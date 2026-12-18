//! Shortcuts that work in every program, through `RegisterHotKey`.
//!
//! There is no keyboard hook: a hook sees every key that is pressed, and security software distrusts that.

use cap_core::{
    action::{Action, Scope},
    settings::Shortcuts,
    shortcut::Shortcut,
};
use windows::Win32::{
    Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, HWND},
    UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
    },
};

/// Why a shortcut does not work at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Another program has it.
    Taken,
    Refused,
}

/// The shortcuts that are registered for one window.
pub struct Hotkeys {
    window: HWND,
    active: Vec<(i32, Action)>,
    trouble: Vec<(Action, Trouble)>,
}

impl Hotkeys {
    /// `window` receives `WM_HOTKEY`. It must belong to the current thread.
    pub fn new(window: HWND) -> Self {
        Self { window, active: Vec::new(), trouble: Vec::new() }
    }

    /// Registers the shortcuts of every action that works in all programs. Call it again after a change.
    pub fn apply(&mut self, shortcuts: &Shortcuts) {
        self.release();
        let global = Action::all().filter(|a| a.scope() == Scope::Global);
        for (index, action) in global.enumerate() {
            let Some(shortcut) = shortcuts.get(action) else { continue };
            let id = index as i32 + 1;
            match register(self.window, id, &shortcut) {
                Ok(()) => self.active.push((id, action)),
                Err(trouble) => self.trouble.push((action, trouble)),
            }
        }
    }

    /// Gives all shortcuts back to Windows, for example while the person is choosing new ones.
    pub fn release(&mut self) {
        for (id, _) in self.active.drain(..) {
            // SAFETY: this thread registered the shortcut for this window.
            let _ = unsafe { UnregisterHotKey(Some(self.window), id) };
        }
        self.trouble.clear();
    }

    /// The action behind the id in a `WM_HOTKEY` message.
    pub fn action(&self, id: i32) -> Option<Action> {
        self.active.iter().find(|(i, _)| *i == id).map(|(_, action)| *action)
    }

    pub fn trouble(&self, action: Action) -> Option<Trouble> {
        self.trouble.iter().find(|(a, _)| *a == action).map(|(_, t)| *t)
    }

    pub fn has_trouble(&self) -> bool {
        !self.trouble.is_empty()
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.release();
    }
}

/// Registers one shortcut under `id`, which must be free.
pub fn register(window: HWND, id: i32, shortcut: &Shortcut) -> Result<(), Trouble> {
    let mut modifiers: HOT_KEY_MODIFIERS = MOD_NOREPEAT;
    for (held, flag) in [(shortcut.ctrl, MOD_CONTROL), (shortcut.alt, MOD_ALT), (shortcut.shift, MOD_SHIFT)] {
        if held {
            modifiers |= flag;
        }
    }
    // SAFETY: `window` belongs to this thread.
    unsafe { RegisterHotKey(Some(window), id, modifiers, u32::from(shortcut.key)) }.map_err(|error| {
        if error.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() { Trouble::Taken } else { Trouble::Refused }
    })
}
