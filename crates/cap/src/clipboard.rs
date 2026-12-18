//! Puts an image on the clipboard, in the two formats that programs ask for.

use std::{
    hash::{DefaultHasher, Hasher},
    mem::size_of,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::Duration,
};

use cap_core::document::Bitmap;
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HWND},
        Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER, LCS_GM_IMAGES},
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardOwner, OpenClipboard, RegisterClipboardFormatW,
                SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_DIBV5,
        },
    },
    core::{Error, w},
};

use crate::capture::Picture;

/// Another program can hold the clipboard for a moment, usually because it looks at what was copied last. With a large
/// picture that takes a while.
const TRIES: u32 = 40;
const PAUSE: Duration = Duration::from_millis(50);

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

/// Why nothing was copied. The log has the details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Another program kept the clipboard to itself.
    Busy,
    Other,
}

impl Failure {
    fn log(self, error: &Error) -> Self {
        tracing::warn!(%error, reason = ?self, "cannot copy");
        self
    }
}

/// What this program copied last.
static LAST: Mutex<Option<Copied>> = Mutex::new(None);

/// One version of a capture.
struct Copied {
    /// Tells one capture from another, without keeping its pixels in memory.
    capture: Weak<Picture>,
    /// Of the PNG file.
    hash: u64,
}

impl Copied {
    fn new(capture: &Arc<Picture>, png: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        hasher.write(png);
        Self { capture: Arc::downgrade(capture), hash: hasher.finish() }
    }

    fn is_other_version_of(&self, other: &Self) -> bool {
        self.capture.ptr_eq(&other.capture) && self.hash != other.hash
    }
}

/// Copies `image`, which was made from `capture`. `png` is the same image as a file, and `scale` is the scale of the
/// monitor it came from.
pub fn copy(owner: Owner, capture: &Arc<Picture>, image: &Bitmap, png: &[u8], scale: f32) -> Result<(), Failure> {
    // Everything slow happens before the clipboard is open, because no other program can use it in the meantime.
    let bitmap = device_independent(image, scale);
    Open::wait(owner)?.fill(&bitmap, png, Copied::new(capture, png))
}

/// As `copy`, but only when the clipboard still holds another version of `capture` that this program put there.
///
/// Returns `None` when it does not.
pub fn update(
    owner: Owner,
    capture: &Arc<Picture>,
    image: &Bitmap,
    png: &[u8],
    scale: f32,
) -> Option<Result<(), Failure>> {
    let new = Copied::new(capture, png);
    let holds_other_version = || {
        // SAFETY: a plain query.
        let is_ours = unsafe { GetClipboardOwner() }.is_ok_and(|window| window == owner.0);
        is_ours && last().as_ref().is_some_and(|last| last.is_other_version_of(&new))
    };
    if !holds_other_version() {
        return None;
    }
    let bitmap = device_independent(image, scale);
    match Open::wait(owner) {
        // Another program can have copied something in the meantime.
        Ok(open) => holds_other_version().then(|| open.fill(&bitmap, png, new)),
        Err(failure) => Some(Err(failure)),
    }
}

fn last() -> std::sync::MutexGuard<'static, Option<Copied>> {
    LAST.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The clipboard, which no other program can use until this is dropped.
struct Open;

impl Open {
    fn wait(owner: Owner) -> Result<Self, Failure> {
        let mut problem = Error::empty();
        for attempt in 0..TRIES {
            if attempt > 0 {
                std::thread::sleep(PAUSE);
            }
            // SAFETY: the clipboard is closed again by `drop`.
            match unsafe { OpenClipboard(Some(owner.0)) } {
                Ok(()) => return Ok(Self),
                Err(e) => problem = e,
            }
        }
        Err(Failure::Busy.log(&problem))
    }

    /// Replaces what is on the clipboard.
    fn fill(self, bitmap: &[u8], png: &[u8], copied: Copied) -> Result<(), Failure> {
        *last() = None;
        // SAFETY: the clipboard is open, and each block is handed over to it.
        let filled = unsafe {
            EmptyClipboard().and_then(|()| {
                // Programs take the first format they know. Only PNG carries transparency.
                let format = RegisterClipboardFormatW(w!("PNG"));
                if format != 0 {
                    put(format, png)?;
                }
                put(u32::from(CF_DIBV5.0), bitmap)
            })
        };
        filled.map_err(|error| Failure::Other.log(&error))?;
        *last() = Some(copied);
        Ok(())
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
unsafe fn put(format: u32, bytes: &[u8]) -> windows::core::Result<()> {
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
    fn only_another_version_of_the_same_capture_is_replaced() {
        let picture = || {
            let image = Arc::new(Bitmap::new(1, 1, vec![0; 4]).unwrap());
            Arc::new(Picture { image, scale: 1.0, area: Default::default() })
        };
        let (capture, other) = (picture(), picture());
        let plain = Copied::new(&capture, b"plain");
        assert!(plain.is_other_version_of(&Copied::new(&capture, b"marked")));
        assert!(!plain.is_other_version_of(&Copied::new(&capture, b"plain")));
        assert!(!plain.is_other_version_of(&Copied::new(&other, b"marked")));
    }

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
