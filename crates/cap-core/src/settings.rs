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
    shortcut::Shortcut,
    style::{Color, Size},
};

/// What happens with a new capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct AfterCapture {
    pub open_editor: bool,
    pub copy: bool,
    pub save: bool,
}

impl Default for AfterCapture {
    fn default() -> Self {
        Self { open_editor: true, copy: true, save: false }
    }
}

impl AfterCapture {
    /// A capture that goes nowhere would look like a fault.
    pub const fn goes_nowhere(&self) -> bool {
        !self.open_editor && !self.copy && !self.save
    }
}

/// The colours and sizes the next marks get.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Styles {
    /// The last tool that left a mark.
    pub tool: Tool,
    /// Shared by every tool except the highlighter.
    pub color: Color,
    pub highlight: Color,
    sizes: BTreeMap<String, Size>,
}

impl Default for Styles {
    fn default() -> Self {
        Self { tool: Tool::Number, color: Color::Red, highlight: Color::Yellow, sizes: BTreeMap::new() }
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
        match self.changed.get(action.id()).map(String::as_str) {
            Some("") => None,
            Some(text) => text.parse().ok().or_else(|| self.free_default(action)),
            None => self.free_default(action),
        }
    }

    pub fn set(&mut self, action: Action, shortcut: Option<Shortcut>) {
        if shortcut == action.default_shortcut() {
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
        Action::all().filter(|a| a.scope() == Scope::Editor).find(|a| self.get(*a) == Some(pressed))
    }

    /// A default does not count when the person already gave those keys to another action.
    fn free_default(&self, action: Action) -> Option<Shortcut> {
        let default = action.default_shortcut()?;
        let taken = Action::all()
            .filter(|other| *other != action)
            .any(|other| self.changed.get(other.id()).and_then(|text| text.parse::<Shortcut>().ok()) == Some(default));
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
    /// The file could not be understood. It was kept under this name.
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
            None => match set_aside(path) {
                Ok(kept_as) => Loaded::Damaged { settings: Self::default(), kept_as },
                Err(error) => Loaded::Unreadable { settings: Self::default(), error },
            },
        }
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
    fn entries_of_a_newer_version_are_kept() {
        let folder = Folder::new("newer");
        fs::write(
            folder.file(),
            "version = 7\nsparkles = true\n[shortcuts]\n\"capture.moon\" = \"Ctrl+M\"\n[galaxy]\nstars = 3\n",
        )
        .unwrap();
        let mut settings = read(&folder.file());
        settings.welcomed = true;
        settings.shortcuts.reset_all();
        settings.save(&folder.file()).unwrap();
        let text = fs::read_to_string(folder.file()).unwrap();
        for kept in ["version = 7", "sparkles = true", "\"capture.moon\" = \"Ctrl+M\"", "stars = 3"] {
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
    fn conflicts_are_found_across_the_editor_and_global_shortcuts() {
        let s = Shortcuts::default();
        assert_eq!(s.conflict(Action::Capture, shortcut("Ctrl+S")), Some(Action::Save));
        assert_eq!(s.conflict(Action::Save, shortcut("Alt+PrintScreen")), Some(Action::CaptureWindow));
        assert_eq!(s.conflict(Action::Save, shortcut("Ctrl+S")), None);
    }
}
