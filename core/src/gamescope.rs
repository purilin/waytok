//! Native Gamescope backend: `gamescope_control` capture, `wl_output` sizing,
//! `gamescope_input_method` UTF-8 fallback, and `libei` (EIS) input sender.
//!
//! Implemented directly over `UnixStream` without extra crates so offline and
//! Nix `--locked` builds stay unchanged.

use crate::{
    desktop::{check, connect_stream, wait},
    model::{Button, key_args},
};
use anyhow::{Context, Result, bail, ensure};
use image::{ImageFormat, RgbImage};
use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Read, Write},
    os::fd::{AsRawFd, RawFd},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{
        Mutex, TryLockError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

// ---------------------------------------------------------------------------
// Shared cancellable non-blocking socket helpers
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct IoCtx<'a> {
    deadline: Instant,
    stop: &'a AtomicBool,
    timeout_msg: &'a str,
}

impl<'a> IoCtx<'a> {
    fn new(timeout: Duration, stop: &'a AtomicBool, timeout_msg: &'a str) -> Self {
        Self {
            deadline: Instant::now() + timeout,
            stop,
            timeout_msg,
        }
    }
}

fn poll_fd(fd: RawFd, events: i16, io: IoCtx<'_>) -> Result<()> {
    loop {
        check(io.stop)?;
        let now = Instant::now();
        ensure!(now < io.deadline, "{}", io.timeout_msg);
        let remaining_ms = io
            .deadline
            .saturating_duration_since(now)
            .as_millis()
            .clamp(1, 30) as i32;
        let mut pfd = libc::pollfd {
            fd,
            events,
            revents: 0,
        };
        match unsafe { libc::poll(&mut pfd, 1, remaining_ms) } {
            -1 => {
                let err = std::io::Error::last_os_error();
                if err.kind() != ErrorKind::Interrupted {
                    return Err(err.into());
                }
            }
            0 => continue,
            _ => return Ok(()),
        }
    }
}

fn write_all_cancellable(stream: &mut UnixStream, mut data: &[u8], io: IoCtx<'_>) -> Result<()> {
    let fd = stream.as_raw_fd();
    while !data.is_empty() {
        check(io.stop)?;
        match stream.write(data) {
            Ok(0) => bail!("会话连接已关闭"),
            Ok(n) => data = &data[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                poll_fd(fd, libc::POLLOUT, io)?;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

fn read_exact_cancellable(
    stream: &mut UnixStream,
    mut buf: &mut [u8],
    io: IoCtx<'_>,
) -> Result<()> {
    let fd = stream.as_raw_fd();
    while !buf.is_empty() {
        check(io.stop)?;
        match stream.read(buf) {
            Ok(0) => bail!("会话连接已断开"),
            Ok(n) => buf = &mut buf[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                poll_fd(fd, libc::POLLIN, io)?;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

fn now_us() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    (ts.tv_sec.max(0) as u64)
        .saturating_mul(1_000_000)
        .saturating_add((ts.tv_nsec.max(0) as u64) / 1_000)
}

// ---------------------------------------------------------------------------
// Minimal Wayland wire codec (gamescope_control, wl_output, gamescope IME)
// ---------------------------------------------------------------------------

const WL_DISPLAY_ID: u32 = 1;
const WL_REGISTRY_ID: u32 = 2;

const WL_DISPLAY_SYNC: u16 = 0;
const WL_DISPLAY_GET_REGISTRY: u16 = 1;
const WL_DISPLAY_EVENT_ERROR: u16 = 0;

const WL_REGISTRY_BIND: u16 = 0;
const WL_REGISTRY_EVENT_GLOBAL: u16 = 0;

const WL_CALLBACK_EVENT_DONE: u16 = 0;

const WL_OUTPUT_EVENT_MODE: u16 = 1;
const WL_OUTPUT_MODE_CURRENT: u32 = 1;

const GS_CONTROL_DESTROY: u16 = 0;
const GS_CONTROL_TAKE_SCREENSHOT: u16 = 2;
const GS_CONTROL_EVENT_SCREENSHOT_TAKEN: u16 = 2;
const GS_SCREENSHOT_TYPE_FULL_COMPOSITION: u32 = 3;

const GS_IME_MGR_DESTROY: u16 = 0;
const GS_IME_MGR_CREATE_INPUT_METHOD: u16 = 1;
const GS_IME_DESTROY: u16 = 0;
const GS_IME_COMMIT: u16 = 1;
const GS_IME_SET_STRING: u16 = 2;
const GS_IME_EVENT_UNAVAILABLE: u16 = 0;
const GS_IME_EVENT_DONE: u16 = 1;

fn wl_push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_ne_bytes());
}

fn wl_push_str(buf: &mut Vec<u8>, s: &str) {
    let len = (s.len() + 1) as u32;
    wl_push_u32(buf, len);
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
    let pad = (4 - (len as usize % 4)) % 4;
    buf.resize(buf.len() + pad, 0);
}

fn wl_encode_msg(obj_id: u32, opcode: u16, payload: &[u8]) -> Result<Vec<u8>> {
    let total = 8usize
        .checked_add(payload.len())
        .context("Wayland 消息溢出")?;
    ensure!(
        total <= u16::MAX as usize && total.is_multiple_of(4),
        "Wayland 消息长度无效 ({total})"
    );
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&obj_id.to_ne_bytes());
    let word = ((total as u32) << 16) | u32::from(opcode);
    out.extend_from_slice(&word.to_ne_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

fn wl_send_msg(
    stream: &mut UnixStream,
    obj_id: u32,
    opcode: u16,
    payload: &[u8],
    io: IoCtx<'_>,
) -> Result<()> {
    let msg = wl_encode_msg(obj_id, opcode, payload)?;
    write_all_cancellable(stream, &msg, io)
}

fn wl_read_msg(stream: &mut UnixStream, io: IoCtx<'_>) -> Result<(u32, u16, Vec<u8>)> {
    let mut hdr = [0u8; 8];
    read_exact_cancellable(stream, &mut hdr, io)?;
    let obj_id = u32::from_ne_bytes(hdr[0..4].try_into().unwrap());
    let word = u32::from_ne_bytes(hdr[4..8].try_into().unwrap());
    let opcode = (word & 0xffff) as u16;
    let size = (word >> 16) as usize;
    ensure!(
        size >= 8 && size.is_multiple_of(4),
        "Wayland 消息头无效 (size={size})"
    );
    let mut payload = vec![0u8; size - 8];
    if !payload.is_empty() {
        read_exact_cancellable(stream, &mut payload, io)?;
    }
    Ok((obj_id, opcode, payload))
}

struct WireCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> WireCursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn read_u32(&mut self) -> Result<u32> {
        let end = self.pos.checked_add(4).context("协议消息截断")?;
        ensure!(end <= self.data.len(), "协议消息截断");
        let v = u32::from_ne_bytes(self.data[self.pos..end].try_into().unwrap());
        self.pos = end;
        Ok(v)
    }

    fn read_i32(&mut self) -> Result<i32> {
        Ok(self.read_u32()? as i32)
    }

    fn read_u64(&mut self) -> Result<u64> {
        let end = self.pos.checked_add(8).context("协议消息截断")?;
        ensure!(end <= self.data.len(), "协议消息截断");
        let v = u64::from_ne_bytes(self.data[self.pos..end].try_into().unwrap());
        self.pos = end;
        Ok(v)
    }

    fn read_str(&mut self) -> Result<String> {
        let len = self.read_u32()? as usize;
        if len == 0 {
            return Ok(String::new());
        }
        let padded = len.checked_add(3).context("字符串长度溢出")? & !3;
        let end = self.pos.checked_add(padded).context("协议消息截断")?;
        ensure!(end <= self.data.len(), "协议消息截断");
        let raw = &self.data[self.pos..self.pos + len];
        let trimmed = raw.strip_suffix(&[0]).unwrap_or(raw);
        let s = String::from_utf8_lossy(trimmed).into_owned();
        self.pos = end;
        Ok(s)
    }
}

fn wl_check_display_error(obj_id: u32, opcode: u16, payload: &[u8]) -> Result<()> {
    if obj_id == WL_DISPLAY_ID && opcode == WL_DISPLAY_EVENT_ERROR {
        let mut cur = WireCursor::new(payload);
        let err_obj = cur.read_u32().unwrap_or(0);
        let code = cur.read_u32().unwrap_or(0);
        let msg = cur.read_str().unwrap_or_default();
        bail!("Wayland 协议错误 (obj={err_obj}, code={code}): {msg}");
    }
    Ok(())
}

fn wl_bind(
    stream: &mut UnixStream,
    name: u32,
    interface: &str,
    version: u32,
    new_id: u32,
    io: IoCtx<'_>,
) -> Result<()> {
    let mut payload = Vec::new();
    wl_push_u32(&mut payload, name);
    wl_push_str(&mut payload, interface);
    wl_push_u32(&mut payload, version);
    wl_push_u32(&mut payload, new_id);
    wl_send_msg(stream, WL_REGISTRY_ID, WL_REGISTRY_BIND, &payload, io)
}

fn wl_sync(stream: &mut UnixStream, callback_id: u32, io: IoCtx<'_>) -> Result<()> {
    let mut payload = Vec::with_capacity(4);
    wl_push_u32(&mut payload, callback_id);
    wl_send_msg(stream, WL_DISPLAY_ID, WL_DISPLAY_SYNC, &payload, io)
}

fn wl_read_globals(stream: &mut UnixStream, io: IoCtx<'_>) -> Result<HashMap<String, (u32, u32)>> {
    let mut reg_payload = Vec::with_capacity(4);
    wl_push_u32(&mut reg_payload, WL_REGISTRY_ID);
    wl_send_msg(
        stream,
        WL_DISPLAY_ID,
        WL_DISPLAY_GET_REGISTRY,
        &reg_payload,
        io,
    )?;
    let sync_cb = 3u32;
    wl_sync(stream, sync_cb, io)?;

    let mut globals = HashMap::new();
    loop {
        let (obj_id, opcode, payload) = wl_read_msg(stream, io)?;
        wl_check_display_error(obj_id, opcode, &payload)?;
        if obj_id == WL_REGISTRY_ID && opcode == WL_REGISTRY_EVENT_GLOBAL {
            let mut cur = WireCursor::new(&payload);
            let name = cur.read_u32()?;
            let interface = cur.read_str()?;
            let version = cur.read_u32()?;
            globals.entry(interface).or_insert((name, version));
        } else if obj_id == sync_cb && opcode == WL_CALLBACK_EVENT_DONE {
            break;
        }
    }
    Ok(globals)
}

struct TempFile(PathBuf);

impl TempFile {
    fn create(runtime: &std::path::Path, extension: &str) -> Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        // Removing the directory on cancellation prevents a delayed writer
        // from recreating a screenshot after the request was dropped.
        loop {
            let seq = SHOT_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = runtime.join(format!("waytok-gs-{}-{seq}", std::process::id()));
            match fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => return Ok(Self(dir.join(format!("frame.{extension}")))),
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err.into()),
            }
        }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let dir = self.0.parent().unwrap();
        if fs::remove_dir(dir).is_err() {
            let _ = fs::remove_file(&self.0);
            let _ = fs::remove_dir(dir);
        }
    }
}

static SHOT_SEQ: AtomicU64 = AtomicU64::new(1);

const CONTROL_ID: u32 = 4;
const OUTPUT_ID: u32 = 5;

// Gamescope serializes full-composition screenshots and broadcasts
// screenshot_taken to every control client. Serializing requests inside this
// process avoids queueing duplicate captures when Runner and live preview are
// both active, while keeping each capturer's protocol state independent.
static CAPTURE_LOCK: Mutex<()> = Mutex::new(());

fn lock_capture(stop: &AtomicBool) -> Result<std::sync::MutexGuard<'static, ()>> {
    loop {
        check(stop)?;
        match CAPTURE_LOCK.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(err)) => return Ok(err.into_inner()),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(2)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Nv12Layout {
    mode: (u32, u32),
    stride: usize,
    uv_offset: usize,
}

pub(crate) struct Capturer {
    stream: UnixStream,
    runtime_dir: PathBuf,
    mode: Option<(u32, u32)>,
    use_nv12: bool,
    nv12_layout: Option<Nv12Layout>,
    nv12_failures: u32,
    nv12_retry_at: Option<Instant>,
}

impl Capturer {
    pub fn open(mut stream: UnixStream, runtime_dir: PathBuf, stop: &AtomicBool) -> Result<Self> {
        stream.set_nonblocking(true)?;
        let io = IoCtx::new(Duration::from_secs(5), stop, "Gamescope 截图超时");

        let globals = wl_read_globals(&mut stream, io)?;
        let (name, version) = globals
            .get("gamescope_control")
            .copied()
            .context("此会话不支持 gamescope_control 截图协议")?;
        ensure!(
            version >= 3,
            "gamescope_control 版本过低 (v{version}，需要 >= 3)"
        );

        wl_bind(&mut stream, name, "gamescope_control", 3, CONTROL_ID, io)?;
        let mut session = Self {
            stream,
            runtime_dir,
            mode: None,
            use_nv12: true,
            nv12_layout: None,
            nv12_failures: 0,
            nv12_retry_at: None,
        };
        if let Some(&(name, _)) = globals.get("wl_output") {
            wl_bind(&mut session.stream, name, "wl_output", 1, OUTPUT_ID, io)?;
            let done = 6;
            wl_sync(&mut session.stream, done, io)?;
            while session.read_event(io)?.0 != done {}
        }
        Ok(session)
    }

    fn read_event(&mut self, io: IoCtx<'_>) -> Result<(u32, u16, Vec<u8>)> {
        let (id, op, payload) = wl_read_msg(&mut self.stream, io)?;
        wl_check_display_error(id, op, &payload)?;
        if id == OUTPUT_ID && op == WL_OUTPUT_EVENT_MODE {
            let mut cur = WireCursor::new(&payload);
            if cur.read_u32()? & WL_OUTPUT_MODE_CURRENT != 0 {
                self.mode = Some((cur.read_u32()?, cur.read_u32()?));
            }
        }
        Ok((id, op, payload))
    }

    fn nv12_ready(&mut self) -> bool {
        if self.use_nv12 {
            return true;
        }
        if self.nv12_retry_at.is_some_and(|at| Instant::now() >= at) {
            self.use_nv12 = true;
            self.nv12_retry_at = None;
            return true;
        }
        false
    }

    fn note_nv12_failure(&mut self) {
        self.use_nv12 = false;
        self.nv12_failures = self.nv12_failures.saturating_add(1);
        let shift = self.nv12_failures.saturating_sub(1).min(4);
        let delay = Duration::from_millis(250u64 << shift);
        self.nv12_retry_at = Some(Instant::now() + delay);
    }

    pub fn capture(&mut self, stop: &AtomicBool) -> Result<RgbImage> {
        let _capture_guard = lock_capture(stop)?;
        if let Some(mode) = self.mode
            && self.nv12_ready()
        {
            let cached = self.nv12_layout.filter(|layout| layout.mode == mode);
            let result = self.request("nv12.bin", stop).and_then(|bytes| {
                ensure!(self.mode == Some(mode), "截图时分辨率变化");
                if let Some(layout) = cached {
                    match decode_nv12_with_layout(&bytes, mode, layout, stop) {
                        Ok(image) => return Ok((image, layout)),
                        Err(err) => check(stop).map_err(|_| err)?,
                    }
                }
                let layout = probe_nv12_layout(&bytes, mode)?;
                let image = decode_nv12_with_layout(&bytes, mode, layout, stop)?;
                Ok((image, layout))
            });
            match result {
                Ok((image, layout)) => {
                    self.use_nv12 = true;
                    self.nv12_layout = Some(layout);
                    self.nv12_failures = 0;
                    self.nv12_retry_at = None;
                    return Ok(image);
                }
                Err(_) => {
                    check(stop)?;
                    self.note_nv12_failure();
                }
            }
        }
        let bytes = self.request("png", stop)?;
        Ok(
            image::load_from_memory_with_format(&bytes, ImageFormat::Png)
                .context("解码 Gamescope 截图失败")?
                .into_rgb8(),
        )
    }

    fn request(&mut self, extension: &str, stop: &AtomicBool) -> Result<Vec<u8>> {
        let io = IoCtx::new(Duration::from_secs(5), stop, "Gamescope 截图超时");
        let temp = TempFile::create(&self.runtime_dir, extension)?;
        let path_str = temp
            .0
            .to_str()
            .context("截图临时路径需要使用 UTF-8")?
            .to_owned();

        let mut req = Vec::new();
        wl_push_str(&mut req, &path_str);
        wl_push_u32(&mut req, GS_SCREENSHOT_TYPE_FULL_COMPOSITION);
        wl_push_u32(&mut req, 0); // flags
        wl_send_msg(
            &mut self.stream,
            CONTROL_ID,
            GS_CONTROL_TAKE_SCREENSHOT,
            &req,
            io,
        )?;

        loop {
            let (obj_id, opcode, payload) = self.read_event(io)?;
            if obj_id == CONTROL_ID && opcode == GS_CONTROL_EVENT_SCREENSHOT_TAKEN {
                let mut cur = WireCursor::new(&payload);
                let taken = cur.read_str()?;
                // screenshot_taken is broadcast to all gamescope_control clients.
                if taken == path_str {
                    break;
                }
            }
        }

        check(stop)?;
        fs::read(&temp.0).context("读取 Gamescope 截图文件失败")
    }
}

impl Drop for Capturer {
    fn drop(&mut self) {
        let stop = AtomicBool::new(false);
        let io = IoCtx::new(Duration::from_millis(30), &stop, "Gamescope 释放超时");
        let _ = wl_send_msg(&mut self.stream, CONTROL_ID, GS_CONTROL_DESTROY, &[], io);
    }
}

// Gamescope dumps a padded GPU allocation without plane metadata. Infer the
// row stride and chroma offset from zero padding, then cache the layout so
// normal frames skip probing. Content pixels are never assumed to be bright:
// dark scenes and black borders must not discard the NV12 fast path.
fn probe_nv12_layout(data: &[u8], mode: (u32, u32)) -> Result<Nv12Layout> {
    let (width, height) = mode;
    let (w, h) = (width as usize, height as usize);
    ensure!(
        w > 0 && h > 0 && w.is_multiple_of(2) && h.is_multiple_of(2) && w <= data.len() / h,
        "无效的 NV12 尺寸"
    );
    let mut best: Option<((usize, usize), Nv12Layout)> = None;
    let mut seen = Vec::new();
    for align in [1usize, 64, 128, 256, 512, 1024, 2048, 4096] {
        let stride = w.next_multiple_of(align);
        if stride > data.len() / h || seen.contains(&stride) {
            continue;
        }
        seen.push(stride);
        let luma_end = stride * h;
        let mut zero_luma = 0usize;
        let mut valid = true;
        for row in data[..luma_end].chunks_exact(stride) {
            if row[w..].iter().any(|&x| x != 0) {
                valid = false;
                break;
            }
            zero_luma += row[..w].iter().filter(|&&x| x == 0).count();
        }
        if !valid {
            continue;
        }
        let Some(relative) = data[luma_end..].iter().position(|&x| x != 0) else {
            continue;
        };
        let first = luma_end + relative;
        let uv_offset = first & !4095;
        if uv_offset < luma_end {
            continue;
        }
        let Some(uv_size) = stride.checked_mul(h / 2) else {
            continue;
        };
        let Some(end) = uv_offset.checked_add(uv_size) else {
            continue;
        };
        if end > data.len() {
            continue;
        }
        // Padded chroma rows should also leave their tail zeroed.
        if stride > w
            && data[uv_offset..end]
                .chunks_exact(stride)
                .any(|row| row[w..].iter().any(|&x| x != 0))
        {
            continue;
        }
        // A smaller stride can swallow real luma and padding as one plane;
        // prefer the layout with the fewest zero content pixels, then the one
        // that accounts for the most of the file.
        let score = (zero_luma, data.len() - end);
        if best.as_ref().is_none_or(|(current, _)| score < *current) {
            best = Some((
                score,
                Nv12Layout {
                    mode,
                    stride,
                    uv_offset,
                },
            ));
        }
    }
    best.map(|(_, layout)| layout).context("无法确定 NV12 行宽")
}

fn decode_nv12_with_layout(
    data: &[u8],
    (width, height): (u32, u32),
    layout: Nv12Layout,
    stop: &AtomicBool,
) -> Result<RgbImage> {
    ensure!(layout.mode == (width, height), "NV12 布局分辨率不匹配");
    let (w, h) = (width as usize, height as usize);
    let uv_size = layout
        .stride
        .checked_mul(h / 2)
        .context("无效的 NV12 尺寸")?;
    let end = layout
        .uv_offset
        .checked_add(uv_size)
        .context("无效的 NV12 尺寸")?;
    ensure!(
        w > 0
            && h > 0
            && w.is_multiple_of(2)
            && h.is_multiple_of(2)
            && layout.stride >= w
            && layout
                .stride
                .checked_mul(h)
                .is_some_and(|len| len <= data.len())
            && end <= data.len(),
        "无效的 NV12 布局"
    );
    let uv = &data[layout.uv_offset..];
    let mut img = RgbImage::new(width, height);
    for (y, out) in img.as_mut().chunks_exact_mut(w * 3).enumerate() {
        if y % 64 == 0 {
            check(stop)?;
        }
        let luma = &data[y * layout.stride..][..w];
        let chroma = &uv[(y / 2) * layout.stride..][..w];
        for ((pair, ys), c) in out
            .as_chunks_mut::<6>()
            .0
            .iter_mut()
            .zip(luma.as_chunks::<2>().0)
            .zip(chroma.as_chunks::<2>().0)
        {
            let u = i32::from(c[0]) - 128;
            let v = i32::from(c[1]) - 128;
            for (rgb, &sample) in pair.as_chunks_mut::<3>().0.iter_mut().zip(ys) {
                let base = 298 * (i32::from(sample) - 16) + 128;
                let channel = |d: i32| ((base + d) >> 8).clamp(0i32, 255) as u8;
                rgb.copy_from_slice(&[
                    channel(409 * v),
                    channel(-100 * u - 208 * v),
                    channel(516 * u),
                ]);
            }
        }
    }
    Ok(img)
}

#[cfg(test)]
fn decode_nv12(data: &[u8], mode: (u32, u32), stop: &AtomicBool) -> Result<RgbImage> {
    let layout = probe_nv12_layout(data, mode)?;
    decode_nv12_with_layout(data, mode, layout, stop)
}

/// Query `wl_output::mode` (current mode) for pointer coordinate scaling when
/// Gamescope upscales (`-w/-h != -W/-H`).
pub(crate) fn query_output_size(
    socket: &fs::File,
    stop: &AtomicBool,
) -> Result<Option<(u32, u32)>> {
    let mut stream = connect_stream(socket)?;
    query_output_size_with_stream(&mut stream, stop)
}

fn query_output_size_with_stream(
    stream: &mut UnixStream,
    stop: &AtomicBool,
) -> Result<Option<(u32, u32)>> {
    stream.set_nonblocking(true)?;
    let io = IoCtx::new(Duration::from_secs(2), stop, "Gamescope 显示信息查询超时");

    let globals = wl_read_globals(stream, io)?;
    let Some((name, version)) = globals.get("wl_output").copied() else {
        return Ok(None);
    };
    let output_id = 4u32;
    let done_cb = 5u32;
    wl_bind(stream, name, "wl_output", version.min(4), output_id, io)?;
    wl_sync(stream, done_cb, io)?;

    let mut current_mode = None;
    loop {
        let (obj_id, opcode, payload) = wl_read_msg(stream, io)?;
        wl_check_display_error(obj_id, opcode, &payload)?;
        if obj_id == output_id && opcode == WL_OUTPUT_EVENT_MODE {
            let mut cur = WireCursor::new(&payload);
            let flags = cur.read_u32()?;
            let width = cur.read_i32()?;
            let height = cur.read_i32()?;
            let _refresh = cur.read_i32()?;
            if (flags & WL_OUTPUT_MODE_CURRENT) != 0 && width > 0 && height > 0 {
                current_mode = Some((width as u32, height as u32));
            }
        } else if obj_id == done_cb && opcode == WL_CALLBACK_EVENT_DONE {
            break;
        }
    }
    Ok(current_mode)
}

/// Map screenshot pixel coordinates `(x, y)` in `frame_size` to Gamescope
/// nested surface logical coordinates (`wl_output.mode`).
pub(crate) fn scale_pointer_coords(
    x: u32,
    y: u32,
    frame_size: (u32, u32),
    logical_size: Option<(u32, u32)>,
) -> (f32, f32) {
    let (fw, fh) = frame_size;
    if let Some((lw, lh)) = logical_size
        && fw > 0
        && fh > 0
        && lw > 0
        && lh > 0
        && (lw, lh) != (fw, fh)
    {
        let tx = (x as f32 + 0.5) * (lw as f32 / fw as f32);
        let ty = (y as f32 + 0.5) * (lh as f32 / fh as f32);
        return (tx, ty);
    }
    (x as f32, y as f32)
}

/// Send arbitrary UTF-8 text (including non-ASCII/CJK) via
/// `gamescope_input_method_manager` / `gamescope_input_method`.
pub(crate) fn send_unicode_text(socket: &fs::File, text: &str, stop: &AtomicBool) -> Result<()> {
    let mut stream = connect_stream(socket)?;
    send_unicode_text_with_stream(&mut stream, text, stop)
}

fn send_unicode_text_with_stream(
    stream: &mut UnixStream,
    text: &str,
    stop: &AtomicBool,
) -> Result<()> {
    stream.set_nonblocking(true)?;
    let io = IoCtx::new(Duration::from_secs(2), stop, "Gamescope 输入法响应超时");

    let globals = wl_read_globals(stream, io)?;
    let (seat_name, seat_ver) = globals
        .get("wl_seat")
        .copied()
        .context("Gamescope 会话缺少 wl_seat")?;
    let (mgr_name, mgr_ver) = globals
        .get("gamescope_input_method_manager")
        .copied()
        .context("此会话不支持 Gamescope 输入法协议，无法输入非 ASCII 文字")?;

    let seat_id = 4u32;
    let mgr_id = 5u32;
    let ime_id = 6u32;
    let ready_cb = 7u32;
    let commit_cb = 8u32;

    wl_bind(stream, seat_name, "wl_seat", seat_ver.min(1), seat_id, io)?;
    wl_bind(
        stream,
        mgr_name,
        "gamescope_input_method_manager",
        mgr_ver.min(3),
        mgr_id,
        io,
    )?;

    let mut create_req = Vec::with_capacity(8);
    wl_push_u32(&mut create_req, seat_id);
    wl_push_u32(&mut create_req, ime_id);
    wl_send_msg(
        stream,
        mgr_id,
        GS_IME_MGR_CREATE_INPUT_METHOD,
        &create_req,
        io,
    )?;
    wl_sync(stream, ready_cb, io)?;

    let mut serial = None;
    loop {
        let (obj_id, opcode, payload) = wl_read_msg(stream, io)?;
        wl_check_display_error(obj_id, opcode, &payload)?;
        if obj_id == ime_id && opcode == GS_IME_EVENT_UNAVAILABLE {
            bail!("Gamescope 输入法当前不可用");
        } else if obj_id == ime_id && opcode == GS_IME_EVENT_DONE {
            let mut cur = WireCursor::new(&payload);
            serial = Some(cur.read_u32()?);
            break;
        } else if obj_id == ready_cb && opcode == WL_CALLBACK_EVENT_DONE {
            if serial.is_some() {
                break;
            }
            bail!("Gamescope 输入法未就绪");
        }
    }

    let serial = serial.context("Gamescope 输入法未返回 serial")?;
    let mut str_req = Vec::new();
    wl_push_str(&mut str_req, text);
    wl_send_msg(stream, ime_id, GS_IME_SET_STRING, &str_req, io)?;

    let mut commit_req = Vec::with_capacity(4);
    wl_push_u32(&mut commit_req, serial);
    wl_send_msg(stream, ime_id, GS_IME_COMMIT, &commit_req, io)?;
    wl_sync(stream, commit_cb, io)?;

    loop {
        let (obj_id, opcode, payload) = wl_read_msg(stream, io)?;
        wl_check_display_error(obj_id, opcode, &payload)?;
        if obj_id == ime_id && opcode == GS_IME_EVENT_UNAVAILABLE {
            bail!("Gamescope 输入法已断开");
        } else if obj_id == commit_cb && opcode == WL_CALLBACK_EVENT_DONE {
            break;
        }
    }

    // Gamescope schedules synthetic key releases ~30 ms after IME commit.
    wait(45, stop)?;
    let cleanup = IoCtx::new(Duration::from_millis(200), stop, io.timeout_msg);
    let _ = wl_send_msg(stream, ime_id, GS_IME_DESTROY, &[], cleanup);
    let _ = wl_send_msg(stream, mgr_id, GS_IME_MGR_DESTROY, &[], cleanup);
    Ok(())
}

// ---------------------------------------------------------------------------
// libei / EIS wire protocol (sender subset for gamescope-*-ei)
// ---------------------------------------------------------------------------

const EI_HANDSHAKE_ID: u64 = 0;

// ei_handshake requests (C->S)
const EI_HANDSHAKE_REQ_VERSION: u32 = 0;
const EI_HANDSHAKE_REQ_FINISH: u32 = 1;
const EI_HANDSHAKE_REQ_CONTEXT_TYPE: u32 = 2;
const EI_HANDSHAKE_REQ_NAME: u32 = 3;
const EI_HANDSHAKE_REQ_INTERFACE_VERSION: u32 = 4;
const EI_CONTEXT_TYPE_SENDER: u32 = 2;

// ei_handshake events (S->C)
const EI_HANDSHAKE_EVT_VERSION: u32 = 0;
const EI_HANDSHAKE_EVT_CONNECTION: u32 = 2;

// ei_connection requests / events
const EI_CONN_REQ_SYNC: u32 = 0;
const EI_CONN_REQ_DISCONNECT: u32 = 1;
const EI_CONN_EVT_DISCONNECTED: u32 = 0;
const EI_CONN_EVT_SEAT: u32 = 1;
const EI_CONN_EVT_INVALID_OBJECT: u32 = 2;
const EI_CONN_EVT_PING: u32 = 3;

// ei_callback / ei_pingpong
const EI_CALLBACK_EVT_DONE: u32 = 0;
const EI_PINGPONG_REQ_DONE: u32 = 0;

// ei_seat requests / events
const EI_SEAT_REQ_BIND: u32 = 1;
const EI_SEAT_EVT_DESTROYED: u32 = 0;
const EI_SEAT_EVT_CAPABILITY: u32 = 2;
const EI_SEAT_EVT_DONE: u32 = 3;
const EI_SEAT_EVT_DEVICE: u32 = 4;

// ei_device requests / events
const EI_DEVICE_REQ_START_EMULATING: u32 = 1;
const EI_DEVICE_REQ_STOP_EMULATING: u32 = 2;
const EI_DEVICE_REQ_FRAME: u32 = 3;
const EI_DEVICE_EVT_DESTROYED: u32 = 0;
const EI_DEVICE_EVT_INTERFACE: u32 = 5;
const EI_DEVICE_EVT_DONE: u32 = 6;
const EI_DEVICE_EVT_RESUMED: u32 = 7;
const EI_DEVICE_EVT_PAUSED: u32 = 8;

// Device capability sub-interface requests
const EI_POINTER_ABS_REQ_MOTION_ABSOLUTE: u32 = 1;
const EI_BUTTON_REQ_BUTTON: u32 = 1;
const EI_KEYBOARD_REQ_KEY: u32 = 1;

const EI_INTERFACES: &[(&str, u32)] = &[
    ("ei_connection", 1),
    ("ei_callback", 1),
    ("ei_pingpong", 1),
    ("ei_seat", 1),
    ("ei_device", 2),
    ("ei_pointer", 1),
    ("ei_pointer_absolute", 1),
    ("ei_scroll", 1),
    ("ei_button", 1),
    ("ei_keyboard", 1),
];

fn ei_push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_ne_bytes());
}

fn ei_push_u64(buf: &mut Vec<u8>, v: u64) {
    buf.extend_from_slice(&v.to_ne_bytes());
}

fn ei_push_f32(buf: &mut Vec<u8>, v: f32) {
    buf.extend_from_slice(&v.to_ne_bytes());
}

fn ei_push_str(buf: &mut Vec<u8>, s: &str) {
    let len = (s.len() + 1) as u32;
    ei_push_u32(buf, len);
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
    let pad = (4 - (len as usize % 4)) % 4;
    buf.resize(buf.len() + pad, 0);
}

fn ei_encode_msg(obj_id: u64, opcode: u32, payload: &[u8]) -> Result<Vec<u8>> {
    let total = 16usize.checked_add(payload.len()).context("EIS 消息溢出")?;
    ensure!(
        total <= u32::MAX as usize && total.is_multiple_of(4),
        "EIS 消息长度无效 ({total})"
    );
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&obj_id.to_ne_bytes());
    out.extend_from_slice(&(total as u32).to_ne_bytes());
    out.extend_from_slice(&opcode.to_ne_bytes());
    out.extend_from_slice(payload);
    Ok(out)
}

fn ei_send_msg(
    stream: &mut UnixStream,
    obj_id: u64,
    opcode: u32,
    payload: &[u8],
    io: IoCtx<'_>,
) -> Result<()> {
    let msg = ei_encode_msg(obj_id, opcode, payload)?;
    write_all_cancellable(stream, &msg, io)
}

fn ei_read_msg(stream: &mut UnixStream, io: IoCtx<'_>) -> Result<(u64, u32, Vec<u8>)> {
    let mut hdr = [0u8; 16];
    read_exact_cancellable(stream, &mut hdr, io)?;
    let obj_id = u64::from_ne_bytes(hdr[0..8].try_into().unwrap());
    let length = u32::from_ne_bytes(hdr[8..12].try_into().unwrap()) as usize;
    let opcode = u32::from_ne_bytes(hdr[12..16].try_into().unwrap());
    ensure!(
        length >= 16 && length.is_multiple_of(4),
        "EIS 消息头无效 (length={length})"
    );
    let mut payload = vec![0u8; length - 16];
    if !payload.is_empty() {
        read_exact_cancellable(stream, &mut payload, io)?;
    }
    Ok((obj_id, opcode, payload))
}

fn ei_reply_ping(stream: &mut UnixStream, ping_id: u64, io: IoCtx<'_>) -> Result<()> {
    let mut payload = Vec::with_capacity(8);
    ei_push_u64(&mut payload, 0);
    ei_send_msg(stream, ping_id, EI_PINGPONG_REQ_DONE, &payload, io)
}

struct EiHandshakeResult {
    conn_id: u64,
    seat_id: u64,
    last_serial: u32,
    seat_caps: HashMap<String, u64>,
}

fn ei_handshake_and_seat(stream: &mut UnixStream, io: IoCtx<'_>) -> Result<EiHandshakeResult> {
    stream.set_nonblocking(true)?;

    // 1. Wait for server's initial ei_handshake::handshake_version(version).
    loop {
        let (obj_id, opcode, payload) = ei_read_msg(stream, io)?;
        if obj_id == EI_HANDSHAKE_ID && opcode == EI_HANDSHAKE_EVT_VERSION {
            let mut cur = WireCursor::new(&payload);
            let ver = cur.read_u32()?;
            ensure!(ver >= 1, "不支持的 EIS 握手版本 {ver}");
            break;
        }
    }

    // 2. Send client handshake messages.
    let mut batch = Vec::new();
    let mut p = Vec::new();
    ei_push_u32(&mut p, 1);
    batch.extend_from_slice(&ei_encode_msg(
        EI_HANDSHAKE_ID,
        EI_HANDSHAKE_REQ_VERSION,
        &p,
    )?);

    p.clear();
    ei_push_str(&mut p, "waytok");
    batch.extend_from_slice(&ei_encode_msg(EI_HANDSHAKE_ID, EI_HANDSHAKE_REQ_NAME, &p)?);

    p.clear();
    ei_push_u32(&mut p, EI_CONTEXT_TYPE_SENDER);
    batch.extend_from_slice(&ei_encode_msg(
        EI_HANDSHAKE_ID,
        EI_HANDSHAKE_REQ_CONTEXT_TYPE,
        &p,
    )?);

    for &(iface, ver) in EI_INTERFACES {
        p.clear();
        ei_push_str(&mut p, iface);
        ei_push_u32(&mut p, ver);
        batch.extend_from_slice(&ei_encode_msg(
            EI_HANDSHAKE_ID,
            EI_HANDSHAKE_REQ_INTERFACE_VERSION,
            &p,
        )?);
    }

    batch.extend_from_slice(&ei_encode_msg(
        EI_HANDSHAKE_ID,
        EI_HANDSHAKE_REQ_FINISH,
        &[],
    )?);
    write_all_cancellable(stream, &batch, io)?;

    // 3. Receive ei_handshake::connection and initial ei_seat + capabilities.
    let mut conn_id = None;
    let mut seat_id = None;
    let mut last_serial = 0u32;
    let mut seat_caps = HashMap::new();

    loop {
        let (obj_id, opcode, payload) = ei_read_msg(stream, io)?;
        if obj_id == EI_HANDSHAKE_ID && opcode == EI_HANDSHAKE_EVT_CONNECTION {
            let mut cur = WireCursor::new(&payload);
            last_serial = cur.read_u32()?;
            conn_id = Some(cur.read_u64()?);
            let _version = cur.read_u32()?;
            continue;
        }
        if Some(obj_id) == conn_id {
            match opcode {
                EI_CONN_EVT_DISCONNECTED => {
                    let mut cur = WireCursor::new(&payload);
                    let _serial = cur.read_u32()?;
                    let reason = cur.read_u32()?;
                    let explanation = cur.read_str().unwrap_or_default();
                    bail!("EIS 连接已断开 (reason={reason}): {explanation}");
                }
                EI_CONN_EVT_SEAT => {
                    let mut cur = WireCursor::new(&payload);
                    let sid = cur.read_u64()?;
                    let _ver = cur.read_u32()?;
                    if seat_id.is_none() {
                        seat_id = Some(sid);
                    }
                }
                EI_CONN_EVT_INVALID_OBJECT => {
                    let mut cur = WireCursor::new(&payload);
                    let _serial = cur.read_u32()?;
                    let invalid_id = cur.read_u64()?;
                    bail!("EIS 无效对象 {invalid_id:#x}");
                }
                EI_CONN_EVT_PING => {
                    let mut cur = WireCursor::new(&payload);
                    let ping_id = cur.read_u64()?;
                    let _ver = cur.read_u32()?;
                    ei_reply_ping(stream, ping_id, io)?;
                }
                _ => {}
            }
            continue;
        }
        if Some(obj_id) == seat_id {
            match opcode {
                EI_SEAT_EVT_DESTROYED => bail!("EIS seat 已销毁"),
                EI_SEAT_EVT_CAPABILITY => {
                    let mut cur = WireCursor::new(&payload);
                    let mask = cur.read_u64()?;
                    let iface = cur.read_str()?;
                    seat_caps.insert(iface, mask);
                }
                EI_SEAT_EVT_DONE => break,
                _ => {}
            }
        }
    }

    Ok(EiHandshakeResult {
        conn_id: conn_id.context("EIS 握手未返回连接对象")?,
        seat_id: seat_id.context("EIS 未提供输入 seat")?,
        last_serial,
        seat_caps,
    })
}

/// Capabilities advertised by a Gamescope `{display}-ei` socket.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EiCaps {
    pub mouse: bool,
    pub keyboard: bool,
}

/// Read-only capability probe for `{display}-ei`. Completes the EIS handshake,
/// inspects advertised seat capabilities, responds to `ping`, and disconnects
/// cleanly without binding devices or injecting events.
pub(crate) fn probe_ei(ei_socket: &fs::File, stop: &AtomicBool) -> Result<EiCaps> {
    let mut stream = connect_stream(ei_socket)?;
    probe_ei_with_stream(&mut stream, stop)
}

fn probe_ei_with_stream(stream: &mut UnixStream, stop: &AtomicBool) -> Result<EiCaps> {
    let io = IoCtx::new(Duration::from_secs(1), stop, "EIS 能力探测超时");
    let hs = ei_handshake_and_seat(stream, io)?;
    let caps = EiCaps {
        mouse: hs.seat_caps.contains_key("ei_pointer_absolute")
            && hs.seat_caps.contains_key("ei_button"),
        keyboard: hs.seat_caps.contains_key("ei_keyboard"),
    };
    let cleanup = IoCtx::new(Duration::from_millis(200), stop, io.timeout_msg);
    let _ = ei_send_msg(stream, hs.conn_id, EI_CONN_REQ_DISCONNECT, &[], cleanup);
    Ok(caps)
}

#[derive(Default)]
struct EiDeviceState {
    pointer_abs_id: Option<u64>,
    button_id: Option<u64>,
    keyboard_id: Option<u64>,
    done: bool,
    resumed: bool,
    paused: bool,
    emulating: bool,
}

/// Persistent libei/EIS sender session bound to `{display}-ei`.
pub(crate) struct EiSession {
    stream: UnixStream,
    conn_id: u64,
    devices: HashMap<u64, EiDeviceState>,
    pointer_dev_id: Option<u64>,
    keyboard_dev_id: Option<u64>,
    last_serial: u32,
    sequence: u32,
    next_cb_id: u64,
    logical_size: Option<(u32, u32)>,
}

impl Drop for EiSession {
    fn drop(&mut self) {
        let stop = AtomicBool::new(false);
        let io = IoCtx::new(Duration::from_millis(200), &stop, "EIS 断开超时");
        let mut batch = Vec::new();
        for (&dev_id, dev) in &self.devices {
            if dev.emulating {
                let mut p = Vec::with_capacity(4);
                ei_push_u32(&mut p, self.last_serial);
                if let Ok(msg) = ei_encode_msg(dev_id, EI_DEVICE_REQ_STOP_EMULATING, &p) {
                    batch.extend_from_slice(&msg);
                }
            }
        }
        if let Ok(msg) = ei_encode_msg(self.conn_id, EI_CONN_REQ_DISCONNECT, &[]) {
            batch.extend_from_slice(&msg);
        }
        let _ = write_all_cancellable(&mut self.stream, &batch, io);
    }
}

impl EiSession {
    pub(crate) fn open(
        ei_socket: &fs::File,
        display_socket: &fs::File,
        need_mouse: bool,
        need_keyboard: bool,
        stop: &AtomicBool,
    ) -> Result<Self> {
        let logical_size = query_output_size(display_socket, stop).ok().flatten();
        let stream = connect_stream(ei_socket)?;
        Self::open_with_stream(stream, logical_size, need_mouse, need_keyboard, stop)
    }

    fn open_with_stream(
        mut stream: UnixStream,
        logical_size: Option<(u32, u32)>,
        need_mouse: bool,
        need_keyboard: bool,
        stop: &AtomicBool,
    ) -> Result<Self> {
        let io = IoCtx::new(Duration::from_secs(2), stop, "EIS 会话初始化超时");
        let hs = ei_handshake_and_seat(&mut stream, io)?;

        let mut bind_mask = 0u64;
        for iface in ["ei_pointer_absolute", "ei_button", "ei_keyboard"] {
            if let Some(&mask) = hs.seat_caps.get(iface) {
                bind_mask |= mask;
            }
        }
        if need_mouse {
            ensure!(
                hs.seat_caps.contains_key("ei_pointer_absolute")
                    && hs.seat_caps.contains_key("ei_button"),
                "此会话不支持虚拟鼠标"
            );
        }
        if need_keyboard {
            ensure!(
                hs.seat_caps.contains_key("ei_keyboard"),
                "此会话不支持虚拟键盘"
            );
        }
        ensure!(bind_mask != 0, "EIS 未提供可用输入设备");

        let mut bind_payload = Vec::with_capacity(8);
        ei_push_u64(&mut bind_payload, bind_mask);
        ei_send_msg(&mut stream, hs.seat_id, EI_SEAT_REQ_BIND, &bind_payload, io)?;

        let mut session = Self {
            stream,
            conn_id: hs.conn_id,
            devices: HashMap::new(),
            pointer_dev_id: None,
            keyboard_dev_id: None,
            last_serial: hs.last_serial,
            sequence: 0,
            next_cb_id: 1,
            logical_size,
        };

        // Sync after bind so the server flushes device creation and resume events.
        session.sync_with_io(hs.seat_id, io)?;

        // Wait briefly if a created device sent `done` but hasn't sent `resumed` yet.
        while (need_mouse && !session.mouse_ready()) || (need_keyboard && !session.keyboard_ready())
        {
            if (need_mouse && session.pointer_dev_id.is_none())
                || (need_keyboard && session.keyboard_dev_id.is_none())
            {
                break;
            }
            let (obj_id, opcode, payload) = ei_read_msg(&mut session.stream, io)?;
            session.handle_event(hs.seat_id, obj_id, opcode, &payload, io)?;
        }

        if need_mouse {
            ensure!(session.mouse_ready(), "此会话不支持虚拟鼠标");
        }
        if need_keyboard {
            ensure!(session.keyboard_ready(), "此会话不支持虚拟键盘");
        }
        Ok(session)
    }

    fn mouse_ready(&self) -> bool {
        self.pointer_dev_id
            .and_then(|id| self.devices.get(&id))
            .is_some_and(|d| {
                d.done
                    && d.resumed
                    && !d.paused
                    && d.pointer_abs_id.is_some()
                    && d.button_id.is_some()
            })
    }

    fn keyboard_ready(&self) -> bool {
        self.keyboard_dev_id
            .and_then(|id| self.devices.get(&id))
            .is_some_and(|d| d.done && d.resumed && !d.paused && d.keyboard_id.is_some())
    }

    fn handle_event(
        &mut self,
        seat_id: u64,
        obj_id: u64,
        opcode: u32,
        payload: &[u8],
        io: IoCtx<'_>,
    ) -> Result<()> {
        if obj_id == self.conn_id {
            match opcode {
                EI_CONN_EVT_DISCONNECTED => {
                    let mut cur = WireCursor::new(payload);
                    let _serial = cur.read_u32()?;
                    let reason = cur.read_u32()?;
                    let explanation = cur.read_str().unwrap_or_default();
                    bail!("EIS 连接已断开 (reason={reason}): {explanation}");
                }
                EI_CONN_EVT_INVALID_OBJECT => {
                    let mut cur = WireCursor::new(payload);
                    let _serial = cur.read_u32()?;
                    let invalid_id = cur.read_u64()?;
                    bail!("EIS 无效对象 {invalid_id:#x}");
                }
                EI_CONN_EVT_PING => {
                    let mut cur = WireCursor::new(payload);
                    let ping_id = cur.read_u64()?;
                    let _ver = cur.read_u32()?;
                    ei_reply_ping(&mut self.stream, ping_id, io)?;
                }
                _ => {}
            }
            return Ok(());
        }

        if seat_id != 0 && obj_id == seat_id {
            if opcode == EI_SEAT_EVT_DEVICE {
                let mut cur = WireCursor::new(payload);
                let dev_id = cur.read_u64()?;
                let _ver = cur.read_u32()?;
                self.devices.entry(dev_id).or_default();
            } else if opcode == EI_SEAT_EVT_DESTROYED {
                bail!("EIS seat 已销毁");
            }
            return Ok(());
        }

        if let Some(dev) = self.devices.get_mut(&obj_id) {
            match opcode {
                EI_DEVICE_EVT_DESTROYED => {
                    let mut cur = WireCursor::new(payload);
                    self.last_serial = cur.read_u32()?;
                    self.devices.remove(&obj_id);
                    if self.pointer_dev_id == Some(obj_id) {
                        self.pointer_dev_id = None;
                    }
                    if self.keyboard_dev_id == Some(obj_id) {
                        self.keyboard_dev_id = None;
                    }
                }
                EI_DEVICE_EVT_INTERFACE => {
                    let mut cur = WireCursor::new(payload);
                    let sub_id = cur.read_u64()?;
                    let iface = cur.read_str()?;
                    let _ver = cur.read_u32()?;
                    match iface.as_str() {
                        "ei_pointer_absolute" => dev.pointer_abs_id = Some(sub_id),
                        "ei_button" => dev.button_id = Some(sub_id),
                        "ei_keyboard" => dev.keyboard_id = Some(sub_id),
                        _ => {}
                    }
                }
                EI_DEVICE_EVT_DONE => {
                    dev.done = true;
                    if dev.pointer_abs_id.is_some()
                        && dev.button_id.is_some()
                        && self.pointer_dev_id.is_none()
                    {
                        self.pointer_dev_id = Some(obj_id);
                    }
                    if dev.keyboard_id.is_some() && self.keyboard_dev_id.is_none() {
                        self.keyboard_dev_id = Some(obj_id);
                    }
                }
                EI_DEVICE_EVT_RESUMED => {
                    let mut cur = WireCursor::new(payload);
                    self.last_serial = cur.read_u32()?;
                    dev.resumed = true;
                    dev.paused = false;
                }
                EI_DEVICE_EVT_PAUSED => {
                    let mut cur = WireCursor::new(payload);
                    self.last_serial = cur.read_u32()?;
                    dev.paused = true;
                    dev.emulating = false;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn sync(&mut self, stop: &AtomicBool) -> Result<()> {
        let io = IoCtx::new(Duration::from_secs(2), stop, "EIS 响应超时");
        self.sync_with_io(0, io)
    }

    fn sync_with_io(&mut self, seat_id: u64, io: IoCtx<'_>) -> Result<()> {
        let cb_id = self.next_cb_id;
        self.next_cb_id += 1;
        let mut payload = Vec::with_capacity(12);
        ei_push_u64(&mut payload, cb_id);
        ei_push_u32(&mut payload, 1);
        ei_send_msg(
            &mut self.stream,
            self.conn_id,
            EI_CONN_REQ_SYNC,
            &payload,
            io,
        )?;
        loop {
            let (obj_id, opcode, payload) = ei_read_msg(&mut self.stream, io)?;
            if obj_id == cb_id && opcode == EI_CALLBACK_EVT_DONE {
                return Ok(());
            }
            self.handle_event(seat_id, obj_id, opcode, &payload, io)?;
        }
    }

    fn ensure_emulating(&mut self, dev_id: u64, stop: &AtomicBool) -> Result<()> {
        let dev = self.devices.get(&dev_id).context("EIS 输入设备已移除")?;
        ensure!(!dev.paused && dev.resumed, "Gamescope 输入设备已暂停");
        if dev.emulating {
            return Ok(());
        }
        self.sequence = self.sequence.wrapping_add(1);
        let mut payload = Vec::with_capacity(8);
        ei_push_u32(&mut payload, self.last_serial);
        ei_push_u32(&mut payload, self.sequence);
        let io = IoCtx::new(Duration::from_secs(2), stop, "EIS 启动模拟超时");
        ei_send_msg(
            &mut self.stream,
            dev_id,
            EI_DEVICE_REQ_START_EMULATING,
            &payload,
            io,
        )?;
        if let Some(dev) = self.devices.get_mut(&dev_id) {
            dev.emulating = true;
        }
        Ok(())
    }

    fn send_frame(&mut self, dev_id: u64, stop: &AtomicBool) -> Result<()> {
        let mut payload = Vec::with_capacity(12);
        ei_push_u32(&mut payload, self.last_serial);
        ei_push_u64(&mut payload, now_us());
        let io = IoCtx::new(Duration::from_secs(2), stop, "EIS 发送帧超时");
        ei_send_msg(&mut self.stream, dev_id, EI_DEVICE_REQ_FRAME, &payload, io)
    }

    pub(crate) fn send_mouse(
        &mut self,
        button: Button,
        position: Option<(u32, u32, (u32, u32))>,
        hold_ms: u64,
        stop: &AtomicBool,
    ) -> Result<()> {
        check(stop)?;
        let dev_id = self.pointer_dev_id.context("此会话不支持虚拟鼠标")?;
        let (ptr_abs_id, btn_id) = {
            let dev = self.devices.get(&dev_id).context("EIS 鼠标设备不可用")?;
            (
                dev.pointer_abs_id.context("此会话不支持绝对坐标鼠标")?,
                dev.button_id.context("此会话不支持鼠标按键")?,
            )
        };
        self.ensure_emulating(dev_id, stop)?;

        let io = IoCtx::new(Duration::from_secs(2), stop, "EIS 移动指针超时");
        if let Some((x, y, frame_size)) = position {
            let (tx, ty) = scale_pointer_coords(x, y, frame_size, self.logical_size);
            let mut p = Vec::with_capacity(8);
            ei_push_f32(&mut p, tx);
            ei_push_f32(&mut p, ty);
            ei_send_msg(
                &mut self.stream,
                ptr_abs_id,
                EI_POINTER_ABS_REQ_MOTION_ABSOLUTE,
                &p,
                io,
            )?;
            self.send_frame(dev_id, stop)?;
            self.sync(stop)?;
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
            self.send_button_event(btn_id, code, 1, stop)?;
            self.send_frame(dev_id, stop)?;
            if hold_ms > 0 {
                self.sync(stop)?;
                wait(hold_ms, stop)?;
                check(stop)?;
            }
            self.send_button_event(btn_id, code, 0, stop)?;
            self.send_frame(dev_id, stop)?;
            self.sync(stop)?;
        }
        Ok(())
    }

    fn send_button_event(
        &mut self,
        btn_id: u64,
        button_code: u32,
        state: u32,
        stop: &AtomicBool,
    ) -> Result<()> {
        let mut p = Vec::with_capacity(8);
        ei_push_u32(&mut p, button_code);
        ei_push_u32(&mut p, state);
        let io = IoCtx::new(Duration::from_secs(2), stop, "EIS 鼠标按键超时");
        ei_send_msg(&mut self.stream, btn_id, EI_BUTTON_REQ_BUTTON, &p, io)
    }

    fn send_key_event(
        &mut self,
        kbd_id: u64,
        evdev_code: u32,
        state: u32,
        stop: &AtomicBool,
    ) -> Result<()> {
        let mut p = Vec::with_capacity(8);
        ei_push_u32(&mut p, evdev_code);
        ei_push_u32(&mut p, state);
        let io = IoCtx::new(Duration::from_secs(2), stop, "EIS 键盘按键超时");
        ei_send_msg(&mut self.stream, kbd_id, EI_KEYBOARD_REQ_KEY, &p, io)
    }

    /// Send a key chord (e.g., `"Return"`, `"Ctrl+Shift+a"`) via EIS `ei_keyboard`.
    ///
    /// Note: Gamescope's EIS backend forwards raw Linux evdev keycodes directly
    /// through `wlserver_key` (`wlr_seat_keyboard_notify_key`), which XWayland
    /// apps (Steam, Proton/Wine games) track into full modifier state; pure
    /// Wayland clients inside Gamescope may not observe modifier bitmask updates
    /// from EIS alone.
    pub(crate) fn send_key_chord(&mut self, chord: &str, stop: &AtomicBool) -> Result<()> {
        check(stop)?;
        let (mods, key) = parse_chord_evdev(chord)?;
        let (dev_id, kbd_id) = self.keyboard_ids()?;
        self.ensure_emulating(dev_id, stop)?;

        if !mods.is_empty() {
            for &m in &mods {
                self.send_key_event(kbd_id, m, 1, stop)?;
            }
            self.send_frame(dev_id, stop)?;
            self.sync(stop)?;
        }

        self.send_key_event(kbd_id, key, 1, stop)?;
        self.send_frame(dev_id, stop)?;
        self.sync(stop)?;

        self.send_key_event(kbd_id, key, 0, stop)?;
        for &m in mods.iter().rev() {
            self.send_key_event(kbd_id, m, 0, stop)?;
        }
        self.send_frame(dev_id, stop)?;
        self.sync(stop)
    }

    /// Send text: pure ASCII goes over EIS `ei_keyboard` (no seat keymap side
    /// effects); lines containing non-ASCII UTF-8 fall back to
    /// `gamescope_input_method_manager`.
    pub(crate) fn send_text(
        &mut self,
        text: &str,
        display_socket: &fs::File,
        stop: &AtomicBool,
    ) -> Result<()> {
        check(stop)?;
        if text.chars().all(|c| ascii_char_to_evdev(c).is_some()) {
            return self.send_ascii_text(text, stop);
        }

        let mut lines = text.split('\n').peekable();
        while let Some(line) = lines.next() {
            check(stop)?;
            if !line.is_empty() {
                if line.chars().all(|c| ascii_char_to_evdev(c).is_some()) {
                    self.send_ascii_text(line, stop)?;
                } else {
                    send_unicode_text(display_socket, line, stop)?;
                }
            }
            if lines.peek().is_some() {
                self.send_ascii_text("\n", stop)?;
            }
        }
        Ok(())
    }

    fn send_ascii_text(&mut self, text: &str, stop: &AtomicBool) -> Result<()> {
        let (dev_id, kbd_id) = self.keyboard_ids()?;
        self.ensure_emulating(dev_id, stop)?;

        for ch in text.chars() {
            check(stop)?;
            let (code, needs_shift) =
                ascii_char_to_evdev(ch).with_context(|| format!("无法通过键盘映射字符 {ch:?}"))?;
            if needs_shift {
                self.send_key_event(kbd_id, KEY_LEFTSHIFT, 1, stop)?;
                self.send_frame(dev_id, stop)?;
            }
            self.send_key_event(kbd_id, code, 1, stop)?;
            self.send_frame(dev_id, stop)?;
            self.send_key_event(kbd_id, code, 0, stop)?;
            if needs_shift {
                self.send_key_event(kbd_id, KEY_LEFTSHIFT, 0, stop)?;
            }
            self.send_frame(dev_id, stop)?;
            self.sync(stop)?;
        }
        Ok(())
    }

    fn keyboard_ids(&self) -> Result<(u64, u64)> {
        let dev_id = self.keyboard_dev_id.context("此会话不支持虚拟键盘")?;
        let kbd_id = self
            .devices
            .get(&dev_id)
            .and_then(|d| d.keyboard_id)
            .context("此会话不支持虚拟键盘")?;
        Ok((dev_id, kbd_id))
    }
}

// ---------------------------------------------------------------------------
// Linux evdev keycode mapping (US-QWERTY + XKB keysym names)
// ---------------------------------------------------------------------------

const KEY_ESC: u32 = 1;
const KEY_1: u32 = 2;
const KEY_2: u32 = 3;
const KEY_3: u32 = 4;
const KEY_4: u32 = 5;
const KEY_5: u32 = 6;
const KEY_6: u32 = 7;
const KEY_7: u32 = 8;
const KEY_8: u32 = 9;
const KEY_9: u32 = 10;
const KEY_0: u32 = 11;
const KEY_MINUS: u32 = 12;
const KEY_EQUAL: u32 = 13;
const KEY_BACKSPACE: u32 = 14;
const KEY_TAB: u32 = 15;
const KEY_Q: u32 = 16;
const KEY_W: u32 = 17;
const KEY_E: u32 = 18;
const KEY_R: u32 = 19;
const KEY_T: u32 = 20;
const KEY_Y: u32 = 21;
const KEY_U: u32 = 22;
const KEY_I: u32 = 23;
const KEY_O: u32 = 24;
const KEY_P: u32 = 25;
const KEY_LEFTBRACE: u32 = 26;
const KEY_RIGHTBRACE: u32 = 27;
const KEY_ENTER: u32 = 28;
const KEY_LEFTCTRL: u32 = 29;
const KEY_A: u32 = 30;
const KEY_S: u32 = 31;
const KEY_D: u32 = 32;
const KEY_F: u32 = 33;
const KEY_G: u32 = 34;
const KEY_H: u32 = 35;
const KEY_J: u32 = 36;
const KEY_K: u32 = 37;
const KEY_L: u32 = 38;
const KEY_SEMICOLON: u32 = 39;
const KEY_APOSTROPHE: u32 = 40;
const KEY_GRAVE: u32 = 41;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_BACKSLASH: u32 = 43;
const KEY_Z: u32 = 44;
const KEY_X: u32 = 45;
const KEY_C: u32 = 46;
const KEY_V: u32 = 47;
const KEY_B: u32 = 48;
const KEY_N: u32 = 49;
const KEY_M: u32 = 50;
const KEY_COMMA: u32 = 51;
const KEY_DOT: u32 = 52;
const KEY_SLASH: u32 = 53;
const KEY_RIGHTSHIFT: u32 = 54;
const KEY_KPASTERISK: u32 = 55;
const KEY_LEFTALT: u32 = 56;
const KEY_SPACE: u32 = 57;
const KEY_CAPSLOCK: u32 = 58;
const KEY_F1: u32 = 59;
const KEY_F2: u32 = 60;
const KEY_F3: u32 = 61;
const KEY_F4: u32 = 62;
const KEY_F5: u32 = 63;
const KEY_F6: u32 = 64;
const KEY_F7: u32 = 65;
const KEY_F8: u32 = 66;
const KEY_F9: u32 = 67;
const KEY_F10: u32 = 68;
const KEY_NUMLOCK: u32 = 69;
const KEY_SCROLLLOCK: u32 = 70;
const KEY_KP7: u32 = 71;
const KEY_KP8: u32 = 72;
const KEY_KP9: u32 = 73;
const KEY_KPMINUS: u32 = 74;
const KEY_KP4: u32 = 75;
const KEY_KP5: u32 = 76;
const KEY_KP6: u32 = 77;
const KEY_KPPLUS: u32 = 78;
const KEY_KP1: u32 = 79;
const KEY_KP2: u32 = 80;
const KEY_KP3: u32 = 81;
const KEY_KP0: u32 = 82;
const KEY_KPDOT: u32 = 83;
const KEY_F11: u32 = 87;
const KEY_F12: u32 = 88;
const KEY_KPENTER: u32 = 96;
const KEY_RIGHTCTRL: u32 = 97;
const KEY_KPSLASH: u32 = 98;
const KEY_SYSRQ: u32 = 99;
const KEY_RIGHTALT: u32 = 100;
const KEY_HOME: u32 = 102;
const KEY_UP: u32 = 103;
const KEY_PAGEUP: u32 = 104;
const KEY_LEFT: u32 = 105;
const KEY_RIGHT: u32 = 106;
const KEY_END: u32 = 107;
const KEY_DOWN: u32 = 108;
const KEY_PAGEDOWN: u32 = 109;
const KEY_INSERT: u32 = 110;
const KEY_DELETE: u32 = 111;
const KEY_KPEQUAL: u32 = 117;
const KEY_PAUSE: u32 = 119;
const KEY_LEFTMETA: u32 = 125;
const KEY_RIGHTMETA: u32 = 126;
const KEY_MENU: u32 = 139;

pub(crate) fn ascii_char_to_evdev(ch: char) -> Option<(u32, bool)> {
    let pair = match ch {
        'a' => (KEY_A, false),
        'b' => (KEY_B, false),
        'c' => (KEY_C, false),
        'd' => (KEY_D, false),
        'e' => (KEY_E, false),
        'f' => (KEY_F, false),
        'g' => (KEY_G, false),
        'h' => (KEY_H, false),
        'i' => (KEY_I, false),
        'j' => (KEY_J, false),
        'k' => (KEY_K, false),
        'l' => (KEY_L, false),
        'm' => (KEY_M, false),
        'n' => (KEY_N, false),
        'o' => (KEY_O, false),
        'p' => (KEY_P, false),
        'q' => (KEY_Q, false),
        'r' => (KEY_R, false),
        's' => (KEY_S, false),
        't' => (KEY_T, false),
        'u' => (KEY_U, false),
        'v' => (KEY_V, false),
        'w' => (KEY_W, false),
        'x' => (KEY_X, false),
        'y' => (KEY_Y, false),
        'z' => (KEY_Z, false),
        'A' => (KEY_A, true),
        'B' => (KEY_B, true),
        'C' => (KEY_C, true),
        'D' => (KEY_D, true),
        'E' => (KEY_E, true),
        'F' => (KEY_F, true),
        'G' => (KEY_G, true),
        'H' => (KEY_H, true),
        'I' => (KEY_I, true),
        'J' => (KEY_J, true),
        'K' => (KEY_K, true),
        'L' => (KEY_L, true),
        'M' => (KEY_M, true),
        'N' => (KEY_N, true),
        'O' => (KEY_O, true),
        'P' => (KEY_P, true),
        'Q' => (KEY_Q, true),
        'R' => (KEY_R, true),
        'S' => (KEY_S, true),
        'T' => (KEY_T, true),
        'U' => (KEY_U, true),
        'V' => (KEY_V, true),
        'W' => (KEY_W, true),
        'X' => (KEY_X, true),
        'Y' => (KEY_Y, true),
        'Z' => (KEY_Z, true),
        '1' => (KEY_1, false),
        '2' => (KEY_2, false),
        '3' => (KEY_3, false),
        '4' => (KEY_4, false),
        '5' => (KEY_5, false),
        '6' => (KEY_6, false),
        '7' => (KEY_7, false),
        '8' => (KEY_8, false),
        '9' => (KEY_9, false),
        '0' => (KEY_0, false),
        '!' => (KEY_1, true),
        '@' => (KEY_2, true),
        '#' => (KEY_3, true),
        '$' => (KEY_4, true),
        '%' => (KEY_5, true),
        '^' => (KEY_6, true),
        '&' => (KEY_7, true),
        '*' => (KEY_8, true),
        '(' => (KEY_9, true),
        ')' => (KEY_0, true),
        '-' => (KEY_MINUS, false),
        '_' => (KEY_MINUS, true),
        '=' => (KEY_EQUAL, false),
        '+' => (KEY_EQUAL, true),
        '[' => (KEY_LEFTBRACE, false),
        '{' => (KEY_LEFTBRACE, true),
        ']' => (KEY_RIGHTBRACE, false),
        '}' => (KEY_RIGHTBRACE, true),
        ';' => (KEY_SEMICOLON, false),
        ':' => (KEY_SEMICOLON, true),
        '\'' => (KEY_APOSTROPHE, false),
        '"' => (KEY_APOSTROPHE, true),
        '`' => (KEY_GRAVE, false),
        '~' => (KEY_GRAVE, true),
        '\\' => (KEY_BACKSLASH, false),
        '|' => (KEY_BACKSLASH, true),
        ',' => (KEY_COMMA, false),
        '<' => (KEY_COMMA, true),
        '.' => (KEY_DOT, false),
        '>' => (KEY_DOT, true),
        '/' => (KEY_SLASH, false),
        '?' => (KEY_SLASH, true),
        ' ' => (KEY_SPACE, false),
        '\n' => (KEY_ENTER, false),
        '\t' => (KEY_TAB, false),
        _ => return None,
    };
    Some(pair)
}

pub(crate) fn xkb_name_to_evdev(name: &str) -> Option<(u32, bool)> {
    if name.len() == 1 {
        let ch = name.chars().next()?;
        return ascii_char_to_evdev(ch);
    }
    let lower = name.to_ascii_lowercase();
    let pair = match lower.as_str() {
        "return" | "enter" => (KEY_ENTER, false),
        "escape" | "esc" => (KEY_ESC, false),
        "tab" | "iso_left_tab" => (KEY_TAB, false),
        "space" => (KEY_SPACE, false),
        "backspace" => (KEY_BACKSPACE, false),
        "delete" => (KEY_DELETE, false),
        "insert" => (KEY_INSERT, false),
        "up" => (KEY_UP, false),
        "down" => (KEY_DOWN, false),
        "left" => (KEY_LEFT, false),
        "right" => (KEY_RIGHT, false),
        "home" => (KEY_HOME, false),
        "end" => (KEY_END, false),
        "page_up" | "prior" => (KEY_PAGEUP, false),
        "page_down" | "next" => (KEY_PAGEDOWN, false),
        "caps_lock" => (KEY_CAPSLOCK, false),
        "num_lock" => (KEY_NUMLOCK, false),
        "scroll_lock" => (KEY_SCROLLLOCK, false),
        "print" | "sys_req" => (KEY_SYSRQ, false),
        "pause" | "break" => (KEY_PAUSE, false),
        "menu" => (KEY_MENU, false),
        "f1" => (KEY_F1, false),
        "f2" => (KEY_F2, false),
        "f3" => (KEY_F3, false),
        "f4" => (KEY_F4, false),
        "f5" => (KEY_F5, false),
        "f6" => (KEY_F6, false),
        "f7" => (KEY_F7, false),
        "f8" => (KEY_F8, false),
        "f9" => (KEY_F9, false),
        "f10" => (KEY_F10, false),
        "f11" => (KEY_F11, false),
        "f12" => (KEY_F12, false),
        "control_l" | "ctrl" => (KEY_LEFTCTRL, false),
        "control_r" => (KEY_RIGHTCTRL, false),
        "shift_l" | "shift" => (KEY_LEFTSHIFT, false),
        "shift_r" => (KEY_RIGHTSHIFT, false),
        "alt_l" | "alt" => (KEY_LEFTALT, false),
        "alt_r" | "iso_level3_shift" => (KEY_RIGHTALT, false),
        "super_l" | "meta_l" | "logo" => (KEY_LEFTMETA, false),
        "super_r" | "meta_r" => (KEY_RIGHTMETA, false),
        "minus" => (KEY_MINUS, false),
        "underscore" => (KEY_MINUS, true),
        "equal" => (KEY_EQUAL, false),
        "plus" => (KEY_EQUAL, true),
        "bracketleft" => (KEY_LEFTBRACE, false),
        "braceleft" => (KEY_LEFTBRACE, true),
        "bracketright" => (KEY_RIGHTBRACE, false),
        "braceright" => (KEY_RIGHTBRACE, true),
        "semicolon" => (KEY_SEMICOLON, false),
        "colon" => (KEY_SEMICOLON, true),
        "apostrophe" | "quoteright" => (KEY_APOSTROPHE, false),
        "quotedbl" => (KEY_APOSTROPHE, true),
        "grave" | "quoteleft" => (KEY_GRAVE, false),
        "asciitilde" => (KEY_GRAVE, true),
        "backslash" => (KEY_BACKSLASH, false),
        "bar" => (KEY_BACKSLASH, true),
        "comma" => (KEY_COMMA, false),
        "less" => (KEY_COMMA, true),
        "period" => (KEY_DOT, false),
        "greater" => (KEY_DOT, true),
        "slash" => (KEY_SLASH, false),
        "question" => (KEY_SLASH, true),
        "exclam" => (KEY_1, true),
        "at" => (KEY_2, true),
        "numbersign" => (KEY_3, true),
        "dollar" => (KEY_4, true),
        "percent" => (KEY_5, true),
        "asciicircum" => (KEY_6, true),
        "ampersand" => (KEY_7, true),
        "asterisk" => (KEY_8, true),
        "parenleft" => (KEY_9, true),
        "parenright" => (KEY_0, true),
        "kp_0" => (KEY_KP0, false),
        "kp_1" => (KEY_KP1, false),
        "kp_2" => (KEY_KP2, false),
        "kp_3" => (KEY_KP3, false),
        "kp_4" => (KEY_KP4, false),
        "kp_5" => (KEY_KP5, false),
        "kp_6" => (KEY_KP6, false),
        "kp_7" => (KEY_KP7, false),
        "kp_8" => (KEY_KP8, false),
        "kp_9" => (KEY_KP9, false),
        "kp_enter" => (KEY_KPENTER, false),
        "kp_add" => (KEY_KPPLUS, false),
        "kp_subtract" => (KEY_KPMINUS, false),
        "kp_multiply" => (KEY_KPASTERISK, false),
        "kp_divide" => (KEY_KPSLASH, false),
        "kp_decimal" => (KEY_KPDOT, false),
        "kp_equal" => (KEY_KPEQUAL, false),
        _ => return None,
    };
    Some(pair)
}

pub(crate) fn parse_chord_evdev(chord: &str) -> Result<(Vec<u32>, u32)> {
    // Reuse model::key_args so validation matches standard Wayland tasks.
    key_args(chord)?;
    let mut parts: Vec<&str> = chord.split('+').map(str::trim).collect();
    let key_name = parts.pop().context("缺少按键名称")?;

    let mut mods = Vec::new();
    for m in parts {
        let code = match m.to_ascii_lowercase().as_str() {
            "ctrl" => KEY_LEFTCTRL,
            "alt" => KEY_LEFTALT,
            "shift" => KEY_LEFTSHIFT,
            "logo" => KEY_LEFTMETA,
            _ => bail!("修饰键支持 ctrl、alt、shift、logo"),
        };
        if !mods.contains(&code) {
            mods.push(code);
        }
    }
    let (key_code, needs_shift) = xkb_name_to_evdev(key_name)
        .with_context(|| format!("Gamescope 暂不支持按键名「{key_name}」"))?;
    if needs_shift && !mods.contains(&KEY_LEFTSHIFT) {
        mods.push(KEY_LEFTSHIFT);
    }
    Ok((mods, key_code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    use std::thread;

    fn test_temp_dir(label: &str) -> PathBuf {
        let seq = SHOT_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "waytok-gs-test-{label}-{}-{seq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_tiny_png(path: &str, rgb: [u8; 3]) {
        let img = RgbImage::from_pixel(4, 3, Rgb(rgb));
        img.save_with_format(path, ImageFormat::Png).unwrap();
    }

    #[test]
    fn scale_pointer_coords_handles_identity_and_upscaling() {
        assert_eq!(
            scale_pointer_coords(100, 200, (2560, 1440), Some((2560, 1440))),
            (100.0, 200.0)
        );
        assert_eq!(
            scale_pointer_coords(100, 200, (2560, 1440), None),
            (100.0, 200.0)
        );
        assert_eq!(
            scale_pointer_coords(100, 200, (2560, 1440), Some((1280, 720))),
            (50.25, 100.25)
        );
        assert_eq!(
            scale_pointer_coords(10, 20, (0, 0), Some((1280, 720))),
            (10.0, 20.0)
        );
    }

    #[test]
    fn keycode_mapping_covers_ascii_and_chords() {
        // Every printable ASCII character must map cleanly.
        for b in 0x20u8..=0x7eu8 {
            assert!(
                ascii_char_to_evdev(b as char).is_some(),
                "missing ASCII mapping for {:?}",
                b as char
            );
        }
        assert_eq!(ascii_char_to_evdev('\n'), Some((KEY_ENTER, false)));
        assert_eq!(ascii_char_to_evdev('\t'), Some((KEY_TAB, false)));
        assert_eq!(ascii_char_to_evdev('中'), None);

        assert_eq!(
            parse_chord_evdev("Ctrl+Shift+a").unwrap(),
            (vec![KEY_LEFTCTRL, KEY_LEFTSHIFT], KEY_A)
        );
        assert_eq!(
            parse_chord_evdev("Ctrl+A").unwrap(),
            (vec![KEY_LEFTCTRL, KEY_LEFTSHIFT], KEY_A)
        );
        assert_eq!(parse_chord_evdev("Return").unwrap(), (vec![], KEY_ENTER));
        assert_eq!(parse_chord_evdev("Escape").unwrap(), (vec![], KEY_ESC));
        assert_eq!(parse_chord_evdev("Page_Up").unwrap(), (vec![], KEY_PAGEUP));
        assert_eq!(parse_chord_evdev("F12").unwrap(), (vec![], KEY_F12));
        assert_eq!(
            parse_chord_evdev("alt+logo+Tab").unwrap(),
            (vec![KEY_LEFTALT, KEY_LEFTMETA], KEY_TAB)
        );
        assert_eq!(
            parse_chord_evdev("underscore").unwrap(),
            (vec![KEY_LEFTSHIFT], KEY_MINUS)
        );
        assert!(parse_chord_evdev("NonExistentKey").is_err());
        assert!(parse_chord_evdev("alt+").is_err());
    }

    #[test]
    #[ignore = "requires a running Gamescope session"]
    fn live_nv12() {
        let stop = AtomicBool::new(false);
        let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
        let stream = UnixStream::connect(dir.join("gamescope-0")).unwrap();
        let mut live = Capturer::open(stream, dir, &stop).unwrap();
        let start = Instant::now();
        for _ in 0..30 {
            let frame = live.capture(&stop).unwrap();
            assert!(live.use_nv12 && live.mode == Some(frame.dimensions()));
            assert!(frame.width() > 0 && frame.height() > 0);
        }
        eprintln!("30 frames, mean {:?}", start.elapsed() / 30);
    }

    #[test]
    fn nv12_stride_alignment_color_and_truncation() {
        let stop = AtomicBool::new(false);
        for stride in [2, 64, 128, 256, 512] {
            let mut bytes = vec![0; 4096 + stride];
            bytes[..2].copy_from_slice(&[16, 235]);
            bytes[stride..stride + 2].copy_from_slice(&[81, 81]);
            bytes[4096..4098].fill(128);
            let image = decode_nv12(&bytes, (2, 2), &stop).unwrap();
            assert_eq!(image.get_pixel(0, 0).0, [0; 3]);
            assert_eq!(image.get_pixel(1, 0).0, [255; 3]);
            bytes[4096..4098].copy_from_slice(&[90, 240]);
            assert_eq!(
                decode_nv12(&bytes, (2, 2), &stop)
                    .unwrap()
                    .get_pixel(0, 1)
                    .0,
                [255, 0, 0]
            );
            bytes.pop();
            assert!(decode_nv12(&bytes, (2, 2), &stop).is_err());
        }
    }

    #[test]
    fn nv12_probe_accepts_dark_edges_and_padded_stride() {
        let stop = AtomicBool::new(false);
        let stride = 64;
        let mut bytes = vec![0; 4096 + stride];
        bytes[..4].copy_from_slice(&[0, 16, 235, 5]);
        bytes[stride..stride + 4].copy_from_slice(&[5, 81, 81, 0]);
        bytes[4096..4100].fill(128);
        let layout = probe_nv12_layout(&bytes, (4, 2)).unwrap();
        assert_eq!(
            layout,
            Nv12Layout {
                mode: (4, 2),
                stride,
                uv_offset: 4096,
            }
        );
        let image = decode_nv12_with_layout(&bytes, (4, 2), layout, &stop).unwrap();
        assert_eq!(image.dimensions(), (4, 2));
        assert_eq!(image.get_pixel(0, 0).0, [0; 3]);
        assert_eq!(image.get_pixel(2, 0).0, [255; 3]);
        assert_eq!(image.get_pixel(3, 1).0, [0; 3]);
    }

    #[test]
    fn nv12_failure_backs_off_and_retries() {
        let (stream, _peer) = UnixStream::pair().unwrap();
        let mut capturer = Capturer {
            stream,
            runtime_dir: test_temp_dir("retry"),
            mode: Some((4, 2)),
            use_nv12: true,
            nv12_layout: None,
            nv12_failures: 0,
            nv12_retry_at: None,
        };
        assert!(capturer.nv12_ready());
        capturer.note_nv12_failure();
        assert!(!capturer.use_nv12);
        assert!(!capturer.nv12_ready());
        capturer.nv12_retry_at = Some(Instant::now() - Duration::from_millis(1));
        assert!(capturer.nv12_ready());
        assert!(capturer.use_nv12);
        capturer.note_nv12_failure();
        let first_retry = capturer.nv12_retry_at.unwrap();
        capturer.note_nv12_failure();
        assert!(capturer.nv12_retry_at.unwrap() > first_retry);
        fs::remove_dir_all(&capturer.runtime_dir).unwrap();
    }

    #[test]
    fn gamescope_control_capture_filters_broadcast_and_cleans_up() {
        let dir = test_temp_dir("capture");
        let (client, mut server) = UnixStream::pair().unwrap();
        let stop = AtomicBool::new(false);

        let srv = thread::spawn(move || {
            let s_stop = AtomicBool::new(false);
            let io = IoCtx::new(Duration::from_secs(3), &s_stop, "srv");
            // Expect get_registry(2) + sync(3)
            let (o1, op1, p1) = wl_read_msg(&mut server, io).unwrap();
            assert_eq!((o1, op1), (WL_DISPLAY_ID, WL_DISPLAY_GET_REGISTRY));
            let reg_id = WireCursor::new(&p1).read_u32().unwrap();
            let (o2, op2, p2) = wl_read_msg(&mut server, io).unwrap();
            assert_eq!((o2, op2), (WL_DISPLAY_ID, WL_DISPLAY_SYNC));
            let cb_id = WireCursor::new(&p2).read_u32().unwrap();

            // Advertise gamescope_control v7 and complete sync.
            let mut g = Vec::new();
            wl_push_u32(&mut g, 10);
            wl_push_str(&mut g, "gamescope_control");
            wl_push_u32(&mut g, 7);
            wl_send_msg(&mut server, reg_id, WL_REGISTRY_EVENT_GLOBAL, &g, io).unwrap();
            let mut done = Vec::new();
            wl_push_u32(&mut done, 0);
            wl_send_msg(&mut server, cb_id, WL_CALLBACK_EVENT_DONE, &done, io).unwrap();

            // Expect bind(gamescope_control, v3) -> id 4
            let (o3, op3, p3) = wl_read_msg(&mut server, io).unwrap();
            assert_eq!((o3, op3), (reg_id, WL_REGISTRY_BIND));
            let mut c3 = WireCursor::new(&p3);
            assert_eq!(c3.read_u32().unwrap(), 10);
            assert_eq!(c3.read_str().unwrap(), "gamescope_control");
            assert_eq!(c3.read_u32().unwrap(), 3);
            let ctrl_id = c3.read_u32().unwrap();

            // Expect take_screenshot(path, type=3, flags=0)
            let (o4, op4, p4) = wl_read_msg(&mut server, io).unwrap();
            assert_eq!((o4, op4), (ctrl_id, GS_CONTROL_TAKE_SCREENSHOT));
            let mut c4 = WireCursor::new(&p4);
            let req_path = c4.read_str().unwrap();
            assert!(
                req_path.ends_with(".png"),
                "path must end with .png: {req_path}"
            );
            assert_eq!(c4.read_u32().unwrap(), GS_SCREENSHOT_TYPE_FULL_COMPOSITION);
            assert_eq!(c4.read_u32().unwrap(), 0);

            // First emit an unrelated broadcast screenshot_taken that must be ignored.
            let mut other = Vec::new();
            wl_push_str(&mut other, "/run/user/1000/unrelated.png");
            wl_send_msg(
                &mut server,
                ctrl_id,
                GS_CONTROL_EVENT_SCREENSHOT_TAKEN,
                &other,
                io,
            )
            .unwrap();

            // Now write the actual PNG and emit matching screenshot_taken.
            write_tiny_png(&req_path, [12, 34, 56]);
            let mut matched = Vec::new();
            wl_push_str(&mut matched, &req_path);
            wl_send_msg(
                &mut server,
                ctrl_id,
                GS_CONTROL_EVENT_SCREENSHOT_TAKEN,
                &matched,
                io,
            )
            .unwrap();

            // Expect destroy.
            let (o5, op5, _) = wl_read_msg(&mut server, io).unwrap();
            assert_eq!((o5, op5), (ctrl_id, GS_CONTROL_DESTROY));
            req_path
        });

        let img = Capturer::open(client, dir.clone(), &stop)
            .and_then(|mut session| session.capture(&stop))
            .unwrap();
        let req_path = srv.join().unwrap();
        assert_eq!(img.dimensions(), (4, 3));
        assert_eq!(img.get_pixel(0, 0).0, [12, 34, 56]);
        assert!(
            !std::path::Path::new(&req_path).exists(),
            "temp PNG must be deleted after capture"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn gamescope_control_capture_handles_display_error_and_cancellation() {
        // Case 1: wl_display::error aborts immediately.
        let dir = test_temp_dir("err");
        let (client, mut server) = UnixStream::pair().unwrap();
        let stop = AtomicBool::new(false);
        let srv = thread::spawn(move || {
            let s_stop = AtomicBool::new(false);
            let io = IoCtx::new(Duration::from_secs(2), &s_stop, "srv");
            let _ = wl_read_msg(&mut server, io).unwrap();
            let _ = wl_read_msg(&mut server, io).unwrap();
            let mut err_p = Vec::new();
            wl_push_u32(&mut err_p, 1);
            wl_push_u32(&mut err_p, 2);
            wl_push_str(&mut err_p, "boom");
            wl_send_msg(
                &mut server,
                WL_DISPLAY_ID,
                WL_DISPLAY_EVENT_ERROR,
                &err_p,
                io,
            )
            .unwrap();
        });
        let err = Capturer::open(client, dir.clone(), &stop)
            .and_then(|mut session| session.capture(&stop))
            .unwrap_err()
            .to_string();
        assert!(err.contains("boom"), "{err}");
        srv.join().unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();

        // Case 2: silent compositor is cancellable via stop flag.
        let dir = test_temp_dir("cancel");
        let (client, _silent_server) = UnixStream::pair().unwrap();
        let stop = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(45));
                stop.store(true, Ordering::Release);
            });
            let err = Capturer::open(client, dir.clone(), &stop)
                .and_then(|mut session| session.capture(&stop))
                .unwrap_err()
                .to_string();
            assert_eq!(err, "已停止");
        });
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn queries_wl_output_current_mode() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let stop = AtomicBool::new(false);
        let srv = thread::spawn(move || {
            let s_stop = AtomicBool::new(false);
            let io = IoCtx::new(Duration::from_secs(2), &s_stop, "srv");
            let (_, _, p1) = wl_read_msg(&mut server, io).unwrap();
            let reg_id = WireCursor::new(&p1).read_u32().unwrap();
            let (_, _, p2) = wl_read_msg(&mut server, io).unwrap();
            let cb1 = WireCursor::new(&p2).read_u32().unwrap();

            let mut g = Vec::new();
            wl_push_u32(&mut g, 5);
            wl_push_str(&mut g, "wl_output");
            wl_push_u32(&mut g, 4);
            wl_send_msg(&mut server, reg_id, WL_REGISTRY_EVENT_GLOBAL, &g, io).unwrap();
            wl_send_msg(
                &mut server,
                cb1,
                WL_CALLBACK_EVENT_DONE,
                &0u32.to_ne_bytes(),
                io,
            )
            .unwrap();

            let (_, _, p3) = wl_read_msg(&mut server, io).unwrap();
            let mut c3 = WireCursor::new(&p3);
            let _ = c3.read_u32().unwrap();
            let _ = c3.read_str().unwrap();
            let _ = c3.read_u32().unwrap();
            let out_id = c3.read_u32().unwrap();

            let (_, _, p4) = wl_read_msg(&mut server, io).unwrap();
            let cb2 = WireCursor::new(&p4).read_u32().unwrap();

            // Non-current mode (flags=0) followed by current mode (flags=1).
            let mut m0 = Vec::new();
            wl_push_u32(&mut m0, 0);
            wl_push_u32(&mut m0, 1920);
            wl_push_u32(&mut m0, 1080);
            wl_push_u32(&mut m0, 60000);
            wl_send_msg(&mut server, out_id, WL_OUTPUT_EVENT_MODE, &m0, io).unwrap();

            let mut m1 = Vec::new();
            wl_push_u32(&mut m1, WL_OUTPUT_MODE_CURRENT);
            wl_push_u32(&mut m1, 1280);
            wl_push_u32(&mut m1, 720);
            wl_push_u32(&mut m1, 60000);
            wl_send_msg(&mut server, out_id, WL_OUTPUT_EVENT_MODE, &m1, io).unwrap();

            wl_send_msg(
                &mut server,
                cb2,
                WL_CALLBACK_EVENT_DONE,
                &0u32.to_ne_bytes(),
                io,
            )
            .unwrap();
        });

        let size = query_output_size_with_stream(&mut client, &stop).unwrap();
        srv.join().unwrap();
        assert_eq!(size, Some((1280, 720)));
    }

    #[test]
    fn gamescope_ime_sends_unicode_and_handles_unavailable() {
        // Case 1: successful UTF-8 commit.
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let stop = AtomicBool::new(false);
        let srv = thread::spawn(move || {
            let s_stop = AtomicBool::new(false);
            let io = IoCtx::new(Duration::from_secs(2), &s_stop, "srv");
            let (_, _, p1) = wl_read_msg(&mut server, io).unwrap();
            let reg_id = WireCursor::new(&p1).read_u32().unwrap();
            let (_, _, p2) = wl_read_msg(&mut server, io).unwrap();
            let cb1 = WireCursor::new(&p2).read_u32().unwrap();

            for (name, iface, ver) in [
                (1u32, "wl_seat", 5u32),
                (2u32, "gamescope_input_method_manager", 3u32),
            ] {
                let mut g = Vec::new();
                wl_push_u32(&mut g, name);
                wl_push_str(&mut g, iface);
                wl_push_u32(&mut g, ver);
                wl_send_msg(&mut server, reg_id, WL_REGISTRY_EVENT_GLOBAL, &g, io).unwrap();
            }
            wl_send_msg(
                &mut server,
                cb1,
                WL_CALLBACK_EVENT_DONE,
                &0u32.to_ne_bytes(),
                io,
            )
            .unwrap();

            // Bind seat + ime manager
            let _ = wl_read_msg(&mut server, io).unwrap();
            let _ = wl_read_msg(&mut server, io).unwrap();
            // create_input_method
            let (mgr_obj, op, p_create) = wl_read_msg(&mut server, io).unwrap();
            assert_eq!((mgr_obj, op), (5, GS_IME_MGR_CREATE_INPUT_METHOD));
            let mut cc = WireCursor::new(&p_create);
            assert_eq!(cc.read_u32().unwrap(), 4);
            let ime_id = cc.read_u32().unwrap();
            // ready sync
            let (_, _, _) = wl_read_msg(&mut server, io).unwrap();
            // send done(serial=7)
            wl_send_msg(
                &mut server,
                ime_id,
                GS_IME_EVENT_DONE,
                &7u32.to_ne_bytes(),
                io,
            )
            .unwrap();

            // Expect set_string + commit(7) + sync
            let (o_str, op_str, p_str) = wl_read_msg(&mut server, io).unwrap();
            assert_eq!((o_str, op_str), (ime_id, GS_IME_SET_STRING));
            assert_eq!(WireCursor::new(&p_str).read_str().unwrap(), "你好世界");

            let (o_com, op_com, p_com) = wl_read_msg(&mut server, io).unwrap();
            assert_eq!((o_com, op_com), (ime_id, GS_IME_COMMIT));
            assert_eq!(WireCursor::new(&p_com).read_u32().unwrap(), 7);

            let (_, _, p_cb) = wl_read_msg(&mut server, io).unwrap();
            let cb2 = WireCursor::new(&p_cb).read_u32().unwrap();
            wl_send_msg(
                &mut server,
                cb2,
                WL_CALLBACK_EVENT_DONE,
                &0u32.to_ne_bytes(),
                io,
            )
            .unwrap();
        });

        send_unicode_text_with_stream(&mut client, "你好世界", &stop).unwrap();
        srv.join().unwrap();

        // Case 2: unavailable event returns clear error.
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let srv = thread::spawn(move || {
            let s_stop = AtomicBool::new(false);
            let io = IoCtx::new(Duration::from_secs(2), &s_stop, "srv");
            let (_, _, p1) = wl_read_msg(&mut server, io).unwrap();
            let reg_id = WireCursor::new(&p1).read_u32().unwrap();
            let (_, _, p2) = wl_read_msg(&mut server, io).unwrap();
            let cb1 = WireCursor::new(&p2).read_u32().unwrap();
            for (name, iface, ver) in [
                (1u32, "wl_seat", 1u32),
                (2u32, "gamescope_input_method_manager", 3u32),
            ] {
                let mut g = Vec::new();
                wl_push_u32(&mut g, name);
                wl_push_str(&mut g, iface);
                wl_push_u32(&mut g, ver);
                wl_send_msg(&mut server, reg_id, WL_REGISTRY_EVENT_GLOBAL, &g, io).unwrap();
            }
            wl_send_msg(
                &mut server,
                cb1,
                WL_CALLBACK_EVENT_DONE,
                &0u32.to_ne_bytes(),
                io,
            )
            .unwrap();
            let _ = wl_read_msg(&mut server, io).unwrap();
            let _ = wl_read_msg(&mut server, io).unwrap();
            let (_, _, p_create) = wl_read_msg(&mut server, io).unwrap();
            let mut cc = WireCursor::new(&p_create);
            let _ = cc.read_u32().unwrap();
            let ime_id = cc.read_u32().unwrap();
            let _ = wl_read_msg(&mut server, io).unwrap();
            wl_send_msg(&mut server, ime_id, GS_IME_EVENT_UNAVAILABLE, &[], io).unwrap();
        });
        let err = send_unicode_text_with_stream(&mut client, "测试", &stop)
            .unwrap_err()
            .to_string();
        assert!(err.contains("不可用"), "{err}");
        srv.join().unwrap();
    }

    fn mock_ei_handshake(server: &mut UnixStream) -> (u64, u64) {
        let s_stop = AtomicBool::new(false);
        let io = IoCtx::new(Duration::from_secs(3), &s_stop, "srv");
        let conn_id = 0xff00_0000_0000_0000u64;
        let ping_id = 0xff00_0000_0000_0001u64;
        let seat_id = 0xff00_0000_0000_0002u64;

        // Server starts with handshake_version(1).
        ei_send_msg(
            server,
            EI_HANDSHAKE_ID,
            EI_HANDSHAKE_EVT_VERSION,
            &1u32.to_ne_bytes(),
            io,
        )
        .unwrap();

        // Read client handshake until finish().
        let mut saw_sender = false;
        let mut saw_name = false;
        loop {
            let (obj, op, p) = ei_read_msg(server, io).unwrap();
            assert_eq!(obj, EI_HANDSHAKE_ID);
            match op {
                EI_HANDSHAKE_REQ_CONTEXT_TYPE => {
                    assert_eq!(
                        WireCursor::new(&p).read_u32().unwrap(),
                        EI_CONTEXT_TYPE_SENDER
                    );
                    saw_sender = true;
                }
                EI_HANDSHAKE_REQ_NAME => {
                    assert_eq!(WireCursor::new(&p).read_str().unwrap(), "waytok");
                    saw_name = true;
                }
                EI_HANDSHAKE_REQ_FINISH => break,
                _ => {}
            }
        }
        assert!(saw_sender && saw_name);

        // Send connection + ping + seat + capabilities + seat.done.
        let mut p = Vec::new();
        ei_push_u32(&mut p, 1); // serial
        ei_push_u64(&mut p, conn_id);
        ei_push_u32(&mut p, 1);
        ei_send_msg(server, EI_HANDSHAKE_ID, EI_HANDSHAKE_EVT_CONNECTION, &p, io).unwrap();

        p.clear();
        ei_push_u64(&mut p, ping_id);
        ei_push_u32(&mut p, 1);
        ei_send_msg(server, conn_id, EI_CONN_EVT_PING, &p, io).unwrap();

        p.clear();
        ei_push_u64(&mut p, seat_id);
        ei_push_u32(&mut p, 1);
        ei_send_msg(server, conn_id, EI_CONN_EVT_SEAT, &p, io).unwrap();

        for (mask, iface) in [
            (0x80u64, "ei_pointer_absolute"),
            (0x200u64, "ei_button"),
            (0x400u64, "ei_keyboard"),
        ] {
            p.clear();
            ei_push_u64(&mut p, mask);
            ei_push_str(&mut p, iface);
            ei_send_msg(server, seat_id, EI_SEAT_EVT_CAPABILITY, &p, io).unwrap();
        }
        ei_send_msg(server, seat_id, EI_SEAT_EVT_DONE, &[], io).unwrap();

        // Client must reply to ping!
        let (obj, op, p) = ei_read_msg(server, io).unwrap();
        assert_eq!((obj, op), (ping_id, EI_PINGPONG_REQ_DONE));
        assert_eq!(WireCursor::new(&p).read_u64().unwrap(), 0);

        (conn_id, seat_id)
    }

    #[test]
    fn ei_probe_is_readonly_and_disconnects_cleanly() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let stop = AtomicBool::new(false);
        let srv = thread::spawn(move || {
            let (conn_id, _seat_id) = mock_ei_handshake(&mut server);
            let s_stop = AtomicBool::new(false);
            let io = IoCtx::new(Duration::from_secs(2), &s_stop, "srv");
            let (obj, op, _) = ei_read_msg(&mut server, io).unwrap();
            assert_eq!(
                (obj, op),
                (conn_id, EI_CONN_REQ_DISCONNECT),
                "probe must disconnect without binding or injecting events"
            );
        });

        let caps = probe_ei_with_stream(&mut client, &stop).unwrap();
        srv.join().unwrap();
        assert_eq!(
            caps,
            EiCaps {
                mouse: true,
                keyboard: true
            }
        );
    }

    #[test]
    fn ei_session_sends_scaled_mouse_buttons_keys_text_and_cleans_up() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let stop = AtomicBool::new(false);

        let srv = thread::spawn(move || {
            let (conn_id, seat_id) = mock_ei_handshake(&mut server);
            let s_stop = AtomicBool::new(false);
            let io = IoCtx::new(Duration::from_secs(3), &s_stop, "srv");
            let dev_id = 0xff00_0000_0000_0003u64;
            let ptr_abs_id = 0xff00_0000_0000_0004u64;
            let btn_id = 0xff00_0000_0000_0005u64;
            let kbd_id = 0xff00_0000_0000_0006u64;
            let mid_ping_id = 0xff00_0000_0000_0099u64;

            // Expect seat.bind(0x80 | 0x200 | 0x400)
            let (obj, op, p) = ei_read_msg(&mut server, io).unwrap();
            assert_eq!((obj, op), (seat_id, EI_SEAT_REQ_BIND));
            assert_eq!(WireCursor::new(&p).read_u64().unwrap(), 0x680);

            // Expect sync after bind; emit device + interfaces + done + resumed + callback.done.
            let (obj, op, p) = ei_read_msg(&mut server, io).unwrap();
            assert_eq!((obj, op), (conn_id, EI_CONN_REQ_SYNC));
            let cb_id = WireCursor::new(&p).read_u64().unwrap();

            let mut msg = Vec::new();
            ei_push_u64(&mut msg, dev_id);
            ei_push_u32(&mut msg, 2);
            ei_send_msg(&mut server, seat_id, EI_SEAT_EVT_DEVICE, &msg, io).unwrap();

            for (sub, name) in [
                (ptr_abs_id, "ei_pointer_absolute"),
                (btn_id, "ei_button"),
                (kbd_id, "ei_keyboard"),
            ] {
                msg.clear();
                ei_push_u64(&mut msg, sub);
                ei_push_str(&mut msg, name);
                ei_push_u32(&mut msg, 1);
                ei_send_msg(&mut server, dev_id, EI_DEVICE_EVT_INTERFACE, &msg, io).unwrap();
            }
            ei_send_msg(&mut server, dev_id, EI_DEVICE_EVT_DONE, &[], io).unwrap();
            ei_send_msg(
                &mut server,
                dev_id,
                EI_DEVICE_EVT_RESUMED,
                &2u32.to_ne_bytes(),
                io,
            )
            .unwrap();
            ei_send_msg(
                &mut server,
                cb_id,
                EI_CALLBACK_EVT_DONE,
                &0u64.to_ne_bytes(),
                io,
            )
            .unwrap();

            // Record all incoming input events until disconnect.
            let mut motions = Vec::new();
            let mut buttons = Vec::new();
            let mut keys = Vec::new();
            let mut started = false;
            let mut stopped = false;
            let mut sent_mid_ping = false;
            let mut saw_mid_pong = false;

            loop {
                let (obj, op, p) = ei_read_msg(&mut server, io).unwrap();
                if obj == dev_id && op == EI_DEVICE_REQ_START_EMULATING {
                    let mut c = WireCursor::new(&p);
                    assert_eq!(c.read_u32().unwrap(), 2); // last_serial from resumed
                    started = true;
                } else if obj == dev_id && op == EI_DEVICE_REQ_STOP_EMULATING {
                    stopped = true;
                } else if obj == ptr_abs_id && op == EI_POINTER_ABS_REQ_MOTION_ABSOLUTE {
                    let mut c = WireCursor::new(&p);
                    let x = f32::from_bits(c.read_u32().unwrap());
                    let y = f32::from_bits(c.read_u32().unwrap());
                    motions.push((x, y));
                } else if obj == btn_id && op == EI_BUTTON_REQ_BUTTON {
                    let mut c = WireCursor::new(&p);
                    buttons.push((c.read_u32().unwrap(), c.read_u32().unwrap()));
                } else if obj == kbd_id && op == EI_KEYBOARD_REQ_KEY {
                    let mut c = WireCursor::new(&p);
                    keys.push((c.read_u32().unwrap(), c.read_u32().unwrap()));
                } else if obj == mid_ping_id && op == EI_PINGPONG_REQ_DONE {
                    saw_mid_pong = true;
                } else if obj == conn_id && op == EI_CONN_REQ_SYNC {
                    let sync_cb = WireCursor::new(&p).read_u64().unwrap();
                    if !sent_mid_ping {
                        sent_mid_ping = true;
                        let mut pp = Vec::new();
                        ei_push_u64(&mut pp, mid_ping_id);
                        ei_push_u32(&mut pp, 1);
                        ei_send_msg(&mut server, conn_id, EI_CONN_EVT_PING, &pp, io).unwrap();
                    }
                    ei_send_msg(
                        &mut server,
                        sync_cb,
                        EI_CALLBACK_EVT_DONE,
                        &0u64.to_ne_bytes(),
                        io,
                    )
                    .unwrap();
                } else if obj == conn_id && op == EI_CONN_REQ_DISCONNECT {
                    break;
                }
            }

            (started, stopped, saw_mid_pong, motions, buttons, keys)
        });

        let mut session =
            EiSession::open_with_stream(client, Some((1280, 720)), true, true, &stop).unwrap();
        // Upscaled click: screenshot 2560x1440 -> logical 1280x720.
        session
            .send_mouse(Button::Left, Some((100, 200, (2560, 1440))), 25, &stop)
            .unwrap();
        // In-place right click (no pointer motion).
        session.send_mouse(Button::Right, None, 0, &stop).unwrap();
        // Move-only (moves pointer, no button press).
        session
            .send_mouse(Button::Move, Some((200, 400, (2560, 1440))), 0, &stop)
            .unwrap();
        // Double-click in place (two press/release cycles).
        session.send_mouse(Button::Double, None, 0, &stop).unwrap();
        // Chord Ctrl+a
        session.send_key_chord("Ctrl+a", &stop).unwrap();
        // ASCII text "H!"
        session.send_ascii_text("H!", &stop).unwrap();
        drop(session);

        let (started, stopped, saw_mid_pong, motions, buttons, keys) = srv.join().unwrap();
        assert!(started);
        assert!(stopped);
        assert!(saw_mid_pong);
        assert_eq!(motions, vec![(50.25, 100.25), (100.25, 200.25)]);
        assert_eq!(
            buttons,
            vec![
                (272, 1),
                (272, 0),
                (273, 1),
                (273, 0),
                (272, 1),
                (272, 0),
                (272, 1),
                (272, 0),
            ]
        );
        assert_eq!(
            keys,
            vec![
                // Ctrl+a
                (KEY_LEFTCTRL, 1),
                (KEY_A, 1),
                (KEY_A, 0),
                (KEY_LEFTCTRL, 0),
                // 'H'
                (KEY_LEFTSHIFT, 1),
                (KEY_H, 1),
                (KEY_H, 0),
                (KEY_LEFTSHIFT, 0),
                // '!'
                (KEY_LEFTSHIFT, 1),
                (KEY_1, 1),
                (KEY_1, 0),
                (KEY_LEFTSHIFT, 0),
            ]
        );
    }
}
