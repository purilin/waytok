use signal_hook::{
    consts::{SIGINT, SIGTERM, SIGUSR1, SIGUSR2},
    flag,
};
use std::{env, path::PathBuf, process::ExitCode, thread, time::Duration};
use waytok_core::{desktop, model::Task, runner::Runner, vision::Detector};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "waytok-cli — Waytok 任务调试

  sessions                         探测会话和协议
  list                             列出任务 ID、名称及目标
  capture DISPLAY FILE.png         截图到新文件
  check TASK [DISPLAY]             试检测一帧，不执行动作
  once TASK [DISPLAY]              等待命中并执行一次
  run TASK [DISPLAY]               按保存的节奏运行

TASK 为 ID 或完整名称。可用 WAYTOK_TASKS 指定 JSON 任务文件。
once 和 run 会执行保存的命令，Ctrl+C 停止。check 未命中返回 2，错误返回 1。";

fn tasks() -> Result<Vec<Task>> {
    let path = if let Some(path) = env::var_os("WAYTOK_TASKS") {
        PathBuf::from(path)
    } else {
        let dir = env::var_os("XDG_CONFIG_HOME")
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".config")))
            .ok_or("找不到配置目录")?;
        dir.join("io.github.purilin.waytok/tasks.json")
    };
    if env::var_os("WAYTOK_TASKS").is_some() && !path.try_exists()? {
        return Err(format!("找不到指定任务文件 {}", path.display()).into());
    }
    Ok(waytok_core::store::load(&path).map_err(|e| format!("{} · {e:#}", path.display()))?)
}

fn lookup(mut tasks: Vec<Task>, key: &str) -> Result<Task> {
    if let Some(i) = tasks.iter().position(|t| t.id == key) {
        return Ok(tasks.swap_remove(i));
    }
    let mut matches = tasks.into_iter().filter(|t| t.name == key);
    let task = matches.next().ok_or("未找到任务，请用 list 检查")?;
    if matches.next().is_some() {
        return Err("有重名任务，请改用 ID".into());
    }
    Ok(task)
}

fn run(t: Task) -> Result<()> {
    let r = Runner::default();
    for signal in [SIGINT, SIGTERM, SIGUSR1, SIGUSR2] {
        flag::register(signal, r.cancel.clone())?;
    }
    eprintln!("{} · {} · Ctrl+C 停止", t.name, t.display);
    r.start(t)?;
    let mut previous = String::new();
    loop {
        let s = r.status();
        let line = format!(
            "{} · 检查 {} · 执行 {} · {}",
            s.phase,
            s.cycles,
            s.fired,
            s.logs.front().map_or("", String::as_str)
        );
        if line != previous {
            eprintln!("{line}");
            previous = line;
        }
        if !s.running {
            return if s.failed {
                Err(s.phase.into())
            } else {
                Ok(())
            };
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn cli() -> Result<ExitCode> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    match args.as_slice() {
        [] | ["help" | "--help" | "-h"] => println!("{HELP}"),
        ["sessions"] => println!("{}", serde_json::to_string_pretty(&desktop::displays()?)?),
        ["list"] => {
            for task in tasks()? {
                println!("{}\t{}\t{}", task.id, task.name, task.display)
            }
        }
        ["capture", display, path] => {
            desktop::save_frame(display, path)?;
        }
        [cmd @ ("check" | "once" | "run"), key, rest @ ..] if rest.len() <= 1 => {
            let mut t = lookup(tasks()?, key)?;
            if let Some(display) = rest.first() {
                t.display = display.to_string();
            }
            if *cmd == "check" {
                let trigger = t.first_trigger().unwrap_or(&t.trigger);
                let detector = Detector::new(trigger)?;
                let frame = desktop::capture(&t.display)?;
                let report = detector.detect(&frame)?;
                println!(
                    "{}",
                    serde_json::json!({
                        "display": t.display,
                        "width": frame.width(),
                        "height": frame.height(),
                        "hit": report.hit,
                        "best": report.best,
                        "hits": report.hits,
                        "region": report.region,
                        "elapsed_ms": report.elapsed_ms,
                        "note": report.note,
                    })
                );
                if report.hit.is_none() {
                    return Ok(ExitCode::from(2));
                }
            } else {
                if *cmd == "once" {
                    t.count = 1;
                }
                run(t)?;
            }
        }
        _ => return Err(HELP.into()),
    }
    Ok(ExitCode::SUCCESS)
}
fn main() -> ExitCode {
    cli().unwrap_or_else(|e| {
        eprintln!("{e:#}");
        ExitCode::FAILURE
    })
}
