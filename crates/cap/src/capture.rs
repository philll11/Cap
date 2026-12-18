//! Copies the screen once, together with where every window was. Everything else works on that copy.

use std::{ffi::c_void, mem::size_of, sync::Arc};

use cap_core::{
    document::Bitmap,
    geometry::{Desktop, Monitor, PxPoint, PxRect},
    picker::{Choice, WindowArea},
};
use windows::{
    Win32::{
        Foundation::{ERROR_CAN_NOT_COMPLETE, HWND, LPARAM, POINT, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1},
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
                DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetDC, HBITMAP, HDC, HMONITOR,
                ReleaseDC, SRCCOPY, SelectObject,
            },
        },
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
                SendInput, VK_CONTROL, VK_ESCAPE, VK_MENU, VK_SHIFT,
            },
            WindowsAndMessaging::{
                EnumWindows, FindWindowW, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetCursorPos, GetForegroundWindow,
                GetLayeredWindowAttributes, GetSystemMetrics, GetWindowDisplayAffinity, GetWindowLongW, IsIconic,
                IsWindowVisible, IsZoomed, LWA_ALPHA, SM_REMOTESESSION, SetForegroundWindow, WDA_EXCLUDEFROMCAPTURE,
                WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_THICKFRAME,
            },
        },
    },
    core::{BOOL, Error, HSTRING, Result, s, w},
};

/// Radius of the rounded corners that Windows 11 gives to windows, in logical units.
const CORNER_RADIUS: f32 = 8.0;

/// The pixels of one monitor, in memory that Windows copied them to.
pub struct Shot {
    pixels: *const u8,
    length: usize,
    bitmap: HBITMAP,
}

impl Shot {
    /// Blue, green, red and an unused byte per pixel, from the top row down.
    pub fn pixels(&self) -> &[u8] {
        // SAFETY: the bitmap owns `length` bytes at `pixels` until `drop`, and nothing writes to them any more.
        unsafe { std::slice::from_raw_parts(self.pixels, self.length) }
    }

    fn take(area: &PxRect) -> Result<Self> {
        let (width, height) = (area.width(), area.height());
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative for rows from the top down.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: every object is released below on every path, and `bits` is valid while the bitmap exists.
        unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let mut bits: *mut c_void = std::ptr::null_mut();
            let made = CreateDIBSection(Some(screen), &info, DIB_RGB_COLORS, &mut bits, None, 0);
            let copied = made.and_then(|bitmap| {
                let shot = Self { pixels: bits.cast(), length: width as usize * height as usize * 4, bitmap };
                let before = SelectObject(memory, bitmap.into());
                let mode = SRCCOPY | CAPTUREBLT;
                let copied = BitBlt(memory, 0, 0, width, height, Some(screen), area.left, area.top, mode);
                let _ = GdiFlush();
                SelectObject(memory, before);
                copied.map(|()| shot)
            });
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            copied
        }
    }
}

impl Drop for Shot {
    fn drop(&mut self) {
        // SAFETY: the bitmap is ours and is not selected into a device context.
        let _ = unsafe { DeleteObject(self.bitmap.into()) };
    }
}

// SAFETY: the pixels are written before the value is handed out, and only read afterwards.
unsafe impl Send for Shot {}

/// An image that was cut out of the screen.
pub struct Picture {
    pub image: Arc<Bitmap>,
    /// The scale of the monitor it came from.
    pub scale: f32,
    /// Where it was on the desktop.
    pub area: PxRect,
}

/// The screen at one moment.
pub struct Frozen {
    pub desktop: Desktop,
    /// One per monitor, in the order of `desktop.monitors()`.
    pub shots: Vec<Shot>,
    /// Front to back.
    pub windows: Vec<WindowArea>,
    pub focused: Option<WindowArea>,
    pub pointer: PxPoint,
}

impl Frozen {
    pub fn take() -> Result<Self> {
        // The focused window comes first: it is what the person was looking at when they pressed the key.
        let focused = focused_window();
        let windows = windows();
        let desktop = Desktop::new(monitors()).ok_or_else(|| Error::from(ERROR_CAN_NOT_COMPLETE))?;
        let shots = std::thread::scope(|scope| {
            let copies: Vec<_> =
                desktop.monitors().iter().map(|m| scope.spawn(move || Shot::take(&m.bounds))).collect();
            copies.into_iter().map(|c| c.join().expect("copying the screen does not panic")).collect::<Result<_>>()
        })?;
        Ok(Self { desktop, shots, windows, focused, pointer: pointer() })
    }

    /// The focused window, or the monitor with the pointer when no window has the focus.
    pub fn focused_choice(&self) -> Choice {
        let window = self.focused.and_then(|w| Some(WindowArea { bounds: self.desktop.visible_part(&w.bounds)?, ..w }));
        window.map_or_else(|| self.screen_choice(), Choice::Window)
    }

    /// The monitor with the pointer.
    pub fn screen_choice(&self) -> Choice {
        Choice::Screen(self.desktop.monitor_at(self.pointer))
    }

    /// Cuts out what was chosen.
    pub fn cut(&self, choice: &Choice) -> Picture {
        let area = match choice {
            Choice::Region(area) => *area,
            Choice::Window(window) => window.bounds,
            Choice::Screen(index) => self.desktop.monitors()[*index].bounds,
        };
        let scale = self.desktop.scale_for(&area);
        let mut pixels = self.pixels_of(&area);
        if let Choice::Window(window) = choice
            && has_round_corners(HWND(window.id as *mut c_void))
        {
            // The choice ends at the edge of the screen, where a window that sticks out has no corner.
            let whole = self.windows.iter().chain(&self.focused).find(|w| w.id == window.id).map_or(area, |w| w.bounds);
            round_corners(&mut pixels, &area, &whole, CORNER_RADIUS * scale);
        }
        Picture { image: Arc::new(image(&area, pixels)), scale, area }
    }

    /// All monitors in one image. Space outside them stays transparent.
    pub fn everything(&self) -> Picture {
        let area = self.desktop.bounds();
        Picture { image: Arc::new(image(&area, self.pixels_of(&area))), scale: self.desktop.scale_for(&area), area }
    }

    fn pixels_of(&self, area: &PxRect) -> Vec<u8> {
        let sources = self.desktop.monitors().iter().zip(&self.shots).map(|(m, shot)| (m.bounds, shot.pixels()));
        compose(area, sources)
    }
}

fn image(area: &PxRect, pixels: Vec<u8>) -> Bitmap {
    Bitmap::new(area.width() as u32, area.height() as u32, pixels).expect("a choice is never empty")
}

/// Puts together the pixels of `area` from pictures that each cover a part of the desktop.
fn compose<'a>(area: &PxRect, sources: impl Iterator<Item = (PxRect, &'a [u8])>) -> Vec<u8> {
    let stride = area.width() as usize * 4;
    let mut pixels = vec![0; stride * area.height() as usize];
    for (bounds, source) in sources {
        let Some(shared) = bounds.intersect(area) else { continue };
        let row = shared.width() as usize * 4;
        let source_stride = bounds.width() as usize * 4;
        for y in shared.top..shared.bottom {
            let from = (y - bounds.top) as usize * source_stride + (shared.left - bounds.left) as usize * 4;
            let to = (y - area.top) as usize * stride + (shared.left - area.left) as usize * 4;
            for (out, pixel) in
                pixels[to..to + row].as_chunks_mut::<4>().0.iter_mut().zip(source[from..from + row].as_chunks::<4>().0)
            {
                *out = [pixel[0], pixel[1], pixel[2], 255];
            }
        }
    }
    pixels
}

/// Makes what is outside the rounded corners of a window transparent. `area` is the part of it in `pixels`.
fn round_corners(pixels: &mut [u8], area: &PxRect, window: &PxRect, radius: f32) {
    let (width, height) = (area.width() as usize, area.height() as usize);
    let (left, right) = (area.left == window.left, area.right == window.right);
    let (top, bottom) = (area.top == window.top, area.bottom == window.bottom);
    let reach = (radius.ceil() as usize).min(width / 2).min(height / 2);
    for y in 0..reach {
        for x in 0..reach {
            let (dx, dy) = (radius - (x as f32 + 0.5), radius - (y as f32 + 0.5));
            if dx <= 0.0 || dy <= 0.0 {
                continue;
            }
            let cover = (radius - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
            let (far_x, far_y) = (width - 1 - x, height - 1 - y);
            let corners = [
                (left && top, x, y),
                (right && top, far_x, y),
                (left && bottom, x, far_y),
                (right && bottom, far_x, far_y),
            ];
            for (_, x, y) in corners.into_iter().filter(|(is_corner, ..)| *is_corner) {
                let at = (y * width + x) * 4;
                for value in &mut pixels[at..at + 4] {
                    *value = (f32::from(*value) * cover).round() as u8;
                }
            }
        }
    }
}

/// Where the pointer is, in physical pixels.
pub fn pointer() -> PxPoint {
    let mut at = POINT::default();
    // SAFETY: `at` outlives the call. It stays at the origin when the desktop is locked.
    let _ = unsafe { GetCursorPos(&mut at) };
    PxPoint::new(at.x, at.y)
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, bounds: *mut RECT, list: LPARAM) -> BOOL {
        let (mut x, mut y) = (96, 96);
        // SAFETY: Windows passes a valid rectangle, and `list` is the vector below.
        unsafe {
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let list = &mut *(list.0 as *mut Vec<Monitor>);
            list.push(Monitor { bounds: from_win(&*bounds), scale: x as f32 / 96.0 });
        }
        true.into()
    }
    let mut list: Vec<Monitor> = Vec::new();
    // SAFETY: the callback only runs during the call, while `list` is alive.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize)) };
    list
}

/// Windows that can be captured, front to back.
fn windows() -> Vec<WindowArea> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        if let Some(area) = visible_area(window) {
            // SAFETY: `list` is the vector below.
            unsafe { (*(list.0 as *mut Vec<WindowArea>)).push(area) };
        }
        true.into()
    }
    let mut list: Vec<WindowArea> = Vec::new();
    // SAFETY: the callback only runs during the call, while `list` is alive.
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut list as isize)) };
    list
}

/// The window that the person works in.
fn focused_window() -> Option<WindowArea> {
    // SAFETY: a plain query.
    let window = unsafe { GetForegroundWindow() };
    // The taskbar gets the focus when it is clicked, but people mean the window that they had in front.
    if is_of_class(window, &TASKBAR) { front_window() } else { visible_area(window) }
}

/// The front window, apart from those that always stay on top, such as the taskbar.
fn front_window() -> Option<WindowArea> {
    windows().into_iter().find(|window| {
        // SAFETY: a plain query.
        let style = unsafe { GetWindowLongW(HWND(window.id as *mut c_void), GWL_EXSTYLE) } as u32;
        style & (WS_EX_TOPMOST.0 | WS_EX_NOACTIVATE.0) == 0
    })
}

/// Gives the focus back to the window that had it before the person clicked in the tray.
pub fn leave_taskbar() {
    if let Some(window) = front_window() {
        // SAFETY: a plain call. Windows refuses it when another program was used in the meantime.
        let _ = unsafe { SetForegroundWindow(HWND(window.id as *mut c_void)) };
    }
}

/// Whether the list of hidden icons next to the clock is open.
pub fn shows_hidden_icons() -> bool {
    HIDDEN_ICONS.iter().any(|class| {
        // SAFETY: the text outlives the call, and the rest are plain queries.
        unsafe {
            FindWindowW(&HSTRING::from(*class), None)
                .is_ok_and(|list| IsWindowVisible(list).as_bool() && !is_cloaked(list))
        }
    })
}

/// Closes the list of hidden icons, which stays open after a click on an icon in it, even without the focus.
///
/// Returns whether the list had the focus, because only then it gets the key.
pub fn close_hidden_icons() -> bool {
    let key = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_ESCAPE, dwFlags: flags, ..Default::default() } },
    };
    // SAFETY: plain calls, and the keys outlive theirs.
    unsafe {
        // Together with one of these keys, Esc opens the Start menu or goes to another window.
        let is_held = [VK_CONTROL, VK_MENU, VK_SHIFT].iter().any(|key| GetAsyncKeyState(key.0.into()) < 0);
        if is_held || !is_of_class(GetForegroundWindow(), &HIDDEN_ICONS) {
            return false;
        }
        SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32) == 2
    }
}

const DESKTOP: [&str; 2] = ["Progman", "WorkerW"];
const HIDDEN_ICONS: [&str; 2] = ["NotifyIconOverflowWindow", "TopLevelWindowForOverflowXamlIsland"];
const TASKBAR: [&str; 4] =
    ["Shell_TrayWnd", "Shell_SecondaryTrayWnd", "NotifyIconOverflowWindow", "TopLevelWindowForOverflowXamlIsland"];

fn is_of_class(window: HWND, names: &[&str]) -> bool {
    let mut class = [0u16; 64];
    // SAFETY: a plain query. It returns 0 for a window that was closed in the meantime.
    let length = unsafe { GetClassNameW(window, &mut class) } as usize;
    names.iter().any(|name| name.encode_utf16().eq(class[..length].iter().copied()))
}

/// Set for windows on another virtual desktop, for suspended apps and for parts of Windows that are closed.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` outlives the call. It stays 0 for a window that was closed in the meantime.
    let _ = unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32) };
    cloaked != 0
}

/// The part of a window that a person sees, without the invisible borders around it.
fn visible_area(window: HWND) -> Option<WindowArea> {
    if window.is_invalid() {
        return None;
    }
    // SAFETY: plain queries. They fail for a window that was closed in the meantime.
    unsafe {
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        let style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
        if is_cloaked(window) || style & WS_EX_TRANSPARENT.0 != 0 {
            return None;
        }
        // The picture of the screen shows what is behind such a window, so nobody can aim at it.
        let mut affinity = 0;
        if GetWindowDisplayAffinity(window, &mut affinity).is_ok() && affinity == WDA_EXCLUDEFROMCAPTURE.0 {
            return None;
        }
        if style & WS_EX_LAYERED.0 != 0 {
            let (mut alpha, mut flags) = (255, Default::default());
            let known = GetLayeredWindowAttributes(window, None, Some(&mut alpha), Some(&mut flags)).is_ok();
            if known && flags.contains(LWA_ALPHA) && alpha == 0 {
                return None;
            }
        }
        // The desktop is a window too, and it covers every monitor.
        if is_of_class(window, &DESKTOP) {
            return None;
        }
        let mut bounds = RECT::default();
        let size = size_of::<RECT>() as u32;
        DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut bounds).cast(), size).ok()?;
        let bounds = from_win(&bounds);
        (!bounds.is_empty()).then_some(WindowArea { id: window.0 as isize, bounds })
    }
}

/// Windows 11 rounds framed windows, unless they are maximised or snapped to a side of the screen.
fn has_round_corners(window: HWND) -> bool {
    type IsWindowArranged = unsafe extern "system" fn(HWND) -> BOOL;
    // SAFETY: plain queries. `IsWindowArranged` has the signature that Microsoft documents, and no import library.
    unsafe {
        let arranged = GetModuleHandleW(w!("user32.dll"))
            .ok()
            .and_then(|user32| GetProcAddress(user32, s!("IsWindowArranged")))
            .is_some_and(|f| {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, IsWindowArranged>(f)(window).as_bool()
            });
        let framed = GetWindowLongW(window, GWL_STYLE) as u32 & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0;
        framed && !arranged && !IsZoomed(window).as_bool() && is_windows_11() && draws_round_corners()
    }
}

/// Windows leaves every corner square in a remote session and without a graphics card, as in a virtual machine.
fn draws_round_corners() -> bool {
    // SAFETY: plain queries. The first adapter is the one that draws the main screen.
    unsafe {
        GetSystemMetrics(SM_REMOTESESSION) == 0
            && CreateDXGIFactory1::<IDXGIFactory1>()
                .and_then(|factory| factory.EnumAdapters1(0))
                .and_then(|adapter| adapter.GetDesc1())
                .is_ok_and(|adapter| adapter.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
    }
}

fn is_windows_11() -> bool {
    windows_build() >= 22_000
}

/// The build number of Windows.
pub fn windows_build() -> u32 {
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;
    let mut version = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: `RtlGetVersion` has this documented signature, and `version` carries its own size.
    unsafe {
        if let Some(f) = GetModuleHandleW(w!("ntdll.dll")).ok().and_then(|m| GetProcAddress(m, s!("RtlGetVersion"))) {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, RtlGetVersion>(f)(&mut version);
        }
    }
    version.dwBuildNumber
}

pub fn from_win(r: &RECT) -> PxRect {
    PxRect::new(r.left, r.top, r.right, r.bottom)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(area: &PxRect, value: u8) -> Vec<u8> {
        vec![value; area.area() as usize * 4]
    }

    #[test]
    fn a_region_across_two_monitors_takes_each_side_from_its_own_monitor() {
        let (laptop, desk) = (PxRect::new(-4, -1, 0, 3), PxRect::new(0, 0, 4, 2));
        let (a, b) = (flat(&laptop, 10), flat(&desk, 20));
        let pixels = compose(&PxRect::new(-1, -1, 1, 1), [(laptop, &a[..]), (desk, &b[..])].into_iter());
        assert_eq!(pixels, [10, 10, 10, 255, 0, 0, 0, 0, 10, 10, 10, 255, 20, 20, 20, 255]);
    }

    #[test]
    fn rounding_only_touches_the_corners() {
        let mut pixels = vec![255; 40 * 30 * 4];
        let area = PxRect::new(5, 5, 45, 35);
        round_corners(&mut pixels, &area, &area, 8.0);
        let alpha = |x: usize, y: usize| pixels[(y * 40 + x) * 4 + 3];
        for (x, y) in [(0, 0), (39, 0), (0, 29), (39, 29)] {
            assert_eq!(alpha(x, y), 0);
        }
        for (x, y) in [(8, 0), (0, 8), (20, 15), (31, 29), (4, 4)] {
            assert_eq!(alpha(x, y), 255);
        }
    }

    #[test]
    fn the_edge_of_the_screen_cuts_a_window_off_straight() {
        let mut pixels = vec![255; 40 * 30 * 4];
        round_corners(&mut pixels, &PxRect::new(0, 0, 40, 30), &PxRect::new(0, 0, 60, 30), 8.0);
        let alpha = |x: usize, y: usize| pixels[(y * 40 + x) * 4 + 3];
        assert_eq!([(0, 0), (39, 0), (0, 29), (39, 29)].map(|(x, y)| alpha(x, y)), [0, 255, 0, 255]);
    }

    #[test]
    fn rounding_survives_windows_smaller_than_the_corners() {
        let mut pixels = vec![255; 3 * 2 * 4];
        let area = PxRect::new(0, 0, 3, 2);
        round_corners(&mut pixels, &area, &area, 20.0);
        assert_eq!(pixels.len(), 24);
    }
}
