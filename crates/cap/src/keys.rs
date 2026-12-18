//! Key presses in the program's own windows, and how shortcuts look on screen.

use cap_core::shortcut::{Shortcut, vk};
use slint::winit_030::winit::{
    event::KeyEvent,
    keyboard::{Key, KeyCode, PhysicalKey},
    platform::scancode::PhysicalKeyExtScancode,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MAPVK_VK_TO_CHAR, MAPVK_VSC_TO_VK_EX, MapVirtualKeyW, VIRTUAL_KEY, VK_CONTROL, VK_DECIMAL, VK_LWIN,
    VK_MENU, VK_RWIN, VK_SHIFT,
};

/// The key of an event together with the modifiers that are held.
///
/// It names keys in the same way as the shortcuts that Windows watches, whatever the keyboard layout.
pub fn pressed(event: &KeyEvent) -> Option<Shortcut> {
    let scan_code = event.physical_key.to_scancode()?;
    // SAFETY: a plain query.
    let key = unsafe { MapVirtualKeyW(scan_code, MAPVK_VSC_TO_VK_EX) } as u16;
    let key = known_key(event).unwrap_or(key);
    // SAFETY: a plain query. The top bit tells whether the key is down.
    let is_held = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;
    let shortcut = Shortcut { ctrl: is_held(VK_CONTROL), alt: is_held(VK_MENU), shift: is_held(VK_SHIFT), key };
    (key != 0).then_some(shortcut.normalised())
}

pub fn windows_key_is_held() -> bool {
    // SAFETY: a plain query.
    [VK_LWIN, VK_RWIN].iter().any(|key| unsafe { GetKeyState(i32::from(key.0)) } < 0)
}

/// Keys whose scan code stands for another key: Pause, and the numeric keypad while Num Lock is on.
fn known_key(event: &KeyEvent) -> Option<u16> {
    let PhysicalKey::Code(code) = event.physical_key else { return None };
    let types = matches!(event.logical_key, Key::Character(_));
    match code {
        KeyCode::Pause => Some(vk::PAUSE),
        KeyCode::NumpadDecimal => types.then_some(VK_DECIMAL.0),
        KeyCode::Numpad0
        | KeyCode::Numpad1
        | KeyCode::Numpad2
        | KeyCode::Numpad3
        | KeyCode::Numpad4
        | KeyCode::Numpad5
        | KeyCode::Numpad6
        | KeyCode::Numpad7
        | KeyCode::Numpad8
        | KeyCode::Numpad9 => digit(event).map(|digit| vk::NUMPAD_0 + digit as u16),
        _ => None,
    }
}

/// The digit that a key types, on any part of the keyboard.
pub fn digit(event: &KeyEvent) -> Option<u32> {
    match &event.logical_key {
        Key::Character(text) => text.parse().ok().filter(|digit| *digit < 10),
        _ => None,
    }
}

/// The character that a key types on the current keyboard layout.
fn typed(key: u16) -> Option<String> {
    // SAFETY: a plain query. The top bit marks a dead key, such as an accent.
    let code = unsafe { MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_CHAR) } & 0x7FFF_FFFF;
    char::from_u32(code).filter(|c| !c.is_control() && *c != ' ').map(on_keycap)
}

/// Keycaps show capitals, except for a letter such as `ß`, whose capital is two letters.
fn on_keycap(c: char) -> String {
    let capital = c.to_uppercase();
    if capital.len() == 1 { capital.to_string() } else { c.to_string() }
}

pub fn caps(shortcut: &Shortcut) -> Vec<String> {
    shortcut.caps(typed)
}

/// For example `Alt + Print Screen`.
pub fn label(shortcut: &Shortcut) -> String {
    caps(shortcut).join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keycap_shows_one_character() {
        assert_eq!(['é', 'ß', '='].map(on_keycap), ["É", "ß", "="]);
    }
}
