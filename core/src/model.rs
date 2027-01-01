use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub name: String,
    pub display: String,
    pub trigger: Trigger,
    pub actions: Vec<Action>,
    pub interval: u64,
    pub delay: u64,
    pub count: u32,
    pub edge: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Trigger {
    Point {
        x: u32,
        y: u32,
    },
    Color {
        hex: String,
        tolerance: u8,
    },
    Template {
        path: String,
        tolerance: u8,
    },
    Yolo {
        path: String,
        class: Option<usize>,
        confidence: u8,
        size: u32,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    Mouse { button: Button, dx: i32, dy: i32 },
    Key { chord: String },
    Text { text: String },
    Wait { ms: u64 },
    Command { script: String },
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Button {
    Left,
    Right,
    Middle,
    Double,
    Move,
}
pub(crate) fn valid_display(s: &str) -> bool {
    s.starts_with("wayland-") && !s.contains('/') && !s.ends_with(".lock")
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
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::Point { .. } => (),
            Self::Color { hex, .. } => {
                rgb(hex)?;
            }
            Self::Template { path, .. } => ensure!(!path.trim().is_empty(), "请选择模板图片"),
            Self::Yolo {
                path,
                confidence,
                size,
                ..
            } => {
                ensure!(!path.trim().is_empty(), "请选择 ONNX 模型");
                ensure!(
                    (1..=100).contains(confidence) && (160..=1536).contains(size),
                    "请检查模型输入大小和置信度"
                );
            }
        }
        Ok(())
    }
}
impl Task {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty() && !self.id.is_empty(),
            "请填写任务名称"
        );
        ensure!(
            (100..=3600000).contains(&self.interval) && self.delay <= 3600000,
            "检查间隔应为 100–3600000 ms，启动等待最长一小时"
        );
        ensure!(valid_display(&self.display), "请选择有效的 Wayland 会话");
        self.trigger.validate()?;
        ensure!(!self.actions.is_empty(), "请添加动作");
        for a in &self.actions {
            match a {
                Action::Wait { ms } => ensure!(*ms <= 3600000, "单次等待最长一小时"),
                Action::Command { script } => ensure!(!script.trim().is_empty(), "命令不能为空"),
                Action::Text { text } => ensure!(!text.is_empty(), "输入文字不能为空"),
                Action::Key { chord } => {
                    key_args(chord)?;
                }
                _ => (),
            }
        }
        Ok(())
    }
}
