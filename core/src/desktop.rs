use crate::{
    gamescope,
    model::{Action, Button, MouseTarget, key_args, valid_display as valid},
    vision::Hit,
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde::Serialize;
use std::{
    env, fs,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
        net::UnixStream,
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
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
pub(crate) fn open_socket(path: &Path) -> Result<fs::File> {
    let socket = fs::File::options()
        .read(true)
        .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
        .open(path)?;
    ensure!(
        socket.metadata()?.file_type().is_socket(),
        "无效的会话套接字"
    );
    Ok(socket)
}

pub(crate) fn connect_stream(socket: &fs::File) -> Result<UnixStream> {
    use std::os::fd::{AsRawFd, FromRawFd};
    // Connect to the checked inode even if the directory entry is replaced.
    let path = format!("/proc/self/fd/{}", socket.as_raw_fd());
    // A zeroed sockaddr_un has a NUL-terminated, empty path.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_family = libc::AF_UNIX as _;
    for (dst, byte) in addr.sun_path.iter_mut().zip(path.bytes()) {
        *dst = byte as _;
    }
    // Linux returns EAGAIN immediately if the compositor's accept queue is full.
    let flags = libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC;
    let fd = unsafe { libc::socket(libc::AF_UNIX, flags, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // Take ownership of the new socket before connect so errors close it too.
    let stream = unsafe { UnixStream::from_raw_fd(fd) };
    let len = std::mem::size_of_val(&addr) as libc::socklen_t;
    if unsafe { libc::connect(fd, (&raw const addr).cast(), len) } < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(stream)
}

fn connect(socket: &fs::File) -> Result<Connection> {
    Ok(Connection::from_socket(connect_stream(socket)?)?)
}

/// Hold the original inode through delays and exclude other Waytok runners
/// targeting this display. Read-only previews do not take the lock.
pub(crate) struct SessionGuard {
    socket: PathBuf,
    original: fs::File,
    lock: fs::File,
}
impl Drop for SessionGuard {
    fn drop(&mut self) {
        // A concurrent fork may briefly hold a copy until exec closes it.
        let _ = self.lock.unlock();
    }
}
impl SessionGuard {
    pub fn acquire(display: &str) -> Result<Self> {
        Self::at(&runtime()?, display)
    }
    pub(crate) fn at(dir: &Path, display: &str) -> Result<Self> {
        ensure!(valid(display), "会话名称无效");
        let socket = dir.join(display);
        let original = open_socket(&socket).with_context(|| format!("找不到会话 {display}"))?;
        let lock = fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(dir.join(format!("waytok-{display}.lock")))?;
        lock.try_lock()
            .with_context(|| format!("{display} 已有 Waytok 任务在运行"))?;
        Ok(Self {
            socket,
            original,
            lock,
        })
    }
    pub fn verify(&self) -> Result<()> {
        let old = self.original.metadata()?;
        let now = fs::symlink_metadata(&self.socket).context("目标会话已断开")?;
        ensure!(
            (old.dev(), old.ino()) == (now.dev(), now.ino()),
            "目标会话已更换，请检查后重新运行"
        );
        Ok(())
    }
}
pub fn displays() -> Result<Vec<Display>> {
    let dir = runtime()?;
    let current = dir.join(env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into()));
    let mut list = vec![];
    for e in fs::read_dir(&dir)?.flatten() {
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        if !valid(&name) {
            continue;
        }
        let Ok(socket) = open_socket(&e.path()) else {
            continue;
        };
        let stop = AtomicBool::new(false);
        let result = connect(&socket).and_then(|c| Registry::read(&c, &stop));
        let online = result.is_ok();
        let globals = result.map(|(globals, _, _)| globals).unwrap_or_default();
        let mut mouse = globals.mouse.is_some();
        let mut keyboard = globals.keyboard;
        let capture = globals.capture || globals.gamescope_control.is_some_and(|v| v >= 3);
        if online
            && (!mouse || !keyboard)
            && let Ok(ei_socket) = open_socket(&dir.join(format!("{name}-ei")))
            && let Ok(caps) = gamescope::probe_ei(&ei_socket, &stop)
        {
            mouse |= caps.mouse;
            keyboard |= caps.keyboard;
        }
        list.push(Display {
            current: e.path() == current,
            name,
            online,
            mouse,
            keyboard,
            capture,
        });
    }
    list.sort_by(|a, b| (!a.online, !a.current, &a.name).cmp(&(!b.online, !b.current, &b.name)));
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
    capture_cancellable(display, &AtomicBool::new(false))
}

pub(crate) fn capture_cancellable(display: &str, stop: &AtomicBool) -> Result<RgbImage> {
    LiveCapturer::open(display, stop)?.capture(stop)
}

pub struct LiveCapturer {
    display: String,
    backend: CaptureBackend,
}

enum CaptureBackend {
    Wayland(Box<crate::screencopy::Capturer>),
    Gamescope(gamescope::Capturer),
    Grim,
}

impl LiveCapturer {
    pub fn open(display: &str, stop: &AtomicBool) -> Result<Self> {
        check(stop)?;
        ensure!(valid(display), "找不到会话 {display}");
        let dir = runtime()?;
        let socket =
            open_socket(&dir.join(display)).with_context(|| format!("找不到会话 {display}"))?;
        let connection = connect(&socket)?;
        let (globals, _, _) = Registry::read(&connection, stop)?;
        let backend = if !globals.capture && globals.gamescope_control.is_some_and(|v| v >= 3) {
            CaptureBackend::Gamescope(gamescope::Capturer::open(
                connect_stream(&socket)?,
                dir,
                stop,
            )?)
        } else if let Ok(native) = crate::screencopy::Capturer::open(connection, stop) {
            CaptureBackend::Wayland(Box::new(native))
        } else {
            check(stop)?;
            CaptureBackend::Grim
        };
        Ok(Self {
            display: display.into(),
            backend,
        })
    }

    pub fn capture(&mut self, stop: &AtomicBool) -> Result<RgbImage> {
        check(stop)?;
        match &mut self.backend {
            CaptureBackend::Gamescope(gs) => return gs.capture(stop),
            CaptureBackend::Wayland(native) => match native.capture(stop) {
                Ok(image) => return Ok(image),
                Err(_) => {
                    self.backend = CaptureBackend::Grim;
                    check(stop)?;
                }
            },
            CaptureBackend::Grim => {}
        }
        let display = &self.display;
        let mut cmd = command(display, "grim");
        cmd.args(["-s", "1", "-t", "ppm", "-"]);
        let bytes = read_frame(cmd, stop)?;
        check(stop)?;
        Ok(image::load_from_memory_with_format(&bytes, image::ImageFormat::Pnm)?.into_rgb8())
    }
}

fn read_frame(mut cmd: Command, stop: &AtomicBool) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut child = cmd
        .stdout(Stdio::piped())
        .process_group(0)
        .spawn()
        .context("无法启动 grim")?;
    let mut pipe = child.stdout.take().unwrap();
    // Drain the PPM stream while polling the child so a full pipe cannot block grim.
    thread::scope(|scope| {
        let reader = scope.spawn(move || {
            let mut bytes = Vec::new();
            pipe.read_to_end(&mut bytes).map(|_| bytes)
        });
        wait_child(
            &mut child,
            stop,
            Some(Instant::now() + Duration::from_secs(5)),
        )
        .context("截图失败，请检查会话及截图协议")?;
        Ok(reader.join().unwrap()?)
    })
}
#[derive(Default)]
struct Registry {
    mouse: Option<u32>,
    keyboard: bool,
    capture: bool,
    gamescope_control: Option<u32>,
}
impl Registry {
    fn read(
        connection: &Connection,
        stop: &AtomicBool,
    ) -> Result<(Self, wl_registry::WlRegistry, QueueHandle<Self>)> {
        let mut queue = connection.new_event_queue::<Self>();
        let qh = queue.handle();
        let reg = connection.display().get_registry(&qh, ());
        let mut globals = Self::default();
        sync(connection, stop)?;
        queue.dispatch_pending(&mut globals)?;
        Ok((globals, reg, qh))
    }
}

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
pub(crate) fn sync(connection: &Connection, stop: &AtomicBool) -> Result<()> {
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
    dispatch_until(connection, &mut queue, &mut SyncDone(false), stop, |s| s.0)
}

pub(crate) fn dispatch_until<S: 'static>(
    connection: &Connection,
    queue: &mut wayland_client::EventQueue<S>,
    state: &mut S,
    stop: &AtomicBool,
    done: impl Fn(&S) -> bool,
) -> Result<()> {
    use std::os::fd::AsRawFd;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        queue.dispatch_pending(state)?;
        if done(state) {
            return Ok(());
        }
        connection.flush()?;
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
    }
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
            name,
            interface,
            version,
        } = e
        {
            match interface.as_str() {
                "zwlr_virtual_pointer_manager_v1" => s.mouse = Some(name),
                "zwp_virtual_keyboard_manager_v1" => s.keyboard = true,
                "zwlr_screencopy_manager_v1" | "ext_image_copy_capture_manager_v1" => {
                    s.capture = true
                }
                "gamescope_control" => s.gamescope_control = Some(version),
                _ => {}
            }
        }
    }
}
delegate_noop!(Registry: ignore Manager);
delegate_noop!(Registry: ignore Pointer);

enum MouseBackend {
    Wayland {
        connection: Connection,
        pointer: Pointer,
    },
    Gamescope {
        session: Mutex<gamescope::EiSession>,
        display_socket: fs::File,
    },
}

pub struct Mouse {
    backend: MouseBackend,
}
impl Mouse {
    pub fn open(display: &str, stop: &AtomicBool) -> Result<Self> {
        Self::open_for_task(display, true, false, stop)?.context("此会话不支持虚拟鼠标")
    }

    pub(crate) fn open_for_task(
        display: &str,
        need_mouse: bool,
        need_keyboard: bool,
        stop: &AtomicBool,
    ) -> Result<Option<Self>> {
        if !need_mouse && !need_keyboard {
            return Ok(None);
        }
        ensure!(valid(display), "会话名称无效");
        let dir = runtime()?;
        let display_socket =
            open_socket(&dir.join(display)).with_context(|| format!("找不到会话 {display}"))?;
        let connection = connect(&display_socket)?;
        let (globals, reg, qh) = Registry::read(&connection, stop)?;
        if need_mouse {
            if let Some(name) = globals.mouse {
                let manager: Manager = reg.bind(name, 1, &qh, ());
                let pointer = manager.create_virtual_pointer(None, &qh, ());
                sync(&connection, stop)?;
                return Ok(Some(Self {
                    backend: MouseBackend::Wayland {
                        connection,
                        pointer,
                    },
                }));
            }
        } else if globals.keyboard {
            // Standard Wayland keyboard-only task uses wtype directly.
            return Ok(None);
        }

        let ei_path = dir.join(format!("{display}-ei"));
        if let Ok(ei_socket) = open_socket(&ei_path) {
            let ei = gamescope::EiSession::open(
                &ei_socket,
                &display_socket,
                need_mouse,
                need_keyboard,
                stop,
            )?;
            return Ok(Some(Self {
                backend: MouseBackend::Gamescope {
                    session: Mutex::new(ei),
                    display_socket,
                },
            }));
        }

        if need_mouse {
            bail!("此会话不支持虚拟鼠标");
        }
        Ok(None)
    }

    fn try_open_gamescope_keyboard(display: &str, stop: &AtomicBool) -> Result<Option<Self>> {
        if !valid(display) {
            return Ok(None);
        }
        let Ok(dir) = runtime() else {
            return Ok(None);
        };
        let Ok(ei_socket) = open_socket(&dir.join(format!("{display}-ei"))) else {
            return Ok(None);
        };
        let display_socket =
            open_socket(&dir.join(display)).with_context(|| format!("找不到会话 {display}"))?;
        let connection = connect(&display_socket)?;
        let (globals, _, _) = Registry::read(&connection, stop)?;
        if globals.keyboard {
            return Ok(None);
        }
        let ei = gamescope::EiSession::open(&ei_socket, &display_socket, false, true, stop)?;
        Ok(Some(Self {
            backend: MouseBackend::Gamescope {
                session: Mutex::new(ei),
                display_socket,
            },
        }))
    }

    fn send(
        &self,
        button: Button,
        position: Option<(u32, u32, (u32, u32))>,
        hold_ms: u64,
        stop: &AtomicBool,
    ) -> Result<()> {
        match &self.backend {
            MouseBackend::Wayland {
                connection,
                pointer,
            } => {
                if let Some((x, y, (w, h))) = position {
                    pointer.motion_absolute(now(), x, y, w, h);
                    pointer.frame();
                    sync(connection, stop)?;
                }
                let code = match button {
                    Button::Left | Button::Double => 272,
                    Button::Right => 273,
                    Button::Middle => 274,
                    Button::Move => return Ok(()),
                };
                for i in 0..=u8::from(matches!(button, Button::Double)) {
                    if i > 0 {
                        wait(80, stop)?;
                    }
                    check(stop)?;
                    pointer.button(now(), code, ButtonState::Pressed);
                    pointer.frame();
                    if hold_ms > 0 {
                        sync(connection, stop)?;
                        wait(hold_ms, stop)?;
                        check(stop)?;
                    }
                    pointer.button(now(), code, ButtonState::Released);
                    pointer.frame();
                    sync(connection, stop)?;
                }
                Ok(())
            }
            MouseBackend::Gamescope { session, .. } => session
                .lock()
                .unwrap()
                .send_mouse(button, position, hold_ms, stop),
        }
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
    wait_child(&mut child, stop, None).with_context(|| format!("{:?} 执行失败", cmd.get_program()))
}
fn wait_child(
    child: &mut std::process::Child,
    stop: &AtomicBool,
    deadline: Option<Instant>,
) -> Result<()> {
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "{status}");
            return Ok(());
        }
        if stop.load(Ordering::Acquire) || deadline.is_some_and(|end| Instant::now() >= end) {
            // Child started in a new process group and hasn't been reaped.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            child.wait()?;
            check(stop)?;
            bail!("截图超时")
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
    hit: Option<Hit>,
    size: (u32, u32),
    stop: &AtomicBool,
) -> Result<()> {
    check(stop)?;
    match a {
        Action::Mouse {
            button,
            target: mode,
            dx,
            dy,
            hold,
            x,
            y,
            ..
        } => {
            let position = match mode {
                MouseTarget::Current => None,
                MouseTarget::Point => {
                    ensure!(*x < size.0 && *y < size.1, "指定坐标超出屏幕");
                    Some((*x, *y, size))
                }
                MouseTarget::Hit => {
                    if let Some(h) = hit {
                        let (x, y) = target(h, *dx, *dy, size)?;
                        Some((x, y, size))
                    } else if *dx == 0 && *dy == 0 && !matches!(button, Button::Move) {
                        None
                    } else {
                        bail!("当前步骤前尚无命中位置，请切换为「原地点击」或先添加检测触发块");
                    }
                }
            };
            mouse
                .context("未连接虚拟鼠标")?
                .send(*button, position, *hold, stop)
        }
        Action::Wait { ms, .. } => wait(*ms, stop),
        Action::Key { chord, .. } => {
            if let Some(m) = mouse {
                if let MouseBackend::Gamescope { session, .. } = &m.backend {
                    return session.lock().unwrap().send_key_chord(chord, stop);
                }
            } else if let Some(gs) = Mouse::try_open_gamescope_keyboard(display, stop)?
                && let MouseBackend::Gamescope { session, .. } = &gs.backend
            {
                return session.lock().unwrap().send_key_chord(chord, stop);
            }
            let mut c = command(display, "wtype");
            c.args(key_args(chord)?);
            run(c, stop)
        }
        Action::Text { text, .. } => {
            if let Some(m) = mouse {
                if let MouseBackend::Gamescope {
                    session,
                    display_socket,
                } = &m.backend
                {
                    return session
                        .lock()
                        .unwrap()
                        .send_text(text, display_socket, stop);
                }
            } else if let Some(gs) = Mouse::try_open_gamescope_keyboard(display, stop)?
                && let MouseBackend::Gamescope {
                    session,
                    display_socket,
                } = &gs.backend
            {
                return session
                    .lock()
                    .unwrap()
                    .send_text(text, display_socket, stop);
            }
            let mut c = command(display, "wtype");
            c.args(["--", text]);
            run(c, stop)
        }
        Action::Command { script, .. } => {
            let mut c = command(display, "sh");
            c.args(["-c", script])
                .env("WAYTOK_X", hit.map_or(0, |h| h.x).to_string())
                .env("WAYTOK_Y", hit.map_or(0, |h| h.y).to_string());
            run(c, stop)
        }
        Action::IfDetected { .. }
        | Action::WaitUntil { .. }
        | Action::Repeat { .. }
        | Action::Restart { .. } => {
            bail!("流程控制动作需由任务执行器处理")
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
    fn session_lock_and_socket_replacement() {
        use std::os::unix::net::UnixListener;
        let dir = env::temp_dir().join(format!("waytok-session-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("wayland-1");
        let first = UnixListener::bind(&path).unwrap();
        let guard = SessionGuard::at(&dir, "wayland-1").unwrap();
        guard.verify().unwrap();
        assert!(SessionGuard::at(&dir, "wayland-1").is_err());
        drop(first);
        fs::remove_file(&path).unwrap();
        let _second = UnixListener::bind(&path).unwrap();
        assert!(guard.verify().is_err());
        let _inherited = guard.lock.try_clone().unwrap();
        drop(guard);
        SessionGuard::at(&dir, "wayland-1")
            .unwrap()
            .verify()
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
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
    #[ignore = "requires a running single-output Wayland compositor"]
    fn live_screencopy() {
        let stop = AtomicBool::new(false);
        let mut live = LiveCapturer::open(&env::var("WAYLAND_DISPLAY").unwrap(), &stop).unwrap();
        let start = Instant::now();
        for _ in 0..30 {
            let frame = live.capture(&stop).unwrap();
            assert!(matches!(live.backend, CaptureBackend::Wayland(_)));
            assert!(frame.width() > 0 && frame.height() > 0);
        }
        eprintln!("30 frames, mean {:?}", start.elapsed() / 30);
    }
    #[test]
    fn point_checks_bounds_without_a_hit() {
        fn assert_send<T: Send>() {}
        assert_send::<LiveCapturer>();
        let action = Action::Mouse {
            name: None,
            x: 10,
            y: 20,
            button: Button::Move,
            target: MouseTarget::Point,
            dx: 999,
            dy: 999,
            hold: 0,
        };
        let stop = AtomicBool::new(false);
        let error = |size| {
            perform("wayland-test", None, &action, None, size, &stop)
                .unwrap_err()
                .to_string()
        };
        assert!(error((10, 21)).contains("超出屏幕"));
        assert!(error((11, 20)).contains("超出屏幕"));
        assert!(error((11, 21)).contains("未连接虚拟鼠标"));
    }
    #[test]
    fn offsets_do_not_wrap() {
        let hit = Hit {
            x: 0,
            y: 3,
            score: 1.,
            bbox: None,
        };
        assert!(target(hit, -1, 0, (4, 4)).is_err());
        assert!(target(hit, 0, 1, (4, 4)).is_err());
        assert_eq!(target(hit, 1, -1, (4, 4)).unwrap(), (1, 2));
    }
    #[test]
    fn stops_blocked_capture() {
        let stop = AtomicBool::new(false);
        let start = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(50));
                stop.store(true, Ordering::Release)
            });
            let mut c = command("wayland-test", "sh");
            c.args(["-c", "printf test; sleep 5"]);
            assert!(format!("{:#}", read_frame(c, &stop).unwrap_err()).contains("已停止"));
            assert!(start.elapsed() < Duration::from_secs(2));
        });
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
            [
                "-M", "ctrl", "-M", "shift", "-k", "a", "-m", "shift", "-m", "ctrl"
            ]
        );
        assert!(key_args("alt+").is_err());
        assert!(!valid("wayland-../bad"));
    }

    #[test]
    fn perform_handles_missing_hit_and_command_env() {
        let stop = AtomicBool::new(false);

        // Hit mode with non-zero offset and no upstream hit errors before requiring mouse.
        let offset_click = Action::Mouse {
            name: None,
            x: 0,
            y: 0,
            button: Button::Left,
            target: MouseTarget::Hit,
            dx: 10,
            dy: 0,
            hold: 0,
        };
        let err = perform("wayland-0", None, &offset_click, None, (0, 0), &stop)
            .unwrap_err()
            .to_string();
        assert!(err.contains("当前步骤前尚无命中位置"), "{err}");

        // Hit mode with Move and no upstream hit also errors.
        let move_only = Action::Mouse {
            name: None,
            x: 0,
            y: 0,
            button: Button::Move,
            target: MouseTarget::Hit,
            dx: 0,
            dy: 0,
            hold: 0,
        };
        let err = perform("wayland-0", None, &move_only, None, (0, 0), &stop)
            .unwrap_err()
            .to_string();
        assert!(err.contains("当前步骤前尚无命中位置"), "{err}");

        // Hit mode with dx=0, dy=0 and non-Move gracefully falls back to in-place click (reaches mouse check).
        let zero_offset_click = Action::Mouse {
            name: None,
            x: 0,
            y: 0,
            button: Button::Left,
            target: MouseTarget::Hit,
            dx: 0,
            dy: 0,
            hold: 0,
        };
        let err = perform("wayland-0", None, &zero_offset_click, None, (0, 0), &stop)
            .unwrap_err()
            .to_string();
        assert!(err.contains("未连接虚拟鼠标"), "{err}");

        // Current mode does not need hit or frame size (reaches mouse check directly).
        let in_place = Action::Mouse {
            name: None,
            x: 0,
            y: 0,
            button: Button::Left,
            target: MouseTarget::Current,
            dx: 999,
            dy: 999,
            hold: 50,
        };
        let err = perform("wayland-0", None, &in_place, None, (0, 0), &stop)
            .unwrap_err()
            .to_string();
        assert!(err.contains("未连接虚拟鼠标"), "{err}");

        // Command with hit=None passes WAYTOK_X=0 and WAYTOK_Y=0.
        let cmd = Action::Command {
            name: None,
            script: "test \"$WAYTOK_X:$WAYTOK_Y\" = 0:0".into(),
        };
        perform("wayland-0", None, &cmd, None, (0, 0), &stop).unwrap();
    }

    #[test]
    fn session_guard_supports_gamescope_and_rejects_ei_socket() {
        use std::os::unix::net::UnixListener;
        let dir = env::temp_dir().join(format!("waytok-gs-session-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("gamescope-0");
        let ei_path = dir.join("gamescope-0-ei");
        let first = UnixListener::bind(&path).unwrap();
        let _ei = UnixListener::bind(&ei_path).unwrap();

        // Companion -ei socket is rejected as a display name.
        assert!(SessionGuard::at(&dir, "gamescope-0-ei").is_err());

        // gamescope-0 acquires waytok-gamescope-0.lock cleanly and tracks inode.
        let guard = SessionGuard::at(&dir, "gamescope-0").unwrap();
        guard.verify().unwrap();
        assert!(dir.join("waytok-gamescope-0.lock").exists());
        assert!(SessionGuard::at(&dir, "gamescope-0").is_err());
        drop(first);
        fs::remove_file(&path).unwrap();
        let _second = UnixListener::bind(&path).unwrap();
        assert!(guard.verify().is_err());
        drop(guard);
        SessionGuard::at(&dir, "gamescope-0")
            .unwrap()
            .verify()
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
    }
}
