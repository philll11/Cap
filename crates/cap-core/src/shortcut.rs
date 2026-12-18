//! Keyboard shortcuts: how they are written in the settings file, and which ones make sense.

use std::{fmt, str::FromStr};

use crate::action::Scope;

/// Windows virtual key codes. Letters and digits use their ASCII code.
pub mod vk {
    pub const CANCEL: u16 = 0x03;
    pub const BACKSPACE: u16 = 0x08;
    pub const TAB: u16 = 0x09;
    pub const ENTER: u16 = 0x0D;
    pub const SHIFT: u16 = 0x10;
    pub const CTRL: u16 = 0x11;
    pub const ALT: u16 = 0x12;
    pub const PAUSE: u16 = 0x13;
    pub const CAPS_LOCK: u16 = 0x14;
    pub const ESCAPE: u16 = 0x1B;
    pub const SPACE: u16 = 0x20;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const PRINT_SCREEN: u16 = 0x2C;
    pub const DELETE: u16 = 0x2E;
    pub const LEFT_WIN: u16 = 0x5B;
    pub const RIGHT_WIN: u16 = 0x5C;
    pub const NUMPAD_0: u16 = 0x60;
    pub const NUMPAD_9: u16 = 0x69;
    pub const NUMPAD_ADD: u16 = 0x6B;
    pub const NUMPAD_SUBTRACT: u16 = 0x6D;
    pub const F1: u16 = 0x70;
    pub const F4: u16 = 0x73;
    pub const F11: u16 = 0x7A;
    pub const F12: u16 = 0x7B;
    pub const F13: u16 = 0x7C;
    pub const F24: u16 = 0x87;
    pub const NUM_LOCK: u16 = 0x90;
    pub const SCROLL_LOCK: u16 = 0x91;
    /// The left and right versions of Shift, Ctrl and Alt.
    pub const LEFT_SHIFT: u16 = 0xA0;
    pub const RIGHT_ALT: u16 = 0xA5;
    pub const OEM_PLUS: u16 = 0xBB;
    pub const OEM_MINUS: u16 = 0xBD;
}

/// Name in the settings file, text on screen, and virtual key code.
const NAMED: &[(&str, &str, u16)] = &[
    ("Backspace", "Backspace", vk::BACKSPACE),
    ("Tab", "Tab", vk::TAB),
    ("Enter", "Enter", vk::ENTER),
    ("Pause", "Pause", vk::PAUSE),
    ("CapsLock", "Caps Lock", vk::CAPS_LOCK),
    ("Esc", "Esc", vk::ESCAPE),
    ("Space", "Space", vk::SPACE),
    ("PageUp", "Page Up", 0x21),
    ("PageDown", "Page Down", 0x22),
    ("End", "End", 0x23),
    ("Home", "Home", 0x24),
    ("Left", "Left", vk::LEFT),
    ("Up", "Up", vk::UP),
    ("Right", "Right", vk::RIGHT),
    ("Down", "Down", vk::DOWN),
    ("PrintScreen", "Print Screen", vk::PRINT_SCREEN),
    ("Insert", "Insert", 0x2D),
    ("Delete", "Delete", vk::DELETE),
    ("Menu", "Menu", 0x5D),
    ("NumMultiply", "Num *", 0x6A),
    ("NumAdd", "Num +", vk::NUMPAD_ADD),
    ("NumSubtract", "Num -", vk::NUMPAD_SUBTRACT),
    ("NumDecimal", "Num .", 0x6E),
    ("NumDivide", "Num /", 0x6F),
    ("ScrollLock", "Scroll Lock", vk::SCROLL_LOCK),
    // What these keys type depends on the keyboard layout. The text here is for a US keyboard.
    ("Oem1", ";", 0xBA),
    ("OemPlus", "=", vk::OEM_PLUS),
    ("OemComma", ",", 0xBC),
    ("OemMinus", "-", vk::OEM_MINUS),
    ("OemPeriod", ".", 0xBE),
    ("Oem2", "/", 0xBF),
    ("Oem3", "`", 0xC0),
    ("Oem4", "[", 0xDB),
    ("Oem5", "\\", 0xDC),
    ("Oem6", "]", 0xDD),
    ("Oem7", "'", 0xDE),
    ("Oem8", "OEM 8", 0xDF),
    ("Oem102", "\\", 0xE2),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows virtual key code.
    pub key: u16,
}

impl Shortcut {
    pub const fn plain(key: u16) -> Self {
        Self { ctrl: false, alt: false, shift: false, key }
    }

    pub const fn ctrl(key: u16) -> Self {
        Self { ctrl: true, ..Self::plain(key) }
    }

    /// With Ctrl held, the keyboard reports Pause as a different key.
    pub const fn normalised(self) -> Self {
        if self.key == vk::CANCEL { Self { key: vk::PAUSE, ..self } } else { self }
    }

    /// The key that Windows watches for, which undoes `normalised`.
    pub const fn watched_key(self) -> u16 {
        if self.ctrl && self.key == vk::PAUSE { vk::CANCEL } else { self.key }
    }

    /// The keys as they appear on screen. `typed` gives the character a layout-dependent key types.
    pub fn caps(&self, typed: impl Fn(u16) -> Option<String>) -> Vec<String> {
        let mut caps: Vec<String> = [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift")]
            .into_iter()
            .filter(|(held, _)| *held)
            .map(|(_, name)| name.to_owned())
            .collect();
        let typed = if is_layout_dependent(self.key) { typed(self.key) } else { None };
        caps.push(typed.unwrap_or_else(|| key_label(self.key)));
        caps
    }
}

/// Punctuation keys, whose character differs between keyboard layouts.
pub const fn is_layout_dependent(key: u16) -> bool {
    matches!(key, 0xBA..=0xC2 | 0xDB..=0xDF | 0xE2)
}

/// Shift, Ctrl, Alt, the Windows keys and the lock keys. They never finish a shortcut.
pub const fn is_modifier(key: u16) -> bool {
    matches!(
        key,
        vk::SHIFT..=vk::ALT
            | vk::CAPS_LOCK
            | vk::NUM_LOCK
            | vk::LEFT_WIN
            | vk::RIGHT_WIN
            | vk::LEFT_SHIFT..=vk::RIGHT_ALT
    )
}

fn key_label(key: u16) -> String {
    match NAMED.iter().find(|(_, _, code)| *code == key) {
        Some((_, label, _)) => (*label).to_owned(),
        None if (vk::NUMPAD_0..=vk::NUMPAD_9).contains(&key) => format!("Num {}", key - vk::NUMPAD_0),
        None => plain_name(key).unwrap_or_else(|| format!("Key {key}")),
    }
}

/// Letters, digits and function keys, which are called the same on screen and in the settings file.
fn plain_name(key: u16) -> Option<String> {
    match key {
        0x30..=0x39 | 0x41..=0x5A => Some(char::from(key as u8).to_string()),
        vk::F1..=vk::F24 => Some(format!("F{}", key - vk::F1 + 1)),
        _ => None,
    }
}

fn key_token(key: u16) -> String {
    if let Some((token, _, _)) = NAMED.iter().find(|(_, _, code)| *code == key) {
        return (*token).to_owned();
    }
    match key {
        vk::NUMPAD_0..=vk::NUMPAD_9 => format!("Num{}", key - vk::NUMPAD_0),
        _ => plain_name(key).unwrap_or_else(|| format!("Vk0x{key:02X}")),
    }
}

fn parse_key(text: &str) -> Option<u16> {
    if let Some((_, _, code)) = NAMED.iter().find(|(token, _, _)| token.eq_ignore_ascii_case(text)) {
        return Some(*code);
    }
    let lower = text.to_ascii_lowercase();
    if let [only] = lower.as_bytes()
        && only.is_ascii_alphanumeric()
    {
        return Some(u16::from(only.to_ascii_uppercase()));
    }
    // `parse` would also accept a leading plus sign.
    let number = |digits: &str| digits.bytes().all(|b| b.is_ascii_digit()).then(|| digits.parse::<u16>().ok())?;
    if let Some(hex) = lower.strip_prefix("vk0x") {
        let valid = !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit());
        return u16::from_str_radix(hex, 16).ok().filter(|code| valid && (1..=0xFE).contains(code));
    }
    if let Some(digits) = lower.strip_prefix("num") {
        return number(digits).filter(|n| *n <= 9 && digits.len() == 1).map(|n| vk::NUMPAD_0 + n);
    }
    if let Some(digits) = lower.strip_prefix('f') {
        return number(digits).filter(|n| (1..=24).contains(n)).map(|n| vk::F1 + n - 1);
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseShortcutError;

impl fmt::Display for ParseShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a keyboard shortcut")
    }
}

impl std::error::Error for ParseShortcutError {}

/// Writes the form used in the settings file, for example `Ctrl+Shift+PrintScreen`.
impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (held, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if held {
                f.write_str(name)?;
            }
        }
        f.write_str(&key_token(self.key))
    }
}

impl FromStr for Shortcut {
    type Err = ParseShortcutError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let key = parts.pop().and_then(parse_key).filter(|k| !is_modifier(*k)).ok_or(ParseShortcutError)?;
        let mut shortcut = Self::plain(key);
        for part in parts {
            let held = match part.to_ascii_lowercase().as_str() {
                "ctrl" => &mut shortcut.ctrl,
                "alt" => &mut shortcut.alt,
                "shift" => &mut shortcut.shift,
                _ => return Err(ParseShortcutError),
            };
            if std::mem::replace(held, true) {
                return Err(ParseShortcutError);
            }
        }
        Ok(shortcut.normalised())
    }
}

/// Whether a shortcut can be used, and what to tell the person if not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Fine,
    /// It works, but has a side effect.
    Warn(&'static str),
    Refuse(&'static str),
}

pub fn check(shortcut: Shortcut, scope: Scope) -> Verdict {
    let Shortcut { ctrl, alt, shift, key } = shortcut;
    let unmodified = !ctrl && !alt;
    let types_text = matches!(key, 0x30..=0x39 | 0x41..=0x5A) || is_layout_dependent(key);

    let reserved = match key {
        vk::TAB | vk::SPACE => alt,
        vk::ESCAPE => ctrl || alt,
        vk::F4 => alt && !ctrl,
        vk::DELETE => ctrl && alt,
        // Turns the contrast theme on and off.
        vk::PRINT_SCREEN => alt && shift && !ctrl,
        _ => false,
    };
    if reserved || is_modifier(key) {
        return Verdict::Refuse("Windows uses this shortcut. Choose another.");
    }

    match scope {
        Scope::Global => {
            if key == vk::F12 {
                return Verdict::Refuse("Windows reserves F12. Choose another.");
            }
            if ctrl && key == vk::SCROLL_LOCK {
                return Verdict::Refuse("Windows takes these keys for Ctrl + Pause. Choose another.");
            }
            let stands_alone = matches!(key, vk::PRINT_SCREEN | vk::PAUSE | vk::SCROLL_LOCK | vk::F1..=vk::F24);
            if unmodified && !stands_alone {
                return Verdict::Refuse("Add Ctrl or Alt. Without them, this key would stop working in other apps.");
            }
            if unmodified && !shift && (vk::F1..=vk::F11).contains(&key) {
                return Verdict::Warn("This key will stop working in other apps.");
            }
            if ctrl && alt && types_text {
                return Verdict::Warn("On some keyboards, Ctrl + Alt types special characters.");
            }
            if ctrl != alt && !shift && !stands_alone {
                return Verdict::Warn("This shortcut will stop working in other apps.");
            }
        }
        Scope::Editor => {
            if key == vk::PRINT_SCREEN {
                return Verdict::Refuse("Print Screen only works for captures. Choose another.");
            }
            if unmodified && matches!(key, vk::ESCAPE | vk::ENTER | vk::SPACE | vk::TAB | vk::LEFT..=vk::DOWN) {
                return Verdict::Refuse("This key has a fixed use in the editor. Choose another.");
            }
            // Also with Shift, which some keyboards need to type a digit.
            if unmodified && matches!(key, 0x30..=0x39 | vk::NUMPAD_0..=vk::NUMPAD_9) {
                return Verdict::Refuse("Digits set the number of a badge. Choose another.");
            }
        }
    }
    Verdict::Fine
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Shortcut {
        text.parse().unwrap_or_else(|_| panic!("{text} should parse"))
    }

    #[test]
    fn every_key_survives_the_settings_file() {
        for key in (1..=0xFE).filter(|k| !is_modifier(*k) && *k != vk::CANCEL) {
            for bits in 0..8 {
                let shortcut = Shortcut { ctrl: bits & 1 != 0, alt: bits & 2 != 0, shift: bits & 4 != 0, key };
                assert_eq!(parse(&shortcut.to_string()), shortcut);
            }
        }
    }

    #[test]
    fn people_can_write_shortcuts_loosely() {
        assert_eq!(parse(" shift + CTRL +printscreen").to_string(), "Ctrl+Shift+PrintScreen");
        assert_eq!(parse("f11"), Shortcut::plain(vk::F11));
        assert_eq!(parse("Ctrl+Vk0x03"), Shortcut::ctrl(vk::PAUSE));
    }

    #[test]
    fn windows_watches_for_the_key_that_the_keyboard_sends() {
        assert_eq!(parse("Ctrl+Pause").watched_key(), vk::CANCEL);
        assert_eq!(parse("Shift+Pause").watched_key(), vk::PAUSE);
        assert_eq!(parse("Ctrl+F11").watched_key(), vk::F11);
    }

    #[test]
    fn nonsense_is_refused() {
        for text in
            ["", "+", "Ctrl", "Ctrl+", "Ctrl+Ctrl+A", "Win+A", "F25", "F0", "F+1", "Num10", "Vk0x00", "Vk0x+1", "AB"]
        {
            assert!(text.parse::<Shortcut>().is_err(), "{text} should not parse");
        }
    }

    #[test]
    fn caps_use_the_keyboard_layout_for_punctuation_only() {
        let typed = |_| Some("é".to_owned());
        assert_eq!(parse("Ctrl+Oem1").caps(typed), ["Ctrl", "é"]);
        assert_eq!(parse("Alt+PrintScreen").caps(typed), ["Alt", "Print Screen"]);
        assert_eq!(parse("Num4").caps(typed), ["Num 4"]);
        // The key next to the right Shift on Brazilian keyboards.
        assert_eq!(parse("Vk0xC1").caps(typed), ["é"]);
    }

    #[test]
    fn a_key_without_a_name_shows_its_number() {
        let untyped = |_| None;
        assert_eq!(parse("Ctrl+Vk0xC1").caps(untyped), ["Ctrl", "Key 193"]);
        assert_eq!(parse("Menu").caps(untyped), ["Menu"]);
        assert_eq!(parse("F9").caps(untyped), ["F9"]);
        assert_eq!(parse("Vk0xC1").to_string(), "Vk0xC1");
    }

    #[test]
    fn a_global_shortcut_must_not_break_typing() {
        let global = |text| check(parse(text), Scope::Global);
        for fine in ["PrintScreen", "Shift+PrintScreen", "Pause", "Alt+F9", "Ctrl+Shift+S", "F13"] {
            assert_eq!(global(fine), Verdict::Fine, "{fine}");
        }
        for refused in [
            "A",
            "Shift+A",
            "Space",
            "Delete",
            "Num5",
            "F12",
            "Alt+Tab",
            "Alt+F4",
            "Ctrl+Alt+Delete",
            "Ctrl+ScrollLock",
            "Alt+Shift+PrintScreen",
        ] {
            assert!(matches!(global(refused), Verdict::Refuse(_)), "{refused}");
        }
        for warned in ["F5", "Ctrl+S", "Ctrl+Alt+E", "Ctrl+Tab", "Ctrl+Space", "Ctrl+Left", "Alt+F"] {
            assert!(matches!(global(warned), Verdict::Warn(_)), "{warned}");
        }
    }

    #[test]
    fn the_editor_allows_single_letters_but_not_its_fixed_keys() {
        let editor = |text| check(parse(text), Scope::Editor);
        for fine in ["A", "Shift+A", "Delete", "F12", "Ctrl+Enter", "Ctrl+5", "Ctrl+Left"] {
            assert_eq!(editor(fine), Verdict::Fine, "{fine}");
        }
        for refused in [
            "Esc",
            "Enter",
            "Shift+Enter",
            "Space",
            "Left",
            "Shift+Left",
            "5",
            "Shift+5",
            "Num5",
            "Alt+Space",
            "PrintScreen",
            "Shift+PrintScreen",
        ] {
            assert!(matches!(editor(refused), Verdict::Refuse(_)), "{refused}");
        }
    }
}
