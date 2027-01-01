use crate::{
    desktop::{self, Mouse, check, wait},
    model::{Action, Task, Trigger},
    vision::{Detector, Hit},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    io::Cursor,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

#[derive(Serialize)]
pub struct Preview {
    width: u32,
    height: u32,
    url: String,
    hit: Option<Hit>,
    targets: Vec<PreviewTarget>,
}

#[derive(Deserialize)]
pub struct MouseOffset {
    step: usize,
    dx: i32,
    dy: i32,
}

#[derive(Serialize)]
struct PreviewTarget {
    step: usize,
    position: Option<(u32, u32)>,
}

fn preview_targets(
    hit: Option<Hit>,
    size: (u32, u32),
    offsets: &[MouseOffset],
) -> Vec<PreviewTarget> {
    let Some(hit) = hit else { return vec![] };
    offsets
        .iter()
        .map(|offset| PreviewTarget {
            step: offset.step,
            position: desktop::target(hit, offset.dx, offset.dy, size).ok(),
        })
        .collect()
}

pub fn preview(display: &str, trigger: Option<Trigger>) -> Result<Preview> {
    preview_with_offsets(display, trigger, &[])
}

pub fn preview_with_offsets(
    display: &str,
    trigger: Option<Trigger>,
    offsets: &[MouseOffset],
) -> Result<Preview> {
    let img = desktop::capture(display)?;
    let (width, height) = img.dimensions();
    let hit = match trigger {
        Some(t) => Detector::new(&t)?.find(&img)?,
        None => None,
    };
    let mut bytes = Cursor::new(Vec::new());
    img.write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(Preview {
        width,
        height,
        url: format!(
            "data:image/png;base64,{}",
            STANDARD.encode(bytes.into_inner())
        ),
        hit,
        targets: preview_targets(hit, (width, height), offsets),
    })
}

#[derive(Clone, Default, Serialize)]
pub struct Status {
    pub running: bool,
    pub failed: bool,
    pub name: String,
    pub phase: String,
    pub cycles: u64,
    pub fired: u64,
    pub logs: VecDeque<String>,
}
impl Status {
    fn log(&mut self, message: String) {
        if self.logs.len() == 60 {
            self.logs.pop_back();
        }
        self.logs.push_front(message)
    }
}
#[derive(Clone, Default)]
pub struct Runner {
    state: Arc<Mutex<Status>>,
    pub cancel: Arc<AtomicBool>,
}
impl Runner {
    pub fn status(&self) -> Status {
        self.state.lock().unwrap().clone()
    }
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Release)
    }
    pub fn start(&self, task: Task) -> Result<()> {
        task.validate()?;
        let mut s = self.state.lock().unwrap();
        ensure!(!s.running, "请先停止当前任务");
        let session = desktop::SessionGuard::acquire(&task.display)?;
        self.cancel.store(false, Ordering::Release);
        *s = Status {
            running: true,
            name: task.name.clone(),
            phase: "准备中".into(),
            ..Default::default()
        };
        s.log(format!("{} · {} ms 后启动", task.display, task.delay));
        let runner = self.clone();
        let spawn = thread::Builder::new().name("waytok".into()).spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                runner.execute(task, session)
            }));
            let mut s = runner.state.lock().unwrap();
            let stopped = runner.cancel.load(Ordering::Acquire);
            s.failed = !stopped && !matches!(&result, Ok(Ok(())));
            let message = if stopped {
                "已停止".into()
            } else {
                match result {
                    Ok(Ok(())) => "已完成".into(),
                    Ok(Err(e)) => format!("失败 · {e:#}"),
                    Err(_) => "运行异常，请检查 ONNX Runtime 和模型".to_string(),
                }
            };
            s.phase = message.clone();
            s.log(message);
            s.running = false;
        });
        if let Err(err) = spawn {
            s.running = false;
            s.phase = "无法创建线程".into();
            return Err(err.into());
        }
        Ok(())
    }
    fn execute(&self, t: Task, session: desktop::SessionGuard) -> Result<()> {
        let stop = &self.cancel;
        check(stop)?;
        session.verify()?;
        let detector = Detector::new(&t.trigger)?;
        let mouse = if t.actions.iter().any(|a| matches!(a, Action::Mouse { .. })) {
            Some(Mouse::open(&t.display, stop)?)
        } else {
            None
        };
        self.state.lock().unwrap().phase = "等待启动".into();
        wait(t.delay, stop)?;
        let mut visible = false;
        loop {
            check(stop)?;
            self.state.lock().unwrap().phase = "检测中".into();
            session.verify()?;
            let frame = desktop::capture_cancellable(&t.display, stop)?;
            let hit = detector.find_cancellable(&frame, stop)?;
            check(stop)?;
            let fire = hit.is_some()
                && (!t.edge || !visible || matches!(t.trigger, Trigger::Point { .. }));
            visible = hit.is_some();
            self.state.lock().unwrap().cycles += 1;
            if let Some(hit) = hit.filter(|_| fire) {
                for a in &t.actions {
                    if let Action::Mouse { dx, dy, .. } = a {
                        desktop::target(hit, *dx, *dy, frame.dimensions())?;
                    }
                }
                for (i, a) in t.actions.iter().enumerate() {
                    let step = i + 1;
                    self.state.lock().unwrap().phase =
                        format!("执行动作 {step} / {}", t.actions.len());
                    session.verify()?;
                    desktop::perform(&t.display, mouse.as_ref(), a, hit, frame.dimensions(), stop)
                        .with_context(|| format!("第 {step} 步"))?;
                }
                let mut s = self.state.lock().unwrap();
                s.fired += 1;
                let n = s.fired;
                s.log(format!("第 {n} 次 · 命中 ({}, {})", hit.x, hit.y));
                if n == t.count as u64 {
                    return Ok(());
                }
            }
            self.state.lock().unwrap().phase =
                if visible && t.edge && !matches!(t.trigger, Trigger::Point { .. }) {
                    "等待目标消失"
                } else {
                    "等待下次检查"
                }
                .into();
            wait(t.interval, stop)?
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_keeps_step_numbers_and_reports_invalid_offsets() {
        let offsets: Vec<MouseOffset> =
            serde_json::from_str(r#"[{"step":2,"dx":10,"dy":-2},{"step":4,"dx":-6,"dy":0}]"#)
                .unwrap();
        let hit = Hit {
            x: 5,
            y: 5,
            score: 1.0,
        };
        let targets = preview_targets(Some(hit), (16, 10), &offsets);
        assert_eq!(targets[0].step, 2);
        assert_eq!(targets[0].position, Some((15, 3)));
        assert_eq!(targets[1].step, 4);
        assert_eq!(targets[1].position, None);
        assert!(preview_targets(None, (16, 10), &offsets).is_empty());
    }
}
