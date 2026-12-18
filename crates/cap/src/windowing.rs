//! What Slint does not do for windows itself.

use std::{cell::Cell, mem::size_of};

use slint::{
    LogicalSize, PhysicalPosition, Window,
    winit_030::{
        WinitWindowAccessor,
        winit::{
            platform::windows::{CornerPreference, WindowAttributesExtWindows},
            window::Theme,
        },
    },
};
use windows::{
    UI::ViewManagement::UISettings,
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Gdi::{
            COLOR_WINDOW, GetMonitorInfoW, GetSysColor, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        },
        System::Threading::{GetCurrentProcessId, GetCurrentThreadId},
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                FindWindowExW, GetForegroundWindow, GetWindowThreadProcessId, SPI_GETHIGHCONTRAST, SW_RESTORE,
                SetForegroundWindow, ShowWindow, SystemParametersInfoW,
            },
        },
    },
    core::PCWSTR,
};

use crate::capture::{from_win, pointer};
use cap_core::geometry::{PxPoint, PxRect};

/// Size of normal text at 100%, in logical pixels.
pub const TEXT: f32 = 14.0;
/// Height of a title bar with the borders around a window, in logical pixels.
const FRAME: f32 = 40.0;

thread_local!(static QUIET: Cell<bool> = const { Cell::new(false) });

/// Selects how Slint talks to Windows. Call it before any window exists.
pub fn start() -> Result<(), slint::PlatformError> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(|attributes| {
            let attributes = attributes.with_theme(contrast_theme());
            if !QUIET.get() {
                return attributes;
            }
            attributes
                .with_active(false)
                .with_skip_taskbar(true)
                .with_corner_preference(CornerPreference::Round)
                .with_content_protected(true)
        })
        .select()
}

/// Whether a contrast theme of Windows is dark or light. `None` while none is on.
///
/// These themes leave the choice between light and dark apps alone, which is all that winit looks at.
fn contrast_theme() -> Option<Theme> {
    let mut contrast = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    // SAFETY: the structure carries its size and outlives the call.
    let known = unsafe {
        let target = (&raw mut contrast).cast();
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, contrast.cbSize, Some(target), Default::default())
    };
    let is_on = known.is_ok() && contrast.dwFlags.contains(HCF_HIGHCONTRASTON);
    // SAFETY: a plain query.
    is_on.then(|| theme_around(unsafe { GetSysColor(COLOR_WINDOW) }))
}

/// The theme that suits a background, which is a `COLORREF`.
fn theme_around(background: u32) -> Theme {
    let [red, green, blue, _] = background.to_le_bytes().map(u32::from);
    let brightness = (red * 299 + green * 587 + blue * 114) / 1000;
    if brightness < 128 { Theme::Dark } else { Theme::Light }
}

/// Creates a component whose window appears without taking the focus, has round corners and stays out of screenshots.
///
/// Slint creates the window itself a moment later, so `handle` finds nothing yet.
pub fn quietly<T>(create: impl FnOnce() -> T) -> T {
    QUIET.set(true);
    let made = create();
    QUIET.set(false);
    made
}

/// The Windows handle, once the window exists.
pub fn handle(window: &Window) -> Option<HWND> {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    window
        .with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
            _ => None,
        })
        .flatten()
}

/// The window of this thread that a library made under this class name.
pub fn find_own(class: PCWSTR) -> Option<HWND> {
    let mut window = None;
    // SAFETY: plain queries. A window that closes in between only ends the search.
    unsafe {
        while let Ok(next) = FindWindowExW(None, window, class, None) {
            if GetWindowThreadProcessId(next, None) == GetCurrentThreadId() {
                return Some(next);
            }
            window = Some(next);
        }
    }
    None
}

/// Whether the person is working in a window of this program.
pub fn is_in_front() -> bool {
    let mut owner = 0;
    // SAFETY: plain queries. Without a window in front, the second one fails and leaves `owner` alone.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut owner));
        owner == GetCurrentProcessId()
    }
}

pub fn bring_to_front(window: &Window) {
    if window.is_minimized()
        && let Some(handle) = handle(window)
    {
        // SAFETY: a plain call for a window of this thread.
        let _ = unsafe { ShowWindow(handle, SW_RESTORE) };
    }
    if let Some(handle) = handle(window) {
        // SAFETY: as above.
        let _ = unsafe { SetForegroundWindow(handle) };
    }
}

/// The part of a monitor that the taskbar leaves free, with the monitor's scale.
pub struct WorkArea {
    pub area: PxRect,
    pub scale: f32,
}

impl WorkArea {
    pub fn at(p: PxPoint) -> Self {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut x, mut y) = (96, 96);
        // SAFETY: the structure carries its size, and the nearest monitor always exists.
        unsafe {
            let monitor = MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST);
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                info.rcWork = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
            }
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        }
        Self { area: from_win(&info.rcWork), scale: x as f32 / 96.0 }
    }
}

/// Puts a window that is not shown yet at `area`, which lies on one monitor.
///
/// Windows creates every window at the scale of the main monitor, and scales it when it moves to its place.
/// A size in logical pixels stays right while that happens.
pub fn place(window: &Window, area: &PxRect) {
    let scale = WorkArea::at(area.centre()).scale;
    window.set_position(PhysicalPosition::new(area.left, area.top));
    window.set_size(LogicalSize::new(area.width() as f32 / scale, area.height() as f32 / scale));
}

/// Makes a logical size fit on the monitor that the person is looking at.
pub fn fitting((width, height): (f32, f32)) -> (f32, f32) {
    let WorkArea { area, scale } = WorkArea::at(pointer());
    (width.min(area.width() as f32 / scale), height.min(area.height() as f32 / scale - FRAME))
}

/// Shows a window in the middle of the monitor that the person is looking at.
///
/// `size` is its expected logical size, so that it does not jump once the real one is known.
pub fn show_centred(window: &Window, size: (f32, f32)) -> Result<(), slint::PlatformError> {
    let WorkArea { area, scale } = WorkArea::at(pointer());
    let centre = |width: f32, height: f32| {
        let left = area.left + ((area.width() as f32 - width) / 2.0) as i32;
        let top = area.top + ((area.height() as f32 - height - FRAME * scale) / 2.0) as i32;
        window.set_position(PhysicalPosition::new(left.max(area.left), top.max(area.top)));
    };
    centre(size.0 * scale, size.1 * scale);
    window.show()?;
    // Slint can make the window later than this, and until then it counts with a scale of its own.
    let shown = window.size().to_logical(window.scale_factor());
    centre(shown.width * scale, shown.height * scale);
    bring_to_front(window);
    Ok(())
}

/// Size of normal text, following the text size in the Windows settings.
pub fn text_size() -> f32 {
    let factor = UISettings::new().and_then(|s| s.TextScaleFactor()).unwrap_or(1.0);
    TEXT * factor.clamp(1.0, 2.25) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_contrast_themes_of_windows_11_are_told_apart() {
        // Window colours as blue, green and red: Aquatic, Dusk, Night sky and Desert.
        let themes = [0x20_20_20, 0x36_32_2D, 0x00_00_00, 0xEF_FA_FF].map(theme_around);
        assert_eq!(themes, [Theme::Dark, Theme::Dark, Theme::Dark, Theme::Light]);
    }
}
