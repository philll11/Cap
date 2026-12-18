//! The Preferences window, with the field that records a new shortcut.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};

use cap_core::{
    action::{Action, Scope, Tool},
    settings::Settings,
    shortcut::{Shortcut, Verdict, check, is_modifier, vk},
};
use slint::{
    CloseRequestResponse, ComponentHandle, Model, ModelRc, SharedString, Timer, VecModel,
    winit_030::{
        EventResult, WinitWindowAccessor,
        winit::event::{ElementState, KeyEvent, WindowEvent},
    },
};

use crate::{
    PreferencesWindow as Ui, ShortcutRow,
    app::{App, app},
    autostart, dialogs,
    hotkeys::Trouble,
    keys, windowing,
};

/// Logical size at the normal text size.
const SIZE: (f32, f32) = (640.0, 640.0);
/// Nothing arrives when another program takes the keys, so after this long the window says so.
const SILENCE: Duration = Duration::from_secs(4);
const NO_KEY: &str = "Nothing happening? Another app may be using those keys.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    General,
    Shortcuts,
}

/// What a row says about its shortcut, until the next change.
struct Note {
    row: usize,
    text: String,
    is_error: bool,
    offer: Option<Offer>,
}

/// What the button next to a note does.
#[derive(Clone, Copy)]
enum Offer {
    /// Takes the keys away from another action.
    UseHere(Shortcut, Action),
    TryAgain(Shortcut),
}

pub struct Preferences {
    ui: Ui,
    actions: Vec<Action>,
    rows: Rc<VecModel<ShortcutRow>>,
    /// The row that waits for new keys.
    recording: Cell<Option<usize>>,
    held: RefCell<String>,
    note: RefCell<Option<Note>>,
    silence: Timer,
}

impl Preferences {
    pub fn open(tab: Tab) -> Result<Rc<Self>, slint::PlatformError> {
        let ui = Ui::new()?;
        let text_size = windowing::text_size();
        ui.set_text_size(text_size);
        // The fields grow with the text, and the list scrolls when it gets too long for the screen.
        let size = windowing::fitting((SIZE.0 + 20.0 * (text_size - windowing::TEXT), SIZE.1));
        ui.window().set_size(slint::LogicalSize::new(size.0, size.1));
        let rows = Rc::new(VecModel::default());
        ui.set_rows(rows.clone().into());
        let window = Rc::new(Self {
            ui,
            actions: Action::all().collect(),
            rows,
            recording: Cell::new(None),
            held: RefCell::default(),
            note: RefCell::default(),
            silence: Timer::default(),
        });
        window.connect();
        window.refresh();
        window.show(tab);
        windowing::show_centred(window.ui.window(), size)?;
        Ok(window)
    }

    /// Switches to a tab and brings the window to the front.
    pub fn show(&self, tab: Tab) {
        self.ui.set_tab(tab as i32);
        windowing::bring_to_front(self.ui.window());
    }

    pub fn close(&self) {
        let _ = self.ui.hide();
    }

    fn connect(self: &Rc<Self>) {
        macro_rules! on {
            ($register:ident, |$window:ident, $app:ident $(, $argument:ident)*| $body:expr) => {{
                let me = Rc::downgrade(self);
                self.ui.$register(move |$($argument),*| {
                    if let (Some($window), Some($app)) = (me.upgrade(), app()) {
                        $body;
                        $window.refresh();
                    }
                });
            }};
        }
        on!(on_change_start, |window, _app, on| {
            let failed = autostart::set(on).is_err();
            window.general_error(failed, "Windows did not accept the change.");
        });
        on!(on_change_after_capture, |_window, app, open_editor, copy, save| {
            app.change_settings(|s| {
                let after = &mut s.after_capture;
                (after.open_editor, after.copy, after.save) = (open_editor, copy, save);
            });
        });
        on!(on_choose_folder, |window, app| {
            window.general_error(false, "");
            dialogs::choose_folder(windowing::handle(window.ui.window()), app.screenshots_folder(), |app, chosen| {
                if let Ok(Some(folder)) = &chosen {
                    app.change_settings(|s| s.folder = Some(folder.clone()));
                    app.refresh_windows();
                }
                if let Some(preferences) = app.preferences() {
                    preferences.general_error(chosen.is_err(), dialogs::FAILED);
                }
            });
        });
        on!(on_reset_folder, |window, app| {
            window.general_error(false, "");
            app.change_settings(|s| s.folder = None);
        });
        on!(on_open_folder, |_window, app| {
            app.open_folder(|app, opened| {
                if let Some(preferences) = app.preferences() {
                    preferences.general_error(!opened, "The folder could not be opened.");
                }
            });
        });
        on!(on_give_back, |window, app| {
            let failed = app.give_print_screen_back().is_err();
            window.general_error(failed, "Windows did not accept the change.");
        });
        on!(on_start_recording, |window, app, row| window.start_recording(&app, row as usize));
        on!(on_stop_recording, |window, app| window.stop_recording(&app));
        on!(on_reset_row, |window, app, row| window.reset(&app, row as usize));
        on!(on_remove_row, |window, app, row| {
            window.stop_recording(&app);
            window.save(&app, row as usize, None);
        });
        on!(on_accept_offer, |window, app, row| window.accept_offer(&app, row as usize));
        on!(on_dismiss, |window, _app, _row| window.note.replace(None));
        on!(on_reset_all, |window, app| {
            window.stop_recording(&app);
            window.note.replace(None);
            app.change_settings(|s| s.shortcuts.reset_all());
            app.apply_shortcuts();
        });
        on!(on_take_key, |window, app| {
            window.stop_recording(&app);
            app.take_print_screen();
        });

        self.ui.window().on_close_requested({
            let me = Rc::downgrade(self);
            move || {
                if let (Some(window), Some(app)) = (me.upgrade(), app()) {
                    window.stop_recording(&app);
                    app.forget_preferences();
                }
                CloseRequestResponse::HideWindow
            }
        });
        self.ui.window().on_winit_window_event({
            let me = Rc::downgrade(self);
            move |_, event| me.upgrade().map_or(EventResult::Propagate, |window| window.event(event))
        });
    }

    fn event(&self, event: &WindowEvent) -> EventResult {
        let Some(app) = app() else { return EventResult::Propagate };
        match event {
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
                if let Some(row) = self.recording.get() {
                    let result = self.key(&app, row, event);
                    self.refresh();
                    return result;
                }
                let is_escape = keys::pressed(event) == Some(Shortcut::plain(vk::ESCAPE));
                let is_press = event.state == ElementState::Pressed && !event.repeat;
                if is_escape && is_press && !self.ui.get_asks_to_reset() {
                    app.forget_preferences();
                    return EventResult::PreventDefault;
                }
            }
            WindowEvent::Focused(true) => {
                // The person may have closed the program that had the shortcut, or changed the setting of Windows.
                app.check_shortcuts();
                self.refresh();
            }
            WindowEvent::Focused(false) => {
                self.stop_recording(&app);
                self.refresh();
            }
            _ => {}
        }
        EventResult::Propagate
    }

    // Showing the settings

    pub fn refresh(&self) {
        let Some(app) = app() else { return };
        let settings = app.settings();
        let ui = &self.ui;
        ui.set_starts_at_sign_in(autostart::is_on());
        ui.set_opens_editor(settings.after_capture.open_editor);
        ui.set_copies(settings.after_capture.copy);
        ui.set_saves(settings.after_capture.save);
        ui.set_folder(app.screenshots_folder().display().to_string().into());
        ui.set_has_own_folder(settings.folder.is_some());
        ui.set_took_print_screen(settings.took_print_screen);
        ui.set_key_owner(app.key_owner());
        ui.set_key_owner_keys("Print Screen".into());
        for (index, action) in self.actions.iter().enumerate() {
            let row = self.row(index, *action, &settings, &app);
            match self.rows.row_data(index) {
                Some(shown) if same(&shown, &row) => {}
                Some(_) => self.rows.set_row_data(index, row),
                None => self.rows.push(row),
            }
        }
    }

    fn row(&self, index: usize, action: Action, settings: &Settings, app: &App) -> ShortcutRow {
        let shortcut = settings.shortcuts.get(action);
        let is_recording = self.recording.get() == Some(index);
        let (heading, heading_note) = heading(action);
        let note = self.note.borrow();
        let note = note.as_ref().filter(|n| n.row == index);
        let trouble = shortcut.and_then(|s| app.trouble(action).map(|trouble| explain(trouble, &s)));
        let (message, is_error, offer) = match (note, trouble) {
            (Some(note), _) => (note.text.clone(), note.is_error, note.offer),
            (None, Some(text)) if !is_recording => (text, true, shortcut.map(Offer::TryAgain)),
            _ => (String::new(), false, None),
        };
        let default = action.default_shortcut().map_or_else(|| "none".to_owned(), |s| keys::label(&s));
        ShortcutRow {
            heading: heading.into(),
            heading_note: heading_note.into(),
            name: action.name().into(),
            caps: caps(shortcut),
            is_recording,
            held: if is_recording { self.held.borrow().as_str().into() } else { SharedString::default() },
            can_reset: !settings.shortcuts.is_default(action),
            reset_tip: format!("Reset to {default}").into(),
            can_remove: shortcut.is_some(),
            message: message.into(),
            is_error,
            offer: match offer {
                Some(Offer::UseHere(..)) => "Use it here".into(),
                Some(Offer::TryAgain(_)) => "Try again".into(),
                None => SharedString::default(),
            },
            can_dismiss: matches!(offer, Some(Offer::UseHere(..))),
        }
    }

    fn general_error(&self, failed: bool, text: &str) {
        self.ui.set_general_error(if failed { text.into() } else { SharedString::default() });
    }

    // Recording

    fn start_recording(self: &Rc<Self>, app: &App, row: usize) {
        self.note.replace(None);
        self.held.borrow_mut().clear();
        self.recording.set(Some(row));
        app.record_shortcut();
        let me: Weak<Self> = Rc::downgrade(self);
        self.silence.start(slint::TimerMode::SingleShot, SILENCE, move || {
            if let Some(window) = me.upgrade()
                && let Some(row) = window.recording.get()
                && window.note.borrow().is_none()
            {
                window.tell(row, NO_KEY, false, None);
                window.refresh();
            }
        });
    }

    fn stop_recording(&self, app: &App) {
        if self.recording.take().is_some() {
            self.note.replace(None);
            self.silence.stop();
            app.stop_recording();
        }
    }

    fn key(&self, app: &App, row: usize, event: &KeyEvent) -> EventResult {
        let Some(shortcut) = keys::pressed(event) else { return EventResult::Propagate };
        if is_modifier(shortcut.key) {
            self.held.replace(held(&shortcut));
            return EventResult::PreventDefault;
        }
        let is_down = event.state == ElementState::Pressed;
        // Windows reports only the release of Print Screen.
        if (!is_down && shortcut.key != vk::PRINT_SCREEN) || event.repeat {
            return EventResult::PreventDefault;
        }
        self.silence.stop();
        let is_plain = shortcut == Shortcut::plain(shortcut.key);
        match shortcut.key {
            vk::ESCAPE if is_plain => self.stop_recording(app),
            // Leaves the field, so that the keyboard never gets stuck in it.
            vk::TAB if !shortcut.ctrl && !shortcut.alt => {
                self.stop_recording(app);
                return EventResult::Propagate;
            }
            vk::BACKSPACE if is_plain => {
                self.stop_recording(app);
                self.save(app, row, None);
            }
            _ if keys::windows_key_is_held() => {
                self.tell(row, "Windows uses shortcuts with this key. Choose another.", true, None);
            }
            _ => self.propose(app, row, shortcut),
        }
        EventResult::PreventDefault
    }

    /// Print Screen was pressed while a row waits for new keys.
    pub fn recorded(&self, shortcut: Shortcut) {
        if let (Some(row), Some(app)) = (self.recording.get(), app()) {
            self.silence.stop();
            self.propose(&app, row, shortcut);
            self.refresh();
        }
    }

    // Changing a shortcut

    /// Uses new keys for a row, unless something speaks against it.
    fn propose(&self, app: &App, row: usize, shortcut: Shortcut) {
        let action = self.actions[row];
        self.note.replace(None);
        if let Verdict::Refuse(reason) = check(shortcut, action.scope()) {
            // The row keeps waiting, so the next try needs no click.
            return self.tell(row, reason, true, None);
        }
        self.stop_recording(app);
        match app.settings().shortcuts.conflict(action, shortcut) {
            Some(other) => {
                let text = format!("{} is already used by {}.", keys::label(&shortcut), other.name());
                self.tell(row, text, true, Some(Offer::UseHere(shortcut, other)));
            }
            None => self.save(app, row, Some(shortcut)),
        }
    }

    fn reset(&self, app: &App, row: usize) {
        self.stop_recording(app);
        match self.actions[row].default_shortcut() {
            Some(shortcut) => self.propose(app, row, shortcut),
            None => self.save(app, row, None),
        }
    }

    fn accept_offer(&self, app: &App, row: usize) {
        self.stop_recording(app);
        let offer = self.note.borrow().as_ref().filter(|n| n.row == row).and_then(|n| n.offer);
        match offer {
            Some(Offer::UseHere(shortcut, other)) => self.store(app, row, Some(shortcut), Some(other)),
            Some(Offer::TryAgain(shortcut)) => self.save(app, row, Some(shortcut)),
            // The shortcut from the settings did not work, and the row itself offered to try again.
            None => app.apply_shortcuts(),
        }
    }

    fn save(&self, app: &App, row: usize, shortcut: Option<Shortcut>) {
        self.store(app, row, shortcut, None);
    }

    /// Stores the keys, taking them from `other`, and starts using them. Keys that another program holds leave
    /// everything as it is.
    fn store(&self, app: &App, row: usize, shortcut: Option<Shortcut>, other: Option<Action>) {
        let action = self.actions[row];
        self.note.replace(None);
        let is_new = app.settings().shortcuts.get(action) != shortcut;
        if let Some(shortcut) = shortcut.filter(|_| is_new && action.scope() == Scope::Global)
            && let Err(trouble) = app.try_shortcut(&shortcut)
        {
            let offer = other.map_or(Offer::TryAgain(shortcut), |other| Offer::UseHere(shortcut, other));
            self.tell(row, explain(trouble, &shortcut), true, Some(offer));
            return app.apply_shortcuts();
        }
        app.change_settings(|s| {
            if let Some(other) = other {
                s.shortcuts.set(other, None);
            }
            s.shortcuts.set(action, shortcut);
        });
        app.apply_shortcuts();
        if let Some(Verdict::Warn(text)) = shortcut.map(|s| check(s, action.scope())) {
            self.tell(row, text, false, None);
        }
    }

    fn tell(&self, row: usize, text: impl Into<String>, is_error: bool, offer: Option<Offer>) {
        self.note.replace(Some(Note { row, text: text.into(), is_error, offer }));
    }
}

/// Why a shortcut does not work, and what to do about it.
pub fn explain(trouble: Trouble, shortcut: &Shortcut) -> String {
    let keys = keys::label(shortcut);
    match trouble {
        Trouble::Taken => format!("Another app is using {keys}. Close that app or choose another shortcut."),
        Trouble::Refused => format!("Windows did not accept {keys}. Choose another shortcut."),
    }
}

/// The title above the first action of each group.
fn heading(action: Action) -> (&'static str, &'static str) {
    match action {
        Action::Capture => {
            ("Capture", "These work in every app. Print Screen can fail while an administrator window is in front.")
        }
        Action::Tool(Tool::Select) => ("Tools", "These work in the editor."),
        Action::CopyAndClose => ("Editor", "These work in the editor."),
        _ => ("", ""),
    }
}

fn caps(shortcut: Option<Shortcut>) -> ModelRc<SharedString> {
    let caps = shortcut.map(|s| keys::caps(&s)).unwrap_or_default();
    ModelRc::new(VecModel::from(caps.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

/// The modifiers that are down, for example `Ctrl + Shift + ...`.
fn held(shortcut: &Shortcut) -> String {
    let names = [(shortcut.ctrl, "Ctrl"), (shortcut.alt, "Alt"), (shortcut.shift, "Shift")];
    let held: Vec<_> = names.into_iter().filter(|(held, _)| *held).map(|(_, name)| name).collect();
    if held.is_empty() { String::new() } else { format!("{} + ...", held.join(" + ")) }
}

/// Lists are compared by what is in them, not by which list they are.
fn same(a: &ShortcutRow, b: &ShortcutRow) -> bool {
    a.caps.iter().eq(b.caps.iter()) && ShortcutRow { caps: b.caps.clone(), ..a.clone() } == *b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_group_has_one_title_at_its_first_action() {
        let actions: Vec<_> = Action::all().collect();
        let titled: Vec<_> = actions.iter().filter(|a| !heading(**a).0.is_empty()).collect();
        assert_eq!(titled.len(), 3);
        assert_eq!(*titled[0], actions[0]);
        let first_command = actions.iter().find(|a| a.scope() == Scope::Editor && !matches!(a, Action::Tool(_)));
        assert_eq!(first_command, Some(titled[2]));
    }

    #[test]
    fn modifiers_appear_while_they_are_held() {
        let both = Shortcut { ctrl: true, shift: true, ..Shortcut::plain(vk::SHIFT) };
        assert_eq!(held(&both), "Ctrl + Shift + ...");
        assert_eq!(held(&Shortcut::plain(vk::SHIFT)), "");
    }
}
