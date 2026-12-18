//! The icon next to the clock.

use cap_core::{action::Action, settings::Shortcuts};
use slint::{PlatformError, SharedPixelBuffer};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};

use crate::{Tray, hotkeys::Hotkeys, identity, keys};

const ICON: &str = include_str!("../assets/cap.svg");

/// Shows the shortcuts in the menu, and a warning on the icon when one of them does not work.
pub fn update(tray: &Tray, shortcuts: &Shortcuts, hotkeys: &Hotkeys) {
    let title = |action: Action| match shortcuts.get(action) {
        Some(shortcut) if hotkeys.trouble(action).is_none() => {
            format!("{}\t{}", action.name(), keys::label(&shortcut)).into()
        }
        _ => action.name().into(),
    };
    tray.set_capture_title(title(Action::Capture));
    tray.set_window_title(title(Action::CaptureWindow));
    tray.set_screen_title(title(Action::CaptureScreen));
    tray.set_hover_text(tooltip(shortcuts, hotkeys).into());
    match icon(hotkeys.has_trouble()) {
        Ok(icon) => tray.set_drawn_icon(icon),
        Err(error) => tracing::error!(%error, "cannot draw the tray icon"),
    }
}

fn tooltip(shortcuts: &Shortcuts, hotkeys: &Hotkeys) -> String {
    let name = identity::NAME;
    match shortcuts.get(Action::Capture).map(|s| keys::label(&s)) {
        _ if hotkeys.has_trouble() => format!("{name} - a shortcut is not available"),
        Some(keys) => format!("{name} - {keys} to capture"),
        None => format!("{name} - click to capture"),
    }
}

fn icon(warning: bool) -> Result<slint::Image, PlatformError> {
    // SAFETY: a plain query.
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as usize;
    // Drawn at the size that Windows shows, because scaling a small icon blurs it.
    let svg = ICON.replacen("width=\"32\" height=\"32\"", &format!("width=\"{side}\" height=\"{side}\""), 1);
    let drawn = slint::Image::load_from_svg_data(svg.as_bytes())
        .ok()
        .and_then(|image| image.to_rgba8())
        .ok_or("the icon is not valid")?;
    let mut pixels =
        SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(drawn.as_bytes(), drawn.width(), drawn.height());
    if warning {
        add_dot(pixels.make_mut_bytes(), side);
    }
    Ok(slint::Image::from_rgba8(pixels))
}

/// An amber dot with a dark edge in the top right corner, which shows on light and dark taskbars.
fn add_dot(pixels: &mut [u8], side: usize) {
    let radius = side as f32 * 0.26;
    let (x0, y0) = (side as f32 - radius, radius);
    for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((index % side) as f32 + 0.5, (index / side) as f32 + 0.5);
        let inside = radius - (x - x0).hypot(y - y0);
        let cover = (inside + 0.5).clamp(0.0, 1.0);
        let dot: [u8; 3] = if inside < side as f32 * 0.06 { [0x20, 0x20, 0x20] } else { [0xFF, 0xB9, 0x00] };
        for (channel, color) in pixel.iter_mut().zip(dot) {
            *channel = (f32::from(*channel) * (1.0 - cover) + f32::from(color) * cover).round() as u8;
        }
        pixel[3] = pixel[3].max((cover * 255.0).round() as u8);
    }
}
