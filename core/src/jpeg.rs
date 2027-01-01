//! Preview-only JPEG encoding. Detection and cropping keep the original RGB frame.
use anyhow::{Result, ensure};
use image::RgbImage;
use std::{
    ffi::{c_int, c_ulong, c_void},
    ptr,
    sync::Mutex,
};

// The TurboJPEG 2 API is available in both libjpeg-turbo 2.x and 3.x.
const TJPF_RGB: c_int = 0;
const TJSAMP_420: c_int = 2;

#[link(name = "turbojpeg")]
unsafe extern "C" {
    fn tjInitCompress() -> *mut c_void;
    fn tjDestroy(handle: *mut c_void) -> c_int;
    fn tjCompress2(
        handle: *mut c_void,
        src: *const u8,
        width: c_int,
        pitch: c_int,
        height: c_int,
        pixel_format: c_int,
        dst: *mut *mut u8,
        size: *mut c_ulong,
        subsampling: c_int,
        quality: c_int,
        flags: c_int,
    ) -> c_int;
    fn tjFree(buffer: *mut u8);
}

struct Compressor {
    handle: *mut c_void,
}

// SAFETY: TurboJPEG compression handles may be used across threads as long as
// access is serialized; the global mutex below guarantees that.
unsafe impl Send for Compressor {}

impl Compressor {
    fn create() -> Result<Self> {
        // SAFETY: tjInitCompress takes no arguments and returns null on failure.
        let handle = unsafe { tjInitCompress() };
        ensure!(!handle.is_null(), "无法初始化 JPEG 编码器");
        Ok(Self { handle })
    }
}

impl Drop for Compressor {
    fn drop(&mut self) {
        // SAFETY: the handle was returned by tjInitCompress and is unused after.
        unsafe {
            tjDestroy(self.handle);
        }
    }
}

static COMPRESSOR: Mutex<Option<Compressor>> = Mutex::new(None);

pub(crate) fn encode(img: &RgbImage, max_width: u32, quality: u8) -> Result<Vec<u8>> {
    let (w, h) = img.dimensions();
    ensure!(max_width > 0 && w > 0 && h > 0, "预览尺寸无效");
    let width = w.min(max_width);
    let height = (u64::from(h) * u64::from(width) / u64::from(w)).max(1) as u32;
    ensure!(width <= 65535 && height <= 65535, "预览尺寸超出 JPEG 限制");
    let scaled;
    let source = if width < w {
        scaled = downsample(img, width, height);
        &scaled
    } else {
        img
    };
    let mut slot = COMPRESSOR
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.is_none() {
        *slot = Some(Compressor::create()?);
    }
    let handle = slot.as_ref().unwrap().handle;
    let mut output = ptr::null_mut();
    let mut len = 0;
    // SAFETY: source is packed RGB8 of exactly the supplied dimensions.
    // Passing a null destination asks TurboJPEG to allocate its own buffer.
    let status = unsafe {
        tjCompress2(
            handle,
            source.as_ptr(),
            width as c_int,
            0,
            height as c_int,
            TJPF_RGB,
            &mut output,
            &mut len,
            TJSAMP_420,
            quality.clamp(1, 100).into(),
            0,
        )
    };
    if status != 0 || output.is_null() || len == 0 || len > isize::MAX as c_ulong {
        // SAFETY: tjCompress2 may have allocated a buffer before failing.
        unsafe {
            if !output.is_null() {
                tjFree(output);
            }
        }
        anyhow::bail!("预览 JPEG 编码失败");
    }
    // SAFETY: successful compression initialized len bytes in output.
    let bytes = unsafe { std::slice::from_raw_parts(output, len as usize) }.to_vec();
    // SAFETY: output is owned by this call and no longer needed after copy.
    unsafe {
        tjFree(output);
    }
    Ok(bytes)
}

fn downsample(img: &RgbImage, width: u32, height: u32) -> RgbImage {
    // Map destination pixel centers once per column and copy whole RGB triples.
    let sample = |index: u32, src: u32, dst: u32| {
        ((2 * u64::from(index) + 1) * u64::from(src) / (2 * u64::from(dst))) as usize
    };
    let columns: Vec<_> = (0..width).map(|x| sample(x, img.width(), width)).collect();
    let mut out = RgbImage::new(width, height);
    let pixels = img.as_raw().as_chunks::<3>().0;
    for (y, row) in out
        .as_mut()
        .as_chunks_mut::<3>()
        .0
        .chunks_exact_mut(width as usize)
        .enumerate()
    {
        let start = sample(y as u32, img.height(), height) * img.width() as usize;
        let src = &pixels[start..];
        for (dst, &x) in row.iter_mut().zip(&columns) {
            *dst = src[x];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn jpeg_preserves_rgb_and_limits_width() {
        let img = RgbImage::from_pixel(17, 9, Rgb([215, 55, 12]));
        for (max_width, dims) in [(32, (17, 9)), (8, (8, 4)), (1, (1, 1))] {
            let bytes = encode(&img, max_width, 78).unwrap();
            let decoded = image::load_from_memory(&bytes).unwrap().into_rgb8();
            assert_eq!(decoded.dimensions(), dims);
            let [r, g, b] = decoded.get_pixel(0, 0).0;
            assert!(r > 200 && g < 70 && b < 30);
        }
        assert!(encode(&img, 0, 78).is_err());
        assert!(encode(&RgbImage::new(0, 1), 8, 78).is_err());
    }

    #[test]
    fn samples_pixel_centers() {
        let img = RgbImage::from_fn(7, 4, |x, y| Rgb([x as u8, y as u8, 0]));
        let small = downsample(&img, 3, 2);
        assert_eq!(small.get_pixel(0, 0).0, [1, 1, 0]);
        assert_eq!(small.get_pixel(2, 1).0, [5, 3, 0]);
    }
}
