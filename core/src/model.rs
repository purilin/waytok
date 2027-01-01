use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

pub const MAX_ACTION_DEPTH: usize = 8;

pub const fn default_template_tolerance() -> u8 {
    12
}

pub const fn default_template_threshold() -> u8 {
    85
}

pub const fn default_wait_timeout() -> u64 {
    10_000
}

pub const fn default_wait_interval() -> u64 {
    33
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum MouseTarget {
    #[default]
    Hit,
    Point,
    Current,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Region {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.width > 0 && self.height > 0, "检测区域宽高需大于 0");
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TemplateMode {
    #[default]
    Auto,
    Fast,
    Exact,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub name: String,
    pub display: String,
    #[serde(default)]
    pub trigger: Trigger,
    pub actions: Vec<Action>,
    pub interval: u64,
    pub delay: u64,
    pub count: u32,
    pub edge: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Trigger {
    #[default]
    Always,
    Point {
        x: u32,
        y: u32,
    },
    Color {
        hex: String,
        tolerance: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<Region>,
    },
    Template {
        path: String,
        #[serde(default = "default_template_tolerance")]
        tolerance: u8,
        #[serde(default = "default_template_threshold")]
        threshold: u8,
        #[serde(default)]
        mode: TemplateMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<Region>,
    },
    Yolo {
        path: String,
        class: Option<usize>,
        confidence: u8,
        size: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<Region>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    Mouse {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        button: Button,
        #[serde(default)]
        target: MouseTarget,
        #[serde(default)]
        x: u32,
        #[serde(default)]
        y: u32,
        #[serde(default)]
        dx: i32,
        #[serde(default)]
        dy: i32,
        #[serde(default, skip_serializing_if = "is_zero_u64")]
        hold: u64,
    },
    Key {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        chord: String,
    },
    Text {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        text: String,
    },
    Wait {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        ms: u64,
    },
    Command {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        script: String,
    },
    IfDetected {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        trigger: Trigger,
        #[serde(default)]
        edge: bool,
        #[serde(default)]
        then: Vec<Action>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        otherwise: Vec<Action>,
    },
    WaitUntil {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        trigger: Trigger,
        #[serde(default = "default_wait_timeout")]
        timeout: u64,
        #[serde(default = "default_wait_interval")]
        interval: u64,
        #[serde(default)]
        then: Vec<Action>,
        #[serde(default, alias = "onTimeout", skip_serializing_if = "Vec::is_empty")]
        on_timeout: Vec<Action>,
    },
    Repeat {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        times: u32,
        #[serde(default)]
        steps: Vec<Action>,
    },
    Restart {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Button {
    Left,
    Right,
    Middle,
    Double,
    Move,
}

pub(crate) fn valid_display(s: &str) -> bool {
    if s.contains('/') || s.contains('\0') || s.ends_with(".lock") {
        return false;
    }
    if let Some(rest) = s.strip_prefix("wayland-") {
        return !rest.is_empty();
    }
    if let Some(rest) = s.strip_prefix("gamescope-") {
        // Only gamescope-<digits> are display sockets (excludes gamescope-0-ei,
        // gamescope-0-ei.lock, gamescope-limiter-*, etc.).
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    false
}

pub fn rgb(hex: &str) -> Result<[u8; 3]> {
    ensure!(
        hex.len() == 7 && hex.starts_with('#') && hex.is_ascii(),
        "颜色格式应为 #RRGGBB"
    );
    Ok([
        u8::from_str_radix(&hex[1..3], 16)?,
        u8::from_str_radix(&hex[3..5], 16)?,
        u8::from_str_radix(&hex[5..7], 16)?,
    ])
}

pub fn key_args(chord: &str) -> Result<Vec<String>> {
    let mut parts = chord.split('+').map(str::trim).collect::<Vec<_>>();
    let key = parts.pop().unwrap();
    ensure!(
        !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        "请使用键名，例如 Return 或 ctrl+c"
    );
    let mut args = vec![];
    for m in &parts {
        let m = m.to_ascii_lowercase();
        ensure!(
            matches!(m.as_str(), "ctrl" | "alt" | "shift" | "logo"),
            "修饰键支持 ctrl、alt、shift、logo"
        );
        args.extend(["-M".to_string(), m]);
    }
    args.extend(["-k".to_string(), key.into()]);
    for m in parts.iter().rev() {
        args.extend(["-m".to_string(), m.to_ascii_lowercase()]);
    }
    Ok(args)
}

impl Trigger {
    pub fn region(&self) -> Option<Region> {
        match self {
            Self::Always | Self::Point { .. } => None,
            Self::Color { region, .. }
            | Self::Template { region, .. }
            | Self::Yolo { region, .. } => *region,
        }
    }

    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Always | Self::Point { .. } => (),
            Self::Color { hex, region, .. } => {
                rgb(hex)?;
                if let Some(r) = region {
                    r.validate()?;
                }
            }
            Self::Template {
                path,
                threshold,
                region,
                ..
            } => {
                ensure!(!path.trim().is_empty(), "请选择模板图片");
                ensure!((1..=100).contains(threshold), "相似度阈值应为 1–100");
                if let Some(r) = region {
                    r.validate()?;
                }
            }
            Self::Yolo {
                path,
                confidence,
                size,
                region,
                ..
            } => {
                ensure!(!path.trim().is_empty(), "请选择 ONNX 模型");
                ensure!(
                    (1..=100).contains(confidence) && (160..=1536).contains(size),
                    "请检查模型输入大小和置信度"
                );
                if let Some(r) = region {
                    r.validate()?;
                }
            }
        }
        Ok(())
    }
}

impl Action {
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Mouse { name, .. }
            | Self::Key { name, .. }
            | Self::Text { name, .. }
            | Self::Wait { name, .. }
            | Self::Command { name, .. }
            | Self::IfDetected { name, .. }
            | Self::WaitUntil { name, .. }
            | Self::Repeat { name, .. }
            | Self::Restart { name, .. } => {
                name.as_deref().map(str::trim).filter(|s| !s.is_empty())
            }
        }
    }

    pub fn validate(&self) -> Result<()> {
        self.validate_depth(1)
    }

    fn validate_depth(&self, depth: usize) -> Result<()> {
        ensure!(
            depth <= MAX_ACTION_DEPTH,
            "步骤嵌套层级不能超过 {MAX_ACTION_DEPTH} 层"
        );
        match self {
            Self::Mouse {
                button,
                target,
                hold,
                ..
            } => {
                ensure!(
                    !(matches!(target, MouseTarget::Current) && matches!(button, Button::Move)),
                    "原地点击模式不能使用「仅移动」"
                );
                ensure!(*hold <= 10_000, "鼠标按住时长最长 10 秒");
            }
            Self::Restart { .. } => (),
            Self::Wait { ms, .. } => ensure!(*ms <= 3600000, "单次等待最长一小时"),
            Self::Command { script, .. } => ensure!(!script.trim().is_empty(), "命令不能为空"),
            Self::Text { text, .. } => ensure!(!text.is_empty(), "输入文字不能为空"),
            Self::Key { chord, .. } => {
                key_args(chord)?;
            }
            Self::IfDetected {
                trigger,
                then,
                otherwise,
                ..
            } => {
                ensure!(
                    !matches!(trigger, Trigger::Always),
                    "条件检测步骤不能使用「始终执行」触发器"
                );
                trigger.validate()?;
                for child in then {
                    child.validate_depth(depth + 1)?;
                }
                for child in otherwise {
                    child.validate_depth(depth + 1)?;
                }
            }
            Self::WaitUntil {
                trigger,
                timeout,
                interval,
                then,
                on_timeout,
                ..
            } => {
                ensure!(
                    !matches!(trigger, Trigger::Always),
                    "等待条件步骤不能使用「始终执行」触发器"
                );
                trigger.validate()?;
                ensure!(*timeout <= 3600000, "等待超时最长一小时");
                ensure!((16..=60000).contains(interval), "轮询间隔应为 16–60000 ms");
                for child in then {
                    child.validate_depth(depth + 1)?;
                }
                for child in on_timeout {
                    child.validate_depth(depth + 1)?;
                }
            }
            Self::Repeat { times, steps, .. } => {
                ensure!((1..=10000).contains(times), "重复次数应为 1–10000");
                ensure!(!steps.is_empty(), "重复步骤不能为空");
                for child in steps {
                    child.validate_depth(depth + 1)?;
                }
            }
        }
        Ok(())
    }

    pub fn uses_mouse(&self) -> bool {
        match self {
            Self::Mouse { .. } => true,
            Self::IfDetected {
                then, otherwise, ..
            } => then.iter().any(Self::uses_mouse) || otherwise.iter().any(Self::uses_mouse),
            Self::WaitUntil {
                then, on_timeout, ..
            } => then.iter().any(Self::uses_mouse) || on_timeout.iter().any(Self::uses_mouse),
            Self::Repeat { steps, .. } => steps.iter().any(Self::uses_mouse),
            _ => false,
        }
    }

    pub fn uses_keyboard(&self) -> bool {
        match self {
            Self::Key { .. } | Self::Text { .. } => true,
            Self::IfDetected {
                then, otherwise, ..
            } => then.iter().any(Self::uses_keyboard) || otherwise.iter().any(Self::uses_keyboard),
            Self::WaitUntil {
                then, on_timeout, ..
            } => then.iter().any(Self::uses_keyboard) || on_timeout.iter().any(Self::uses_keyboard),
            Self::Repeat { steps, .. } => steps.iter().any(Self::uses_keyboard),
            _ => false,
        }
    }

    pub fn first_trigger(&self) -> Option<&Trigger> {
        match self {
            Self::IfDetected {
                trigger,
                then,
                otherwise,
                ..
            } => {
                if !matches!(trigger, Trigger::Always) {
                    Some(trigger)
                } else {
                    then.iter()
                        .chain(otherwise.iter())
                        .find_map(Self::first_trigger)
                }
            }
            Self::WaitUntil {
                trigger,
                then,
                on_timeout,
                ..
            } => {
                if !matches!(trigger, Trigger::Always) {
                    Some(trigger)
                } else {
                    then.iter()
                        .chain(on_timeout.iter())
                        .find_map(Self::first_trigger)
                }
            }
            Self::Repeat { steps, .. } => steps.iter().find_map(Self::first_trigger),
            _ => None,
        }
    }
}

impl Task {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty() && !self.id.is_empty(),
            "请填写任务名称"
        );
        ensure!(
            (16..=3600000).contains(&self.interval) && self.delay <= 3600000,
            "检查间隔应为 16–3600000 ms，启动等待最长一小时"
        );
        ensure!(valid_display(&self.display), "请选择有效的 Wayland 会话");
        self.trigger.validate()?;
        ensure!(!self.actions.is_empty(), "请添加动作");
        for a in &self.actions {
            a.validate()?;
        }
        Ok(())
    }

    pub fn uses_mouse(&self) -> bool {
        self.actions.iter().any(Action::uses_mouse)
    }

    pub fn uses_keyboard(&self) -> bool {
        self.actions.iter().any(Action::uses_keyboard)
    }

    pub fn first_trigger(&self) -> Option<&Trigger> {
        if !matches!(self.trigger, Trigger::Always) {
            Some(&self.trigger)
        } else {
            self.actions.iter().find_map(Action::first_trigger)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_legacy_tasks_and_defaults() {
        let json = r##"[
            {
                "id": "t1",
                "name": "legacy-template",
                "display": "wayland-0",
                "trigger": {"kind": "template", "path": "/tmp/a.png", "tolerance": 8},
                "actions": [{"kind": "mouse", "button": "left", "dx": 0, "dy": 0}],
                "interval": 500,
                "delay": 0,
                "count": 1,
                "edge": false
            },
            {
                "id": "t2",
                "name": "legacy-color",
                "display": "wayland-0",
                "trigger": {"kind": "color", "hex": "#FF00AA", "tolerance": 5},
                "actions": [{"kind": "wait", "ms": 100}],
                "interval": 500,
                "delay": 0,
                "count": 0,
                "edge": true
            },
            {
                "id": "t3",
                "name": "legacy-yolo",
                "display": "wayland-0",
                "trigger": {"kind": "yolo", "path": "/tmp/m.onnx", "class": 0, "confidence": 60, "size": 640},
                "actions": [{"kind": "key", "chord": "Return"}],
                "interval": 500,
                "delay": 0,
                "count": 1,
                "edge": false
            },
            {
                "id": "t4",
                "name": "step-driven-omitted-trigger",
                "display": "wayland-0",
                "actions": [{"kind": "key", "chord": "Return"}],
                "interval": 500,
                "delay": 0,
                "count": 1,
                "edge": false
            }
        ]"##;
        let tasks: Vec<Task> = serde_json::from_str(json).unwrap();
        assert_eq!(tasks.len(), 4);
        for task in &tasks {
            task.validate().unwrap();
        }
        assert_eq!(
            tasks[0].trigger,
            Trigger::Template {
                path: "/tmp/a.png".into(),
                tolerance: 8,
                threshold: 85,
                mode: TemplateMode::Auto,
                region: None,
            }
        );
        assert_eq!(tasks[3].trigger, Trigger::Always);
        assert!(tasks[0].uses_mouse());
        assert!(!tasks[1].uses_mouse());
        assert_eq!(tasks[3].first_trigger(), None);
    }

    #[test]
    fn nested_control_flow_validation_and_helpers() {
        let nested_trigger = Trigger::Color {
            hex: "#00FF00".into(),
            tolerance: 10,
            region: Some(Region {
                x: 10,
                y: 20,
                width: 100,
                height: 50,
            }),
        };
        let task = Task {
            id: "flow-1".into(),
            name: "nested".into(),
            display: "wayland-0".into(),
            trigger: Trigger::Always,
            actions: vec![Action::Repeat {
                name: None,
                times: 3,
                steps: vec![Action::WaitUntil {
                    name: None,
                    trigger: nested_trigger.clone(),
                    timeout: default_wait_timeout(),
                    interval: default_wait_interval(),
                    then: vec![Action::IfDetected {
                        name: None,
                        trigger: Trigger::Point { x: 5, y: 5 },
                        edge: true,
                        then: vec![Action::Mouse {
                            name: None,
                            x: 0,
                            y: 0,
                            button: Button::Left,
                            target: MouseTarget::Hit,
                            dx: 1,
                            dy: 2,
                            hold: 0,
                        }],
                        otherwise: vec![Action::Wait { name: None, ms: 50 }],
                    }],
                    on_timeout: vec![Action::Key {
                        name: None,
                        chord: "Escape".into(),
                    }],
                }],
            }],
            interval: 200,
            delay: 0,
            count: 1,
            edge: false,
        };
        task.validate().unwrap();
        assert!(task.uses_mouse());
        assert_eq!(task.first_trigger(), Some(&nested_trigger));

        let roundtrip: Task = serde_json::from_str(&serde_json::to_string(&task).unwrap()).unwrap();
        roundtrip.validate().unwrap();
        assert!(roundtrip.uses_mouse());
        assert_eq!(roundtrip.first_trigger(), Some(&nested_trigger));
    }

    #[test]
    fn rejects_invalid_nested_actions_and_excess_depth() {
        // Always trigger forbidden in IfDetected and WaitUntil
        assert!(
            Action::IfDetected {
                name: None,
                trigger: Trigger::Always,
                edge: false,
                then: vec![Action::Wait { name: None, ms: 10 }],
                otherwise: vec![],
            }
            .validate()
            .is_err()
        );
        assert!(
            Action::WaitUntil {
                name: None,
                trigger: Trigger::Always,
                timeout: 1000,
                interval: 100,
                then: vec![],
                on_timeout: vec![],
            }
            .validate()
            .is_err()
        );
        // Invalid WaitUntil interval / timeout
        assert!(
            Action::WaitUntil {
                name: None,
                trigger: Trigger::Point { x: 0, y: 0 },
                timeout: 1000,
                interval: 10,
                then: vec![],
                on_timeout: vec![],
            }
            .validate()
            .is_err()
        );
        // Invalid Repeat
        assert!(
            Action::Repeat {
                name: None,
                times: 0,
                steps: vec![Action::Wait { name: None, ms: 10 }],
            }
            .validate()
            .is_err()
        );
        assert!(
            Action::Repeat {
                name: None,
                times: 2,
                steps: vec![],
            }
            .validate()
            .is_err()
        );
        // Invalid Region
        assert!(
            Region {
                x: 0,
                y: 0,
                width: 0,
                height: 10,
            }
            .validate()
            .is_err()
        );
        // Depth 8 ok, depth 9 rejected
        let mut ok_action = Action::Wait { name: None, ms: 10 };
        for _ in 1..MAX_ACTION_DEPTH {
            ok_action = Action::Repeat {
                name: None,
                times: 1,
                steps: vec![ok_action],
            };
        }
        ok_action.validate().unwrap();
        let too_deep = Action::Repeat {
            name: None,
            times: 1,
            steps: vec![ok_action],
        };
        assert!(too_deep.validate().is_err());
    }

    #[test]
    fn mouse_target_hold_validation_and_legacy_deserialization() {
        // Legacy mouse JSON without target/hold defaults to Hit and hold=0.
        let legacy: Action =
            serde_json::from_str(r#"{"kind":"mouse","button":"left","dx":4,"dy":-2}"#).unwrap();
        legacy.validate().unwrap();
        match legacy {
            Action::Mouse {
                button,
                target,
                dx,
                dy,
                hold,
                ..
            } => {
                assert_eq!(button, Button::Left);
                assert_eq!(target, MouseTarget::Hit);
                assert_eq!((dx, dy), (4, -2));
                assert_eq!(hold, 0);
            }
            _ => panic!("expected Action::Mouse"),
        }

        // Legacy/minimal JSON also allows omitting dx/dy.
        let minimal: Action =
            serde_json::from_str(r#"{"kind":"mouse","button":"right","target":"current"}"#)
                .unwrap();
        minimal.validate().unwrap();
        let serialized_minimal = serde_json::to_string(&minimal).unwrap();
        assert!(!serialized_minimal.contains("\"hold\""));

        // Current target with hold roundtrips and validates up to 10_000 ms.
        let in_place = Action::Mouse {
            name: None,
            x: 0,
            y: 0,
            button: Button::Left,
            target: MouseTarget::Current,
            dx: 0,
            dy: 0,
            hold: 10_000,
        };
        in_place.validate().unwrap();
        let serialized = serde_json::to_string(&in_place).unwrap();
        assert!(serialized.contains("\"target\":\"current\""));
        assert!(serialized.contains("\"hold\":10000"));
        let roundtrip: Action = serde_json::from_str(&serialized).unwrap();
        roundtrip.validate().unwrap();

        // Current target cannot use Button::Move.
        let invalid_move = Action::Mouse {
            name: None,
            x: 0,
            y: 0,
            button: Button::Move,
            target: MouseTarget::Current,
            dx: 0,
            dy: 0,
            hold: 0,
        };
        let err = invalid_move.validate().unwrap_err().to_string();
        assert!(err.contains("原地点击模式不能使用「仅移动」"), "{err}");

        // Hit target can still use Button::Move.
        Action::Mouse {
            name: None,
            x: 0,
            y: 0,
            button: Button::Move,
            target: MouseTarget::Hit,
            dx: 0,
            dy: 0,
            hold: 0,
        }
        .validate()
        .unwrap();

        // Hold over 10s is rejected.
        let too_long_hold = Action::Mouse {
            name: None,
            x: 0,
            y: 0,
            button: Button::Left,
            target: MouseTarget::Current,
            dx: 0,
            dy: 0,
            hold: 10_001,
        };
        let err = too_long_hold.validate().unwrap_err().to_string();
        assert!(err.contains("鼠标按住时长最长 10 秒"), "{err}");
    }

    #[test]
    fn validates_wayland_and_gamescope_display_names() {
        for ok in [
            "wayland-0",
            "wayland-1",
            "wayland-custom",
            "gamescope-0",
            "gamescope-1",
            "gamescope-12",
        ] {
            assert!(valid_display(ok), "expected valid display: {ok}");
        }
        for bad in [
            "",
            "wayland-",
            "wayland-0.lock",
            "wayland-../bad",
            "gamescope-",
            "gamescope-0-ei",
            "gamescope-0.lock",
            "gamescope-0-ei.lock",
            "gamescope-limiter-XXoFHyl3",
            "gamescope-abc",
            "gamescope-0/1",
            "../gamescope-0",
            "gamescope-0\0",
            "x11-0",
        ] {
            assert!(!valid_display(bad), "expected invalid display: {bad}");
        }
    }

    #[test]
    fn detects_keyboard_usage_in_nested_tasks() {
        let task = Task {
            id: "kbd-1".into(),
            name: "gamescope-key".into(),
            display: "gamescope-0".into(),
            trigger: Trigger::Always,
            actions: vec![Action::Repeat {
                name: None,
                times: 1,
                steps: vec![Action::IfDetected {
                    name: None,
                    trigger: Trigger::Point { x: 1, y: 1 },
                    edge: false,
                    then: vec![Action::Text {
                        name: None,
                        text: "hello".into(),
                    }],
                    otherwise: vec![],
                }],
            }],
            interval: 200,
            delay: 0,
            count: 1,
            edge: false,
        };
        task.validate().unwrap();
        assert!(!task.uses_mouse());
        assert!(task.uses_keyboard());
    }
}
