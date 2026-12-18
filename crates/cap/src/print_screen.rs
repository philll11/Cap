//! The Windows setting that opens the Snipping Tool with the Print Screen key.

use windows_registry::{CURRENT_USER, LOCAL_MACHINE, Result};

const KEYBOARD: &str = r"Control Panel\Keyboard";
const SETTING: &str = "PrintScreenKeyForSnippingEnabled";
const VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const WINDOWS_11: u32 = 22000;

/// Whether Windows keeps the key. A program can register it all the same, but then does not always receive it.
pub fn windows_has_it() -> bool {
    let setting = CURRENT_USER.open(KEYBOARD).and_then(|key| key.get_u32(SETTING)).ok();
    let build = LOCAL_MACHINE.open(VERSION).and_then(|key| key.get_string("CurrentBuildNumber"));
    is_on(setting, build.ok().and_then(|b| b.parse().ok()).unwrap_or(WINDOWS_11))
}

/// Without a setting, Windows 11 keeps the key and Windows 10 does not.
fn is_on(setting: Option<u32>, build: u32) -> bool {
    setting.map_or(build >= WINDOWS_11, |on| on != 0)
}

/// Only call this when the person asked for it.
pub fn set_windows_has_it(on: bool) -> Result<()> {
    CURRENT_USER.create(KEYBOARD)?.set_u32(SETTING, u32::from(on))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_setting_means_the_default_of_the_windows_version() {
        assert!(is_on(None, 26100));
        assert!(!is_on(None, 19045));
        assert!(!is_on(Some(0), 26100));
        assert!(is_on(Some(1), 19045));
    }
}
