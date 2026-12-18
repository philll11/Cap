//! The running program: it listens for shortcuts, takes captures and passes them on.

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use cap_core::{
    action::Action,
    filename,
    settings::{Loaded, Settings},
};
use slint::Timer;

use crate::{
    Tray, autostart,
    capture::{self, Frozen, Picture},
    clipboard,
    editor::{EditorWindow, Message},
    folders::{self, Folders},
    host::{Event, Host},
    hotkeys::Hotkeys,
    keys,
    launch::{Command, Launch},
    notice::{Notice, Notices, Offer, thumbnail},
    overlay, png,
    render::Renderer,
    saving::SavedFile,
    tray, windowing,
    worker::Worker,
};

/// Another program can hold a shortcut for a moment while Windows starts.
const RETRIES: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(5)];
/// The menu and the list of hidden icons fade out, and must not be in the picture.
const TRAY_FADE: Duration = Duration::from_millis(250);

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
    folders: Folders,
    renderer: Renderer,
    hotkeys: RefCell<Hotkeys>,
    tray: Tray,
    notices: Notices,
    host: Host,
    worker: Worker,
    editors: RefCell<Vec<Rc<EditorWindow>>>,
    last_editor: Cell<u64>,
    /// What to tell in an editor that is about to open.
    early: RefCell<Option<(u64, Message)>>,
    /// Quit was chosen, and goes on as soon as the last editor has closed.
    is_quitting: Cell<bool>,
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
    // Wakes the event loop, which otherwise looks at its timers only after the next event.
    let _ = slint::invoke_from_event_loop(|| {});
}

/// Runs the program until the person quits it.
pub fn run(launch: &Launch, instance: &str) -> Result<(), Box<dyn std::error::Error>> {
    windowing::start()?;
    let folders = Folders::new(launch.data_dir.as_deref())?;
    crate::report::start(&folders.logs);
    let app = Rc::new(App::new(folders, instance)?);
    APP.set(Some(app.clone()));
    app.start(launch);
    let result = slint::run_event_loop_until_quit();
    app.notices.hide();
    APP.set(None);
    Ok(result?)
}

impl App {
    fn new(folders: Folders, instance: &str) -> Result<Self, Box<dyn std::error::Error>> {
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
        let host = Host::new(instance, |event| {
            if let Some(app) = app() {
                app.handle(event);
            }
        })?;
        let app = Self {
            settings: RefCell::new(settings),
            keeps_settings,
            folders,
            renderer: Renderer::new()?,
            hotkeys: RefCell::new(Hotkeys::new(host.window())),
            tray: Tray::new()?,
            notices: Notices::default(),
            host,
            worker: Worker::new()?,
            editors: RefCell::default(),
            last_editor: Cell::new(0),
            early: RefCell::default(),
            is_quitting: Cell::new(false),
        };
        if let Some(text) = problem {
            app.notices.show(Notice { text, is_error: true, ..Notice::default() });
        }
        Ok(app)
    }

    fn start(self: &Rc<Self>, launch: &Launch) {
        self.connect_tray();
        self.apply_shortcuts();
        for pause in RETRIES {
            Timer::single_shot(pause, || with(|app| app.retry_shortcuts()));
        }
        autostart::repair();
        if let Some(command) = launch.command {
            later(move || with(|app| app.obey(command)));
        }
    }

    fn connect_tray(&self) {
        let tray = &self.tray;
        tray.on_capture(|| from_tray(Action::Capture));
        tray.on_capture_window(|| from_tray(Action::CaptureWindow));
        tray.on_capture_screen(|| from_tray(Action::CaptureScreen));
        tray.on_open_folder(|| later(|| with(|app| app.open_folder())));
        tray.on_preferences(|| later(|| with(|app| app.obey(Command::Preferences))));
        tray.on_about(|| {});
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
        self.worker.run(move || {
            if let Err(error) = settings.save(&path) {
                tracing::error!(%error, "cannot save the settings");
            }
        });
    }

    /// Registers the shortcuts from the settings with Windows.
    pub fn apply_shortcuts(&self) {
        let shortcuts = self.settings.borrow().shortcuts.clone();
        self.hotkeys.borrow_mut().apply(&shortcuts);
        tray::update(&self.tray, &shortcuts, &self.hotkeys.borrow());
        for editor in self.editors.borrow().iter() {
            editor.show_shortcuts(&shortcuts);
        }
    }

    /// Another program may have let go of a shortcut.
    fn retry_shortcuts(&self) {
        let has_trouble = self.hotkeys.borrow().has_trouble();
        if has_trouble {
            self.apply_shortcuts();
        }
    }

    // Events

    fn handle(self: &Rc<Self>, event: Event) {
        match event {
            Event::Hotkey(id) => {
                let action = self.hotkeys.borrow().action(id);
                if let Some(action) = action {
                    self.capture(action);
                }
            }
            Event::Command(command) => later(move || with(|app| app.obey(command))),
            Event::TaskbarCreated => self.retry_shortcuts(),
            // Nobody can see what they choose on the lock screen.
            Event::Locked => overlay::cancel(),
            Event::Unlocked => self.retry_shortcuts(),
        }
    }

    fn obey(self: &Rc<Self>, command: Command) {
        match command {
            Command::Capture => self.capture(Action::Capture),
            Command::CaptureWindow => self.capture(Action::CaptureWindow),
            Command::CaptureScreen => self.capture(Action::CaptureScreen),
            Command::Preferences => {}
            Command::Quit => {
                self.is_quitting.set(true);
                self.go_on_quitting();
            }
        }
    }

    // Captures

    /// Starts one of the four captures. Safe to call from a window procedure.
    pub fn capture(self: &Rc<Self>, action: Action) {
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
        let hint = match shortcut.map(|s| keys::label(&s)) {
            Some(keys) => format!("Drag an area, click a window, or press {keys} again for the full screen."),
            None => "Drag an area or click a window.".to_owned(),
        };
        let opened = overlay::open(&self.renderer, frozen, &hint, |chosen| {
            if let (Some(app), Some((frozen, choice))) = (app(), chosen) {
                app.deliver(frozen.cut(&choice));
            }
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
        let owner = self.clipboard_owner();
        let job = capture.clone();
        self.in_background(
            move || {
                let Picture { image, scale, .. } = &*job.picture;
                let png = png::encode(image, *scale);
                let copied = after.copy.then(|| clipboard::copy(owner, image, &png, *scale).map_err(|e| e.to_string()));
                let saved = folder.map(|folder| job.file.save(&folder, &png).map_err(|e| e.to_string()));
                Outcome { copied, saved }
            },
            move |app, outcome| app.report(capture, outcome.message(), editor),
        );
    }

    /// Tells how copying and saving a new capture went, in its editor if it has one.
    fn report(self: &Rc<Self>, capture: Capture, message: Message, editor: Option<u64>) {
        if let Some(id) = editor {
            match self.editor(id) {
                Some(editor) => editor.tell(message),
                None if id == self.last_editor.get() => {
                    self.early.replace(Some((id, message)));
                }
                None => {}
            }
            return;
        }
        let Message { text, is_error, .. } = message;
        let picture = (!is_error).then(|| thumbnail(&self.renderer, &capture.picture.image)).flatten();
        let edit = move || {
            with(|app| {
                app.open_editor(capture);
            });
        };
        self.notices.show(Notice {
            text,
            is_error,
            picture,
            action: Some(Offer { label: "Edit", act: Box::new(edit) }),
        });
    }

    fn complain(&self, text: &str) {
        let text = text.to_owned();
        later(move || with(|app| app.notices.show(Notice { text, is_error: true, ..Notice::default() })));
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
                let others = app.editors.borrow().len();
                match EditorWindow::open(id, capture, others) {
                    Ok(editor) => {
                        if let Some((_, message)) = app.early.borrow_mut().take_if(|(early, _)| *early == id) {
                            editor.tell(message);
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
        if self.is_quitting.get() {
            self.go_on_quitting();
        }
    }

    /// Closes the editors, and asks about unsaved marks one window at a time. The last one ends the program.
    fn go_on_quitting(&self) {
        let editors = self.editors.borrow().clone();
        if editors.is_empty() {
            let _ = slint::quit_event_loop();
        } else if let Some(editor) = editors.iter().find(|e| e.can_close()).or(editors.first()) {
            editor.request_close();
        }
    }

    /// Takes back Quit, because the person wants to keep an editor.
    pub fn keep_running(&self) {
        self.is_quitting.set(false);
    }

    // Services for the windows

    pub fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    pub fn clipboard_owner(&self) -> clipboard::Owner {
        clipboard::Owner::new(self.host.window())
    }

    /// Does slow work on the worker thread, and then passes the result to `done` on this thread.
    pub fn in_background<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&Rc<Self>, T) + Send + 'static,
    ) {
        self.worker.run(move || {
            let result = work();
            let _ = slint::invoke_from_event_loop(move || with(|app| done(app, result)));
        });
    }

    // Folders

    /// The folder that Save uses.
    pub fn screenshots_folder(&self) -> PathBuf {
        let chosen = self.settings.borrow().folder.clone();
        chosen.or_else(|| folders::screenshots().ok()).unwrap_or_else(std::env::temp_dir)
    }

    /// The file that a screenshot gets when it is saved for the first time.
    pub fn new_file(&self) -> PathBuf {
        self.screenshots_folder().join(filename::file_name(folders::now()))
    }

    fn open_folder(&self) {
        let folder = self.screenshots_folder();
        let opened = std::fs::create_dir_all(&folder).is_ok() && folders::open(&folder).is_ok();
        if !opened {
            self.complain(&format!("{} could not be opened.", folder.display()));
        }
    }
}

/// How copying and saving went. `None` means that the settings did not ask for it.
struct Outcome {
    copied: Option<Result<(), String>>,
    saved: Option<Result<PathBuf, String>>,
}

impl Outcome {
    /// What to tell the person.
    fn message(self) -> Message {
        match (self.copied, self.saved) {
            (Some(Err(_)), Some(Err(error))) => {
                Message::error(format!("The screenshot could not be copied or saved. {error}"))
            }
            (Some(Err(_)), _) => Message::error("Another app is using the clipboard, so nothing was copied."),
            (_, Some(Err(error))) => Message::error(format!("The screenshot could not be saved. {error}")),
            (copied, Some(Ok(path))) => {
                let start = if copied.is_some() { "Copied, and saved" } else { "Saved" };
                let text = format!("{start} to {}", folders::folder_name(&path));
                Message { file: Some(path), ..Message::plain(text) }
            }
            (_, None) => Message::plain("Copied to the clipboard"),
        }
    }
}

fn with(f: impl FnOnce(&Rc<App>)) {
    if let Some(app) = app() {
        f(&app);
    }
}

/// Gives the focus back to the window behind the tray first, so that it is the one that gets captured.
fn from_tray(action: Action) {
    capture::leave_taskbar();
    Timer::single_shot(TRAY_FADE, move || with(|app| app.capture(action)));
}
