use crate::{
    model::{Action, Button, key_args},
    vision::Hit,
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde::Serialize;
use std::{
    env, fs,
    os::unix::{fs::FileTypeExt, net::UnixStream, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    protocol::{wl_pointer::ButtonState, wl_registry},
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1 as Manager,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1 as Pointer,
};

#[derive(Serialize, Debug)]
pub struct Display {
    pub name: String,
    pub current: bool,
    pub online: bool,
    pub mouse: bool,
    pub keyboard: bool,
    pub capture: bool,
}
fn runtime() -> Result<PathBuf> {
    Ok(env::var_os("XDG_RUNTIME_DIR")
        .context("缺少 XDG_RUNTIME_DIR")?
        .into())
}
fn valid(s: &str) -> bool {
    s.starts_with("wayland-") && !s.contains('/') && !s.ends_with(".lock")
}
pub fn displays() -> Result<Vec<Display>> {
    let current = env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "wayland-0".into());
    let mut list = vec![];
    for e in fs::read_dir(runtime()?)?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !valid(&name) || !e.file_type()?.is_socket() {
            continue;
        }
        let result = command(&name, "timeout")
            .args(["2", "wayland-info"])
            .output()
            .context("无法运行 timeout wayland-info")?;
        let globals = String::from_utf8_lossy(&result.stdout);
        list.push(Display {
            current: name == current,
            name,
            online: result.status.success(),
            mouse: globals.contains("zwlr_virtual_pointer_manager_v1"),
            keyboard: globals.contains("zwp_virtual_keyboard_manager_v1"),
            capture: globals.contains("zwlr_screencopy_manager_v1")
                || globals.contains("ext_image_copy_capture_manager_v1"),
        });
    }
    list.sort_by_key(|d| (!d.current, d.name.clone()));
    Ok(list)
}
fn command(display: &str, bin: &str) -> Command {
    let mut cmd = Command::new(bin);
    cmd.env_remove("WAYLAND_SOCKET")
        .env("WAYLAND_DISPLAY", display)
        .stdin(Stdio::null());
    cmd
}
pub fn capture(display: &str) -> Result<RgbImage> {
    ensure!(
        valid(display)
            && fs::symlink_metadata(runtime()?.join(display))
                .is_ok_and(|m| m.file_type().is_socket()),
        "找不到会话 {display}"
    );
    let out = command(display, "timeout")
        .args(["5", "grim", "-s", "1", "-t", "ppm", "-"])
        .output()
        .context("需要 coreutils 和 grim")?;
    ensure!(
        out.status.success(),
        "截图失败，请检查会话及截图协议。{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(image::load_from_memory_with_format(&out.stdout, image::ImageFormat::Pnm)?.into_rgb8())
}
struct Registry(Option<u32>);

struct SyncDone(bool);
use wayland_client::protocol::wl_callback::{self, WlCallback};
impl Dispatch<WlCallback, ()> for SyncDone {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.0 = true;
    }
}

// A compositor may stop responding while its socket remains open.
fn sync(connection: &Connection, stop: &AtomicBool) -> Result<()> {
    let queue = connection.new_event_queue::<SyncDone>();
    connection.display().sync(&queue.handle(), ());
    connection.flush()?;
    wait_for_sync(connection, queue, stop)
}
fn wait_for_sync(
    connection: &Connection,
    mut queue: wayland_client::EventQueue<SyncDone>,
    stop: &AtomicBool,
) -> Result<()> {
    use std::os::fd::AsRawFd;
    let mut state = SyncDone(false);
    let deadline = Instant::now() + Duration::from_secs(2);
    while !state.0 {
        check(stop)?;
        ensure!(Instant::now() < deadline, "Wayland 会话响应超时");
        if let Some(guard) = connection.prepare_read() {
            let mut fd = libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // The read guard keeps the socket alive during this bounded poll.
            match unsafe { libc::poll(&mut fd, 1, 30) } {
                -1 => {
                    let err = std::io::Error::last_os_error();
                    if err.kind() != std::io::ErrorKind::Interrupted {
                        return Err(err.into());
                    }
                }
                0 => continue,
                _ => {
                    guard.read()?;
                }
            }
        }
        queue.dispatch_pending(&mut state)?;
    }
    Ok(())
}
impl Dispatch<wl_registry::WlRegistry, ()> for Registry {
    fn event(
        s: &mut Self,
        _: &wl_registry::WlRegistry,
        e: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = e
            && interface == "zwlr_virtual_pointer_manager_v1"
        {
            s.0 = Some(name);
        }
    }
}
delegate_noop!(Registry: ignore Manager);
delegate_noop!(Registry: ignore Pointer);

pub struct Mouse {
    connection: Connection,
    pointer: Pointer,
}
impl Mouse {
    pub fn open(display: &str, stop: &AtomicBool) -> Result<Self> {
        ensure!(valid(display), "会话名称无效");
        let connection = Connection::from_socket(UnixStream::connect(runtime()?.join(display))?)?;
        let mut queue = connection.new_event_queue::<Registry>();
        let qh = queue.handle();
        let reg = connection.display().get_registry(&qh, ());
        let mut globals = Registry(None);
        sync(&connection, stop)?;
        queue.dispatch_pending(&mut globals)?;
        let manager: Manager = reg.bind(globals.0.context("此会话不支持虚拟鼠标")?, 1, &qh, ());
        let pointer = manager.create_virtual_pointer(None, &qh, ());
        sync(&connection, stop)?;
        Ok(Self {
            connection,
            pointer,
        })
    }
    fn send(
        &self,
        button: Button,
        x: u32,
        y: u32,
        (w, h): (u32, u32),
        stop: &AtomicBool,
    ) -> Result<()> {
        let p = &self.pointer;
        p.motion_absolute(now(), x, y, w, h);
        p.frame();
        sync(&self.connection, stop)?;
        let code = match button {
            Button::Left | Button::Double => 272,
            Button::Right => 273,
            Button::Middle => 274,
            Button::Move => return Ok(()),
        };
        for i in 0..=u8::from(matches!(button, Button::Double)) {
            if i > 0 {
                wait(80, stop)?
            }
            check(stop)?;
            p.button(now(), code, ButtonState::Pressed);
            p.frame();
            p.button(now(), code, ButtonState::Released);
            p.frame();
            sync(&self.connection, stop)?;
        }
        Ok(())
    }
}
fn now() -> u32 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // CLOCK_MONOTONIC supplies Wayland event time, wrapping every 2^32 ms.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    (ts.tv_sec * 1000 + ts.tv_nsec / 1000000) as u32
}
pub fn check(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Acquire), "已停止");
    Ok(())
}
pub fn wait(ms: u64, stop: &AtomicBool) -> Result<()> {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        check(stop)?;
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        thread::sleep(left.min(Duration::from_millis(20)))
    }
}
fn run(mut cmd: Command, stop: &AtomicBool) -> Result<()> {
    check(stop)?;
    let mut child = cmd
        .process_group(0)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("无法启动 {:?}", cmd.get_program()))?;
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(
                status.success(),
                "{:?} 执行失败 {status}",
                cmd.get_program()
            );
            return Ok(());
        }
        if stop.load(Ordering::Acquire) {
            // Child started in a new process group and hasn't been reaped.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            child.wait()?;
            bail!("已停止")
        }
        thread::sleep(Duration::from_millis(20))
    }
}
pub fn target(hit: Hit, dx: i32, dy: i32, (w, h): (u32, u32)) -> Result<(u32, u32)> {
    let x = hit
        .x
        .checked_add_signed(dx)
        .filter(|x| *x < w)
        .context("横向偏移超出屏幕")?;
    let y = hit
        .y
        .checked_add_signed(dy)
        .filter(|y| *y < h)
        .context("纵向偏移超出屏幕")?;
    Ok((x, y))
}
pub fn perform(
    display: &str,
    mouse: Option<&Mouse>,
    a: &Action,
    hit: Hit,
    size: (u32, u32),
    stop: &AtomicBool,
) -> Result<()> {
    check(stop)?;
    match a {
        Action::Mouse { button, dx, dy } => {
            let (x, y) = target(hit, *dx, *dy, size)?;
            mouse
                .context("未连接虚拟鼠标")?
                .send(*button, x, y, size, stop)
        }
        Action::Wait { ms } => wait(*ms, stop),
        Action::Key { chord } => {
            let mut c = command(display, "wtype");
            c.args(key_args(chord)?);
            run(c, stop)
        }
        Action::Text { text } => {
            let mut c = command(display, "wtype");
            c.args(["--", text]);
            run(c, stop)
        }
        Action::Command { script } => {
            let mut c = command(display, "sh");
            c.args(["-c", script])
                .env("WAYTOK_X", hit.x.to_string())
                .env("WAYTOK_Y", hit.y.to_string());
            run(c, stop)
        }
    }
}
/// Save one frame without replacing an existing file.
pub fn save_frame(display: &str, path: &str) -> Result<()> {
    use std::{
        io::{BufWriter, Write},
        os::unix::fs::OpenOptionsExt,
    };
    let img = capture(display)?;
    let file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    let mut out = BufWriter::new(file);
    img.write_to(&mut out, image::ImageFormat::Png)?;
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unresponsive_compositor_is_cancellable() {
        let (client, _silent_server) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let stop = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(45));
                stop.store(true, Ordering::Release)
            });
            assert_eq!(
                wait_for_sync(&connection, connection.new_event_queue(), &stop)
                    .unwrap_err()
                    .to_string(),
                "已停止"
            );
        });
    }
    #[test]
    fn offsets_do_not_wrap() {
        let hit = Hit {
            x: 0,
            y: 3,
            score: 1.,
        };
        assert!(target(hit, -1, 0, (4, 4)).is_err());
        assert!(target(hit, 0, 1, (4, 4)).is_err());
        assert_eq!(target(hit, 1, -1, (4, 4)).unwrap(), (1, 2));
    }
    #[test]
    fn stops_running_process() {
        let stop = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(50));
                stop.store(true, Ordering::Release)
            });
            let mut c = command("wayland-test", "sh");
            c.args(["-c", "sleep 5"]);
            assert!(run(c, &stop).is_err());
        });
    }
    #[test]
    fn key_sequence() {
        assert_eq!(
            key_args("Ctrl+Shift+a").unwrap(),
            ["-M", "ctrl", "-M", "shift", "-k", "a"]
        );
        assert!(key_args("alt+").is_err());
        assert!(!valid("wayland-../bad"));
    }
}
