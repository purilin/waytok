use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::PathBuf,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{
    Manager, State,
    ipc::{InvokeBody, Request},
};
use waytok_core::{
    desktop::{Display, capture, displays},
    model::{Region, Task, TemplateMode, Trigger, default_template_threshold},
    runner::{MouseOffset, Preview, Runner, Status, preview_image},
    vision::{Detector, RgbImage, crop_to_png, load_rgb},
    wallpaper::{WallpaperTheme, extract_wallpaper_theme},
};

type Reply<T> = Result<T, String>;

struct FrameCache(Mutex<Option<RgbImage>>);

#[tauri::command]
async fn sessions() -> Reply<Vec<Display>> {
    tauri::async_runtime::spawn_blocking(|| displays().map_err(|e| format!("{e:#}")))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn wallpaper_theme(path: Option<String>) -> Reply<WallpaperTheme> {
    tauri::async_runtime::spawn_blocking(move || {
        extract_wallpaper_theme(path.as_deref()).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn inspect(
    display: String,
    trigger: Option<Trigger>,
    offsets: Option<Vec<MouseOffset>>,
    reuse_frame: Option<bool>,
    image_path: Option<String>,
    cache: State<'_, FrameCache>,
) -> Reply<Preview> {
    let image_path = image_path.filter(|p| !p.trim().is_empty());
    let cached = if image_path.is_none() && reuse_frame == Some(true) {
        let guard = cache.0.lock().unwrap();
        Some(guard.as_ref().ok_or("尚未捕获画面，请先刷新预览")?.clone())
    } else {
        None
    };

    let (preview, new_frame) =
        tauri::async_runtime::spawn_blocking(move || -> Reply<(Preview, Option<RgbImage>)> {
            let (img, should_cache) = if let Some(path) = image_path {
                (load_rgb(&path).map_err(|e| format!("{e:#}"))?, true)
            } else if let Some(img) = cached {
                (img, false)
            } else {
                (capture(&display).map_err(|e| format!("{e:#}"))?, true)
            };
            let preview = preview_image(&img, trigger, offsets.as_deref().unwrap_or_default())
                .map_err(|e| format!("{e:#}"))?;
            Ok((preview, should_cache.then_some(img)))
        })
        .await
        .map_err(|e| e.to_string())??;

    if let Some(frame) = new_frame {
        *cache.0.lock().unwrap() = Some(frame);
    }
    Ok(preview)
}

#[tauri::command]
async fn crop_cached_frame(
    region: Region,
    app: tauri::AppHandle,
    cache: State<'_, FrameCache>,
) -> Reply<String> {
    let frame = cache
        .0
        .lock()
        .unwrap()
        .as_ref()
        .ok_or("尚未捕获画面，请先刷新预览")?
        .clone();
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("templates");
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let png = crop_to_png(&frame, region).map_err(|e| format!("{e:#}"))?;
        write_template(dir, stamp.as_nanos(), &png)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn save_template(app: tauri::AppHandle, request: Request<'_>) -> Reply<String> {
    let InvokeBody::Raw(png) = request.body() else {
        return Err("未收到模板图片".into());
    };
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("templates");
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    write_template(dir, stamp.as_nanos(), png)
}

fn write_template(dir: PathBuf, stamp: u128, png: &[u8]) -> Reply<String> {
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") || png.len() > 64 * 1024 * 1024 {
        return Err("请使用不超过 64 MiB 的 PNG 图片".into());
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|e| format!("无法创建模板目录：{e}"))?;
    let file = dir.join(format!("template-{stamp}.png"));
    let path = file.to_str().ok_or("模板路径需要使用 UTF-8")?.to_owned();
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .map_err(|e| format!("无法新建模板：{e}"))?;
    let result = (|| {
        output
            .write_all(png)
            .map_err(|e| format!("写入模板失败：{e}"))?;
        // Verify the exact file the detector will load before adopting its path.
        Detector::new(&Trigger::Template {
            path: path.clone(),
            tolerance: 0,
            threshold: default_template_threshold(),
            mode: TemplateMode::Auto,
            region: None,
        })
        .map_err(|e| format!("{e:#}"))?;
        Ok(path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(file);
    }
    result
}

#[tauri::command]
fn start(task: Task, runner: State<Runner>) -> Reply<()> {
    runner.start(task).map_err(|e| e.to_string())
}

#[tauri::command]
fn stop(runner: State<Runner>) {
    runner.stop()
}

#[tauri::command]
fn status(runner: State<Runner>) -> Status {
    runner.status()
}

fn path(app: &tauri::AppHandle) -> Reply<PathBuf> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("tasks.json"))
}

#[tauri::command]
fn tasks(app: tauri::AppHandle) -> Reply<Vec<Task>> {
    waytok_core::store::load(&path(&app)?).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn save(app: tauri::AppHandle, expected: Vec<Task>, items: Vec<Task>) -> Reply<()> {
    waytok_core::store::save(&path(&app)?, &expected, &items).map_err(|e| format!("{e:#}"))
}

fn main() {
    let runner = Runner::default();
    // WebKitGTK reserves SIGUSR1 for JavaScriptCore garbage collection.
    signal_hook::flag::register(signal_hook::consts::SIGUSR2, runner.cancel.clone())
        .expect("register stop signal");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(runner)
        .manage(FrameCache(Mutex::new(None)))
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let runner = window.state::<Runner>();
                runner.stop();
                for _ in 0..20 {
                    if !runner.status().running {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            sessions,
            wallpaper_theme,
            inspect,
            crop_cached_frame,
            save_template,
            start,
            stop,
            status,
            tasks,
            save
        ])
        .run(tauri::generate_context!())
        .expect("Waytok 启动失败");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn crops_are_private_and_existing_files_are_preserved() {
        let dir = std::env::temp_dir().join(format!("waytok-templates-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let png = include_bytes!("../icons/icon.png");
        let path = write_template(dir.clone(), 1, png).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        assert!(write_template(dir.clone(), 1, &png[..16]).is_err());
        assert_eq!(fs::read(&path).unwrap(), png);
        assert!(write_template(dir.clone(), 2, &png[..16]).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
}
