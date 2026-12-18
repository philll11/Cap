//! The running program: it listens for shortcuts, takes captures and passes them on.

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use cap_core::{
    action::Action,
    filename,
    settings::{Loaded, Settings},
    shortcut::{Shortcut, vk},
};
use slint::{Timer, TimerMode};
use windows::{
    Win32::System::Recovery::{RESTART_NO_CRASH, RESTART_NO_HANG, RESTART_NO_REBOOT, RegisterApplicationRestart},
    core::{Error, Result, w},
};
use windows_canvas::is_device_lost;

use crate::{
    KeyOwner, Tray, autostart,
    capture::{self, Frozen, Picture},
    clipboard::{self, Failure},
    editor::{EditorWindow, Message},
    folders::{self, Folders},
    host::{Event, Host},
    hotkeys::{Hotkeys, Trouble},
    instance, keys,
    launch::{Command, Launch},
    notice::{Notice, Notices, Offer, thumbnail},
    overlay, png,
    preferences::{Preferences, Tab, explain},
    print_screen,
    render::Renderer,
    saving::{SavedFile, reason},
    tray,
    welcome::{About, Welcome},
    windowing,
    worker::Worker,
};

/// Another program can hold a shortcut for a moment while Windows starts.
const RETRIES: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(5)];
/// When to look once more whether the taskbar has the icon. It can be busy for longer than it takes to sign in.
const SLOW_TASKBAR: Duration = Duration::from_secs(60);
/// How often to try a shortcut that another program holds. Windows does not tell when it becomes free.
const NEXT_TRY: Duration = Duration::from_secs(5);
/// The chosen row of the menu fades out, and must not be in the picture. Windows shows it for about a third of a
/// second after the click.
const TRAY_FADE: Duration = Duration::from_millis(500);
/// How often to look whether the list of hidden icons has closed, how long that may take, and how long the list
/// gets to fade out.
const LIST_CHECK: Duration = Duration::from_millis(25);
const LIST_CLOSES: Duration = Duration::from_secs(2);
const LIST_FADE: Duration = Duration::from_millis(200);
/// How long saves may go on when the program has to stop. Windows ends a program that takes five seconds.
const LAST_SAVES: Duration = Duration::from_secs(4);
/// How long nothing has to be captured or closed before the program gives memory back.
const IDLE: Duration = Duration::from_secs(3);

/// Two presses of one shortcut closer together than this, in milliseconds, come from a worn key and not from a person.
const BOUNCE: u32 = 60;

const PRINT_SCREEN: Shortcut = Shortcut::plain(vk::PRINT_SCREEN);

/// One screenshot, as it was taken.
#[derive(Clone)]
pub struct Capture {
    pub picture: Arc<Picture>,
    pub file: SavedFile,
}

pub struct App {
    settings: RefCell<Settings>,
    /// Off when the file exists but cannot be read, because saving could destroy good settings.
    keeps_settings: bool,
    /// The last attempt to save the settings failed.
    settings_failed: Cell<bool>,
    folders: Folders,
    renderer: RefCell<Rc<Renderer>>,
    hotkeys: RefCell<Hotkeys>,
    tray: Tray,
    notices: Notices,
    host: Host,
    /// Fills the clipboard and writes the settings.
    worker: Worker,
    /// Writes screenshots. A slow folder must not hold up the next copy.
    files: Worker,
    /// The name under which other copies of the program find this one.
    instance: String,
    editors: RefCell<Vec<Rc<EditorWindow>>>,
    last_editor: Cell<u64>,
    /// The last editor that opened.
    last_opened: Cell<u64>,
    /// How copying and saving went, for an editor that is about to open.
    early: RefCell<Option<(u64, Outcome)>>,
    preferences: RefCell<Option<Rc<Preferences>>>,
    welcome: RefCell<Option<Rc<Welcome>>>,
    about: RefCell<Option<Rc<About>>>,
    /// When a shortcut was last pressed, and which one.
    last_press: Cell<Option<(i32, u32)>>,
    /// How far taking Print Screen from the Snipping Tool has come.
    key_test: Cell<Option<KeyOwner>>,
    /// Quit was chosen, and goes on as soon as the last editor has closed.
    is_quitting: Cell<bool>,
    idle: Timer,
    /// Runs as long as a shortcut does not work.
    retry: Timer,
}

thread_local!(static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) });

/// The running program, unless it is starting or stopping.
pub fn app() -> Option<Rc<App>> {
    APP.with_borrow(Clone::clone)
}

/// Runs `f` once Windows and Slint are done with what they are doing now.
///
/// Slint cannot create or close windows from inside a window procedure.
pub fn later(f: impl FnOnce() + 'static) {
    Timer::single_shot(Duration::ZERO, f);
    wake();
}

/// Wakes the event loop, which otherwise looks at new timers only after the next event.
fn wake() {
    let _ = slint::invoke_from_event_loop(|| {});
}

/// Runs the program until the person quits it.
pub fn run(launch: &Launch, instance: &str) -> std::result::Result<(), Box<dyn std::error::Error>> {
    windowing::start()?;
    let folders = Folders::new(launch.data_dir.as_deref())?;
    crate::report::start(&folders.logs);
    let app = Rc::new(App::new(folders, instance)?);
    APP.set(Some(app.clone()));
    app.start(launch);
    if launch.data_dir.is_none() {
        start_again_after_an_upgrade();
    }
    let result = slint::run_event_loop_until_quit();
    // These windows use what the program is about to let go of.
    overlay::cancel();
    app.notices.hide();
    app.host.stop_listening();
    app.finish_work(None);
    APP.set(None);
    Ok(result?)
}

/// Puts back what the program changed in Windows. The uninstaller asks for it.
pub fn undo_windows_changes(launch: &Launch) {
    let Ok(folders) = Folders::new(launch.data_dir.as_deref()) else { return };
    let (Loaded::Fine(mut settings) | Loaded::Damaged { mut settings, .. }) = Settings::load(&folders.settings) else {
        return;
    };
    // Without an answer there is nothing to undo, and no reason to leave a file behind.
    if !settings.welcomed && !settings.took_print_screen {
        return;
    }
    if settings.took_print_screen && print_screen::set_windows_has_it(true).is_ok() {
        settings.took_print_screen = false;
    }
    // The uninstaller also removes the start at sign-in, so the next installation has to ask about both again.
    settings.welcomed = false;
    let _ = settings.save(&folders.settings);
}

/// Asks Windows to start the program again when an installer stopped it to replace it.
fn start_again_after_an_upgrade() {
    let flags = RESTART_NO_CRASH | RESTART_NO_HANG | RESTART_NO_REBOOT;
    // SAFETY: a plain call with a fixed text.
    if let Err(error) = unsafe { RegisterApplicationRestart(w!("--autostart"), flags) } {
        tracing::warn!(%error, "the program will not start again after an upgrade");
    }
}

impl App {
    fn new(folders: Folders, instance: &str) -> std::result::Result<Self, Box<dyn std::error::Error>> {
        let (settings, keeps_settings, problem) = match Settings::load(&folders.settings) {
            Loaded::Fine(settings) => (settings, true, None),
            Loaded::Damaged { settings, kept_as } => {
                let name = kept_as.file_name().unwrap_or_default().to_string_lossy().into_owned();
                (settings, true, Some(format!("Some settings could not be read. The old file was kept as {name}.")))
            }
            Loaded::Unreadable { settings, error } => {
                tracing::error!(%error, "cannot read the settings");
                let text = "The settings could not be read. Changes are lost when Cap closes.";
                (settings, false, Some(text.to_owned()))
            }
        };
        let handle = |event| with(|app| app.handle(event));
        let host = Host::new(instance, handle, || app().is_none_or(|app| app.may_end()))?;
        let app = Self {
            settings: RefCell::new(settings),
            keeps_settings,
            settings_failed: Cell::new(false),
            folders,
            renderer: RefCell::new(Rc::new(Renderer::new()?)),
            hotkeys: RefCell::new(Hotkeys::new(host.window())),
            tray: Tray::new()?,
            notices: Notices::default(),
            host,
            worker: Worker::new("clipboard")?,
            files: Worker::new("files")?,
            instance: instance.to_owned(),
            editors: RefCell::default(),
            last_editor: Cell::new(0),
            last_opened: Cell::new(0),
            early: RefCell::default(),
            preferences: RefCell::default(),
            welcome: RefCell::default(),
            about: RefCell::default(),
            last_press: Cell::new(None),
            key_test: Cell::new(None),
            is_quitting: Cell::new(false),
            idle: Timer::default(),
            retry: Timer::default(),
        };
        if let Some(text) = problem {
            // Not at once: Slint makes the tray icon when the first window opens, and gives up when it has no picture.
            app.complain(&text);
        }
        Ok(app)
    }

    fn start(self: &Rc<Self>, launch: &Launch) {
        self.connect_tray();
        self.apply_shortcuts();
        for pause in RETRIES {
            Timer::single_shot(pause, || with(|app| app.retry_shortcuts()));
            Timer::single_shot(pause, tray::add_if_missing);
        }
        Timer::single_shot(SLOW_TASKBAR, tray::add_if_missing);
        // The entry starts the copy without a folder of its own.
        if launch.data_dir.is_none() {
            autostart::repair(launch.is_by_hand());
        }
        match launch.command {
            Some(command) => later(move || with(|app| app.obey(command))),
            None if launch.autostart => {
                // Says nothing as long as everything works.
                let after_retries = RETRIES[1] + Duration::from_millis(100);
                Timer::single_shot(after_retries, || {
                    with(|app| {
                        app.tell_about_trouble(true);
                    });
                });
            }
            None => later(|| with(|app| app.greet())),
        }
    }

    fn connect_tray(&self) {
        let tray = &self.tray;
        tray.on_capture(|| from_tray(Action::Capture));
        tray.on_capture_window(|| from_tray(Action::CaptureWindow));
        tray.on_capture_screen(|| from_tray(Action::CaptureScreen));
        tray.on_open_folder(|| {
            later(|| {
                with(|app| {
                    app.open_folder(|app, opened| {
                        if !opened {
                            app.complain(&format!("{} could not be opened.", app.screenshots_folder().display()));
                        }
                    });
                });
            });
        });
        tray.on_preferences(|| later(|| with(|app| app.obey(Command::Preferences))));
        tray.on_about(|| later(|| with(|app| app.open_about())));
        tray.on_quit(|| later(|| with(|app| app.obey(Command::Quit))));
    }

    // Settings

    pub fn settings(&self) -> Settings {
        self.settings.borrow().clone()
    }

    /// Changes the settings and writes them to disk.
    pub fn change_settings(&self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings.borrow_mut());
        if !self.keeps_settings {
            return;
        }
        let (settings, path) = (self.settings(), self.folders.settings.clone());
        run_on(
            &self.worker,
            move || settings.save(&path).inspect_err(|error| tracing::error!(%error, "cannot save the settings")),
            |app, saved| {
                // Settings change often, and one message is enough until saving works again.
                let failed_before = app.settings_failed.replace(saved.is_err());
                if saved.is_err() && !failed_before {
                    app.complain("The settings could not be saved. Changes are lost when Cap closes.");
                }
            },
        );
    }

    /// Registers the shortcuts from the settings with Windows. While a new one is being recorded, that has to wait.
    pub fn apply_shortcuts(&self) {
        if self.hotkeys.borrow().is_recording() {
            return;
        }
        let shortcuts = self.settings.borrow().shortcuts.clone();
        self.hotkeys.borrow_mut().apply(&shortcuts);
        for editor in self.editors.borrow().iter() {
            editor.show_shortcuts(&shortcuts);
        }
        self.show_shortcuts();
    }

    /// Shows in the tray and in the open windows which shortcuts work, and keeps trying the others.
    fn show_shortcuts(&self) {
        let has_trouble = self.hotkeys.borrow().has_trouble();
        tray::update(&self.tray, |action| self.working_keys(action), has_trouble);
        self.refresh_windows();
        if has_trouble {
            self.retry.start(TimerMode::Repeated, NEXT_TRY, || with(|app| app.retry_shortcuts()));
            wake();
        } else {
            self.retry.stop();
        }
    }

    /// Lets the person press any keys in Preferences, until `stop_recording`.
    pub fn record_shortcut(&self) {
        self.hotkeys.borrow_mut().record();
    }

    pub fn stop_recording(&self) {
        self.hotkeys.borrow_mut().stop_recording();
        self.apply_shortcuts();
    }

    /// Finds out whether a shortcut is free. Call `apply_shortcuts` afterwards.
    pub fn try_shortcut(&self, shortcut: &Shortcut) -> std::result::Result<(), Trouble> {
        self.hotkeys.borrow_mut().try_shortcut(shortcut)
    }

    /// Why the shortcut of an action does not work, if it does not.
    pub fn trouble(&self, action: Action) -> Option<Trouble> {
        self.hotkeys.borrow().trouble(action)
    }

    /// The keys that start a capture from any program. `None` when there are none, or when they do not reach this one.
    pub fn working_keys(&self, action: Action) -> Option<String> {
        let shortcut = self.settings.borrow().shortcuts.get(action)?;
        // Windows accepts the registration of Print Screen also while it keeps the key.
        let is_lost = shortcut == PRINT_SCREEN && self.key_owner() == KeyOwner::Windows;
        (!is_lost && self.trouble(action).is_none()).then(|| keys::label(&shortcut))
    }

    /// Another program may have let go of a shortcut.
    fn retry_shortcuts(&self) {
        let shortcuts = self.settings.borrow().shortcuts.clone();
        let is_better = self.hotkeys.borrow_mut().retry(&shortcuts);
        if is_better {
            self.show_shortcuts();
        }
    }

    /// Looks again which shortcuts work, after something outside the program may have changed that.
    pub fn check_shortcuts(&self) {
        self.retry_shortcuts();
        self.show_shortcuts();
    }

    // Events

    fn handle(self: &Rc<Self>, event: Event) {
        match event {
            Event::Hotkey(id, at) => self.handle_hotkey(id, at),
            Event::Command(command) => later(move || with(|app| app.obey(command))),
            // Windows also sends this when the scale of the main monitor changes, and then the icon has another size.
            Event::TaskbarCreated => self.check_shortcuts(),
            // Nobody can see what they choose on the lock screen.
            Event::Locked => overlay::cancel(),
            Event::Unlocked => {
                self.check_shortcuts();
                tray::add_if_missing();
            }
            Event::MustStop => {
                self.save_everything();
                let _ = slint::quit_event_loop();
            }
        }
    }

    fn handle_hotkey(self: &Rc<Self>, id: i32, at: u32) {
        let before = self.last_press.replace(Some((id, at)));
        if before.is_some_and(|(last, before)| last == id && at.wrapping_sub(before) < BOUNCE) {
            return;
        }
        let (recorded, action) = {
            let hotkeys = self.hotkeys.borrow();
            (hotkeys.recorded(id), hotkeys.action(id))
        };
        if let Some(shortcut) = recorded {
            let preferences = self.preferences.borrow().clone();
            if let Some(preferences) = preferences {
                preferences.recorded(shortcut);
            }
        } else if let Some(action) = action {
            let is_test = self.key_test.get() == Some(KeyOwner::Testing)
                && self.settings.borrow().shortcuts.get(action) == Some(PRINT_SCREEN);
            if is_test {
                self.key_test.set(Some(KeyOwner::Works));
                self.refresh_windows();
            }
            // In another program, the person wants a picture and not an answer.
            if !is_test || !windowing::is_in_front() {
                self.capture(action);
            }
        }
    }

    fn obey(self: &Rc<Self>, command: Command) {
        match command {
            Command::Capture => self.capture(Action::Capture),
            Command::CaptureWindow => self.capture(Action::CaptureWindow),
            Command::CaptureScreen => self.capture(Action::CaptureScreen),
            Command::Preferences => self.open_preferences(Tab::General),
            Command::Quit => {
                self.is_quitting.set(true);
                self.go_on_quitting();
            }
        }
    }

    // Captures

    /// Starts one of the four captures. Safe to call from a window procedure.
    pub fn capture(self: &Rc<Self>, action: Action) {
        self.keep_running();
        if overlay::is_open() {
            if action == Action::Capture {
                overlay::shortcut_again();
            }
            return;
        }
        let frozen = match Frozen::take() {
            Ok(frozen) => frozen,
            Err(error) => {
                tracing::error!(%error, "cannot copy the screen");
                return self.complain("Windows did not allow a picture of the screen.");
            }
        };
        match action {
            Action::CaptureWindow => self.deliver(frozen.cut(&frozen.focused_choice())),
            Action::CaptureScreen => self.deliver(frozen.cut(&frozen.screen_choice())),
            Action::CaptureAllScreens => self.deliver(frozen.everything()),
            _ => self.choose(frozen),
        }
    }

    fn choose(self: &Rc<Self>, frozen: Frozen) {
        let shortcut = self.settings.borrow().shortcuts.get(Action::Capture);
        let shortcut = shortcut.filter(|_| self.trouble(Action::Capture).is_none());
        let hint = match shortcut.map(|s| keys::label(&s)) {
            Some(keys) => format!("Drag an area, click a window, or press {keys} again for the full screen."),
            None => "Drag an area or click a window.".to_owned(),
        };
        let opens_editor = self.settings.borrow().after_capture.open_editor;
        let mut frozen = Some(frozen);
        let opened = self.draw(|renderer| {
            // A first attempt uses the picture up.
            let frozen = frozen.take().map_or_else(Frozen::take, Ok)?;
            overlay::open(renderer, frozen, &hint, opens_editor, |chosen| {
                let Some(app) = app() else { return };
                if let Some((frozen, choice)) = chosen {
                    app.deliver(frozen.cut(&choice));
                }
                app.free_memory_when_idle();
            })
        });
        if let Err(error) = opened {
            tracing::error!(%error, "cannot show the overlay");
            self.complain("The screen could not be frozen. Try again.");
        }
    }

    /// Does with a new capture what the settings say.
    fn deliver(self: &Rc<Self>, picture: Picture) {
        let after = self.settings.borrow().after_capture.clone();
        let capture = Capture { picture: Arc::new(picture), file: SavedFile::default() };
        let editor = after.open_editor.then(|| self.open_editor(capture.clone()));
        if !after.copy && !after.save {
            return;
        }
        let folder = after.save.then(|| self.screenshots_folder());
        let (owner, files) = (self.clipboard_owner(), self.files.queue());
        self.worker.run(move || {
            let Picture { image, scale, .. } = &*capture.picture;
            let png = png::encode(image, *scale);
            let copied = after.copy.then(|| clipboard::copy(owner, &capture.picture, image, &png, *scale));
            let file = capture.file.clone();
            let report = move |saved| answer(move |app| app.report(capture, Outcome { copied, saved }, editor));
            match folder {
                Some(folder) => {
                    files.run(move || report(Some(file.save_first(&folder, &png).map_err(|e| reason(&e)))));
                }
                None => report(None),
            }
        });
    }

    /// Tells how copying and saving a new capture went, in its editor if it has one.
    fn report(self: &Rc<Self>, capture: Capture, outcome: Outcome, editor: Option<u64>) {
        let Message { text, is_error, .. } = outcome.message();
        if let Some(id) = editor {
            if let Some(editor) = self.editor(id) {
                return editor.delivered(&outcome);
            }
            if id > self.last_opened.get() {
                self.early.replace(Some((id, outcome)));
                return;
            }
            // The editor has closed already, and then only an error still matters.
            if !is_error {
                return;
            }
        }
        let picture = (!is_error).then(|| self.draw(|r| thumbnail(r, &capture.picture.image)).ok()).flatten();
        self.free_memory_when_idle();
        let edit = move || {
            with(|app| {
                let id = app.open_editor(capture);
                app.early.replace(Some((id, outcome)));
            });
        };
        self.notices.show(Notice {
            text,
            is_error,
            picture,
            action: Some(Offer { label: "Edit", act: Box::new(edit) }),
        });
    }

    /// Tells about a problem for which no window is open.
    pub fn complain(&self, text: &str) {
        let text = text.to_owned();
        later(move || with(|app| app.notices.show(Notice { text, is_error: true, ..Notice::default() })));
    }

    // The other windows

    /// Answers a start by hand, after which nothing but a small icon would show that the program runs.
    fn greet(self: &Rc<Self>) {
        if !self.settings.borrow().welcomed {
            return self.open_welcome();
        }
        if self.tell_about_trouble(false) {
            return;
        }
        let text = match self.working_keys(Action::Capture) {
            Some(keys) => format!("Cap is ready. Press {keys} to capture."),
            None => "Cap is ready. Click its icon next to the clock to capture.".to_owned(),
        };
        self.notices.show(Notice { text, ..Notice::default() });
    }

    /// Tells why a shortcut does not work, if one does not. Returns whether a message is open.
    fn tell_about_trouble(&self, at_sign_in: bool) -> bool {
        // A message about damaged settings appears only once, while the others come back at the next start.
        if self.notices.is_open() {
            return true;
        }
        let Settings { shortcuts, took_print_screen, .. } = self.settings();
        // Who left the key with Windows does not need to hear that at every sign-in.
        let is_lost = self.key_owner() == KeyOwner::Windows && (took_print_screen || !at_sign_in);
        let trouble = if is_lost {
            Some("Print Screen opens the Windows Snipping Tool instead of Cap.".to_owned())
        } else {
            Action::CAPTURES.into_iter().find_map(|action| {
                let trouble = self.trouble(action)?;
                Some(explain(trouble, &shortcuts.get(action)?))
            })
        };
        let Some(text) = trouble else { return false };
        let open = || with(|app| app.open_preferences(Tab::Shortcuts));
        let action = Some(Offer { label: "Preferences", act: Box::new(open) });
        self.notices.show(Notice { text, is_error: true, action, ..Notice::default() });
        true
    }

    pub fn open_preferences(&self, tab: Tab) {
        self.keep_running();
        let open = self.preferences.borrow().clone();
        match open {
            Some(preferences) => preferences.show(tab),
            None => match Preferences::open(tab) {
                Ok(preferences) => {
                    self.preferences.replace(Some(preferences));
                }
                Err(error) => tracing::error!(%error, "cannot open Preferences"),
            },
        }
    }

    fn open_welcome(&self) {
        match Welcome::open() {
            Ok(welcome) => {
                self.welcome.replace(Some(welcome));
            }
            Err(error) => tracing::error!(%error, "cannot open the welcome window"),
        }
    }

    fn open_about(&self) {
        let open = self.about.borrow().clone();
        match open {
            Some(about) => about.bring_to_front(),
            None => match About::open() {
                Ok(about) => {
                    self.about.replace(Some(about));
                }
                Err(error) => tracing::error!(%error, "cannot open the About window"),
            },
        }
    }

    /// Lets go of a window that is closing. Slint still uses it while it handles the click.
    pub fn forget_preferences(&self) {
        self.key_test.set(None);
        if let Some(preferences) = self.preferences.take() {
            preferences.close();
            later(move || drop(preferences));
        }
    }

    pub fn preferences(&self) -> Option<Rc<Preferences>> {
        self.preferences.borrow().clone()
    }

    pub fn forget_welcome(&self) {
        // Without a window that asks for it, the next press is not a test.
        if self.preferences.borrow().is_none() {
            self.key_test.set(None);
        }
        if let Some(welcome) = self.welcome.take() {
            welcome.close();
            later(move || drop(welcome));
        }
    }

    pub fn forget_about(&self) {
        if let Some(about) = self.about.take() {
            about.close();
            later(move || drop(about));
        }
    }

    /// Shows the current settings and shortcuts in the windows that are open.
    pub fn refresh_windows(&self) {
        if let Some(preferences) = self.preferences.borrow().clone() {
            preferences.refresh();
        }
        if let Some(welcome) = self.welcome.borrow().clone() {
            welcome.refresh();
        }
    }

    // The Print Screen key

    /// Who gets Print Screen, as far as it matters for the current shortcuts.
    pub fn key_owner(&self) -> KeyOwner {
        let shortcuts = &self.settings.borrow().shortcuts;
        let user = Action::CAPTURES.into_iter().find(|action| shortcuts.get(*action) == Some(PRINT_SCREEN));
        match (user, self.key_test.get()) {
            (None, _) => KeyOwner::Cap,
            // While another program holds the key, the message about that says what to do.
            (Some(action), Some(state)) if self.trouble(action).is_none() => state,
            _ if print_screen::windows_has_it() => KeyOwner::Windows,
            _ => KeyOwner::Cap,
        }
    }

    /// Takes Print Screen from the Snipping Tool. Only a click on a button that says so leads here.
    pub fn take_print_screen(&self) {
        if let Err(error) = print_screen::set_windows_has_it(false) {
            tracing::error!(%error, "cannot change the Print Screen setting");
            return self.complain("Windows did not accept the change.");
        }
        self.change_settings(|s| s.took_print_screen = true);
        self.key_test.set(Some(KeyOwner::Testing));
        self.apply_shortcuts();
        // Windows lets go of the key a little later.
        for pause in RETRIES {
            Timer::single_shot(pause, || with(|app| app.apply_shortcuts()));
        }
    }

    pub fn give_print_screen_back(&self) -> windows::core::Result<()> {
        print_screen::set_windows_has_it(true)?;
        self.key_test.set(None);
        self.change_settings(|s| s.took_print_screen = false);
        self.apply_shortcuts();
        Ok(())
    }

    // Editors

    /// Opens an editor for a capture and returns its number. Safe to call from a window procedure.
    pub fn open_editor(&self, capture: Capture) -> u64 {
        let id = self.last_editor.get() + 1;
        self.last_editor.set(id);
        // Windows allows this only while it handles the key press, and the editor appears a little later.
        self.host.take_focus();
        later(move || {
            with(|app| {
                app.last_opened.set(id);
                let others = app.editors.borrow().len();
                match EditorWindow::open(id, capture, others) {
                    Ok(editor) => {
                        if let Some((_, outcome)) = app.early.borrow_mut().take_if(|(early, _)| *early == id) {
                            editor.delivered(&outcome);
                        }
                        app.editors.borrow_mut().push(editor);
                    }
                    Err(error) => {
                        tracing::error!(%error, "cannot open the editor");
                        app.complain("The editor could not be opened.");
                    }
                }
            });
        });
        id
    }

    pub fn editor(&self, id: u64) -> Option<Rc<EditorWindow>> {
        self.editors.borrow().iter().find(|e| e.id == id).cloned()
    }

    /// Lets go of an editor that has closed.
    pub fn forget_editor(&self, id: u64) {
        self.editors.borrow_mut().retain(|e| e.id != id);
        self.free_memory_when_idle();
        if self.is_quitting.get() {
            self.go_on_quitting();
        }
    }

    /// Closes the editors, and asks about unsaved marks one window at a time. The last one ends the program.
    fn go_on_quitting(&self) {
        let editors = self.editors.borrow().clone();
        if editors.is_empty() {
            // The last saves can take a while, and nothing on the screen answers during that time.
            let _ = self.tray.hide();
            self.notices.hide();
            self.forget_preferences();
            self.forget_welcome();
            self.forget_about();
            // The event loop needs one more turn to take them off the screen.
            later(|| drop(slint::quit_event_loop()));
            return;
        }
        // An editor that is leaving closes by itself, and then leads back here.
        let mut staying = editors.iter().filter(|e| !e.is_leaving());
        if let Some(editor) = staying.clone().find(|e| e.can_close()).or(staying.next()) {
            editor.request_close();
        }
    }

    /// Whether the program can stop right away without losing marks.
    fn may_end(&self) -> bool {
        self.editors.borrow().iter().all(|editor| editor.can_close())
    }

    /// Saves the marks that exist nowhere else, because the program has to stop and cannot ask.
    fn save_everything(&self) {
        let editors = self.editors.borrow().clone();
        editors.iter().filter(|editor| !editor.is_safe()).for_each(|editor| editor.save());
        self.finish_work(Some(LAST_SAVES));
    }

    /// Takes back Quit, which an editor can still hold up, because the person wants to keep that editor or uses the
    /// program again.
    pub fn keep_running(&self) {
        if self.is_quitting.take() {
            instance::stay(&self.instance);
        }
    }

    // Services for the windows

    /// Draws something, and once more when Windows took the graphics device away.
    pub fn draw<T>(&self, mut draw: impl FnMut(&Renderer) -> Result<T>) -> Result<T> {
        let renderer = self.renderer.borrow().clone();
        let drawn = draw(&renderer);
        if !drawn.as_ref().is_err_and(|error| self.recover(error)) {
            return drawn;
        }
        let renderer = self.renderer.borrow().clone();
        draw(&renderer)
    }

    /// Gets a new graphics device when `error` says that the old one is gone. Returns whether there is a new one.
    fn recover(&self, error: &Error) -> bool {
        if !is_device_lost(error.code()) {
            return false;
        }
        tracing::warn!("the graphics device was lost");
        Renderer::new().map(|new| self.renderer.replace(Rc::new(new))).is_ok()
    }

    /// The screens of a capture take a lot of memory, and the program may then wait for hours.
    fn free_memory_when_idle(&self) {
        self.idle.start(TimerMode::SingleShot, IDLE, || {
            with(|app| {
                if !overlay::is_open() {
                    app.renderer.borrow().trim();
                }
            });
        });
        wake();
    }

    pub fn clipboard_owner(&self) -> clipboard::Owner {
        clipboard::Owner::new(self.host.window())
    }

    /// Fills the clipboard on another thread, and then passes the result to `done` on this one.
    pub fn copy_in_background<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&Rc<Self>, T) + Send + 'static,
    ) {
        run_on(&self.worker, work, done);
    }

    /// Writes a file on another thread, and then passes the result to `done` on this one.
    pub fn save_in_background<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&Rc<Self>, T) + Send + 'static,
    ) {
        run_on(&self.files, work, done);
    }

    /// Waits for everything that is still being copied or saved. Copies hand their files on, so they go first.
    fn finish_work(&self, limit: Option<Duration>) {
        let end = limit.map(|limit| Instant::now() + limit);
        let is_done = self.worker.finish(end) && self.files.finish(end);
        if !is_done {
            tracing::warn!("stopped before everything was saved");
        }
    }

    // Folders

    /// The folder that Save uses.
    pub fn screenshots_folder(&self) -> PathBuf {
        self.settings.borrow().folder.clone().unwrap_or_else(folders::screenshots)
    }

    /// The file that a screenshot gets when it is saved for the first time.
    pub fn new_file(&self) -> PathBuf {
        self.screenshots_folder().join(filename::file_name(folders::now()))
    }

    /// Opens the folder that Save uses, and then tells `done` whether that worked.
    pub fn open_folder(&self, done: impl FnOnce(&Rc<Self>, bool) + Send + 'static) {
        let folder = self.screenshots_folder();
        // A folder on a network can take long to answer. Once it has, opening it is quick, and needs the COM of this
        // thread.
        self.save_in_background(
            move || std::fs::create_dir_all(&folder).map(|()| folder),
            move |app, folder| done(app, folder.is_ok_and(|folder| folders::open(&folder).is_ok())),
        );
    }
}

/// How copying and saving went. `None` means that nobody asked for it.
pub struct Outcome {
    pub copied: Option<std::result::Result<(), Failure>>,
    /// The file, or what went wrong in words for the person.
    pub saved: Option<std::result::Result<PathBuf, String>>,
}

impl Outcome {
    /// Whether the picture is still only in this program.
    pub fn went_nowhere(&self) -> bool {
        !matches!(self.copied, Some(Ok(()))) && !matches!(self.saved, Some(Ok(_)))
    }

    /// What to tell the person.
    pub fn message(&self) -> Message {
        match (&self.copied, &self.saved) {
            (Some(Err(_)), Some(Err(error))) => {
                Message::error(format!("The screenshot could not be copied or saved. {error}"))
            }
            (_, Some(Err(error))) => Message::error(format!("The screenshot could not be saved. {error}")),
            (copied, Some(Ok(path))) => {
                let folder = folders::folder_name(path);
                let message = match copied {
                    None => Message::plain(format!("Saved to {folder}")),
                    Some(Ok(())) => Message::plain(format!("Copied, and saved to {folder}")),
                    Some(Err(_)) => Message::error(format!("Saved to {folder}, but not copied")),
                };
                Message { file: Some(path.clone()), ..message }
            }
            (Some(Err(Failure::Busy)), None) => {
                Message::error("Another app is using the clipboard, so nothing was copied.")
            }
            (Some(Err(Failure::Other)), None) => Message::error("The screenshot could not be copied."),
            (_, None) => Message::plain("Copied to the clipboard"),
        }
    }
}

fn run_on<T: Send + 'static>(
    worker: &Worker,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&Rc<App>, T) + Send + 'static,
) {
    worker.run(move || {
        let result = work();
        answer(move |app| done(app, result));
    });
}

/// Runs `f` on the interface thread. Other threads use it to pass on a result.
fn answer(f: impl FnOnce(&Rc<App>) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || with(f));
}

fn with(f: impl FnOnce(&Rc<App>)) {
    if let Some(app) = app() {
        f(&app);
    }
}

/// Waits until the menu and the list of hidden icons are gone. The window behind them gets the focus back, so that it
/// is the one that gets captured.
fn from_tray(action: Action) {
    if !capture::close_hidden_icons() {
        capture::leave_taskbar();
    }
    leave_tray(action, Instant::now());
}

fn leave_tray(action: Action, clicked: Instant) {
    if capture::shows_hidden_icons() && clicked.elapsed() < LIST_CLOSES {
        Timer::single_shot(LIST_CHECK, move || leave_tray(action, clicked));
        return;
    }
    capture::leave_taskbar();
    let pause = TRAY_FADE.saturating_sub(clicked.elapsed()).max(LIST_FADE);
    Timer::single_shot(pause, move || {
        with(|app| {
            // Only a second press of the shortcut takes the whole screen. A double click on the icon means one click.
            if !overlay::is_open() {
                app.capture(action);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(copied: Option<std::result::Result<(), Failure>>, saved: Option<bool>) -> Outcome {
        let saved = saved.map(|fine| {
            let file = PathBuf::from(r"C:\Pictures\Screenshots\a.png");
            if fine { Ok(file) } else { Err("The disk is full.".to_owned()) }
        });
        Outcome { copied, saved }
    }

    #[test]
    fn a_message_tells_what_worked_and_what_did_not() {
        let tell = |copied, saved| {
            let message = outcome(copied, saved).message();
            (message.text, message.is_error, message.file.is_some())
        };
        let text = |text: &str, is_error, has_file| (text.to_owned(), is_error, has_file);
        assert_eq!(tell(Some(Ok(())), None), text("Copied to the clipboard", false, false));
        assert_eq!(tell(Some(Ok(())), Some(true)), text("Copied, and saved to Screenshots", false, true));
        assert_eq!(tell(None, Some(true)), text("Saved to Screenshots", false, true));
        for failure in [Failure::Busy, Failure::Other] {
            assert_eq!(tell(Some(Err(failure)), Some(true)), text("Saved to Screenshots, but not copied", true, true));
            let (message, ..) = tell(Some(Err(failure)), None);
            assert_eq!(message.contains("Another app"), failure == Failure::Busy, "{message}");
        }
    }

    #[test]
    fn a_picture_is_lost_only_when_nothing_worked() {
        let failed = || Some(Err(Failure::Busy));
        for lost in [(failed(), None), (failed(), Some(false)), (None, Some(false))] {
            assert!(outcome(lost.0, lost.1).went_nowhere(), "{lost:?}");
        }
        for kept in [(Some(Ok(())), None), (Some(Ok(())), Some(false)), (failed(), Some(true)), (None, Some(true))] {
            assert!(!outcome(kept.0, kept.1).went_nowhere(), "{kept:?}");
        }
    }
}
