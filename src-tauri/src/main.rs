use std::{fs, path::PathBuf, time::Duration};
use tauri::{Manager, State};
use waytok_core::{
    desktop::{Display, displays},
    model::{Task, Trigger},
    runner::{Preview, Runner, Status, preview},
};

type Reply<T> = Result<T, String>;

#[tauri::command]
async fn sessions() -> Reply<Vec<Display>> {
    tauri::async_runtime::spawn_blocking(|| displays().map_err(|e| format!("{e:#}")))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
async fn inspect(display: String, trigger: Option<Trigger>) -> Reply<Preview> {
    tauri::async_runtime::spawn_blocking(move || {
        preview(&display, trigger).map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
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
    signal_hook::flag::register(signal_hook::consts::SIGUSR1, runner.cancel.clone())
        .expect("register stop signal");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(runner)
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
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
            sessions, inspect, start, stop, status, tasks, save
        ])
        .run(tauri::generate_context!())
        .expect("Waytok 启动失败");
}
