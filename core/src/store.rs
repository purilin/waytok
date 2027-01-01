//! The on-disk list is also the revision the editor read.
use crate::model::Task;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

pub fn load(path: &Path) -> Result<Vec<Task>> {
    match fs::read(path) {
        Ok(data) => Ok(serde_json::from_slice(&data).context("读取任务失败")?),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.into()),
    }
}

pub fn save(path: &Path, expected: &[Task], items: &[Task]) -> Result<()> {
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path.with_extension("lock"))?;
    lock.try_lock().context("其他窗口正在保存，请稍后重试")?;
    let current = load(path)?;
    ensure!(
        serde_json::to_vec(&current)? == serde_json::to_vec(expected)?,
        "任务已在其他窗口修改，请重新打开 Waytok 后再编辑"
    );
    for task in items {
        task.validate()?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .mode(0o600)
        .open(&temp)?;
    f.write_all(&serde_json::to_vec_pretty(items)?)?;
    f.sync_all()?;
    fs::rename(temp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_or_invalid_write_preserves_saved_task() {
        let dir = std::env::temp_dir().join(format!("waytok-store-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("tasks.json");
        let mut tasks:Vec<Task>=serde_json::from_str(r#"[{"id":"a","name":"test","display":"wayland-0","trigger":{"kind":"point","x":1,"y":1},"actions":[{"kind":"key","chord":"Return"}],"count":1,"edge":false,"delay":0,"interval":100}]"#).unwrap();
        save(&file, &[], &tasks).unwrap();
        assert!(save(&file, &[], &[]).is_err());
        let before = fs::read(&file).unwrap();
        let old = tasks.clone();
        tasks[0].actions[0] = crate::model::Action::Key {
            name: None,
            chord: "ctrl+".into(),
        };
        assert!(save(&file, &old, &tasks).is_err());
        assert_eq!(fs::read(&file).unwrap(), before);
        fs::remove_dir_all(dir).unwrap();
    }
}
