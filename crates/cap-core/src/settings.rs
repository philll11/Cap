//! What Cap remembers between runs, stored as a TOML file that people can read and back up.

use std::{
    collections::BTreeMap,
    fs, io,
    io::Write as _,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    action::{Action, Scope, Tool},
    shortcut::{Shortcut, Verdict, check, vk},
    style::{Color, Size},
};

/// What happens with a new capture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct AfterCapture {
    pub open_editor: bool,
    pub copy: bool,
    pub save: bool,
    /// Entries of a newer version, kept so that going back and forth loses nothing.
    #[serde(flatten)]
    unknown: toml::Table,
}

impl Default for AfterCapture {
    fn default() -> Self {
        Self { open_editor: true, copy: true, save: false, unknown: toml::Table::new() }
    }
}

impl AfterCapture {
    /// A capture that goes nowhere would look like a fault.
    pub const fn goes_nowhere(&self) -> bool {
        !self.open_editor && !self.copy && !self.save
    }
}

/// The colours and sizes the next marks get.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Styles {
    /// The last tool that left a mark.
    pub tool: Tool,
    /// Shared by every tool except the highlighter.
    pub color: Color,
    pub highlight: Color,
    sizes: BTreeMap<String, Size>,
    /// As in `AfterCapture`.
    #[serde(flatten)]
    unknown: toml::Table,
}

impl Default for Styles {
    fn default() -> Self {
        Self {
            tool: Tool::Number,
            color: Color::Red,
            highlight: Color::Yellow,
            sizes: BTreeMap::new(),
            unknown: toml::Table::new(),
        }
    }
}

impl Styles {
    pub fn color(&self, tool: Tool) -> Color {
        if tool == Tool::Highlight { self.highlight } else { self.color }
    }

    pub fn set_color(&mut self, tool: Tool, color: Color) {
        if tool == Tool::Highlight {
            self.highlight = color;
        } else {
            self.color = color;
        }
    }

    pub fn size(&self, tool: Tool) -> Size {
        self.sizes.get(Action::Tool(tool).id()).copied().unwrap_or_default()
    }

    pub fn set_size(&mut self, tool: Tool, size: Size) {
        self.sizes.insert(Action::Tool(tool).id().to_owned(), size);
    }

    /// Takes over what is different in `after` than in `before`. The rest can have changed elsewhere, and stays.
    pub fn take_changes(&mut self, before: &Self, after: &Self) {
        if after.tool != before.tool {
            self.tool = after.tool;
        }
        if after.color != before.color {
            self.color = after.color;
        }
        if after.highlight != before.highlight {
            self.highlight = after.highlight;
        }
        let changed = after.sizes.iter().filter(|(tool, size)| before.sizes.get(*tool) != Some(size));
        self.sizes.extend(changed.map(|(tool, size)| (tool.clone(), *size)));
    }
}

/// The shortcuts that differ from the defaults. An empty text means that the person removed the shortcut.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Shortcuts {
    changed: BTreeMap<String, String>,
}

impl Shortcuts {
    /// The shortcut of an action, or `None` when it has none.
    pub fn get(&self, action: Action) -> Option<Shortcut> {
        if self.changed.get(action.id()).is_some_and(String::is_empty) {
            return None;
        }
        self.chosen(action).or_else(|| self.free_default(action))
    }

    /// The shortcut in the settings, unless it cannot be read or would break something.
    fn chosen(&self, action: Action) -> Option<Shortcut> {
        let shortcut = self.changed.get(action.id())?.parse().ok()?;
        (!matches!(check(shortcut, action.scope()), Verdict::Refuse(_))).then_some(shortcut)
    }

    pub fn set(&mut self, action: Action, shortcut: Option<Shortcut>) {
        let shortcut = shortcut.map(Shortcut::normalised);
        // A default that another action holds must be stored, or this action would end up without keys.
        if shortcut == action.default_shortcut() && shortcut == self.free_default(action) {
            self.changed.remove(action.id());
        } else {
            self.changed.insert(action.id().to_owned(), shortcut.map(|s| s.to_string()).unwrap_or_default());
        }
    }

    pub fn is_default(&self, action: Action) -> bool {
        self.get(action) == action.default_shortcut()
    }

    pub fn reset_all(&mut self) {
        let known = |id: &String| Action::all().any(|a| a.id() == id);
        self.changed.retain(|id, _| !known(id));
    }

    /// The other action that already answers to `shortcut`. A global shortcut also works in the editor.
    pub fn conflict(&self, action: Action, shortcut: Shortcut) -> Option<Action> {
        let shortcut = shortcut.normalised();
        Action::all().find(|other| {
            *other != action
                && (other.scope() == action.scope()
                    || other.scope() == Scope::Global
                    || action.scope() == Scope::Global)
                && self.get(*other) == Some(shortcut)
        })
    }

    /// The action for a key press in the editor.
    pub fn editor_action(&self, pressed: Shortcut) -> Option<Action> {
        let pressed = pressed.normalised();
        let find = |keys| Action::all().filter(|a| a.scope() == Scope::Editor).find(|a| self.get(*a) == Some(keys));
        // With Ctrl, these keys of the numeric keypad also stand for the ones elsewhere, which some keyboards lack.
        let elsewhere = match pressed.key {
            vk::NUMPAD_ADD => Some(vk::OEM_PLUS),
            vk::NUMPAD_SUBTRACT => Some(vk::OEM_MINUS),
            vk::NUMPAD_0 => Some(u16::from(b'0')),
            _ => None,
        };
        find(pressed).or_else(|| find(Shortcut { key: elsewhere.filter(|_| pressed.ctrl)?, ..pressed }))
    }

    /// A default does not count when the person already gave those keys to another action.
    fn free_default(&self, action: Action) -> Option<Shortcut> {
        let default = action.default_shortcut()?;
        let taken = Action::all().filter(|other| *other != action).any(|other| self.chosen(other) == Some(default));
        (!taken).then_some(default)
    }
}

const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    version: u32,
    /// Whether the first-run window was answered.
    pub welcomed: bool,
    /// Whether Cap took Print Screen from the Snipping Tool, so that Preferences can offer to give it back.
    pub took_print_screen: bool,
    /// Where Save puts files. Without a value it is the Windows Screenshots folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    pub after_capture: AfterCapture,
    pub styles: Styles,
    pub shortcuts: Shortcuts,
    /// Entries of a newer version, kept so that going back and forth loses nothing.
    #[serde(flatten)]
    unknown: toml::Table,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: VERSION,
            welcomed: false,
            took_print_screen: false,
            folder: None,
            after_capture: AfterCapture::default(),
            styles: Styles::default(),
            shortcuts: Shortcuts::default(),
            unknown: toml::Table::new(),
        }
    }
}

/// How reading the settings went.
#[derive(Debug)]
pub enum Loaded {
    /// The file was read, or did not exist yet.
    Fine(Settings),
    /// A part of the file, or all of it, could not be understood. The original was kept under this name.
    /// The settings hold every entry that could be read.
    Damaged { settings: Settings, kept_as: PathBuf },
    /// The file exists but could not be read. Saving now could destroy good settings.
    Unreadable { settings: Settings, error: io::Error },
}

impl Settings {
    pub fn load(path: &Path) -> Loaded {
        let text = match fs::read(path) {
            Ok(bytes) => String::from_utf8(bytes).ok(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Loaded::Fine(Self::default()),
            Err(error) => return Loaded::Unreadable { settings: Self::default(), error },
        };
        // Editors on Windows can add a byte order mark.
        let parsed = text.as_deref().and_then(|t| toml::from_str::<Self>(t.trim_start_matches('\u{feff}')).ok());
        match parsed {
            Some(settings) => Loaded::Fine(settings),
            None => {
                let file = text.and_then(|t| t.trim_start_matches('\u{feff}').parse().ok());
                let settings = file.map(Self::salvage).unwrap_or_default();
                // Saved at once, because the next start finds no file under the old name.
                match set_aside(path).and_then(|kept_as| settings.save(path).map(|()| kept_as)) {
                    Ok(kept_as) => Loaded::Damaged { settings, kept_as },
                    Err(error) => Loaded::Unreadable { settings, error },
                }
            }
        }
    }

    /// Leaves out the entries that this version cannot read, such as a colour that a newer version added.
    fn salvage(file: toml::Table) -> Self {
        let read = |table: &toml::Table| toml::from_str::<Self>(&toml::to_string(table).ok()?).ok();
        read(&readable(file, &|table| read(table).is_some())).unwrap_or_default()
    }

    /// Replaces the file in one step, so a crash leaves either the old or the new settings.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let temporary = path.with_extension("toml.new");
        let mut file = fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    }
}

/// Keeps every entry of `table`, or of a table inside it, that `fits` accepts next to the ones before it.
fn readable(table: toml::Table, fits: &dyn Fn(&toml::Table) -> bool) -> toml::Table {
    let mut kept = toml::Table::new();
    for (key, value) in table {
        let with = |value: toml::Value| {
            let mut with = kept.clone();
            with.insert(key.clone(), value);
            with
        };
        let mut attempt = with(value.clone());
        if let toml::Value::Table(inner) = value
            && !fits(&attempt)
        {
            attempt = with(readable(inner, &|inner| fits(&with(inner.clone().into()))).into());
        }
        if fits(&attempt) {
            kept = attempt;
        }
    }
    kept
}

fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let kept_as = (1..)
        .map(|n| path.with_extension(if n == 1 { "damaged.toml".to_owned() } else { format!("damaged-{n}.toml") }))
        .find(|p| !p.exists())
        .unwrap_or_else(|| path.with_extension("damaged.toml"));
    fs::rename(path, &kept_as)?;
    Ok(kept_as)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("cap-core-test-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn file(&self) -> PathBuf {
            self.0.join("settings.toml")
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn read(path: &Path) -> Settings {
        match Settings::load(path) {
            Loaded::Fine(settings) => settings,
            other => panic!("{other:?}"),
        }
    }

    fn shortcut(text: &str) -> Shortcut {
        text.parse().unwrap()
    }

    #[test]
    fn settings_survive_saving() {
        let folder = Folder::new("round-trip");
        let mut settings = Settings { welcomed: true, folder: Some("D:\\Shots é".into()), ..Settings::default() };
        settings.after_capture.save = true;
        settings.styles.set_color(Tool::Arrow, Color::Blue);
        settings.styles.set_size(Tool::Number, Size::Large);
        settings.shortcuts.set(Action::Capture, Some(shortcut("Ctrl+Shift+F9")));
        settings.shortcuts.set(Action::Undo, None);
        settings.save(&folder.file()).unwrap();
        settings.save(&folder.file()).unwrap();
        assert_eq!(read(&folder.file()), settings);
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
    }

    #[test]
    fn only_changed_styles_are_taken_over() {
        let before = Styles::default();
        let mut elsewhere = before.clone();
        elsewhere.set_color(Tool::Arrow, Color::Blue);
        elsewhere.set_size(Tool::Number, Size::Small);
        let mut after = before.clone();
        after.tool = Tool::Arrow;
        after.set_color(Tool::Highlight, Color::Green);
        after.set_size(Tool::Arrow, Size::Large);

        let mut both = elsewhere.clone();
        both.take_changes(&before, &after);
        assert_eq!((both.tool, both.color, both.highlight), (Tool::Arrow, Color::Blue, Color::Green));
        assert_eq!((both.size(Tool::Number), both.size(Tool::Arrow)), (Size::Small, Size::Large));
    }

    #[test]
    fn a_missing_file_means_defaults() {
        let folder = Folder::new("missing");
        assert_eq!(read(&folder.file()), Settings::default());
    }

    #[test]
    fn a_damaged_file_is_kept_under_another_name() {
        let folder = Folder::new("damaged");
        for expected in ["settings.damaged.toml", "settings.damaged-2.toml"] {
            fs::write(folder.file(), "shortcuts = [oops").unwrap();
            let Loaded::Damaged { settings, kept_as } = Settings::load(&folder.file()) else { panic!() };
            assert_eq!(settings, Settings::default());
            assert_eq!(kept_as, folder.0.join(expected));
            assert_eq!(fs::read_to_string(kept_as).unwrap(), "shortcuts = [oops");
        }
    }

    #[test]
    fn one_unreadable_entry_does_not_cost_the_others() {
        let folder = Folder::new("partly");
        let text = "welcomed = true\nfolder = \"D:/Shots\"\nsince = 2026-12-18\n\
            [after-capture]\nopen-editor = false\nsave = \"yes\"\n\
            [styles]\ncolor = \"ultraviolet\"\nhighlight = \"green\"\n\
            [shortcuts]\nedit.redo = \"Ctrl+R\"\n\"edit.undo\" = \"Ctrl+U\"\n";
        fs::write(folder.file(), text).unwrap();
        let Loaded::Damaged { settings, kept_as } = Settings::load(&folder.file()) else { panic!() };
        assert_eq!(fs::read_to_string(kept_as).unwrap(), text);
        assert!(settings.welcomed && !settings.after_capture.open_editor && !settings.after_capture.save);
        assert_eq!(settings.folder, Some("D:/Shots".into()));
        assert_eq!((settings.styles.color, settings.styles.highlight), (Color::Red, Color::Green));
        assert_eq!(settings.shortcuts.get(Action::Undo), Some(shortcut("Ctrl+U")));
        assert!(settings.unknown.contains_key("since"));
        assert_eq!(read(&folder.file()), settings);
    }

    #[test]
    fn entries_of_a_newer_version_are_kept() {
        let folder = Folder::new("newer");
        fs::write(
            folder.file(),
            "version = 7\nsparkles = true\n[shortcuts]\n\"capture.moon\" = \"Ctrl+M\"\n[galaxy]\nstars = 3\n\
             [after-capture]\nupload = true\n[styles]\nshadow = 2\n",
        )
        .unwrap();
        let mut settings = read(&folder.file());
        settings.welcomed = true;
        settings.shortcuts.reset_all();
        settings.save(&folder.file()).unwrap();
        let text = fs::read_to_string(folder.file()).unwrap();
        for kept in [
            "version = 7",
            "sparkles = true",
            "\"capture.moon\" = \"Ctrl+M\"",
            "stars = 3",
            "upload = true",
            "shadow = 2",
        ] {
            assert!(text.contains(kept), "{kept} is missing from:\n{text}");
        }
    }

    #[test]
    fn one_bad_shortcut_only_affects_its_own_action() {
        let mut s = Shortcuts::default();
        s.changed.insert("edit.undo".into(), "Ctrl+Nonsense".into());
        s.changed.insert("edit.redo".into(), "Ctrl+R".into());
        assert_eq!(s.get(Action::Undo), Action::Undo.default_shortcut());
        assert_eq!(s.get(Action::Redo), Some(shortcut("Ctrl+R")));
    }

    #[test]
    fn keys_that_would_break_something_are_ignored() {
        let mut s = Shortcuts::default();
        s.changed.insert("tool.arrow".into(), "Enter".into());
        s.changed.insert("capture".into(), "N".into());
        assert_eq!(s.editor_action(shortcut("Enter")), None);
        assert_eq!(s.get(Action::Capture), Action::Capture.default_shortcut());
        assert_eq!(s.get(Action::Tool(Tool::Number)), Some(shortcut("N")));
    }

    #[test]
    fn a_default_that_another_action_holds_can_still_be_chosen() {
        let (arrow, number) = (Action::Tool(Tool::Arrow), Action::Tool(Tool::Number));
        let mut s = Shortcuts::default();
        s.set(arrow, Some(shortcut("N")));
        s.set(number, Some(shortcut("Q")));
        s.set(number, number.default_shortcut());
        assert_eq!(s.get(number), Some(shortcut("N")));
        assert_eq!(s.conflict(number, shortcut("N")), Some(arrow));
    }

    #[test]
    fn ctrl_pause_is_found_under_the_code_that_the_keyboard_sends() {
        let mut s = Shortcuts::default();
        s.set(Action::CaptureWindow, Some(shortcut("Ctrl+Pause")));
        let sent = Shortcut::ctrl(vk::CANCEL);
        assert_eq!(s.conflict(Action::CaptureScreen, sent), Some(Action::CaptureWindow));
    }

    #[test]
    fn only_differences_from_the_defaults_are_stored() {
        let mut s = Shortcuts::default();
        s.set(Action::Copy, None);
        assert_eq!(s.get(Action::Copy), None);
        s.set(Action::Copy, Action::Copy.default_shortcut());
        assert_eq!(s, Shortcuts::default());
    }

    #[test]
    fn a_default_gives_way_to_what_the_person_chose() {
        let mut s = Shortcuts::default();
        s.changed.insert("tool.arrow".into(), "N".into());
        assert_eq!(s.get(Action::Tool(Tool::Arrow)), Some(shortcut("N")));
        assert_eq!(s.get(Action::Tool(Tool::Number)), None);
        assert_eq!(s.editor_action(shortcut("N")), Some(Action::Tool(Tool::Arrow)));
    }

    #[test]
    fn the_numeric_keypad_zooms_unless_its_keys_have_another_use() {
        let mut s = Shortcuts::default();
        for (keys, action) in
            [("Ctrl+NumAdd", Action::ZoomIn), ("Ctrl+NumSubtract", Action::ZoomOut), ("Ctrl+Num0", Action::ZoomActual)]
        {
            assert_eq!(s.editor_action(shortcut(keys)), Some(action), "{keys}");
        }
        assert_eq!(s.editor_action(shortcut("NumAdd")), None);
        s.set(Action::Duplicate, Some(shortcut("Ctrl+NumAdd")));
        assert_eq!(s.editor_action(shortcut("Ctrl+NumAdd")), Some(Action::Duplicate));
    }

    #[test]
    fn conflicts_are_found_across_the_editor_and_global_shortcuts() {
        let s = Shortcuts::default();
        assert_eq!(s.conflict(Action::Capture, shortcut("Ctrl+S")), Some(Action::Save));
        assert_eq!(s.conflict(Action::Save, shortcut("Alt+PrintScreen")), Some(Action::CaptureWindow));
        assert_eq!(s.conflict(Action::Save, shortcut("Ctrl+S")), None);
    }
}
