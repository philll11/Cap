//! What the command line asks for.

use std::{ffi::OsString, path::PathBuf};

/// What a second start asks the running program to do. The numbers travel in a window message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Command {
    Preferences = 1,
    Capture = 2,
    CaptureWindow = 3,
    CaptureScreen = 4,
    Quit = 5,
}

impl Command {
    const ALL: [(Self, &str); 5] = [
        (Self::Preferences, "--preferences"),
        (Self::Capture, "--capture"),
        (Self::CaptureWindow, "--capture-window"),
        (Self::CaptureScreen, "--capture-screen"),
        (Self::Quit, "--quit"),
    ];

    pub fn from_number(number: usize) -> Option<Self> {
        Self::ALL.iter().map(|(command, _)| *command).find(|command| *command as usize == number)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub command: Option<Command>,
    /// Windows started the program at sign-in, so nobody is waiting for a window.
    pub autostart: bool,
    /// The uninstaller asks the program to stop and to undo what it changed in Windows.
    pub uninstall: bool,
    /// Keeps settings and logs here, and runs next to a copy that uses another folder.
    pub data_dir: Option<PathBuf>,
}

impl Launch {
    /// Whether the person just opened the program. Windows, a script or the uninstaller asks for something specific.
    pub fn is_by_hand(&self) -> bool {
        self.command.is_none() && !self.autostart && !self.uninstall
    }

    /// Reads the arguments after the program's own name. Returns the first one that makes no sense.
    pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Self, OsString> {
        let mut launch = Self::default();
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            let command = Command::ALL.iter().find(|(_, name)| argument == *name);
            if let Some((command, _)) = command {
                launch.command = Some(*command);
            } else if argument == "--autostart" {
                launch.autostart = true;
            } else if argument == "--prepare-uninstall" {
                launch.uninstall = true;
            } else if argument == "--data-dir" {
                launch.data_dir = Some(arguments.next().ok_or(argument)?.into());
            } else {
                return Err(argument);
            }
        }
        Ok(launch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Launch, OsString> {
        Launch::parse(text.split_whitespace().map(OsString::from))
    }

    #[test]
    fn arguments_come_in_any_order() {
        let launch = parse("--data-dir C:\\x --capture-window").unwrap();
        assert_eq!(launch.command, Some(Command::CaptureWindow));
        assert_eq!(launch.data_dir, Some("C:\\x".into()));
        assert!(parse("--autostart").unwrap().autostart);
        assert!(parse("--prepare-uninstall").unwrap().uninstall);
        assert_eq!(parse("").unwrap(), Launch::default());
    }

    #[test]
    fn only_a_start_without_a_task_is_by_hand() {
        assert!(parse("").unwrap().is_by_hand() && parse("--data-dir C:\\x").unwrap().is_by_hand());
        for task in ["--autostart", "--prepare-uninstall", "--capture", "--preferences", "--quit"] {
            assert!(!parse(task).unwrap().is_by_hand(), "{task}");
        }
    }

    #[test]
    fn mistakes_are_reported() {
        assert_eq!(parse("--quit --captur").unwrap_err(), "--captur");
        assert_eq!(parse("--data-dir").unwrap_err(), "--data-dir");
    }

    #[test]
    fn every_command_survives_the_message() {
        for (command, _) in Command::ALL {
            assert_eq!(Command::from_number(command as usize), Some(command));
        }
        assert_eq!(Command::from_number(0), None);
    }
}
