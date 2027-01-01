use crate::model::{Region, TemplateMode, Trigger, rgb};
use anyhow::{Context, Result, ensure};
pub use image::RgbImage;
use image::{RgbaImage, imageops};
use ndarray::{Array4, ArrayViewD};
use ort::{session::Session, tensor::TensorElementType, value::ValueType};
use serde::Serialize;
use std::{collections::HashSet, io::Cursor, path::Path, sync::atomic::AtomicBool, time::Instant};

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Hit {
    pub x: u32,
    pub y: u32,
    pub score: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbox: Option<Region>,
}

impl Hit {
    pub(crate) fn exact(x: u32, y: u32) -> Self {
        Self {
            x,
            y,
            score: 1.0,
            bbox: None,
        }
    }

    fn translate(self, ox: u32, oy: u32) -> Self {
        Self {
            x: self.x + ox,
            y: self.y + oy,
            score: self.score,
            bbox: self.bbox.map(|b| Region {
                x: b.x + ox,
                y: b.y + oy,
                width: b.width,
                height: b.height,
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DetectReport {
    pub hit: Option<Hit>,
    pub best: Option<Hit>,
    pub hits: Vec<Hit>,
    pub region: Option<Region>,
    pub elapsed_ms: u64,
    pub note: String,
}

pub fn load_rgb(path: &str) -> Result<RgbImage> {
    Ok(image::open(path).context("读取图片失败")?.into_rgb8())
}

pub fn crop_to_png(img: &RgbImage, region: Region) -> Result<Vec<u8>> {
    let roi = clamp_region(region, img.dimensions())?;
    let cropped = imageops::crop_imm(img, roi.x, roi.y, roi.width, roi.height).to_image();
    let mut bytes = Cursor::new(Vec::new());
    cropped.write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

fn clamp_region(region: Region, (w, h): (u32, u32)) -> Result<Region> {
    region.validate()?;
    ensure!(region.x < w && region.y < h, "检测区域超出画面 ({w} × {h})");
    let width = region.width.min(w - region.x);
    let height = region.height.min(h - region.y);
    ensure!(width > 0 && height > 0, "检测区域超出画面");
    Ok(Region {
        x: region.x,
        y: region.y,
        width,
        height,
    })
}

pub enum Detector {
    Always,
    Point(u32, u32),
    Color {
        rgb: [u8; 3],
        tolerance: u8,
        region: Option<Region>,
    },
    Template {
        image: RgbaImage,
        tolerance: u8,
        threshold: f32,
        mode: TemplateMode,
        region: Option<Region>,
    },
    Yolo {
        session: Box<Session>,
        class: Option<usize>,
        threshold: f32,
        size: u32,
        region: Option<Region>,
    },
}

impl Detector {
    pub fn new(t: &Trigger) -> Result<Self> {
        t.validate()?;
        Ok(match t {
            Trigger::Always => Self::Always,
            Trigger::Point { x, y } => Self::Point(*x, *y),
            Trigger::Color {
                hex,
                tolerance,
                region,
            } => Self::Color {
                rgb: rgb(hex)?,
                tolerance: *tolerance,
                region: *region,
            },
            Trigger::Template {
                path,
                tolerance,
                threshold,
                mode,
                region,
            } => {
                let rgba = image::open(path).context("读取模板失败")?.into_rgba8();
                ensure!(rgba.width() > 0 && rgba.height() > 0, "模板图片尺寸无效");
                ensure!(
                    rgba.pixels().any(|p| p[3] >= 128),
                    "模板图片全透明，无法匹配"
                );
                Self::Template {
                    image: rgba,
                    tolerance: *tolerance,
                    threshold: *threshold as f32 / 100.0,
                    mode: *mode,
                    region: *region,
                }
            }
            Trigger::Yolo {
                path,
                class,
                confidence,
                size,
                region,
            } => {
                // ort 2.0-rc.9 panics on missing or incompatible dynamic libraries.
                if let Ok(lib) = std::env::var("ORT_DYLIB_PATH") {
                    let lib = Path::new(&lib);
                    ensure!(
                        !lib.is_absolute() || lib.is_file(),
                        "找不到 ONNX Runtime，请检查 ORT_DYLIB_PATH ({})",
                        lib.display()
                    );
                }
                std::panic::catch_unwind(ort::api).map_err(|_| {
                    anyhow::anyhow!("无法初始化 ONNX Runtime，请检查版本及 ORT_DYLIB_PATH")
                })?;
                let session = Session::builder()?
                    .commit_from_file(path)
                    .context("无法加载 ONNX 模型")?;
                ensure!(
                    session.inputs.len() == 1 && !session.outputs.is_empty(),
                    "需要单输入检测模型"
                );
                let ValueType::Tensor {
                    ty: TensorElementType::Float32,
                    dimensions,
                    ..
                } = &session.inputs[0].input_type
                else {
                    anyhow::bail!("需要 FP32 图像输入");
                };
                let n = i64::from(*size);
                ensure!(
                    dimensions.len() == 4
                        && dimensions
                            .iter()
                            .zip([1, 3, n, n])
                            .all(|(&d, expected)| d == -1 || d == expected),
                    "模型输入为 {dimensions:?}，请检查输入边长（当前 {size}）"
                );
                Self::Yolo {
                    session: Box::new(session),
                    class: *class,
                    threshold: *confidence as f32 / 100.0,
                    size: *size,
                    region: *region,
                }
            }
        })
    }

    pub fn detect(&self, img: &RgbImage) -> Result<DetectReport> {
        self.detect_cancellable(img, &AtomicBool::new(false))
    }

    pub fn find(&self, img: &RgbImage) -> Result<Option<Hit>> {
        Ok(self.detect(img)?.hit)
    }

    pub(crate) fn find_cancellable(
        &self,
        img: &RgbImage,
        stop: &AtomicBool,
    ) -> Result<Option<Hit>> {
        Ok(self.detect_cancellable(img, stop)?.hit)
    }

    pub(crate) fn detect_cancellable(
        &self,
        img: &RgbImage,
        stop: &AtomicBool,
    ) -> Result<DetectReport> {
        crate::desktop::check(stop)?;
        let start = Instant::now();
        let (w, h) = img.dimensions();
        let mut report = match self {
            Self::Always => {
                let hit = Hit::exact(0, 0);
                DetectReport {
                    hit: Some(hit),
                    best: Some(hit),
                    hits: vec![hit],
                    region: None,
                    elapsed_ms: 0,
                    note: "始终命中".into(),
                }
            }
            Self::Point(x, y) => {
                ensure!(*x < w && *y < h, "目标超出画面 {w} × {h}");
                let hit = Hit::exact(*x, *y);
                DetectReport {
                    hit: Some(hit),
                    best: Some(hit),
                    hits: vec![hit],
                    region: None,
                    elapsed_ms: 0,
                    note: format!("固定坐标 ({x}, {y})"),
                }
            }
            Self::Color {
                rgb: color,
                tolerance,
                region,
            } => detect_color(img, *color, *tolerance, *region, stop)?,
            Self::Template {
                image: tile,
                tolerance,
                threshold,
                mode,
                region,
            } => detect_template(img, tile, *tolerance, *threshold, *mode, *region, stop)?,
            Self::Yolo {
                session,
                class,
                threshold,
                size,
                region,
            } => detect_yolo(img, session, *class, *threshold, *size, *region, stop)?,
        };
        report.elapsed_ms = start.elapsed().as_millis() as u64;
        Ok(report)
    }
}

fn near(a: &[u8; 3], b: &[u8; 3], t: u8) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= t)
}

fn max_channel_diff(a: &[u8; 3], b: &[u8; 3]) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

fn detect_color(
    img: &RgbImage,
    color: [u8; 3],
    tolerance: u8,
    region: Option<Region>,
    stop: &AtomicBool,
) -> Result<DetectReport> {
    let (w, h) = img.dimensions();
    let roi = match region {
        Some(r) => Some(clamp_region(r, (w, h))?),
        None => None,
    };
    let (x0, y0, x1, y1) = match roi {
        Some(r) => (r.x, r.y, r.x + r.width, r.y + r.height),
        None => (0, 0, w, h),
    };
    let raw = img.as_raw();
    let stride = w as usize;
    let mut best: Option<(u32, u32, u8)> = None;
    for y in y0..y1 {
        crate::desktop::check(stop)?;
        let row = y as usize * stride;
        for x in x0..x1 {
            let idx = (row + x as usize) * 3;
            let px = [raw[idx], raw[idx + 1], raw[idx + 2]];
            let diff = max_channel_diff(&px, &color);
            if diff <= tolerance {
                let score = 1.0 - diff as f32 / 255.0;
                let hit = Hit {
                    x,
                    y,
                    score,
                    bbox: Some(Region {
                        x,
                        y,
                        width: 1,
                        height: 1,
                    }),
                };
                return Ok(DetectReport {
                    hit: Some(hit),
                    best: Some(hit),
                    hits: vec![hit],
                    region: roi,
                    elapsed_ms: 0,
                    note: format!("色差 {diff} · 相似度 {:.1}%", score * 100.0),
                });
            }
            if best.is_none_or(|(_, _, b_diff)| diff < b_diff) {
                best = Some((x, y, diff));
            }
        }
    }
    let best_hit = best.map(|(x, y, diff)| Hit {
        x,
        y,
        score: 1.0 - diff as f32 / 255.0,
        bbox: Some(Region {
            x,
            y,
            width: 1,
            height: 1,
        }),
    });
    let note = match best {
        Some((_, _, diff)) => format!(
            "未达容差 · 最小色差 {diff} ({:.1}%)",
            (1.0 - diff as f32 / 255.0) * 100.0
        ),
        None => "检测区域为空".into(),
    };
    Ok(DetectReport {
        hit: None,
        best: best_hit,
        hits: vec![],
        region: roi,
        elapsed_ms: 0,
        note,
    })
}

#[derive(Clone, Copy)]
struct TplPixel {
    x: u32,
    y: u32,
    r: u8,
    g: u8,
    b: u8,
    luma_centered: f64,
}

struct PreparedSet {
    pixels: Vec<TplPixel>,
    luma_norm_sq: f64,
    use_zncc: bool,
}

impl PreparedSet {
    fn from_raw_pixels(raw_pixels: Vec<(u32, u32, u8, u8, u8)>) -> Option<Self> {
        let n = raw_pixels.len();
        if n == 0 {
            return None;
        }
        let mut luma_sum = 0.0_f64;
        let lumas: Vec<f64> = raw_pixels
            .iter()
            .map(|&(_, _, r, g, b)| {
                let l = 0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64;
                luma_sum += l;
                l
            })
            .collect();
        let mean = luma_sum / n as f64;
        let mut norm_sq = 0.0_f64;
        let pixels: Vec<TplPixel> = raw_pixels
            .into_iter()
            .zip(lumas)
            .map(|((x, y, r, g, b), l)| {
                let centered = l - mean;
                norm_sq += centered * centered;
                TplPixel {
                    x,
                    y,
                    r,
                    g,
                    b,
                    luma_centered: centered,
                }
            })
            .collect();
        let luma_std = (norm_sq / n as f64).sqrt();
        let use_zncc = luma_std > 1.0 && n >= 4;
        Some(Self {
            pixels,
            luma_norm_sq: norm_sq,
            use_zncc,
        })
    }
}

struct PreparedTemplate {
    w: u32,
    h: u32,
    full: PreparedSet,
    coarse: Option<PreparedSet>,
    probes: Vec<TplPixel>,
}

impl PreparedTemplate {
    fn from_rgba(rgba: &RgbaImage) -> Option<Self> {
        let (w, h) = rgba.dimensions();
        let mut raw_pixels = Vec::new();
        for (x, y, p) in rgba.enumerate_pixels() {
            if p[3] >= 128 {
                raw_pixels.push((x, y, p[0], p[1], p[2]));
            }
        }
        let n = raw_pixels.len();
        if n == 0 {
            return None;
        }
        let coarse = if n > 144 {
            let count = 144;
            let sampled: Vec<_> = (0..count).map(|i| raw_pixels[(i * n) / count]).collect();
            PreparedSet::from_raw_pixels(sampled)
        } else {
            None
        };
        let full = PreparedSet::from_raw_pixels(raw_pixels)?;
        let probe_count = 16.min(full.pixels.len());
        let probes = (0..probe_count)
            .map(|i| full.pixels[(i * full.pixels.len()) / probe_count])
            .collect();
        Some(Self {
            w,
            h,
            full,
            coarse,
            probes,
        })
    }
}

fn score_set(raw: &[u8], fw: usize, ox: u32, oy: u32, set: &PreparedSet, tol: u8) -> f32 {
    let n = set.pixels.len();
    if n == 0 {
        return 0.0;
    }
    let mut total_err: u64 = 0;
    let mut sum_i = 0.0_f64;
    let mut sum_ii = 0.0_f64;
    let mut sum_it = 0.0_f64;
    let ox = ox as usize;
    let oy = oy as usize;
    if set.use_zncc {
        for p in &set.pixels {
            let idx = ((oy + p.y as usize) * fw + (ox + p.x as usize)) * 3;
            let r = raw[idx];
            let g = raw[idx + 1];
            let b = raw[idx + 2];
            let err = r.abs_diff(p.r).saturating_sub(tol) as u32
                + g.abs_diff(p.g).saturating_sub(tol) as u32
                + b.abs_diff(p.b).saturating_sub(tol) as u32;
            total_err += err as u64;
            let il = 0.299 * r as f64 + 0.587 * g as f64 + 0.114 * b as f64;
            sum_i += il;
            sum_ii += il * il;
            sum_it += il * p.luma_centered;
        }
    } else {
        for p in &set.pixels {
            let idx = ((oy + p.y as usize) * fw + (ox + p.x as usize)) * 3;
            let r = raw[idx];
            let g = raw[idx + 1];
            let b = raw[idx + 2];
            let err = r.abs_diff(p.r).saturating_sub(tol) as u32
                + g.abs_diff(p.g).saturating_sub(tol) as u32
                + b.abs_diff(p.b).saturating_sub(tol) as u32;
            total_err += err as u64;
        }
    }
    let n_f = n as f64;
    let color_sim = (1.0 - (total_err as f64 / n_f) / (3.0 * 255.0)).clamp(0.0, 1.0);
    if set.use_zncc {
        let var_i = (sum_ii - (sum_i * sum_i) / n_f).max(0.0);
        let denom = (var_i * set.luma_norm_sq).sqrt();
        let zncc = if denom > 1e-6 {
            (sum_it / denom).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (0.65 * zncc + 0.35 * color_sim) as f32
    } else {
        color_sim as f32
    }
}

fn push_peak(peaks: &mut Vec<(u32, u32, f32)>, x: u32, y: u32, score: f32, limit: usize, sep: u32) {
    if peaks.len() >= limit && score <= peaks[limit - 1].2 {
        return;
    }
    for p in peaks.iter_mut() {
        if p.0.abs_diff(x) <= sep && p.1.abs_diff(y) <= sep {
            if score > p.2 {
                *p = (x, y, score);
                peaks.sort_by(|a, b| b.2.total_cmp(&a.2));
            }
            return;
        }
    }
    peaks.push((x, y, score));
    peaks.sort_by(|a, b| b.2.total_cmp(&a.2));
    if peaks.len() > limit {
        peaks.truncate(limit);
    }
}

// The search only needs factors of two. A 2×2 box average avoids a floating
// point resampling pass and keeps the coarse coordinates aligned on odd widths.
fn half_size(img: &RgbImage) -> RgbImage {
    let (w, h) = img.dimensions();
    let mut out = RgbImage::new(w / 2, h / 2);
    let stride = w as usize * 3;
    for (pair, dest) in img
        .as_raw()
        .chunks_exact(stride * 2)
        .zip(out.chunks_exact_mut((w / 2) as usize * 3))
    {
        let (a, b) = pair.split_at(stride);
        for ((p, q), dst) in a
            .as_chunks::<6>()
            .0
            .iter()
            .zip(b.as_chunks::<6>().0.iter())
            .zip(dest.as_chunks_mut::<3>().0)
        {
            for c in 0..3 {
                dst[c] = ((p[c] as u16 + p[c + 3] as u16 + q[c] as u16 + q[c + 3] as u16 + 2) >> 2)
                    as u8;
            }
        }
    }
    out
}

fn build_frame_pyramid(base: &RgbImage) -> Vec<std::borrow::Cow<'_, RgbImage>> {
    let mut pyr = vec![std::borrow::Cow::Borrowed(base)];
    for _ in 0..4 {
        let prev = pyr.last().unwrap();
        let (pw, ph) = prev.dimensions();
        if pw < 32 || ph < 32 {
            break;
        }
        pyr.push(std::borrow::Cow::Owned(half_size(prev)));
    }
    pyr
}

fn match_exact(
    img: &RgbImage,
    tile: &RgbaImage,
    tol: u8,
    threshold: f32,
    stop: &AtomicBool,
) -> Result<Option<(u32, u32, f32)>> {
    let (tw, th) = tile.dimensions();
    let (sw, sh) = img.dimensions();
    ensure!(tw > 0 && th > 0 && tw <= sw && th <= sh, "模板尺寸超出画面");
    let tpl = PreparedTemplate::from_rgba(tile).context("模板图片全透明，无法匹配")?;
    let total = tpl.full.pixels.len();
    let min_matches = ((total as f64) * (threshold as f64)).ceil() as usize;
    let min_matches = min_matches.clamp(1, total);
    let max_misses = total - min_matches;
    let raw = img.as_raw();
    let fw = sw as usize;
    let use_probes = max_misses < tpl.probes.len();
    let mut best: Option<(u32, u32, f32)> = None;

    for y in 0..=sh - th {
        crate::desktop::check(stop)?;
        'candidate: for x in 0..=sw - tw {
            if use_probes {
                let mut probe_misses = 0usize;
                for p in &tpl.probes {
                    let idx = ((y + p.y) as usize * fw + (x + p.x) as usize) * 3;
                    let px = [raw[idx], raw[idx + 1], raw[idx + 2]];
                    if !near(&px, &[p.r, p.g, p.b], tol) {
                        probe_misses += 1;
                        if probe_misses > max_misses {
                            continue 'candidate;
                        }
                    }
                }
            }
            let mut misses = 0usize;
            for (i, p) in tpl.full.pixels.iter().enumerate() {
                if i & 1023 == 0 {
                    crate::desktop::check(stop)?;
                }
                let idx = ((y + p.y) as usize * fw + (x + p.x) as usize) * 3;
                let px = [raw[idx], raw[idx + 1], raw[idx + 2]];
                if !near(&px, &[p.r, p.g, p.b], tol) {
                    misses += 1;
                    if misses > max_misses {
                        continue 'candidate;
                    }
                }
            }
            let ratio = (total - misses) as f32 / total as f32;
            if best.is_none_or(|b| ratio > b.2) {
                best = Some((x, y, ratio));
                if misses == 0 {
                    return Ok(best);
                }
            }
        }
    }
    Ok(best)
}

// Score neighbouring windows together. Each template pixel now reads one
// contiguous span of the frame, letting LLVM vectorize across candidates.
// Only the coarse pass uses f32; final verification still scores every
// opaque pixel with the original f64 metric.
fn score_span<const N: usize>(
    raw: &[u8],
    fw: usize,
    x: u32,
    y: u32,
    set: &PreparedSet,
    tol: u8,
) -> [f32; N] {
    let mut err = [0u32; N];
    let mut sum = [0f32; N];
    let mut squares = [0f32; N];
    let mut dot = [0f32; N];
    for p in &set.pixels {
        let idx = ((y + p.y) as usize * fw + (x + p.x) as usize) * 3;
        let pixels = &raw[idx..idx + 3 * N];
        for i in 0..N {
            let r = pixels[i * 3];
            let g = pixels[i * 3 + 1];
            let b = pixels[i * 3 + 2];
            err[i] += r.abs_diff(p.r).saturating_sub(tol) as u32
                + g.abs_diff(p.g).saturating_sub(tol) as u32
                + b.abs_diff(p.b).saturating_sub(tol) as u32;
            if set.use_zncc {
                let l = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32 - 128.;
                sum[i] += l;
                squares[i] += l * l;
                dot[i] += l * p.luma_centered as f32;
            }
        }
    }
    let n = set.pixels.len() as f32;
    std::array::from_fn(|i| {
        let color = 1. - err[i] as f32 / (n * 765.);
        if !set.use_zncc {
            return color;
        }
        let var = (squares[i] - sum[i] * sum[i] / n).max(0.);
        let denom = (var * set.luma_norm_sq as f32).sqrt();
        let corr = if denom > 1e-6 {
            (dot[i] / denom).clamp(0., 1.)
        } else {
            0.
        };
        0.65 * corr + 0.35 * color
    })
}

fn match_pyramid(
    frame_pyr: &[std::borrow::Cow<'_, RgbImage>],
    tile: &RgbaImage,
    tol: u8,
    stop: &AtomicBool,
) -> Result<Option<(u32, u32, f32)>> {
    let base = &frame_pyr[0];
    let (sw, sh) = base.dimensions();
    let (tw, th) = tile.dimensions();
    if tw == 0 || th == 0 || tw > sw || th > sh {
        return Ok(None);
    }
    let Some(base_prep) = PreparedTemplate::from_rgba(tile) else {
        return Ok(None);
    };

    let max_x0 = sw - tw;
    let max_y0 = sh - th;
    let positions0 = (max_x0 as u64 + 1) * (max_y0 as u64 + 1);
    if positions0 <= 64 {
        let raw = base.as_raw();
        let fw = sw as usize;
        let mut best: Option<(u32, u32, f32)> = None;
        for y in 0..=max_y0 {
            crate::desktop::check(stop)?;
            for x in 0..=max_x0 {
                let s = score_set(raw, fw, x, y, &base_prep.full, tol);
                if best.is_none_or(|b| s > b.2) {
                    best = Some((x, y, s));
                }
            }
        }
        return Ok(best);
    }

    // Build template pyramid up to available frame pyramid levels.
    let mut tpl_imgs: Vec<RgbaImage> = Vec::new();
    let mut tpl_preps: Vec<PreparedTemplate> = vec![base_prep];
    for level in 1..frame_pyr.len() {
        let (pw, ph) = if level == 1 {
            (tw, th)
        } else {
            tpl_imgs.last().unwrap().dimensions()
        };
        let f_dim = frame_pyr[level - 1].dimensions();
        let should_downscale = pw.min(ph) >= 6 && (pw.max(ph) > 40 || f_dim.0.max(f_dim.1) > 96);
        if !should_downscale {
            break;
        }
        let nw = (pw / 2).max(1);
        let nh = (ph / 2).max(1);
        let next_frame = &frame_pyr[level];
        if nw > next_frame.width() || nh > next_frame.height() {
            break;
        }
        let src = if level == 1 {
            tile
        } else {
            tpl_imgs.last().unwrap()
        };
        let resized = imageops::resize(src, nw, nh, imageops::FilterType::Triangle);
        let Some(prep) = PreparedTemplate::from_rgba(&resized) else {
            break;
        };
        tpl_imgs.push(resized);
        tpl_preps.push(prep);
    }

    let top_level = tpl_preps.len() - 1;
    let top_frame = &frame_pyr[top_level];
    let top_tpl = &tpl_preps[top_level];
    let top_raw = top_frame.as_raw();
    let top_fw = top_frame.width() as usize;
    let max_x = top_frame.width() - top_tpl.w;
    let max_y = top_frame.height() - top_tpl.h;
    let positions = (max_x as u64 + 1) * (max_y as u64 + 1);
    let stride: u32 = if top_tpl.w.min(top_tpl.h) >= 8 && positions > 150_000 {
        2
    } else {
        1
    };
    let sep = (top_tpl.w.min(top_tpl.h) / 4).max(2);
    let coarse_set = top_tpl.coarse.as_ref().unwrap_or(&top_tpl.full);

    let mut peaks: Vec<(u32, u32, f32)> = Vec::with_capacity(16);
    let mut y = 0u32;
    loop {
        crate::desktop::check(stop)?;
        let mut x = 0u32;
        const LANES: usize = 16;
        while stride == 1 && max_x - x >= LANES as u32 {
            let scores = score_span::<LANES>(top_raw, top_fw, x, y, coarse_set, tol);
            for (dx, s) in scores.into_iter().enumerate() {
                push_peak(&mut peaks, x + dx as u32, y, s, 16, sep);
            }
            x += LANES as u32;
        }
        loop {
            let s = score_set(top_raw, top_fw, x, y, coarse_set, tol);
            push_peak(&mut peaks, x, y, s, 16, sep);
            if x >= max_x {
                break;
            }
            x = (x + stride).min(max_x);
        }
        if y >= max_y {
            break;
        }
        y = (y + stride).min(max_y);
    }

    // Refine stride-2 peaks on top level before ascending.
    if stride > 1 {
        let mut refined = Vec::with_capacity(16);
        for &(px, py, _) in &peaks {
            crate::desktop::check(stop)?;
            let x0 = px.saturating_sub(stride);
            let y0 = py.saturating_sub(stride);
            let x1 = (px + stride).min(max_x);
            let y1 = (py + stride).min(max_y);
            for ry in y0..=y1 {
                for rx in x0..=x1 {
                    let s = score_set(top_raw, top_fw, rx, ry, coarse_set, tol);
                    push_peak(&mut refined, rx, ry, s, 16, sep);
                }
            }
        }
        peaks = refined;
    }

    // Ascend pyramid from top_level - 1 down to 0.
    for level in (0..top_level).rev() {
        let frame = &frame_pyr[level];
        let tpl = &tpl_preps[level];
        let raw = frame.as_raw();
        let fw = frame.width() as usize;
        let mx = frame.width() - tpl.w;
        let my = frame.height() - tpl.h;
        let l_sep = (tpl.w.min(tpl.h) / 4).max(2);
        let limit = if level == 0 { 6 } else { 10 };
        let set = tpl.coarse.as_ref().unwrap_or(&tpl.full);
        let radius = 3u32;
        let mut next_peaks = Vec::with_capacity(limit);

        for &(px, py, _) in &peaks {
            crate::desktop::check(stop)?;
            let cx = (px * 2).min(mx);
            let cy = (py * 2).min(my);
            let x0 = cx.saturating_sub(radius);
            let y0 = cy.saturating_sub(radius);
            let x1 = (cx + radius).min(mx);
            let y1 = (cy + radius).min(my);
            for ry in y0..=y1 {
                for rx in x0..=x1 {
                    let s = score_set(raw, fw, rx, ry, set, tol);
                    push_peak(&mut next_peaks, rx, ry, s, limit, l_sep);
                }
            }
        }
        peaks = next_peaks;
    }

    // Final exact full-pixel verification around level-0 top peaks.
    let raw0 = base.as_raw();
    let fw0 = sw as usize;
    let tpl0 = &tpl_preps[0];
    let mut best: Option<(u32, u32, f32)> = None;
    let verify_radius = if tpl0.coarse.is_some() { 1u32 } else { 0u32 };
    for &(px, py, _) in peaks.iter().take(6) {
        crate::desktop::check(stop)?;
        let x0 = px.saturating_sub(verify_radius);
        let y0 = py.saturating_sub(verify_radius);
        let x1 = (px + verify_radius).min(max_x0);
        let y1 = (py + verify_radius).min(max_y0);
        for ry in y0..=y1 {
            for rx in x0..=x1 {
                let s = score_set(raw0, fw0, rx, ry, &tpl0.full, tol);
                if best.is_none_or(|b| s > b.2) {
                    best = Some((rx, ry, s));
                }
            }
        }
    }
    Ok(best)
}

fn make_template_hit(x: u32, y: u32, w: u32, h: u32, score: f32) -> Hit {
    Hit {
        x: x + w / 2,
        y: y + h / 2,
        score,
        bbox: Some(Region {
            x,
            y,
            width: w,
            height: h,
        }),
    }
}

// For native screenshots the template is often a literal crop. Test a few
// separated pixels first, then confirm complete rows byte-for-byte. A bounded
// number of verifications prevents a uniform background dominating the scan.
// Always fall through to the regular detector for noise or transparency.
fn find_crop(frame: &RgbImage, tile: &RgbaImage, stop: &AtomicBool) -> Result<Option<Hit>> {
    let (w, h) = frame.dimensions();
    let (tw, th) = tile.dimensions();
    if tw > w || th > h || tw < 3 || th < 3 || tile.pixels().any(|p| p[3] != 255) {
        return Ok(None);
    }
    let rgb: Vec<[u8; 3]> = tile.pixels().map(|p| [p[0], p[1], p[2]]).collect();
    let (stride, width) = (w as usize, tw as usize);
    let pixels = frame.as_raw().as_chunks::<3>().0;
    let mid = th as usize / 2 * stride + width / 2;
    let last = (th as usize - 1) * stride + width - 1;
    let mut attempts = 0;
    for y in 0..=h - th {
        crate::desktop::check(stop)?;
        let row = &pixels[y as usize * stride..];
        for (x, pixel) in row[..=stride - width].iter().enumerate() {
            if *pixel != rgb[0]
                || row[x + mid] != rgb[th as usize / 2 * width + width / 2]
                || row[x + last] != rgb[rgb.len() - 1]
            {
                continue;
            }
            if rgb.chunks_exact(width).enumerate().all(|(dy, expected)| {
                let start = dy * stride + x;
                &row[start..start + width] == expected
            }) {
                return Ok(Some(make_template_hit(x as u32, y, tw, th, 1.0)));
            }
            attempts += 1;
            if attempts == 64 {
                return Ok(None);
            }
        }
    }
    Ok(None)
}

fn detect_template(
    img: &RgbImage,
    tile: &RgbaImage,
    tol: u8,
    threshold: f32,
    mode: TemplateMode,
    region: Option<Region>,
    stop: &AtomicBool,
) -> Result<DetectReport> {
    let (w, h) = img.dimensions();
    let roi = match region {
        Some(r) => Some(clamp_region(r, (w, h))?),
        None => None,
    };
    let cropped;
    let (search, ox, oy) = match roi {
        Some(r) => {
            cropped = imageops::crop_imm(img, r.x, r.y, r.width, r.height).to_image();
            (&cropped, r.x, r.y)
        }
        None => (img, 0, 0),
    };
    let (sw, sh) = search.dimensions();
    let (tw, th) = tile.dimensions();
    ensure!(tw > 0 && th > 0, "模板图片尺寸无效");

    if mode != TemplateMode::Exact
        && let Some(hit) = find_crop(search, tile, stop)?
    {
        let hit = hit.translate(ox, oy);
        return Ok(DetectReport {
            hit: Some(hit),
            best: Some(hit),
            hits: vec![hit],
            region: roi,
            elapsed_ms: 0,
            note: "缩放 1.00× · 相似度 100.0%".into(),
        });
    }

    match mode {
        TemplateMode::Exact => {
            let best = match_exact(search, tile, tol, threshold, stop)?
                .map(|(x, y, score)| make_template_hit(x, y, tw, th, score).translate(ox, oy));
            let hit = best.filter(|h| h.score >= threshold);
            let note = match hit {
                Some(h) => format!("精确匹配 · 命中率 {:.1}%", h.score * 100.0),
                None => "精确匹配未命中".into(),
            };
            Ok(DetectReport {
                hit,
                best,
                hits: hit.into_iter().collect(),
                region: roi,
                elapsed_ms: 0,
                note,
            })
        }
        TemplateMode::Fast => {
            ensure!(tw <= sw && th <= sh, "模板尺寸超出画面");
            let frame_pyr = build_frame_pyramid(search);
            let best = match_pyramid(&frame_pyr, tile, tol, stop)?
                .map(|(x, y, score)| make_template_hit(x, y, tw, th, score).translate(ox, oy));
            let hit = best.filter(|h| h.score >= threshold);
            let note = match (hit, best) {
                (Some(h), _) => format!("缩放 1.00× · 相似度 {:.1}%", h.score * 100.0),
                (None, Some(b)) => format!("未达阈值 · 最高 {:.1}% (缩放 1.00×)", b.score * 100.0),
                (None, None) => "模板尺寸与画面不匹配".into(),
            };
            Ok(DetectReport {
                hit,
                best,
                hits: hit.into_iter().collect(),
                region: roi,
                elapsed_ms: 0,
                note,
            })
        }
        TemplateMode::Auto => {
            let frame_pyr = build_frame_pyramid(search);
            let early_accept = threshold.max(0.95);
            let mut seen_dims: HashSet<(u32, u32)> = HashSet::new();
            let mut best_candidate: Option<(Hit, f32)> = None;

            // 1. Try 1.0x first when template fits.
            if tw <= sw && th <= sh {
                seen_dims.insert((tw, th));
                if let Some((x, y, score)) = match_pyramid(&frame_pyr, tile, tol, stop)? {
                    let h = make_template_hit(x, y, tw, th, score);
                    best_candidate = Some((h, 1.0));
                    if score >= early_accept {
                        let hit = h.translate(ox, oy);
                        return Ok(DetectReport {
                            hit: Some(hit),
                            best: Some(hit),
                            hits: vec![hit],
                            region: roi,
                            elapsed_ms: 0,
                            note: format!("缩放 1.00× · 相似度 {:.1}%", score * 100.0),
                        });
                    }
                }
            }

            // 2. Build multi-scale candidates.
            let mut scales: Vec<f32> = Vec::with_capacity(20);
            if tw > sw || th > sh {
                let fit = (sw as f32 / tw as f32).min(sh as f32 / th as f32);
                scales.extend([fit, fit * 0.9, fit * 0.8, fit * 0.67, fit * 0.5]);
            }
            scales.extend([
                1.0, 0.8, 1.25, 0.667, 1.5, 0.625, 1.6, 0.5, 2.0, 0.75, 0.9, 1.1, 1.33, 1.75,
            ]);

            let mut dimensions = |s: f32| {
                let nw = (tw as f32 * s).round() as u32;
                let nh = (th as f32 * s).round() as u32;
                (nw >= 4 && nh >= 4 && nw <= sw && nh <= sh && seen_dims.insert((nw, nh)))
                    .then_some((nw, nh, s))
            };
            let eval_scale = |(nw, nh, scale): (u32, u32, f32)| -> Result<Option<(Hit, f32)>> {
                crate::desktop::check(stop)?;
                let resized = imageops::resize(tile, nw, nh, imageops::FilterType::Triangle);
                Ok(match_pyramid(&frame_pyr, &resized, tol, stop)?
                    .map(|(x, y, score)| (make_template_hit(x, y, nw, nh, score), scale)))
            };

            // Share one frame pyramid across scales. Merge in the original order
            // so early acceptance and ties stay deterministic. Avoid concurrent
            // full-size prepared templates when memory would dominate.
            let scales: Vec<_> = scales.into_iter().filter_map(&mut dimensions).collect();
            let workers = if sw as u64 * sh as u64 >= 65_536 && tw as u64 * th as u64 <= 100_000 {
                std::thread::available_parallelism().map_or(1, |n| n.get().min(6))
            } else {
                1
            };
            let mut accepted_early = false;
            'batches: for batch in scales.chunks(workers) {
                let results = std::thread::scope(|scope| {
                    let handles: Vec<_> = batch[1..]
                        .iter()
                        .map(|&dims| scope.spawn(move || eval_scale(dims)))
                        .collect();
                    let mut results = vec![eval_scale(batch[0])];
                    results.extend(handles.into_iter().map(|h| h.join().unwrap()));
                    results
                });
                for result in results {
                    if let Some((hit, scale)) = result?
                        && best_candidate.is_none_or(|(b, _)| hit.score > b.score)
                    {
                        best_candidate = Some((hit, scale));
                        if hit.score >= early_accept {
                            accepted_early = true;
                            break 'batches;
                        }
                    }
                }
            }
            if !accepted_early
                && let Some((b, best_s)) = best_candidate
                && b.score >= (threshold - 0.15).max(0.4)
            {
                for factor in [0.95_f32, 1.05_f32] {
                    if let Some(dims) = dimensions(best_s * factor)
                        && let Some((hit, scale)) = eval_scale(dims)?
                        && best_candidate.is_none_or(|(b, _)| hit.score > b.score)
                    {
                        best_candidate = Some((hit, scale));
                        if hit.score >= early_accept {
                            break;
                        }
                    }
                }
            }

            let best = best_candidate.map(|(h, _)| h.translate(ox, oy));
            let best_scale = best_candidate.map_or(1.0, |(_, s)| s);
            let hit = best.filter(|h| h.score >= threshold);
            let note = match (hit, best) {
                (Some(h), _) => {
                    format!("缩放 {best_scale:.2}× · 相似度 {:.1}%", h.score * 100.0)
                }
                (None, Some(b)) => format!(
                    "未达阈值 · 最高 {:.1}% (缩放 {best_scale:.2}×)",
                    b.score * 100.0
                ),
                (None, None) => "模板尺寸与画面不匹配".into(),
            };
            Ok(DetectReport {
                hit,
                best,
                hits: hit.into_iter().collect(),
                region: roi,
                elapsed_ms: 0,
                note,
            })
        }
    }
}

fn detect_yolo(
    img: &RgbImage,
    session: &Session,
    class: Option<usize>,
    threshold: f32,
    size: u32,
    region: Option<Region>,
    stop: &AtomicBool,
) -> Result<DetectReport> {
    crate::desktop::check(stop)?;
    let (w, h) = img.dimensions();
    let roi = match region {
        Some(r) => Some(clamp_region(r, (w, h))?),
        None => None,
    };
    let cropped;
    let (search, ox, oy) = match roi {
        Some(r) => {
            cropped = imageops::crop_imm(img, r.x, r.y, r.width, r.height).to_image();
            (&cropped, r.x, r.y)
        }
        None => (img, 0, 0),
    };
    let (sw, sh) = search.dimensions();
    let n = size as usize;
    let scale = size as f32 / sw.max(sh) as f32;
    let resized = imageops::resize(
        search,
        ((sw as f32 * scale).round() as u32).max(1),
        ((sh as f32 * scale).round() as u32).max(1),
        imageops::FilterType::Triangle,
    );
    let px = (size - resized.width()) / 2;
    let py = (size - resized.height()) / 2;
    let mut input = Array4::<f32>::from_elem((1, 3, n, n), 114.0 / 255.0);
    for (x, y, p) in resized.enumerate_pixels() {
        for c in 0..3 {
            input[[0, c, (y + py) as usize, (x + px) as usize]] = p[c] as f32 / 255.0;
        }
    }
    crate::desktop::check(stop)?;
    let out = session.run(ort::inputs![input]?)?;
    let mut hits = decode(
        out[0].try_extract_tensor::<f32>()?,
        class,
        threshold,
        (sw, sh),
        (px, py, scale),
    )?;
    for hit in &mut hits {
        *hit = hit.translate(ox, oy);
    }
    let hit = hits.first().copied();
    let note = match hit {
        Some(top) => format!(
            "检测到 {} 个目标 · 最高 {:.1}%",
            hits.len(),
            top.score * 100.0
        ),
        None => "未检测到目标".into(),
    };
    Ok(DetectReport {
        hit,
        best: hit,
        hits,
        region: roi,
        elapsed_ms: 0,
        note,
    })
}

fn clamp_bbox(x1: f32, y1: f32, x2: f32, y2: f32, (w, h): (u32, u32)) -> Region {
    let bx1 = x1.clamp(0.0, (w.saturating_sub(1)) as f32).floor() as u32;
    let by1 = y1.clamp(0.0, (h.saturating_sub(1)) as f32).floor() as u32;
    let bx2 = x2.clamp(0.0, w as f32).ceil() as u32;
    let by2 = y2.clamp(0.0, h as f32).ceil() as u32;
    let bw = bx2.saturating_sub(bx1).max(1).min(w - bx1);
    let bh = by2.saturating_sub(by1).max(1).min(h - by1);
    Region {
        x: bx1,
        y: by1,
        width: bw,
        height: bh,
    }
}

// Ultralytics raw Detect or post-NMS boxes in model input pixels.
fn decode(
    data: ArrayViewD<f32>,
    class: Option<usize>,
    threshold: f32,
    (w, h): (u32, u32),
    (px, py, scale): (u32, u32, f32),
) -> Result<Vec<Hit>> {
    let shape = data.shape();
    let boxes = match shape {
        [1, rows, 6] if *rows > 6 => true,
        [1, channels, anchors] if *channels >= 5 && channels < anchors => false,
        _ => anyhow::bail!("需要 YOLO 输出 [1,4+类别数,N] 或 [1,N,6]，实际 {shape:?}"),
    };
    if !boxes {
        ensure!(
            class.is_none_or(|c| c < shape[1] - 4),
            "类别编号超出模型范围"
        );
    }
    let mut hits = Vec::new();
    let count = if boxes { shape[1] } else { shape[2] };
    for i in 0..count {
        let (cx, cy, bx1, by1, bx2, by2, score) = if boxes {
            let at = |j: usize| data[[0, i, j]];
            let id = at(5);
            if !id.is_finite()
                || id < 0.0
                || id.fract() != 0.0
                || class.is_some_and(|c| c != id as usize)
                || at(2) <= at(0)
                || at(3) <= at(1)
            {
                continue;
            }
            let x1 = (at(0) - px as f32) / scale;
            let y1 = (at(1) - py as f32) / scale;
            let x2 = (at(2) - px as f32) / scale;
            let y2 = (at(3) - py as f32) / scale;
            ((x1 + x2) / 2.0, (y1 + y2) / 2.0, x1, y1, x2, y2, at(4))
        } else {
            let score = class.map_or_else(
                || (4..shape[1]).map(|j| data[[0, j, i]]).fold(0.0, f32::max),
                |c| data[[0, c + 4, i]],
            );
            let cx = (data[[0, 0, i]] - px as f32) / scale;
            let cy = (data[[0, 1, i]] - py as f32) / scale;
            let bw = (data[[0, 2, i]] / scale).max(0.0);
            let bh = (data[[0, 3, i]] / scale).max(0.0);
            (
                cx,
                cy,
                cx - bw / 2.0,
                cy - bh / 2.0,
                cx + bw / 2.0,
                cy + bh / 2.0,
                score,
            )
        };
        if !(threshold..=1.0).contains(&score) {
            continue;
        }
        if (0.0..w as f32).contains(&cx) && (0.0..h as f32).contains(&cy) {
            hits.push(Hit {
                x: cx as u32,
                y: cy as u32,
                score,
                bbox: Some(clamp_bbox(bx1, by1, bx2, by2, (w, h))),
            });
        }
    }
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    Ok(hits)
}

fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let h = if delta <= 1e-6 {
        0.0
    } else if (max - rf).abs() <= 1e-6 {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if (max - gf).abs() <= 1e-6 {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    let h = if h < 0.0 { h + 360.0 } else { h };
    let s = if max <= 1e-6 { 0.0 } else { delta / max };
    (h, s, max)
}

pub fn extract_palette(img: &RgbImage, max_colors: usize) -> Vec<String> {
    if max_colors == 0 || img.width() == 0 || img.height() == 0 {
        return vec![];
    }
    let small = imageops::resize(
        img,
        img.width().min(64),
        img.height().min(64),
        imageops::FilterType::Triangle,
    );
    const HUE_BINS: usize = 18;
    // Bins 0..18 are vibrant chromatic hue bins; bin 18 is neutral fallback.
    let mut bins = [(0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64); HUE_BINS + 1];
    for p in small.pixels() {
        let [r, g, b] = p.0;
        let (h, s, v) = rgb_to_hsv(r, g, b);
        if s >= 0.18 && (0.18..=0.96).contains(&v) {
            let idx = ((h / 20.0).floor() as usize).min(HUE_BINS - 1);
            let w = (0.4 + s * (1.0 - (v - 0.6).abs())) as f64;
            bins[idx].0 += w;
            bins[idx].1 += r as f64 * w;
            bins[idx].2 += g as f64 * w;
            bins[idx].3 += b as f64 * w;
        } else if (0.12..=0.92).contains(&v) {
            let w = 0.25_f64;
            bins[HUE_BINS].0 += w;
            bins[HUE_BINS].1 += r as f64 * w;
            bins[HUE_BINS].2 += g as f64 * w;
            bins[HUE_BINS].3 += b as f64 * w;
        }
    }
    let mut candidates: Vec<(f64, [u8; 3])> = bins[..HUE_BINS]
        .iter()
        .filter(|b| b.0 > 0.0)
        .map(|b| {
            (
                b.0,
                [
                    (b.1 / b.0).round().clamp(0.0, 255.0) as u8,
                    (b.2 / b.0).round().clamp(0.0, 255.0) as u8,
                    (b.3 / b.0).round().clamp(0.0, 255.0) as u8,
                ],
            )
        })
        .collect();
    if candidates.is_empty() && bins[HUE_BINS].0 > 0.0 {
        let b = bins[HUE_BINS];
        candidates.push((
            b.0,
            [
                (b.1 / b.0).round().clamp(0.0, 255.0) as u8,
                (b.2 / b.0).round().clamp(0.0, 255.0) as u8,
                (b.3 / b.0).round().clamp(0.0, 255.0) as u8,
            ],
        ));
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut chosen: Vec<[u8; 3]> = Vec::with_capacity(max_colors);
    for (_, rgb) in candidates {
        let distinct = chosen.iter().all(|c| {
            let dr = rgb[0] as i32 - c[0] as i32;
            let dg = rgb[1] as i32 - c[1] as i32;
            let db = rgb[2] as i32 - c[2] as i32;
            dr * dr + dg * dg + db * db >= 36 * 36
        });
        if distinct {
            chosen.push(rgb);
            if chosen.len() == max_colors {
                break;
            }
        }
    }
    chosen
        .into_iter()
        .map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, Rgba};

    fn synthetic_scene(w: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            let r = ((x.wrapping_mul(7) ^ y.wrapping_mul(13)) % 200 + 20) as u8;
            let g = ((x.wrapping_mul(3) + y.wrapping_mul(11)) % 180 + 30) as u8;
            let b = ((x.wrapping_mul(17) + y.wrapping_mul(5)) % 190 + 25) as u8;
            Rgb([r, g, b])
        })
    }

    fn draw_badge(img: &mut RgbImage, ox: u32, oy: u32, w: u32, h: u32) {
        for y in 0..h {
            for x in 0..w {
                let border = x < 3 || y < 3 || x + 3 >= w || y + 3 >= h;
                let diag = (x * h).abs_diff(y * w) < w.max(h) * 2;
                let px = if border {
                    Rgb([240, 60, 40])
                } else if diag {
                    Rgb([250, 230, 50])
                } else {
                    Rgb([30, 120, 220])
                };
                img.put_pixel(ox + x, oy + y, px);
            }
        }
    }

    #[test]
    #[ignore = "run with --release --ignored --nocapture for timing"]
    fn benchmark_template_detection() {
        let frame = synthetic_scene(2560, 1440);
        let mut scene = frame.clone();
        draw_badge(&mut scene, 1801, 987, 64, 48);
        let tile = to_rgba(&imageops::crop_imm(&scene, 1801, 987, 64, 48).to_image());
        for mode in [TemplateMode::Fast, TemplateMode::Auto] {
            let detector = Detector::Template {
                image: tile.clone(),
                tolerance: 12,
                threshold: 0.85,
                mode,
                region: None,
            };
            for (input, present) in [(&frame, false), (&scene, true)] {
                let start = Instant::now();
                for _ in 0..3 {
                    let hit = detector.find(input).unwrap();
                    assert_eq!(hit.map(|h| (h.x, h.y)), present.then_some((1833, 1011)));
                }
                eprintln!(
                    "{mode:?} present={present} average {:?}",
                    start.elapsed() / 3
                );
            }
        }
    }

    fn to_rgba(rgb: &RgbImage) -> RgbaImage {
        RgbaImage::from_fn(rgb.width(), rgb.height(), |x, y| {
            let p = rgb.get_pixel(x, y).0;
            Rgba([p[0], p[1], p[2], 255])
        })
    }

    #[test]
    fn bottom_right_and_tolerance() {
        let mut frame = RgbImage::new(6, 4);
        let tile_rgb = RgbImage::from_pixel(2, 2, Rgb([19, 0, 0]));
        imageops::replace(&mut frame, &tile_rgb, 4, 2);
        frame.put_pixel(4, 3, Rgb([20, 0, 0]));
        let tile = to_rgba(&tile_rgb);

        let exact0 = Detector::Template {
            image: tile.clone(),
            tolerance: 0,
            threshold: 1.0,
            mode: TemplateMode::Exact,
            region: None,
        };
        assert!(exact0.find(&frame).unwrap().is_none());

        let exact1 = Detector::Template {
            image: tile.clone(),
            tolerance: 1,
            threshold: 1.0,
            mode: TemplateMode::Exact,
            region: None,
        };
        assert_eq!(
            exact1.find(&frame).unwrap(),
            Some(Hit {
                x: 5,
                y: 3,
                score: 1.0,
                bbox: Some(Region {
                    x: 4,
                    y: 2,
                    width: 2,
                    height: 2,
                }),
            })
        );

        let oversized_exact = Detector::Template {
            image: to_rgba(&frame),
            tolerance: 1,
            threshold: 1.0,
            mode: TemplateMode::Exact,
            region: None,
        };
        assert!(oversized_exact.find(&tile_rgb).is_err());

        let d = Detector::new(&Trigger::Color {
            hex: "#140000".into(),
            tolerance: 0,
            region: None,
        })
        .unwrap();
        assert_eq!(
            d.find(&frame).unwrap(),
            Some(Hit {
                x: 4,
                y: 3,
                score: 1.0,
                bbox: Some(Region {
                    x: 4,
                    y: 3,
                    width: 1,
                    height: 1,
                }),
            })
        );
        assert!(Detector::Point(6, 1).find(&frame).is_err());
    }

    #[test]
    fn cancels_slow_template_scan() {
        use std::{sync::atomic::Ordering, thread, time::Duration};
        let frame = RgbImage::new(256, 192);
        let mut tile = RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 255]));
        // Every candidate passes the distributed probes, then fails near the end.
        tile.put_pixel(62, 63, Rgba([255, 0, 0, 255]));
        let detector = Detector::Template {
            image: tile,
            tolerance: 0,
            threshold: 1.0,
            mode: TemplateMode::Exact,
            region: None,
        };
        let stop = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(10));
                stop.store(true, Ordering::Release);
            });
            let err = detector.find_cancellable(&frame, &stop).unwrap_err();
            assert_eq!(err.to_string(), "已停止");
        });
    }

    #[test]
    fn template_self_match_exact_bbox_and_score() {
        let frame = synthetic_scene(240, 160);
        let detector = Detector::Template {
            image: to_rgba(&frame),
            tolerance: 12,
            threshold: 0.85,
            mode: TemplateMode::Auto,
            region: None,
        };
        let report = detector.detect(&frame).unwrap();
        let hit = report.hit.expect("self match should hit");
        assert!(hit.score > 0.999, "score={}", hit.score);
        assert_eq!(
            hit.bbox,
            Some(Region {
                x: 0,
                y: 0,
                width: 240,
                height: 160,
            })
        );
    }

    #[test]
    fn template_multiscale_matches_larger_and_smaller_templates() {
        // Full-frame 2x larger template vs frame
        let small_frame = synthetic_scene(160, 100);
        let double_tpl = to_rgba(&imageops::resize(
            &small_frame,
            320,
            200,
            imageops::FilterType::Triangle,
        ));
        let det_2x_full = Detector::Template {
            image: double_tpl,
            tolerance: 12,
            threshold: 0.85,
            mode: TemplateMode::Auto,
            region: None,
        };
        let rep = det_2x_full.detect(&small_frame).unwrap();
        let hit = rep.hit.expect("2x larger full-frame template should hit");
        assert!(hit.score >= 0.85, "score={}", hit.score);
        assert_eq!(
            hit.bbox,
            Some(Region {
                x: 0,
                y: 0,
                width: 160,
                height: 100,
            })
        );

        // Badge inside a scene: test 1.5x larger template and 0.67x smaller template
        let mut scene = synthetic_scene(240, 180);
        draw_badge(&mut scene, 90, 60, 48, 36);
        let badge_1x = imageops::crop_imm(&scene, 90, 60, 48, 36).to_image();

        // 1.5x larger template (72x54) -> matches at scale ~0.67
        let badge_15x = to_rgba(&imageops::resize(
            &badge_1x,
            72,
            54,
            imageops::FilterType::Triangle,
        ));
        let det_15x = Detector::Template {
            image: badge_15x,
            tolerance: 12,
            threshold: 0.82,
            mode: TemplateMode::Auto,
            region: None,
        };
        let hit_15x = det_15x
            .detect(&scene)
            .unwrap()
            .hit
            .expect("1.5x larger badge template should hit");
        assert!(hit_15x.x.abs_diff(90 + 24) <= 4, "hit={hit_15x:?}");
        assert!(hit_15x.y.abs_diff(60 + 18) <= 4, "hit={hit_15x:?}");

        // 0.67x smaller template (32x24) -> matches at scale ~1.5
        let badge_067x = to_rgba(&imageops::resize(
            &badge_1x,
            32,
            24,
            imageops::FilterType::Triangle,
        ));
        let det_067x = Detector::Template {
            image: badge_067x,
            tolerance: 12,
            threshold: 0.82,
            mode: TemplateMode::Auto,
            region: None,
        };
        let hit_067x = det_067x
            .detect(&scene)
            .unwrap()
            .hit
            .expect("0.67x smaller badge template should hit");
        assert!(hit_067x.x.abs_diff(90 + 24) <= 4, "hit={hit_067x:?}");
        assert!(hit_067x.y.abs_diff(60 + 18) <= 4, "hit={hit_067x:?}");

        // 1.6x fractional-scale template (77x58) -> matches at scale 0.625 (e.g. 2560x1440 @ 1.6x)
        let badge_16x = to_rgba(&imageops::resize(
            &badge_1x,
            77,
            58,
            imageops::FilterType::Triangle,
        ));
        let det_16x = Detector::Template {
            image: badge_16x,
            tolerance: 12,
            threshold: 0.85,
            mode: TemplateMode::Auto,
            region: None,
        };
        let hit_16x = det_16x
            .detect(&scene)
            .unwrap()
            .hit
            .expect("1.6x fractional-scale badge template should hit");
        assert!(hit_16x.x.abs_diff(90 + 24) <= 4, "hit={hit_16x:?}");
        assert!(hit_16x.y.abs_diff(60 + 18) <= 4, "hit={hit_16x:?}");
    }

    #[test]
    fn template_rgba_transparency_ignores_transparent_corners() {
        let mut scene = RgbImage::from_pixel(160, 120, Rgb([210, 180, 40]));
        draw_badge(&mut scene, 50, 40, 32, 32);

        // Template has transparent 8px border filled with black RGB (0,0,0,0)
        let mut tpl = RgbaImage::from_pixel(48, 48, Rgba([0, 0, 0, 0]));
        for y in 0..32 {
            for x in 0..32 {
                let p = scene.get_pixel(50 + x, 40 + y).0;
                tpl.put_pixel(x + 8, y + 8, Rgba([p[0], p[1], p[2], 255]));
            }
        }
        let det = Detector::Template {
            image: tpl,
            tolerance: 12,
            threshold: 0.90,
            mode: TemplateMode::Auto,
            region: None,
        };
        let hit = det
            .detect(&scene)
            .unwrap()
            .hit
            .expect("transparent-border template should hit on bright background");
        assert!(hit.score > 0.99, "score={}", hit.score);
        assert!(hit.x.abs_diff(50 + 16) <= 1, "hit={hit:?}");
        assert!(hit.y.abs_diff(40 + 16) <= 1, "hit={hit:?}");
    }

    #[test]
    fn template_with_noise_and_flat_solid_template_no_nan() {
        let mut scene = synthetic_scene(160, 120);
        draw_badge(&mut scene, 40, 30, 36, 36);
        let tpl = to_rgba(&imageops::crop_imm(&scene, 40, 30, 36, 36).to_image());

        // Add ±8 noise to the badge in the scene
        for y in 30..66 {
            for x in 40..76 {
                let p = scene.get_pixel_mut(x, y);
                let d: i16 = if (x + y) % 2 == 0 { 8 } else { -8 };
                for c in 0..3 {
                    p.0[c] = (p.0[c] as i16 + d).clamp(0, 255) as u8;
                }
            }
        }
        let det_noisy = Detector::Template {
            image: tpl,
            tolerance: 12,
            threshold: 0.90,
            mode: TemplateMode::Fast,
            region: None,
        };
        let hit = det_noisy
            .detect(&scene)
            .unwrap()
            .hit
            .expect("noisy badge should hit");
        assert!(
            hit.score.is_finite() && hit.score >= 0.95,
            "score={}",
            hit.score
        );

        // Solid-color flat template (zero luminance variance -> must not produce NaN)
        let mut flat_scene = RgbImage::from_pixel(100, 80, Rgb([20, 20, 20]));
        let patch = RgbImage::from_pixel(20, 20, Rgb([100, 180, 240]));
        imageops::replace(&mut flat_scene, &patch, 60, 40);
        let det_flat = Detector::Template {
            image: to_rgba(&patch),
            tolerance: 5,
            threshold: 0.95,
            mode: TemplateMode::Auto,
            region: None,
        };
        let flat_hit = det_flat
            .detect(&flat_scene)
            .unwrap()
            .hit
            .expect("solid flat template should hit");
        assert!(flat_hit.score.is_finite() && flat_hit.score > 0.99);
        assert_eq!(flat_hit.x, 70);
        assert_eq!(flat_hit.y, 50);

        // Translucent HUD button with shifted background brightness/tint
        let mut hud_scene = synthetic_scene(180, 130);
        draw_badge(&mut hud_scene, 70, 45, 44, 44);
        let hud_tpl = to_rgba(&imageops::crop_imm(&hud_scene, 70, 45, 44, 44).to_image());
        // Simulate 25% translucent overlay/background shift on the live frame
        for y in 45..89 {
            for x in 70..114 {
                let p = hud_scene.get_pixel_mut(x, y);
                p.0[0] = ((p.0[0] as f32) * 0.78 + 30.0).clamp(0.0, 255.0) as u8;
                p.0[1] = ((p.0[1] as f32) * 0.78 + 40.0).clamp(0.0, 255.0) as u8;
                p.0[2] = ((p.0[2] as f32) * 0.78 + 55.0).clamp(0.0, 255.0) as u8;
            }
        }
        let det_hud = Detector::Template {
            image: hud_tpl,
            tolerance: 12,
            threshold: 0.85,
            mode: TemplateMode::Auto,
            region: None,
        };
        let hud_hit = det_hud
            .detect(&hud_scene)
            .unwrap()
            .hit
            .expect("translucent HUD template should hit");
        assert!(hud_hit.score >= 0.85, "score={}", hud_hit.score);
        assert_eq!((hud_hit.x, hud_hit.y), (92, 67));
    }

    #[test]
    fn region_roi_filters_color_template_and_maps_coordinates() {
        let mut frame = RgbImage::from_pixel(120, 90, Rgb([10, 10, 10]));
        // Target 1 at (10, 10), Target 2 at (65, 45)
        frame.put_pixel(10, 10, Rgb([250, 0, 0]));
        frame.put_pixel(65, 45, Rgb([250, 0, 0]));
        draw_badge(&mut frame, 15, 15, 24, 24);
        draw_badge(&mut frame, 75, 50, 24, 24);
        let badge_tpl = to_rgba(&imageops::crop_imm(&frame, 75, 50, 24, 24).to_image());

        let right_roi = Region {
            x: 60,
            y: 40,
            width: 60,
            height: 50,
        };
        let empty_roi = Region {
            x: 42,
            y: 0,
            width: 15,
            height: 40,
        };

        // Color ROI
        let color_in = Detector::new(&Trigger::Color {
            hex: "#FA0000".into(),
            tolerance: 0,
            region: Some(right_roi),
        })
        .unwrap();
        let c_hit = color_in.find(&frame).unwrap().unwrap();
        assert_eq!((c_hit.x, c_hit.y), (65, 45));

        let color_out = Detector::new(&Trigger::Color {
            hex: "#FA0000".into(),
            tolerance: 0,
            region: Some(empty_roi),
        })
        .unwrap();
        assert!(color_out.find(&frame).unwrap().is_none());

        // Template ROI
        let tpl_in = Detector::Template {
            image: badge_tpl.clone(),
            tolerance: 10,
            threshold: 0.90,
            mode: TemplateMode::Auto,
            region: Some(right_roi),
        };
        let t_hit = tpl_in.find(&frame).unwrap().unwrap();
        assert_eq!(
            t_hit.bbox,
            Some(Region {
                x: 75,
                y: 50,
                width: 24,
                height: 24,
            })
        );
        assert_eq!((t_hit.x, t_hit.y), (87, 62));

        let tpl_out = Detector::Template {
            image: badge_tpl,
            tolerance: 10,
            threshold: 0.90,
            mode: TemplateMode::Auto,
            region: Some(empty_roi),
        };
        assert!(tpl_out.find(&frame).unwrap().is_none());

        // ROI translation check for YOLO hits
        let roi_hit = Hit {
            x: 15,
            y: 12,
            score: 0.9,
            bbox: Some(Region {
                x: 5,
                y: 4,
                width: 20,
                height: 16,
            }),
        }
        .translate(right_roi.x, right_roi.y);
        assert_eq!((roi_hit.x, roi_hit.y), (75, 52));
        assert_eq!(
            roi_hit.bbox,
            Some(Region {
                x: 65,
                y: 44,
                width: 20,
                height: 16,
            })
        );
    }

    #[test]
    fn extract_palette_returns_hex_colors() {
        let mut img = RgbImage::from_pixel(64, 64, Rgb([30, 140, 230]));
        for y in 0..32 {
            for x in 0..32 {
                img.put_pixel(x, y, Rgb([230, 70, 50]));
            }
        }
        let palette = extract_palette(&img, 4);
        assert!(palette.len() >= 2, "palette={palette:?}");
        for hex in &palette {
            assert!(rgb(hex).is_ok(), "invalid hex {hex}");
        }
    }

    #[test]
    fn yolo_nms_boxes_use_center_and_skip_padding() {
        let mut a = ndarray::Array3::<f32>::zeros((1, 300, 6));
        for (i, row) in [
            [160., 200., 240., 300., 0.81, 2.],
            [20., 0., 60., 30., 0.99, 2.],
            [20., 220., 60., 260., 0.93, 0.],
        ]
        .iter()
        .enumerate()
        {
            for (j, x) in row.iter().enumerate() {
                a[[0, i, j]] = *x;
            }
        }
        let detect =
            |class| decode(a.view().into_dyn(), class, 0.6, (320, 160), (0, 160, 2.)).unwrap();
        assert_eq!(
            detect(Some(2)),
            vec![Hit {
                x: 100,
                y: 45,
                score: 0.81,
                bbox: Some(Region {
                    x: 80,
                    y: 20,
                    width: 40,
                    height: 50,
                }),
            }]
        );
        let all = detect(None);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].x, 20);
        assert_eq!(all[1].x, 100);
        assert!(detect(Some(1)).is_empty());
    }

    #[test]
    fn yolo_reverses_padding_and_filters_class() {
        let mut a = ndarray::Array3::<f32>::zeros((1, 6, 10));
        a[[0, 0, 0]] = 200.;
        a[[0, 1, 0]] = 250.;
        a[[0, 2, 0]] = 40.;
        a[[0, 3, 0]] = 20.;
        a[[0, 4, 0]] = 0.75;
        a[[0, 5, 1]] = 0.99; // in padding
        let detect = |class| decode(a.view().into_dyn(), class, 0.6, (320, 160), (0, 160, 2.));
        assert_eq!(
            detect(None).unwrap(),
            vec![Hit {
                x: 100,
                y: 45,
                score: 0.75,
                bbox: Some(Region {
                    x: 90,
                    y: 40,
                    width: 20,
                    height: 10,
                }),
            }]
        );
        assert!(detect(Some(1)).unwrap().is_empty());
        assert!(detect(Some(2)).is_err());
    }
}
