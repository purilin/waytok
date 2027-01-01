use crate::model::{Trigger, rgb};
use anyhow::{Context, Result, ensure};
use image::{RgbImage, imageops};
use ndarray::{Array4, ArrayViewD};
use ort::{session::Session, tensor::TensorElementType, value::ValueType};
use serde::Serialize;
use std::{path::Path, sync::atomic::AtomicBool};

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Hit {
    pub x: u32,
    pub y: u32,
    pub score: f32,
}
impl Hit {
    fn exact(x: u32, y: u32) -> Self {
        Self { x, y, score: 1. }
    }
}

pub enum Detector {
    Point(u32, u32),
    Color([u8; 3], u8),
    Template(RgbImage, u8),
    Yolo {
        session: Box<Session>,
        class: Option<usize>,
        threshold: f32,
        size: u32,
    },
}
impl Detector {
    pub fn new(t: &Trigger) -> Result<Self> {
        t.validate()?;
        Ok(match t {
            Trigger::Point { x, y } => Self::Point(*x, *y),
            Trigger::Color { hex, tolerance } => Self::Color(rgb(hex)?, *tolerance),
            Trigger::Template { path, tolerance } => Self::Template(
                image::open(path).context("读取模板失败")?.into_rgb8(),
                *tolerance,
            ),
            Trigger::Yolo {
                path,
                class,
                confidence,
                size,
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
                    threshold: *confidence as f32 / 100.,
                    size: *size,
                }
            }
        })
    }
    pub fn find(&self, img: &RgbImage) -> Result<Option<Hit>> {
        self.find_cancellable(img, &AtomicBool::new(false))
    }
    pub(crate) fn find_cancellable(
        &self,
        img: &RgbImage,
        stop: &AtomicBool,
    ) -> Result<Option<Hit>> {
        crate::desktop::check(stop)?;
        let (w, h) = img.dimensions();
        Ok(match self {
            Self::Point(x, y) => {
                ensure!(*x < w && *y < h, "目标超出画面 {w} × {h}");
                Some(Hit::exact(*x, *y))
            }
            Self::Color(color, t) => img
                .enumerate_pixels()
                .find(|(_, _, p)| near(&p.0, color, *t))
                .map(|(x, y, _)| Hit::exact(x, y)),
            Self::Template(tile, t) => template(img, tile, *t, stop)?,
            Self::Yolo {
                session,
                class,
                threshold,
                size,
            } => {
                let n = *size as usize;
                let scale = *size as f32 / w.max(h) as f32;
                let resized = imageops::resize(
                    img,
                    ((w as f32 * scale).round() as u32).max(1),
                    ((h as f32 * scale).round() as u32).max(1),
                    imageops::FilterType::Triangle,
                );
                let px = (*size - resized.width()) / 2;
                let py = (*size - resized.height()) / 2;
                let mut input = Array4::<f32>::from_elem((1, 3, n, n), 114. / 255.);
                for (x, y, p) in resized.enumerate_pixels() {
                    for c in 0..3 {
                        input[[0, c, (y + py) as usize, (x + px) as usize]] = p[c] as f32 / 255.;
                    }
                }
                let out = session.run(ort::inputs![input]?)?;
                decode(
                    out[0].try_extract_tensor::<f32>()?,
                    *class,
                    *threshold,
                    (w, h),
                    (px, py, scale),
                )?
            }
        })
    }
}
fn near(a: &[u8; 3], b: &[u8; 3], t: u8) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= t)
}
fn template(img: &RgbImage, tile: &RgbImage, t: u8, stop: &AtomicBool) -> Result<Option<Hit>> {
    let (tw, th) = tile.dimensions();
    ensure!(
        tw > 0 && th > 0 && tw <= img.width() && th <= img.height(),
        "模板尺寸超出画面"
    );
    let mid = (tw / 2, th / 2);
    for y in 0..=img.height() - th {
        crate::desktop::check(stop)?;
        'candidate: for x in 0..=img.width() - tw {
            let matches = |(i, j)| near(&img.get_pixel(x + i, y + j).0, &tile.get_pixel(i, j).0, t);
            if ![(0, 0), mid, (tw - 1, th - 1)].into_iter().all(matches) {
                continue;
            }
            for j in 0..th {
                crate::desktop::check(stop)?;
                if !(0..tw).all(|i| matches((i, j))) {
                    continue 'candidate;
                }
            }
            return Ok(Some(Hit::exact(x + mid.0, y + mid.1)));
        }
    }
    Ok(None)
}

// Ultralytics raw Detect or post-NMS boxes in model input pixels.
fn decode(
    data: ArrayViewD<f32>,
    class: Option<usize>,
    threshold: f32,
    (w, h): (u32, u32),
    (px, py, scale): (u32, u32, f32),
) -> Result<Option<Hit>> {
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
    let mut best = None;
    let count = if boxes { shape[1] } else { shape[2] };
    for i in 0..count {
        let (cx, cy, score) = if boxes {
            let at = |j: usize| data[[0, i, j]];
            let id = at(5);
            if !id.is_finite()
                || id < 0.
                || id.fract() != 0.
                || class.is_some_and(|c| c != id as usize)
                || at(2) <= at(0)
                || at(3) <= at(1)
            {
                continue;
            }
            ((at(0) + at(2)) / 2., (at(1) + at(3)) / 2., at(4))
        } else {
            let score = class.map_or_else(
                || (4..shape[1]).map(|j| data[[0, j, i]]).fold(0., f32::max),
                |c| data[[0, c + 4, i]],
            );
            (data[[0, 0, i]], data[[0, 1, i]], score)
        };
        if !(threshold..=1.).contains(&score) || best.is_some_and(|b: Hit| b.score >= score) {
            continue;
        }
        let x = (cx - px as f32) / scale;
        let y = (cy - py as f32) / scale;
        if (0.0..w as f32).contains(&x) && (0.0..h as f32).contains(&y) {
            best = Some(Hit {
                x: x as u32,
                y: y as u32,
                score,
            })
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    #[test]
    fn bottom_right_and_tolerance() {
        let template = |frame, tile, t| template(frame, tile, t, &AtomicBool::new(false));
        let mut frame = RgbImage::new(6, 4);
        let tile = RgbImage::from_pixel(2, 2, Rgb([19, 0, 0]));
        imageops::replace(&mut frame, &tile, 4, 2);
        frame.put_pixel(4, 3, Rgb([20, 0, 0]));
        assert!(template(&frame, &tile, 0).unwrap().is_none());
        assert_eq!(template(&frame, &tile, 1).unwrap(), Some(Hit::exact(5, 3)));
        assert!(template(&tile, &frame, 1).is_err());
        let d = Detector::new(&Trigger::Color {
            hex: "#140000".into(),
            tolerance: 0,
        })
        .unwrap();
        assert_eq!(d.find(&frame).unwrap(), Some(Hit::exact(4, 3)));
        assert!(Detector::Point(6, 1).find(&frame).is_err());
    }
    #[test]
    fn cancels_slow_template_scan() {
        use std::{sync::atomic::Ordering, thread, time::Duration};
        let frame = RgbImage::new(256, 192);
        let mut tile = RgbImage::new(64, 64);
        // Every candidate passes the fast checks, then fails near the end.
        tile.put_pixel(62, 63, Rgb([255, 0, 0]));
        let detector = Detector::Template(tile, 0);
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
            Some(Hit {
                x: 100,
                y: 45,
                score: 0.81
            })
        );
        assert_eq!(detect(None).unwrap().x, 20);
        assert_eq!(detect(Some(1)), None);
    }
    #[test]
    fn yolo_reverses_padding_and_filters_class() {
        let mut a = ndarray::Array3::<f32>::zeros((1, 6, 10));
        a[[0, 0, 0]] = 200.;
        a[[0, 1, 0]] = 250.;
        a[[0, 4, 0]] = 0.75;
        a[[0, 5, 1]] = 0.99; // in padding
        let detect = |class| decode(a.view().into_dyn(), class, 0.6, (320, 160), (0, 160, 2.));
        assert_eq!(
            detect(None).unwrap(),
            Some(Hit {
                x: 100,
                y: 45,
                score: 0.75
            })
        );
        assert_eq!(detect(Some(1)).unwrap(), None);
        assert!(detect(Some(2)).is_err());
    }
}
