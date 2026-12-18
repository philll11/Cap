//! Shortcuts that work in every program, through `RegisterHotKey`.
//!
//! There is no keyboard hook: a hook sees every key that is pressed, and security software distrusts that.

use cap_core::{
    action::Action,
    settings::Shortcuts,
    shortcut::{Shortcut, vk},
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

/// Ids of the combinations with Print Screen while a new shortcut is being chosen.
const RECORDER: i32 = 100;
/// Id that is only used to find out whether a shortcut is free.
const TRIAL: i32 = 200;

/// The shortcuts that are registered for one window.
pub struct Hotkeys {
    window: HWND,
    active: Vec<(i32, Action)>,
    recorder: Vec<(i32, Shortcut)>,
    is_recording: bool,
    trouble: Vec<(Action, Trouble)>,
}

impl Hotkeys {
    /// `window` receives `WM_HOTKEY`. It must belong to the current thread.
    pub fn new(window: HWND) -> Self {
        Self { window, active: Vec::new(), recorder: Vec::new(), is_recording: false, trouble: Vec::new() }
    }

    /// Registers the shortcuts of every action that works in all programs. Call it again after a change.
    pub fn apply(&mut self, shortcuts: &Shortcuts) {
        self.release();
        self.trouble.clear();
        self.take(shortcuts, |_| true);
    }

    /// Tries the shortcuts again that did not work. Returns whether one of them works now.
    pub fn retry(&mut self, shortcuts: &Shortcuts) -> bool {
        if self.is_recording {
            return false;
        }
        let (before, waiting) = (self.active.len(), std::mem::take(&mut self.trouble));
        self.take(shortcuts, |action| waiting.iter().any(|(a, _)| *a == action));
        self.active.len() > before
    }

    fn take(&mut self, shortcuts: &Shortcuts, wanted: impl Fn(Action) -> bool) {
        for (id, action) in (1..).zip(Action::CAPTURES).filter(|(_, action)| wanted(*action)) {
            let Some(shortcut) = shortcuts.get(action) else { continue };
            match register(self.window, id, &shortcut) {
                Ok(()) => self.active.push((id, action)),
                Err(trouble) => self.trouble.push((action, trouble)),
            }
        }
    }

    /// Lets every key through while the person is choosing a new shortcut, except for Print Screen.
    ///
    /// Windows does not tell a window when Print Screen goes down, so that key has to arrive as a shortcut.
    pub fn record(&mut self) {
        self.release();
        self.is_recording = true;
        for bits in 0..8 {
            let shortcut = Shortcut {
                ctrl: bits & 1 != 0,
                alt: bits & 2 != 0,
                shift: bits & 4 != 0,
                ..Shortcut::plain(vk::PRINT_SCREEN)
            };
            if register(self.window, RECORDER + bits, &shortcut).is_ok() {
                self.recorder.push((RECORDER + bits, shortcut));
            }
        }
    }

    pub fn is_recording(&self) -> bool {
        self.is_recording
    }

    pub fn stop_recording(&mut self) {
        self.release();
        self.is_recording = false;
    }

    /// The combination behind the id in a `WM_HOTKEY` message, while recording.
    pub fn recorded(&self, id: i32) -> Option<Shortcut> {
        self.recorder.iter().find(|(i, _)| *i == id).map(|(_, shortcut)| *shortcut)
    }

    /// Finds out whether Windows would give out a shortcut. Call `apply` afterwards.
    pub fn try_shortcut(&mut self, shortcut: &Shortcut) -> Result<(), Trouble> {
        self.release();
        register(self.window, TRIAL, shortcut)?;
        // SAFETY: the shortcut was registered just now, for this window.
        let _ = unsafe { UnregisterHotKey(Some(self.window), TRIAL) };
        Ok(())
    }

    /// Gives all shortcuts back to Windows.
    fn release(&mut self) {
        let recorder = self.recorder.drain(..).map(|(id, _)| id);
        for id in self.active.drain(..).map(|(id, _)| id).chain(recorder) {
            // SAFETY: this thread registered the shortcut for this window.
            let _ = unsafe { UnregisterHotKey(Some(self.window), id) };
        }
    }

    /// The action behind the id in a `WM_HOTKEY` message.
    pub fn action(&self, id: i32) -> Option<Action> {
        self.active.iter().find(|(i, _)| *i == id).map(|(_, action)| *action)
    }

    /// As it was at the last `apply` or `retry`.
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
    unsafe { RegisterHotKey(Some(window), id, modifiers, u32::from(shortcut.watched_key())) }.map_err(|error| {
        if error.code() == ERROR_HOTKEY_ALREADY_REGISTERED.to_hresult() { Trouble::Taken } else { Trouble::Refused }
    })
}
