//! What Slint does not do for windows itself.

use std::{cell::Cell, mem::size_of};

use slint::{
    LogicalSize, PhysicalPosition, Window,
    winit_030::{WinitWindowAccessor, winit::platform::windows::WindowAttributesExtWindows},
};
use windows::{
    UI::ViewManagement::UISettings,
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::{
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
            Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                SW_RESTORE, SetForegroundWindow, SetWindowDisplayAffinity, ShowWindow, WDA_EXCLUDEFROMCAPTURE,
            },
        },
    },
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
            if QUIET.get() { attributes.with_active(false).with_skip_taskbar(true) } else { attributes }
        })
        .select()
}

/// Creates a component whose window appears without taking the focus.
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

/// Rounds the corners of a window without a frame, and keeps it out of screenshots.
pub fn style_card(window: &Window) {
    let Some(handle) = handle(window) else { return };
    // SAFETY: the value has the size that the attribute expects. Windows 10 ignores it.
    unsafe {
        let round = DWMWCP_ROUND;
        let size = size_of_val(&round) as u32;
        let _ = DwmSetWindowAttribute(handle, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), size);
        let _ = SetWindowDisplayAffinity(handle, WDA_EXCLUDEFROMCAPTURE);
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
        let top = area.top + ((area.height() as f32 - height) / 2.0) as i32;
        window.set_position(PhysicalPosition::new(left.max(area.left), top.max(area.top)));
    };
    centre(size.0 * scale, size.1 * scale);
    window.show()?;
    let shown = window.size();
    centre(shown.width as f32, shown.height as f32);
    bring_to_front(window);
    Ok(())
}

/// Size of normal text, following the text size in the Windows settings.
pub fn text_size() -> f32 {
    let factor = UISettings::new().and_then(|s| s.TextScaleFactor()).unwrap_or(1.0);
    TEXT * factor.clamp(1.0, 2.25) as f32
}
