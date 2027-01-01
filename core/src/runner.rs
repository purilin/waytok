use crate::{
    desktop::{self, Mouse, check, wait},
    model::{Action, Task, Trigger},
    vision::{Detector, Hit},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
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
}
pub fn preview(display: &str, trigger: Option<Trigger>) -> Result<Preview> {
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
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runner.execute(task)));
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
    fn execute(&self, t: Task) -> Result<()> {
        let stop = &self.cancel;
        wait(t.delay, stop)?;
        let detector = Detector::new(&t.trigger)?;
        let mouse = if t.actions.iter().any(|a| matches!(a, Action::Mouse { .. })) {
            Some(Mouse::open(&t.display, stop)?)
        } else {
            None
        };
        let mut visible = false;
        loop {
            check(stop)?;
            self.state.lock().unwrap().phase = "检测中".into();
            let frame = desktop::capture(&t.display)?;
            let hit = detector.find(&frame)?;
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
    fn serialized_task_has_exclusive_run_and_stops_during_delay() {
        let t:Task=serde_json::from_str(r##"{"id":"t","name":"test","display":"wayland-0","trigger":{"kind":"color","hex":"#ff0000","tolerance":1},"actions":[{"kind":"mouse","button":"left","dx":0,"dy":0}],"count":1,"edge":false,"delay":30000,"interval":100}"##).unwrap();
        let r = Runner::default();
        r.start(t.clone()).unwrap();
        assert!(r.start(t).is_err());
        r.stop();
        for _ in 0..100 {
            if !r.status().running {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(r.status().phase, "已停止");
        assert_eq!(r.status().cycles, 0);
    }
}
