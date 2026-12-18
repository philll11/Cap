//! Puts an image on the clipboard, in the two formats that programs ask for.

use std::{mem::size_of, time::Duration};

use cap_core::document::Bitmap;
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HWND},
        Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER, LCS_GM_IMAGES},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_DIBV5,
        },
    },
    core::{Error, Result, w},
};

/// Another program can hold the clipboard for a moment, usually because it looks at what was copied last.
const TRIES: u32 = 12;
const PAUSE: Duration = Duration::from_millis(25);

/// "sRGB" as a colour space.
const LCS_SRGB: u32 = 0x7352_4742;

/// The window that Windows records as the owner of what is copied. It may belong to another thread.
#[derive(Clone, Copy)]
pub struct Owner(HWND);

// SAFETY: a window handle is only a number, and the clipboard functions take one from any thread.
unsafe impl Send for Owner {}

impl Owner {
    pub fn new(window: HWND) -> Self {
        Self(window)
    }
}

/// Copies `image`. `png` is the same image as a file, and `scale` is the scale of the monitor it came from.
pub fn copy(owner: Owner, image: &Bitmap, png: &[u8], scale: f32) -> Result<()> {
    // Everything slow happens before the clipboard is open, because no other program can use it in the meantime.
    let bitmap = device_independent(image, scale);
    let _open = Open::wait(owner)?;
    // SAFETY: the clipboard is open, and each block is handed over to it.
    unsafe {
        EmptyClipboard()?;
        // Programs take the first format they know. Only PNG carries transparency.
        let format = RegisterClipboardFormatW(w!("PNG"));
        if format != 0 {
            put(format, png)?;
        }
        put(u32::from(CF_DIBV5.0), &bitmap)
    }
}

struct Open;

impl Open {
    fn wait(owner: Owner) -> Result<Self> {
        let mut last = Error::empty();
        for attempt in 0..TRIES {
            if attempt > 0 {
                std::thread::sleep(PAUSE);
            }
            // SAFETY: the clipboard is closed again by `drop`.
            match unsafe { OpenClipboard(Some(owner.0)) } {
                Ok(()) => return Ok(Self),
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this thread opened the clipboard.
        let _ = unsafe { CloseClipboard() };
    }
}

/// # Safety
/// The clipboard must be open, and emptied by this thread.
unsafe fn put(format: u32, bytes: &[u8]) -> Result<()> {
    // SAFETY: the block is as large as `bytes`, and is freed unless the clipboard took it over.
    unsafe {
        let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
        let memory = GlobalLock(block);
        if memory.is_null() {
            let error = Error::from_thread();
            let _ = GlobalFree(Some(block));
            return Err(error);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), memory.cast(), bytes.len());
        let _ = GlobalUnlock(block);
        SetClipboardData(format, Some(HANDLE(block.0))).map(|_| ()).inspect_err(|_| {
            let _ = GlobalFree(Some(block));
        })
    }
}

/// A `CF_DIBV5` block: header and pixels from the bottom row up, on white where the image is transparent.
fn device_independent(image: &Bitmap, scale: f32) -> Vec<u8> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let per_metre = (96.0 * scale / 0.0254).round() as i32;
    let header = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: width as i32,
        bV5Height: height as i32,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: (width * height * 4) as u32,
        bV5XPelsPerMeter: per_metre,
        bV5YPelsPerMeter: per_metre,
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        bV5CSType: LCS_SRGB,
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    };
    let mut bytes = Vec::with_capacity(size_of::<BITMAPV5HEADER>() + width * height * 4);
    // SAFETY: the header is plain data without padding.
    bytes.extend_from_slice(unsafe {
        std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<BITMAPV5HEADER>())
    });
    for row in image.pixels().chunks_exact(width * 4).rev() {
        for p in row.as_chunks::<4>().0 {
            let white = 255 - p[3];
            bytes.extend_from_slice(&[
                p[0].saturating_add(white),
                p[1].saturating_add(white),
                p[2].saturating_add(white),
                255,
            ]);
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bitmap_is_upside_down_and_on_white() {
        let top = [10, 20, 30, 255, 0, 0, 0, 0];
        let bottom = [0, 0, 128, 128, 1, 2, 3, 255];
        let image = Bitmap::new(2, 2, [top, bottom].concat()).unwrap();
        let bytes = device_independent(&image, 1.0);
        assert_eq!(bytes[..4], 124u32.to_le_bytes());
        assert_eq!(bytes[124..], [127, 127, 255, 255, 1, 2, 3, 255, 10, 20, 30, 255, 255, 255, 255, 255]);
    }
}
