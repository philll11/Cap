//! Everything a shortcut can do. The Shortcuts page lists exactly these actions, in this order.

use serde::{Deserialize, Serialize};

use crate::shortcut::{Shortcut, vk};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tool {
    Select,
    #[default]
    Number,
    Arrow,
    Line,
    Rectangle,
    Ellipse,
    Pen,
    Text,
    Bubble,
    Highlight,
    Obfuscate,
    Crop,
    Resize,
}

impl Tool {
    /// In toolbar order.
    pub const ALL: [Self; 13] = [
        Self::Select,
        Self::Number,
        Self::Arrow,
        Self::Line,
        Self::Rectangle,
        Self::Ellipse,
        Self::Pen,
        Self::Text,
        Self::Bubble,
        Self::Highlight,
        Self::Obfuscate,
        Self::Crop,
        Self::Resize,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Number => "Number",
            Self::Arrow => "Arrow",
            Self::Line => "Line",
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Pen => "Pen",
            Self::Text => "Text",
            Self::Bubble => "Speech bubble",
            Self::Highlight => "Highlight",
            Self::Obfuscate => "Obfuscate",
            Self::Crop => "Crop",
            Self::Resize => "Resize",
        }
    }

    /// Whether the tool leaves a mark. The last one used is active when the editor opens.
    pub const fn draws(self) -> bool {
        !matches!(self, Self::Select | Self::Crop | Self::Resize)
    }

    pub const fn has_color(self) -> bool {
        self.draws() && !matches!(self, Self::Obfuscate)
    }

    pub const fn has_size(self) -> bool {
        self.has_color() && !matches!(self, Self::Highlight)
    }
}

/// Where a shortcut works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// In every program.
    Global,
    /// While the editor has the focus.
    Editor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Capture,
    CaptureWindow,
    CaptureScreen,
    CaptureAllScreens,
    Tool(Tool),
    Undo,
    Redo,
    Copy,
    CopyAndClose,
    Save,
    SaveAs,
    Duplicate,
    Delete,
    ZoomIn,
    ZoomOut,
    ZoomActual,
    ZoomFit,
    Close,
}

impl Action {
    pub const CAPTURES: [Self; 4] = [Self::Capture, Self::CaptureWindow, Self::CaptureScreen, Self::CaptureAllScreens];

    pub const COMMANDS: [Self; 13] = [
        Self::CopyAndClose,
        Self::Copy,
        Self::Save,
        Self::SaveAs,
        Self::Undo,
        Self::Redo,
        Self::Duplicate,
        Self::Delete,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ZoomActual,
        Self::ZoomFit,
        Self::Close,
    ];

    pub fn all() -> impl Iterator<Item = Self> {
        Self::CAPTURES.into_iter().chain(Tool::ALL.map(Self::Tool)).chain(Self::COMMANDS)
    }

    pub const fn scope(self) -> Scope {
        match self {
            Self::Capture | Self::CaptureWindow | Self::CaptureScreen | Self::CaptureAllScreens => Scope::Global,
            _ => Scope::Editor,
        }
    }

    /// The name in the settings file. Renaming one loses people's shortcuts.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Capture => "capture",
            Self::CaptureWindow => "capture.window",
            Self::CaptureScreen => "capture.screen",
            Self::CaptureAllScreens => "capture.all-screens",
            Self::Tool(Tool::Select) => "tool.select",
            Self::Tool(Tool::Number) => "tool.number",
            Self::Tool(Tool::Arrow) => "tool.arrow",
            Self::Tool(Tool::Line) => "tool.line",
            Self::Tool(Tool::Rectangle) => "tool.rectangle",
            Self::Tool(Tool::Ellipse) => "tool.ellipse",
            Self::Tool(Tool::Pen) => "tool.pen",
            Self::Tool(Tool::Text) => "tool.text",
            Self::Tool(Tool::Bubble) => "tool.bubble",
            Self::Tool(Tool::Highlight) => "tool.highlight",
            Self::Tool(Tool::Obfuscate) => "tool.obfuscate",
            Self::Tool(Tool::Crop) => "tool.crop",
            Self::Tool(Tool::Resize) => "tool.resize",
            Self::Undo => "edit.undo",
            Self::Redo => "edit.redo",
            Self::Copy => "edit.copy",
            Self::CopyAndClose => "edit.copy-and-close",
            Self::Duplicate => "edit.duplicate",
            Self::Delete => "edit.delete",
            Self::Save => "file.save",
            Self::SaveAs => "file.save-as",
            Self::ZoomIn => "view.zoom-in",
            Self::ZoomOut => "view.zoom-out",
            Self::ZoomActual => "view.actual-size",
            Self::ZoomFit => "view.fit",
            Self::Close => "editor.close",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Capture => "Capture",
            Self::CaptureWindow => "Capture focused window",
            Self::CaptureScreen => "Capture full screen",
            Self::CaptureAllScreens => "Capture all screens",
            Self::Tool(tool) => tool.name(),
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Copy => "Copy",
            Self::CopyAndClose => "Copy and close",
            Self::Save => "Save",
            Self::SaveAs => "Save as",
            Self::Duplicate => "Duplicate",
            Self::Delete => "Delete",
            Self::ZoomIn => "Zoom in",
            Self::ZoomOut => "Zoom out",
            Self::ZoomActual => "Actual size",
            Self::ZoomFit => "Fit to window",
            Self::Close => "Close editor",
        }
    }

    pub fn default_shortcut(self) -> Option<Shortcut> {
        let plain = |key: u8| Some(Shortcut::plain(u16::from(key)));
        let ctrl = |key: u16| Some(Shortcut::ctrl(key));
        match self {
            Self::Capture => Some(Shortcut::plain(vk::PRINT_SCREEN)),
            Self::CaptureWindow => Some(Shortcut { alt: true, ..Shortcut::plain(vk::PRINT_SCREEN) }),
            Self::CaptureScreen => ctrl(vk::PRINT_SCREEN),
            Self::CaptureAllScreens => None,
            Self::Tool(Tool::Select) => plain(b'V'),
            Self::Tool(Tool::Number) => plain(b'N'),
            Self::Tool(Tool::Arrow) => plain(b'A'),
            Self::Tool(Tool::Line) => plain(b'L'),
            Self::Tool(Tool::Rectangle) => plain(b'R'),
            Self::Tool(Tool::Ellipse) => plain(b'E'),
            Self::Tool(Tool::Pen) => plain(b'P'),
            Self::Tool(Tool::Text) => plain(b'T'),
            Self::Tool(Tool::Bubble) => plain(b'S'),
            Self::Tool(Tool::Highlight) => plain(b'H'),
            Self::Tool(Tool::Obfuscate) => plain(b'O'),
            Self::Tool(Tool::Crop) => plain(b'C'),
            Self::Tool(Tool::Resize) => plain(b'Z'),
            Self::Undo => ctrl(b'Z' as u16),
            Self::Redo => ctrl(b'Y' as u16),
            Self::Copy => ctrl(b'C' as u16),
            Self::CopyAndClose => ctrl(vk::ENTER),
            Self::Save => ctrl(b'S' as u16),
            Self::SaveAs => Some(Shortcut { shift: true, ..Shortcut::ctrl(b'S' as u16) }),
            Self::Duplicate => ctrl(b'D' as u16),
            Self::Delete => Some(Shortcut::plain(vk::DELETE)),
            Self::ZoomIn => ctrl(vk::OEM_PLUS),
            Self::ZoomOut => ctrl(vk::OEM_MINUS),
            Self::ZoomActual => ctrl(b'0' as u16),
            Self::ZoomFit => ctrl(b'1' as u16),
            Self::Close => ctrl(b'W' as u16),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::shortcut::{Verdict, check};

    #[test]
    fn ids_are_unique() {
        let ids: HashSet<&str> = Action::all().map(Action::id).collect();
        assert_eq!(ids.len(), Action::all().count());
    }

    #[test]
    fn defaults_are_allowed_and_do_not_clash() {
        let mut seen = HashSet::new();
        for action in Action::all() {
            if let Some(shortcut) = action.default_shortcut() {
                assert_eq!(check(shortcut, action.scope()), Verdict::Fine, "{}", action.name());
                assert!(seen.insert(shortcut), "{} uses a shortcut twice", action.name());
            }
        }
    }
}
