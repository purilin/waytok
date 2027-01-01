use crate::model::{Trigger, rgb};
use anyhow::{Context, Result, ensure};
use image::{RgbImage, imageops};
use ndarray::{Array4, ArrayViewD};
use ort::session::Session;
use serde::Serialize;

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
                ensure!(
                    (1..=100).contains(confidence) && (160..=1536).contains(size),
                    "请检查模型输入大小和置信度"
                );
                let session = Session::builder()?
                    .commit_from_file(path)
                    .context("无法加载 ONNX 模型")?;
                ensure!(
                    session.inputs.len() == 1 && !session.outputs.is_empty(),
                    "需要单输入检测模型"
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
            Self::Template(tile, t) => template(img, tile, *t)?,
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
fn template(img: &RgbImage, tile: &RgbImage, t: u8) -> Result<Option<Hit>> {
    let (tw, th) = tile.dimensions();
    ensure!(
        tw > 0 && th > 0 && tw <= img.width() && th <= img.height(),
        "模板尺寸超出画面"
    );
    let mid = (tw / 2, th / 2);
    for y in 0..=img.height() - th {
        for x in 0..=img.width() - tw {
            let matches = |(i, j)| near(&img.get_pixel(x + i, y + j).0, &tile.get_pixel(i, j).0, t);
            if [(0, 0), mid, (tw - 1, th - 1)].into_iter().all(matches)
                && tile.enumerate_pixels().all(|(i, j, _)| matches((i, j)))
            {
                return Ok(Some(Hit::exact(x + mid.0, y + mid.1)));
            }
        }
    }
    Ok(None)
}

// Ultralytics raw Detect export, [batch, 4 + classes, anchors].
fn decode(
    data: ArrayViewD<f32>,
    class: Option<usize>,
    threshold: f32,
    (w, h): (u32, u32),
    (px, py, scale): (u32, u32, f32),
) -> Result<Option<Hit>> {
    let shape = data.shape();
    ensure!(
        shape.len() == 3 && shape[0] == 1 && shape[1] >= 5 && shape[1] < shape[2],
        "需要 YOLO 原始输出 [1,4+类别数,N]，实际 {shape:?}"
    );
    ensure!(
        class.is_none_or(|c| c < shape[1] - 4),
        "类别编号超出模型范围"
    );
    let mut best = None;
    for i in 0..shape[2] {
        let score = class.map_or_else(
            || (4..shape[1]).map(|j| data[[0, j, i]]).fold(0., f32::max),
            |c| data[[0, c + 4, i]],
        );
        if !(threshold..=1.).contains(&score) || best.is_some_and(|b: Hit| b.score >= score) {
            continue;
        }
        let x = (data[[0, 0, i]] - px as f32) / scale;
        let y = (data[[0, 1, i]] - py as f32) / scale;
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
