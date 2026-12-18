//! The window of the first run, and the About window.

use std::{path::Path, rc::Rc};

use cap_core::action::Action;
use slint::{
    CloseRequestResponse, ComponentHandle, PlatformError,
    winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent},
};

use crate::{
    AboutLink, AboutWindow, WelcomeWindow,
    app::app,
    autostart, folders, identity,
    preferences::{Tab, explain},
    windowing,
};

/// Logical sizes, to place a window before it knows its own.
const WELCOME: (f32, f32) = (480.0, 260.0);
const ABOUT: (f32, f32) = (440.0, 320.0);

pub struct Welcome(WelcomeWindow);

impl Welcome {
    pub fn open() -> Result<Rc<Self>, PlatformError> {
        let ui = WelcomeWindow::new()?;
        ui.set_text_size(windowing::text_size());
        let (width, height) = windowing::fitting((f32::MAX, f32::MAX));
        ui.set_most_width(width);
        ui.set_most_height(height);
        ui.on_done(|starts_at_sign_in| {
            let Some(app) = app() else { return };
            if let Err(error) = autostart::set(starts_at_sign_in) {
                tracing::error!(%error, "cannot change the start at sign-in");
            }
            app.change_settings(|s| s.welcomed = true);
            app.forget_welcome();
        });
        ui.on_dismissed(|| app().into_iter().for_each(|app| app.forget_welcome()));
        ui.on_take_key(|| app().into_iter().for_each(|app| app.take_print_screen()));
        ui.on_open_preferences(|| app().into_iter().for_each(|app| app.open_preferences(Tab::Shortcuts)));
        ui.window().on_close_requested(|| {
            app().into_iter().for_each(|app| app.forget_welcome());
            CloseRequestResponse::HideWindow
        });
        ui.window().on_winit_window_event(|_, event| {
            if let (WindowEvent::Focused(true), Some(app)) = (event, app()) {
                // The person may have closed the program that had the shortcut, or changed the setting of Windows.
                app.check_shortcuts();
            }
            EventResult::Propagate
        });
        let welcome = Rc::new(Self(ui));
        welcome.refresh();
        windowing::show_centred(welcome.0.window(), grown(WELCOME))?;
        Ok(welcome)
    }

    pub fn refresh(&self) {
        let Some(app) = app() else { return };
        let shortcut = app.settings().shortcuts.get(Action::Capture);
        let problem = shortcut.and_then(|s| app.trouble(Action::Capture).map(|trouble| explain(trouble, &s)));
        self.0.set_keys(app.working_keys(Action::Capture).unwrap_or_default().into());
        self.0.set_problem(problem.unwrap_or_default().into());
        self.0.set_key_owner(app.key_owner());
    }

    pub fn close(&self) {
        let _ = self.0.hide();
    }
}

pub struct About(AboutWindow);

impl About {
    pub fn open() -> Result<Rc<Self>, PlatformError> {
        let ui = AboutWindow::new()?;
        ui.set_text_size(windowing::text_size());
        ui.set_version(identity::VERSION.into());
        ui.on_open(|link| {
            let opened = match link {
                AboutLink::Source => folders::open(Path::new(identity::REPOSITORY)),
                AboutLink::Releases => folders::open(Path::new(&format!("{}/releases", identity::REPOSITORY))),
                AboutLink::Notices => folders::open(&notices()),
            };
            if let Err(error) = opened {
                tracing::error!(%error, "cannot open the link");
            }
        });
        ui.on_dismissed(|| app().into_iter().for_each(|app| app.forget_about()));
        ui.window().on_close_requested(|| {
            app().into_iter().for_each(|app| app.forget_about());
            CloseRequestResponse::HideWindow
        });
        windowing::show_centred(ui.window(), grown(ABOUT))?;
        Ok(Rc::new(Self(ui)))
    }

    pub fn bring_to_front(&self) {
        windowing::bring_to_front(self.0.window());
    }

    pub fn close(&self) {
        let _ = self.0.hide();
    }
}

/// The size of a window whose width follows the text size.
fn grown((width, height): (f32, f32)) -> (f32, f32) {
    let more = windowing::text_size() - windowing::TEXT;
    (width + 30.0 * more, height + 10.0 * more)
}

/// The licences of everything inside the program: the file next to it, or the project page without one.
fn notices() -> std::path::PathBuf {
    let file = std::env::current_exe().ok().map(|exe| exe.with_file_name(identity::NOTICES));
    file.filter(|file| file.exists()).unwrap_or_else(|| identity::REPOSITORY.into())
}
