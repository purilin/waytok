use crate::{
    desktop::{self, Mouse, check, wait},
    model::{Action, MouseTarget, Region, Task, Trigger},
    vision::{DetectReport, Detector, Hit, RgbImage, extract_palette},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    io::Cursor,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Serialize)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub url: String,
    pub hit: Option<Hit>,
    pub best: Option<Hit>,
    pub hits: Vec<Hit>,
    pub region: Option<Region>,
    pub elapsed_ms: u64,
    pub note: String,
    pub targets: Vec<PreviewTarget>,
    pub palette: Vec<String>,
}

#[derive(Deserialize)]
pub struct MouseOffset {
    pub step: usize,
    pub dx: i32,
    pub dy: i32,
}

#[derive(Serialize)]
pub struct PreviewTarget {
    pub step: usize,
    pub position: Option<(u32, u32)>,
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

pub fn preview_image(
    img: &RgbImage,
    trigger: Option<Trigger>,
    offsets: &[MouseOffset],
) -> Result<Preview> {
    let (width, height) = img.dimensions();
    let report = match trigger {
        Some(t) => Detector::new(&t)?.detect(img)?,
        None => DetectReport {
            hit: None,
            best: None,
            hits: vec![],
            region: None,
            elapsed_ms: 0,
            note: String::new(),
        },
    };
    let mut bytes = Cursor::new(Vec::new());
    img.write_to(&mut bytes, image::ImageFormat::Png)?;
    let palette = extract_palette(img, 5);
    Ok(Preview {
        width,
        height,
        url: format!(
            "data:image/png;base64,{}",
            STANDARD.encode(bytes.into_inner())
        ),
        hit: report.hit,
        best: report.best,
        hits: report.hits,
        region: report.region,
        elapsed_ms: report.elapsed_ms,
        note: report.note,
        targets: preview_targets(report.hit, (width, height), offsets),
        palette,
    })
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
    preview_image(&img, trigger, offsets)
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

fn compile_detectors(task: &Task) -> Result<HashMap<Vec<usize>, Detector>> {
    let mut map = HashMap::new();
    if !matches!(task.trigger, Trigger::Always) {
        map.insert(vec![], Detector::new(&task.trigger)?);
    }
    compile_action_detectors(&task.actions, &mut Vec::new(), &mut map)?;
    Ok(map)
}

fn compile_action_detectors(
    actions: &[Action],
    prefix: &mut Vec<usize>,
    map: &mut HashMap<Vec<usize>, Detector>,
) -> Result<()> {
    for (i, action) in actions.iter().enumerate() {
        prefix.push(i);
        match action {
            Action::IfDetected {
                trigger,
                then,
                otherwise,
                ..
            } => {
                map.insert(prefix.clone(), Detector::new(trigger)?);
                prefix.push(0);
                compile_action_detectors(then, prefix, map)?;
                prefix.pop();
                prefix.push(1);
                compile_action_detectors(otherwise, prefix, map)?;
                prefix.pop();
            }
            Action::WaitUntil {
                trigger,
                then,
                on_timeout,
                ..
            } => {
                map.insert(prefix.clone(), Detector::new(trigger)?);
                prefix.push(0);
                compile_action_detectors(then, prefix, map)?;
                prefix.pop();
                prefix.push(1);
                compile_action_detectors(on_timeout, prefix, map)?;
                prefix.pop();
            }
            Action::Repeat { steps, .. } => {
                prefix.push(0);
                compile_action_detectors(steps, prefix, map)?;
                prefix.pop();
            }
            _ => (),
        }
        prefix.pop();
    }
    Ok(())
}

struct ExecCtx<'a> {
    runner: &'a Runner,
    display: &'a str,
    session: &'a desktop::SessionGuard,
    mouse: Option<&'a Mouse>,
    detectors: &'a HashMap<Vec<usize>, Detector>,
    edge_state: HashMap<Vec<usize>, bool>,
    stop: &'a AtomicBool,
}

impl ExecCtx<'_> {
    fn ensure_frame<'f>(
        &self,
        current_frame: &'f mut Option<RgbImage>,
        frame_size: &mut Option<(u32, u32)>,
    ) -> Result<&'f RgbImage> {
        if current_frame.is_none() {
            self.session.verify()?;
            let frame = desktop::capture_cancellable(self.display, self.stop)?;
            *frame_size = Some(frame.dimensions());
            *current_frame = Some(frame);
        }
        Ok(current_frame.as_ref().unwrap())
    }

    fn ensure_frame_size(
        &self,
        current_frame: &mut Option<RgbImage>,
        frame_size: &mut Option<(u32, u32)>,
    ) -> Result<(u32, u32)> {
        if let Some(size) = *frame_size {
            Ok(size)
        } else {
            Ok(self.ensure_frame(current_frame, frame_size)?.dimensions())
        }
    }

    fn set_phase(&self, phase: impl Into<String>) {
        self.runner.state.lock().unwrap().phase = phase.into();
    }
}

fn execute_steps(
    ctx: &mut ExecCtx<'_>,
    actions: &[Action],
    path: &mut Vec<usize>,
    current_frame: &mut Option<RgbImage>,
    frame_size: &mut Option<(u32, u32)>,
    active_hit: &mut Option<Hit>,
    did_act: &mut bool,
) -> Result<()> {
    let total = actions.len();
    for (i, a) in actions.iter().enumerate() {
        check(ctx.stop)?;
        let step = i + 1;
        path.push(i);
        let result = match a {
            Action::Mouse { .. }
            | Action::Key { .. }
            | Action::Text { .. }
            | Action::Wait { .. }
            | Action::Command { .. } => {
                ctx.set_phase(format!("执行动作 {step} / {total}"));
                ctx.session.verify()?;
                let needs_frame_size = matches!(
                    a,
                    Action::Mouse {
                        target: MouseTarget::Hit,
                        ..
                    }
                ) && active_hit.is_some();
                let size = if needs_frame_size {
                    ctx.ensure_frame_size(current_frame, frame_size)?
                } else {
                    frame_size.unwrap_or((0, 0))
                };
                desktop::perform(ctx.display, ctx.mouse, a, *active_hit, size, ctx.stop)
                    .with_context(|| format!("第 {step} 步"))?;
                *did_act = true;
                *current_frame = None;
                Ok(())
            }
            Action::IfDetected {
                trigger,
                edge,
                then,
                otherwise,
            } => {
                ctx.set_phase(format!("条件检测 · 第 {step} 步"));
                let detector = &ctx.detectors[path.as_slice()];
                let hit = {
                    let frame = ctx.ensure_frame(current_frame, frame_size)?;
                    detector.find_cancellable(frame, ctx.stop)?
                };
                check(ctx.stop)?;
                let was_visible = ctx
                    .edge_state
                    .get(path.as_slice())
                    .copied()
                    .unwrap_or(false);
                let fire = hit.is_some()
                    && (!*edge || !was_visible || matches!(trigger, Trigger::Point { .. }));
                ctx.edge_state.insert(path.clone(), hit.is_some());
                if let Some(h) = hit.filter(|_| fire) {
                    *active_hit = Some(h);
                    path.push(0);
                    let r = execute_steps(
                        ctx,
                        then,
                        path,
                        current_frame,
                        frame_size,
                        active_hit,
                        did_act,
                    );
                    path.pop();
                    r
                } else if !otherwise.is_empty() {
                    path.push(1);
                    let r = execute_steps(
                        ctx,
                        otherwise,
                        path,
                        current_frame,
                        frame_size,
                        active_hit,
                        did_act,
                    );
                    path.pop();
                    r
                } else {
                    Ok(())
                }
            }
            Action::WaitUntil {
                timeout,
                interval,
                then,
                on_timeout,
                ..
            } => {
                let deadline = Instant::now() + Duration::from_millis(*timeout);
                let detector = &ctx.detectors[path.as_slice()];
                loop {
                    check(ctx.stop)?;
                    ctx.set_phase(format!("等待目标出现 · 第 {step} 步"));
                    let hit = {
                        let frame = ctx.ensure_frame(current_frame, frame_size)?;
                        detector.find_cancellable(frame, ctx.stop)?
                    };
                    check(ctx.stop)?;
                    if let Some(h) = hit {
                        *active_hit = Some(h);
                        path.push(0);
                        let r = execute_steps(
                            ctx,
                            then,
                            path,
                            current_frame,
                            frame_size,
                            active_hit,
                            did_act,
                        );
                        path.pop();
                        break r;
                    }
                    if Instant::now() >= deadline {
                        if !on_timeout.is_empty() {
                            path.push(1);
                            let r = execute_steps(
                                ctx,
                                on_timeout,
                                path,
                                current_frame,
                                frame_size,
                                active_hit,
                                did_act,
                            );
                            path.pop();
                            break r;
                        }
                        break Ok(());
                    }
                    *current_frame = None;
                    let left = deadline.saturating_duration_since(Instant::now());
                    wait((*interval).min(left.as_millis() as u64), ctx.stop)?;
                }
            }
            Action::Repeat { times, steps } => {
                let mut r = Ok(());
                for iter in 1..=*times {
                    check(ctx.stop)?;
                    ctx.set_phase(format!("重复执行 {iter} / {times}"));
                    path.push(0);
                    r = execute_steps(
                        ctx,
                        steps,
                        path,
                        current_frame,
                        frame_size,
                        active_hit,
                        did_act,
                    );
                    path.pop();
                    if r.is_err() {
                        break;
                    }
                }
                r
            }
        };
        path.pop();
        result?;
    }
    Ok(())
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
        let detectors = compile_detectors(&t)?;
        let mouse = if t.uses_mouse() {
            Some(Mouse::open(&t.display, stop)?)
        } else {
            None
        };
        self.state.lock().unwrap().phase = "等待启动".into();
        wait(t.delay, stop)?;

        let mut ctx = ExecCtx {
            runner: self,
            display: &t.display,
            session: &session,
            mouse: mouse.as_ref(),
            detectors: &detectors,
            edge_state: HashMap::new(),
            stop,
        };

        if matches!(t.trigger, Trigger::Always) {
            loop {
                check(stop)?;
                session.verify()?;
                let mut current_frame = None;
                let mut frame_size = None;
                let mut active_hit: Option<Hit> = None;
                let mut did_act = false;
                let mut path = Vec::new();
                execute_steps(
                    &mut ctx,
                    &t.actions,
                    &mut path,
                    &mut current_frame,
                    &mut frame_size,
                    &mut active_hit,
                    &mut did_act,
                )?;
                let done = {
                    let mut s = self.state.lock().unwrap();
                    s.cycles += 1;
                    if did_act {
                        s.fired += 1;
                        let n = s.fired;
                        if let Some(h) = active_hit {
                            s.log(format!("第 {n} 次 · 命中 ({}, {})", h.x, h.y));
                        } else {
                            s.log(format!("第 {n} 次 · 执行完成"));
                        }
                        t.count > 0 && n == t.count as u64
                    } else {
                        false
                    }
                };
                if done {
                    return Ok(());
                }
                self.state.lock().unwrap().phase = "等待下次检查".into();
                wait(t.interval, stop)?;
            }
        }

        let top_detector = &detectors[&vec![]];
        let mut visible = false;
        loop {
            check(stop)?;
            self.state.lock().unwrap().phase = "检测中".into();
            session.verify()?;
            let frame = desktop::capture_cancellable(&t.display, stop)?;
            let hit = top_detector.find_cancellable(&frame, stop)?;
            check(stop)?;
            let fire = hit.is_some()
                && (!t.edge || !visible || matches!(t.trigger, Trigger::Point { .. }));
            visible = hit.is_some();
            self.state.lock().unwrap().cycles += 1;
            if let Some(hit) = hit.filter(|_| fire) {
                let dims = frame.dimensions();
                for a in &t.actions {
                    if let Action::Mouse {
                        target: MouseTarget::Hit,
                        dx,
                        dy,
                        ..
                    } = a
                    {
                        desktop::target(hit, *dx, *dy, dims)?;
                    }
                }
                let mut current_frame = Some(frame);
                let mut frame_size = Some(dims);
                let mut active_hit = Some(hit);
                let mut did_act = false;
                let mut path = Vec::new();
                execute_steps(
                    &mut ctx,
                    &t.actions,
                    &mut path,
                    &mut current_frame,
                    &mut frame_size,
                    &mut active_hit,
                    &mut did_act,
                )?;
                let mut s = self.state.lock().unwrap();
                s.fired += 1;
                let n = s.fired;
                s.log(format!("第 {n} 次 · 命中 ({}, {})", hit.x, hit.y));
                if t.count > 0 && n == t.count as u64 {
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
    use crate::model::{Button, default_wait_interval, default_wait_timeout};
    use image::Rgb;

    #[test]
    fn preview_keeps_step_numbers_and_reports_invalid_offsets() {
        let offsets: Vec<MouseOffset> =
            serde_json::from_str(r#"[{"step":2,"dx":10,"dy":-2},{"step":4,"dx":-6,"dy":0}]"#)
                .unwrap();
        let hit = Hit {
            x: 5,
            y: 5,
            score: 1.0,
            bbox: None,
        };
        let targets = preview_targets(Some(hit), (16, 10), &offsets);
        assert_eq!(targets[0].step, 2);
        assert_eq!(targets[0].position, Some((15, 3)));
        assert_eq!(targets[1].step, 4);
        assert_eq!(targets[1].position, None);
        assert!(preview_targets(None, (16, 10), &offsets).is_empty());
    }

    #[test]
    fn preview_image_returns_report_targets_and_palette() {
        let mut img = RgbImage::from_pixel(32, 24, Rgb([20, 110, 220]));
        img.put_pixel(10, 8, Rgb([250, 40, 40]));
        let trigger = Trigger::Color {
            hex: "#FA2828".into(),
            tolerance: 0,
            region: None,
        };
        let offsets = vec![MouseOffset {
            step: 1,
            dx: 2,
            dy: -3,
        }];
        let preview = preview_image(&img, Some(trigger), &offsets).unwrap();
        assert_eq!((preview.width, preview.height), (32, 24));
        assert!(preview.url.starts_with("data:image/png;base64,"));
        let hit = preview.hit.unwrap();
        assert_eq!((hit.x, hit.y), (10, 8));
        assert_eq!(preview.hits.len(), 1);
        assert_eq!(preview.targets.len(), 1);
        assert_eq!(preview.targets[0].position, Some((12, 5)));
        assert!(!preview.palette.is_empty());
    }

    #[test]
    fn compiles_detectors_for_nested_workflow() {
        let task = Task {
            id: "nested-1".into(),
            name: "nested".into(),
            display: "wayland-0".into(),
            trigger: Trigger::Always,
            actions: vec![Action::Repeat {
                times: 2,
                steps: vec![Action::WaitUntil {
                    trigger: Trigger::Point { x: 1, y: 2 },
                    timeout: default_wait_timeout(),
                    interval: default_wait_interval(),
                    then: vec![Action::IfDetected {
                        trigger: Trigger::Color {
                            hex: "#112233".into(),
                            tolerance: 5,
                            region: None,
                        },
                        edge: false,
                        then: vec![Action::Mouse {
                            button: Button::Left,
                            target: MouseTarget::Hit,
                            dx: 0,
                            dy: 0,
                            hold: 0,
                        }],
                        otherwise: vec![],
                    }],
                    on_timeout: vec![Action::IfDetected {
                        trigger: Trigger::Point { x: 3, y: 4 },
                        edge: true,
                        then: vec![],
                        otherwise: vec![],
                    }],
                }],
            }],
            interval: 200,
            delay: 0,
            count: 1,
            edge: false,
        };
        let compiled = compile_detectors(&task).unwrap();
        assert!(!compiled.contains_key(&vec![]));
        assert!(compiled.contains_key(&vec![0, 0, 0]));
        assert!(compiled.contains_key(&vec![0, 0, 0, 0, 0]));
        assert!(compiled.contains_key(&vec![0, 0, 0, 1, 0]));
        assert_eq!(compiled.len(), 3);
    }
}
