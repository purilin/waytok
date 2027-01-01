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

#[derive(Serialize)]
pub struct LiveFrameMeta {
    pub width: u32,
    pub height: u32,
    #[serde(flatten)]
    pub report: DetectReport,
    pub targets: Vec<PreviewTarget>,
}

pub fn encode_preview_jpeg(img: &RgbImage, max_width: u32, quality: u8) -> Result<Vec<u8>> {
    crate::jpeg::encode(img, max_width, quality)
}

pub fn detect_with_detector(
    img: &RgbImage,
    detector: Option<&Detector>,
    offsets: &[MouseOffset],
    stop: &AtomicBool,
) -> Result<LiveFrameMeta> {
    let (width, height) = img.dimensions();
    let report = match detector {
        Some(d) => d.detect_cancellable(img, stop)?,
        None => DetectReport {
            hit: None,
            best: None,
            hits: vec![],
            region: None,
            elapsed_ms: 0,
            note: String::new(),
        },
    };
    Ok(LiveFrameMeta {
        width,
        height,
        targets: preview_targets(report.hit, (width, height), offsets),
        report,
    })
}

pub fn preview_image(
    img: &RgbImage,
    trigger: Option<Trigger>,
    offsets: &[MouseOffset],
) -> Result<Preview> {
    let detector = trigger.as_ref().map(Detector::new).transpose()?;
    let LiveFrameMeta {
        width,
        height,
        report,
        targets,
    } = detect_with_detector(img, detector.as_ref(), offsets, &AtomicBool::new(false))?;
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
        targets,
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
    pub detections: u64,
    pub fired: u64,
    pub active_step: Vec<usize>,
    pub completed_steps: Vec<Vec<usize>>,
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

#[derive(Clone)]
struct LatestFrame {
    display: String,
    image: Arc<RgbImage>,
    captured_at: Instant,
}

#[derive(Clone, Default)]
pub struct Runner {
    state: Arc<Mutex<Status>>,
    pub cancel: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<LatestFrame>>>,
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
    capturer: Option<desktop::LiveCapturer>,
    detectors: &'a HashMap<Vec<usize>, Detector>,
    edge_state: HashMap<Vec<usize>, bool>,
    stop: &'a AtomicBool,
}

impl ExecCtx<'_> {
    fn capture(&mut self) -> Result<Arc<RgbImage>> {
        self.session.verify()?;
        if self.capturer.is_none() {
            self.capturer = Some(desktop::LiveCapturer::open(self.display, self.stop)?);
        }
        let image = Arc::new(self.capturer.as_mut().unwrap().capture(self.stop)?);
        *self.runner.latest.lock().unwrap() = Some(LatestFrame {
            display: self.display.to_owned(),
            image: image.clone(),
            captured_at: Instant::now(),
        });
        Ok(image)
    }

    fn ensure_frame<'f>(
        &mut self,
        current_frame: &'f mut Option<Arc<RgbImage>>,
        frame_size: &mut Option<(u32, u32)>,
    ) -> Result<&'f RgbImage> {
        if current_frame.is_none() {
            let frame = self.capture()?;
            *frame_size = Some(frame.dimensions());
            *current_frame = Some(frame);
        }
        Ok(current_frame.as_ref().unwrap().as_ref())
    }

    fn ensure_frame_size(
        &mut self,
        current_frame: &mut Option<Arc<RgbImage>>,
        frame_size: &mut Option<(u32, u32)>,
    ) -> Result<(u32, u32)> {
        if let Some(size) = *frame_size {
            Ok(size)
        } else {
            Ok(self.ensure_frame(current_frame, frame_size)?.dimensions())
        }
    }

    fn detect(
        &mut self,
        detector: &Detector,
        current_frame: &mut Option<Arc<RgbImage>>,
        frame_size: &mut Option<(u32, u32)>,
    ) -> Result<Option<Hit>> {
        let frame = self.ensure_frame(current_frame, frame_size)?;
        let hit = detector.find_cancellable(frame, self.stop)?;
        self.runner.state.lock().unwrap().detections += 1;
        Ok(hit)
    }

    fn set_phase(&self, phase: impl Into<String>) {
        self.runner.state.lock().unwrap().phase = phase.into();
    }
}

#[derive(Debug, PartialEq)]
enum Flow {
    Continue,
    Restart,
}

fn execute_steps(
    ctx: &mut ExecCtx<'_>,
    actions: &[Action],
    path: &mut Vec<usize>,
    current_frame: &mut Option<Arc<RgbImage>>,
    frame_size: &mut Option<(u32, u32)>,
    active_hit: &mut Option<Hit>,
    did_act: &mut bool,
) -> Result<Flow> {
    let total = actions.len();
    for (i, a) in actions.iter().enumerate() {
        check(ctx.stop)?;
        let step = i + 1;
        path.push(i);
        ctx.runner
            .state
            .lock()
            .unwrap()
            .active_step
            .clone_from(path);
        let result = match a {
            Action::Restart { .. } => Ok(Flow::Restart),
            Action::Mouse { .. }
            | Action::Key { .. }
            | Action::Text { .. }
            | Action::Wait { .. }
            | Action::Command { .. } => {
                ctx.set_phase(format!(
                    "{} {step} / {total}",
                    a.name().unwrap_or("执行动作")
                ));
                ctx.session.verify()?;
                let needs_frame_size = matches!(
                    a,
                    Action::Mouse {
                        target: MouseTarget::Hit,
                        ..
                    }
                ) && active_hit.is_some()
                    || matches!(
                        a,
                        Action::Mouse {
                            target: MouseTarget::Point,
                            ..
                        }
                    );
                let size = if needs_frame_size {
                    ctx.ensure_frame_size(current_frame, frame_size)?
                } else {
                    frame_size.unwrap_or((0, 0))
                };
                desktop::perform(ctx.display, ctx.mouse, a, *active_hit, size, ctx.stop)
                    .with_context(|| format!("第 {step} 步"))?;
                *did_act = true;
                *current_frame = None;
                Ok(Flow::Continue)
            }
            Action::IfDetected {
                trigger,
                edge,
                then,
                otherwise,
                ..
            } => {
                ctx.set_phase(format!("条件检测 · 第 {step} 步"));
                let detector = &ctx.detectors[path.as_slice()];
                let hit = ctx.detect(detector, current_frame, frame_size)?;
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
                } else if hit.is_none() && !otherwise.is_empty() {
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
                    Ok(Flow::Continue)
                }
            }
            Action::WaitUntil {
                timeout,
                interval,
                then,
                on_timeout,
                ..
            } => {
                let deadline =
                    (*timeout > 0).then(|| Instant::now() + Duration::from_millis(*timeout));
                let detector = &ctx.detectors[path.as_slice()];
                loop {
                    check(ctx.stop)?;
                    let tick = Instant::now();
                    ctx.set_phase(format!("等待目标出现 · 第 {step} 步"));
                    let hit = ctx.detect(detector, current_frame, frame_size)?;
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
                    if deadline.is_some_and(|end| Instant::now() >= end) {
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
                        break Ok(Flow::Continue);
                    }
                    *current_frame = None;
                    let left = deadline.map_or(Duration::from_millis(*interval), |end| {
                        end.saturating_duration_since(Instant::now())
                    });
                    wait(
                        remaining(*interval, tick).min(left.as_millis() as u64),
                        ctx.stop,
                    )?;
                }
            }
            Action::Repeat { times, steps, .. } => {
                let mut r = Ok(Flow::Continue);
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
                    if !matches!(r, Ok(Flow::Continue)) {
                        break;
                    }
                }
                r
            }
        };
        let flow = result?;
        {
            let mut state = ctx.runner.state.lock().unwrap();
            if !state.completed_steps.contains(path) {
                state.completed_steps.push(path.clone());
            }
            path.pop();
            state.active_step.clone_from(path);
        }
        if flow == Flow::Restart {
            return Ok(flow);
        }
    }
    Ok(Flow::Continue)
}

fn remaining(interval: u64, tick: Instant) -> u64 {
    interval.saturating_sub(tick.elapsed().as_millis() as u64)
}

impl Runner {
    pub fn status(&self) -> Status {
        self.state.lock().unwrap().clone()
    }
    pub fn latest_frame(&self, display: &str, max_age: Duration) -> Option<Arc<RgbImage>> {
        let latest = self.latest.lock().unwrap();
        let latest = latest.as_ref()?;
        (latest.display == display && latest.captured_at.elapsed() <= max_age)
            .then(|| latest.image.clone())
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
        *self.latest.lock().unwrap() = None;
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
            s.active_step.clear();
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
        let mouse = Mouse::open_for_task(&t.display, t.uses_mouse(), t.uses_keyboard(), stop)?;
        self.state.lock().unwrap().phase = "等待启动".into();
        wait(t.delay, stop)?;

        let mut ctx = ExecCtx {
            runner: self,
            display: &t.display,
            session: &session,
            mouse: mouse.as_ref(),
            capturer: None,
            detectors: &detectors,
            edge_state: HashMap::new(),
            stop,
        };

        let top_detector = detectors.get(&Vec::new());
        let edge = t.edge && !matches!(t.trigger, Trigger::Point { .. });
        let mut visible = false;
        loop {
            let tick = Instant::now();
            check(stop)?;
            let mut current_frame = None;
            let mut frame_size = None;
            let mut active_hit = None;
            if let Some(detector) = top_detector {
                ctx.set_phase("检测中");
                active_hit = ctx.detect(detector, &mut current_frame, &mut frame_size)?;
                let fire = active_hit.is_some() && (!edge || !visible);
                visible = active_hit.is_some();
                if !fire {
                    {
                        let mut state = self.state.lock().unwrap();
                        state.cycles += 1;
                        state.phase = if visible {
                            "等待目标消失"
                        } else {
                            "等待下次检查"
                        }
                        .into();
                    }
                    wait(remaining(t.interval, tick), stop)?;
                    continue;
                }
            } else {
                session.verify()?;
            }
            self.state.lock().unwrap().completed_steps.clear();
            let mut did_act = false;
            let flow = execute_steps(
                &mut ctx,
                &t.actions,
                &mut Vec::new(),
                &mut current_frame,
                &mut frame_size,
                &mut active_hit,
                &mut did_act,
            )?;
            {
                let mut s = self.state.lock().unwrap();
                s.cycles += 1;
                if flow == Flow::Restart {
                    s.phase = "从头开始".into();
                    // Re-enter the root trigger even if the previous hit is still visible.
                    visible = false;
                } else {
                    if did_act || top_detector.is_some() {
                        s.fired += 1;
                        let n = s.fired;
                        if let Some(h) = active_hit {
                            s.log(format!("第 {n} 次 · 命中 ({}, {})", h.x, h.y));
                        } else {
                            s.log(format!("第 {n} 次 · 执行完成"));
                        }
                        if t.count > 0 && n == t.count as u64 {
                            return Ok(());
                        }
                    }
                    s.phase = if visible && edge {
                        "等待目标消失"
                    } else {
                        "等待下次检查"
                    }
                    .into();
                }
            }
            // Poll on a start-to-start cadence. Preserve the configured cooldown after actions.
            wait(
                if flow == Flow::Restart {
                    remaining(16, tick)
                } else if did_act {
                    t.interval
                } else {
                    remaining(t.interval, tick)
                },
                stop,
            )?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Button, default_wait_interval, default_wait_timeout};
    use image::Rgb;

    #[test]
    fn restart_escapes_every_branch_and_skips_following_actions() {
        use std::{fs, os::unix::net::UnixListener};
        let dir = std::env::temp_dir().join(format!("waytok-restart-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let display = "wayland-test";
        let _socket = UnixListener::bind(dir.join(display)).unwrap();
        let session = desktop::SessionGuard::at(&dir, display).unwrap();
        let task: Task = serde_json::from_str(
            r##"{
          "id":"test", "name":"test", "display":"wayland-test", "delay":0,
          "interval":16, "edge":false, "count":1,
          "actions":[
            {"kind":"repeat", "times":4,"steps":[
              {"kind":"ifDetected","trigger":{"kind":"color","hex":"#000000","tolerance":0},
               "then":[{"kind":"waitUntil", "trigger":{"kind":"point","x":0,"y":0},
                 "then":[{"kind":"restart","name":"retry"}]}]},
              {"kind":"wait","ms":0}]},
            {"kind":"wait","ms":0}]
        }"##,
        )
        .unwrap();
        task.validate().unwrap();
        let detectors = compile_detectors(&task).unwrap();
        let runner = Runner::default();
        let mut ctx = ExecCtx {
            runner: &runner,
            display,
            session: &session,
            mouse: None,
            capturer: None,
            detectors: &detectors,
            edge_state: HashMap::new(),
            stop: &runner.cancel,
        };
        let mut path = vec![];
        let mut did_act = false;
        let flow = execute_steps(
            &mut ctx,
            &task.actions,
            &mut path,
            &mut Some(Arc::new(RgbImage::new(1, 1))),
            &mut None,
            &mut None,
            &mut did_act,
        )
        .unwrap();
        assert_eq!(flow, Flow::Restart);
        assert!(!did_act && path.is_empty());
        let status = runner.status();
        assert!(status.active_step.is_empty());
        assert_eq!(status.detections, 2);
        assert_eq!(status.completed_steps[0], [0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(status.completed_steps.len(), 4);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn latest_frame_is_shared_only_for_matching_display_and_fresh_age() {
        let runner = Runner::default();
        let image = Arc::new(RgbImage::from_pixel(2, 2, Rgb([1, 2, 3])));
        *runner.latest.lock().unwrap() = Some(LatestFrame {
            display: "gamescope-0".into(),
            image: image.clone(),
            captured_at: Instant::now() - Duration::from_secs(1),
        });
        assert!(
            runner
                .latest_frame("gamescope-0", Duration::from_millis(100))
                .is_none()
        );
        assert!(
            runner
                .latest_frame("wayland-0", Duration::from_secs(5))
                .is_none()
        );
        *runner.latest.lock().unwrap() = Some(LatestFrame {
            display: "gamescope-0".into(),
            image: image.clone(),
            captured_at: Instant::now(),
        });
        let shared = runner
            .latest_frame("gamescope-0", Duration::from_secs(5))
            .unwrap();
        assert!(Arc::ptr_eq(&shared, &image));
    }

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
                name: None,
                times: 2,
                steps: vec![Action::WaitUntil {
                    name: None,
                    trigger: Trigger::Point { x: 1, y: 2 },
                    timeout: default_wait_timeout(),
                    interval: default_wait_interval(),
                    then: vec![Action::IfDetected {
                        name: None,
                        trigger: Trigger::Color {
                            hex: "#112233".into(),
                            tolerance: 5,
                            region: None,
                        },
                        edge: false,
                        then: vec![Action::Mouse {
                            name: None,
                            x: 0,
                            y: 0,
                            button: Button::Left,
                            target: MouseTarget::Hit,
                            dx: 0,
                            dy: 0,
                            hold: 0,
                        }],
                        otherwise: vec![],
                    }],
                    on_timeout: vec![Action::IfDetected {
                        name: None,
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
