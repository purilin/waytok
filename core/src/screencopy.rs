//! Single-output wlroots screencopy. One pending frame at a time allows
//! reusing the same shared memory once the compositor signals ready.
use crate::desktop::{check, dispatch_until, sync};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use std::{
    fs::File,
    os::fd::{AsFd, AsRawFd, FromRawFd},
    sync::atomic::AtomicBool,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop,
    protocol::{
        wl_buffer::WlBuffer,
        wl_output, wl_registry,
        wl_shm::{Format, WlShm},
        wl_shm_pool::WlShmPool,
    },
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self as frame, ZwlrScreencopyFrameV1 as Frame},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Manager,
};

pub(crate) struct Capturer {
    connection: Connection,
    queue: EventQueue<State>,
    state: State,
    buffer: Option<Buffer>,
}

#[derive(Default)]
struct State {
    manager: Option<Manager>,
    output: Option<wl_output::WlOutput>,
    output_name: Option<u32>,
    shm: Option<WlShm>,
    incompatible: bool,
    layout: Option<Layout>,
    inverted: bool,
    ready: bool,
}

impl Capturer {
    pub fn open(connection: Connection, stop: &AtomicBool) -> Result<Self> {
        let mut queue = connection.new_event_queue();
        connection.display().get_registry(&queue.handle(), ());
        sync(&connection, stop)?;
        let mut state = State::default();
        queue.dispatch_pending(&mut state)?;
        ensure!(
            state.manager.is_some()
                && state.shm.is_some()
                && state.output.is_some()
                && !state.incompatible,
            "需要单输出和 wl_shm 截图支持"
        );
        Ok(Self {
            connection,
            queue,
            state,
            buffer: None,
        })
    }

    pub fn capture(&mut self, stop: &AtomicBool) -> Result<RgbImage> {
        let state = &mut self.state;
        state.layout = None;
        state.inverted = false;
        state.ready = false;
        let qh = self.queue.handle();
        let frame = state.manager.as_ref().unwrap().capture_output(
            0,
            state.output.as_ref().unwrap(),
            &qh,
            (),
        );
        dispatch_until(&self.connection, &mut self.queue, state, stop, |s| {
            s.layout.is_some() || s.incompatible
        })?;
        ensure!(!state.incompatible, "此输出无法使用原生截图");
        let layout = state.layout.context("缺少截图缓冲区参数")?;
        if self.buffer.as_ref().is_none_or(|buf| buf.layout != layout) {
            self.buffer = Some(Buffer::new(layout, state.shm.as_ref().unwrap(), &qh)?);
        }
        let buffer = self.buffer.as_ref().unwrap();
        frame.copy(&buffer.wl);
        dispatch_until(&self.connection, &mut self.queue, state, stop, |s| {
            s.ready || s.incompatible
        })?;
        frame.destroy();
        self.connection.flush()?;
        ensure!(state.ready && !state.incompatible, "原生截图失败");
        check(stop)?;
        // The memfd is sealed against shrinking, and the server has finished
        // writing. No slice is kept across another copy request.
        let bytes = unsafe { std::slice::from_raw_parts(buffer.ptr.cast::<u8>(), buffer.len) };
        Ok(layout.decode(bytes, state.inverted))
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        s: &mut Self,
        reg: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name, interface, ..
            } => match interface.as_str() {
                // v1 always sends a single shm offer, with no dmabuf negotiation.
                "zwlr_screencopy_manager_v1" => s.manager = Some(reg.bind(name, 1, qh, ())),
                "wl_output" if s.output.is_some() => s.incompatible = true,
                "wl_output" => {
                    s.output_name = Some(name);
                    s.output = Some(reg.bind(name, 1, qh, ()));
                }
                "wl_shm" => s.shm = Some(reg.bind(name, 1, qh, ())),
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } if Some(name) == s.output_name => {
                s.incompatible = true
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        s: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Geometry { transform, .. } = event {
            s.incompatible |= transform != WEnum::Value(wl_output::Transform::Normal);
        }
    }
}

impl Dispatch<Frame, ()> for State {
    fn event(
        s: &mut Self,
        _: &Frame,
        event: frame::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            frame::Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => {
                s.layout = Some(Layout {
                    format,
                    width,
                    height,
                    stride,
                })
            }
            frame::Event::Flags {
                flags: WEnum::Value(flags),
            } => s.inverted = flags.contains(frame::Flags::YInvert),
            frame::Event::Ready { .. } => s.ready = true,
            _ => s.incompatible = true,
        }
    }
}

delegate_noop!(State: ignore Manager);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore WlBuffer);

#[derive(Clone, Copy, PartialEq)]
struct Layout {
    format: Format,
    width: u32,
    height: u32,
    stride: u32,
}

impl Layout {
    // DRM fourcc lists channels from most to least significant byte.
    fn channels(self) -> Option<(usize, bool)> {
        use Format::*;
        match self.format {
            Xrgb8888 | Argb8888 => Some((4, true)),
            Xbgr8888 | Abgr8888 => Some((4, false)),
            Rgb888 => Some((3, true)),
            Bgr888 => Some((3, false)),
            _ => None,
        }
    }

    fn decode(self, data: &[u8], inverted: bool) -> RgbImage {
        let (bpp, swap) = self.channels().unwrap();
        let mut img = RgbImage::new(self.width, self.height);
        let stride = self.stride as usize;
        for (y, row) in img
            .as_mut()
            .chunks_exact_mut(self.width as usize * 3)
            .enumerate()
        {
            let src_y = if inverted {
                self.height as usize - 1 - y
            } else {
                y
            };
            let src = &data[src_y * stride..][..stride];
            for (pixel, input) in row
                .as_chunks_mut::<3>()
                .0
                .iter_mut()
                .zip(src.chunks_exact(bpp))
            {
                if swap {
                    pixel.copy_from_slice(&[input[2], input[1], input[0]]);
                } else {
                    pixel.copy_from_slice(&input[..3]);
                }
            }
        }
        img
    }
}

struct Buffer {
    layout: Layout,
    wl: WlBuffer,
    ptr: *mut libc::c_void,
    len: usize,
}

// The mapping is exclusively owned and is not tied to a thread.
unsafe impl Send for Buffer {}

impl Buffer {
    fn new(layout: Layout, shm: &WlShm, qh: &QueueHandle<State>) -> Result<Self> {
        let Layout {
            format,
            width,
            height,
            stride,
        } = layout;
        let (bpp, _) = layout.channels().context("不支持的截图像素格式")?;
        let len = u64::from(stride) * u64::from(height);
        ensure!(
            width > 0
                && height > 0
                && u64::from(width) * bpp as u64 <= u64::from(stride)
                && len <= i32::MAX as u64,
            "无效的截图尺寸"
        );
        // SAFETY: the C string is terminated; success transfers ownership.
        let fd = unsafe {
            libc::memfd_create(
                c"waytok-frame".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let file = unsafe { File::from_raw_fd(fd) };
        file.set_len(len)?;
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, libc::F_SEAL_SHRINK) } < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: the memfd spans len bytes and is live for this call.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len as usize,
                libc::PROT_READ,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error().into());
        }
        let pool = shm.create_pool(file.as_fd(), len as i32, qh, ());
        let wl = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            stride as i32,
            format,
            qh,
            (),
        );
        pool.destroy();
        Ok(Self {
            layout,
            wl,
            ptr,
            len: len as usize,
        })
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.wl.destroy();
        // SAFETY: matches the unique successful mmap in new.
        unsafe {
            libc::munmap(self.ptr, self.len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decodes_padded_inverted_rows() {
        use Format::*;
        for (format, expected) in [
            (Argb8888, [3, 2, 1]),
            (Xrgb8888, [3, 2, 1]),
            (Rgb888, [3, 2, 1]),
            (Abgr8888, [1, 2, 3]),
            (Xbgr8888, [1, 2, 3]),
            (Bgr888, [1, 2, 3]),
        ] {
            let layout = Layout {
                format,
                width: 1,
                height: 2,
                stride: 5,
            };
            let image = layout.decode(&[0, 0, 0, 255, 255, 1, 2, 3, 255, 255], true);
            assert_eq!(image.get_pixel(0, 0).0, expected);
            assert_eq!(image.get_pixel(0, 1).0, [0, 0, 0]);
        }
    }
}
