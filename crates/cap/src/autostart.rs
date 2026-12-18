//! Starts the program at sign-in, through the Run key of the current user.

use std::path::{Path, PathBuf};

use windows_registry::{CURRENT_USER, Result};

use crate::identity::RUN_VALUE;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager and the Windows settings remember that the person switched an entry off.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// Whether Windows will start the program at sign-in.
pub fn is_on() -> bool {
    let entry = CURRENT_USER.open(RUN).and_then(|key| key.get_string(RUN_VALUE));
    let approval = CURRENT_USER.open(APPROVED).and_then(|key| key.get_bytes(RUN_VALUE));
    entry.is_ok() && approval.map_or(true, |bytes| is_approved(&bytes))
}

pub fn set(on: bool) -> Result<()> {
    if !on {
        return remove(RUN);
    }
    let program = std::env::current_exe().map_err(windows::core::Error::from)?;
    // An entry that was switched off in Task Manager stays off as long as Windows remembers it.
    remove(APPROVED)?;
    CURRENT_USER.create(RUN)?.set_string(RUN_VALUE, command(&program))
}

/// Corrects the entry after the program was moved.
pub fn repair() {
    let Ok(entry) = CURRENT_USER.open(RUN).and_then(|key| key.get_string(RUN_VALUE)) else { return };
    let is_gone = program_in(&entry).is_some_and(|program| !program.exists());
    if is_gone && let Ok(program) = std::env::current_exe() {
        let _ = CURRENT_USER.create(RUN).and_then(|key| key.set_string(RUN_VALUE, command(&program)));
    }
}

fn remove(path: &str) -> Result<()> {
    let Ok(key) = CURRENT_USER.options().read().write().open(path) else { return Ok(()) };
    if key.get_type(RUN_VALUE).is_ok() { key.remove_value(RUN_VALUE) } else { Ok(()) }
}

fn command(program: &Path) -> String {
    format!("\"{}\" --autostart", program.display())
}

fn program_in(command: &str) -> Option<PathBuf> {
    command.strip_prefix('"')?.split_once('"').map(|(program, _)| program.into())
}

/// Windows stores 2 or 6 in the first byte of an allowed entry, and 3 or 7 in one that was switched off.
fn is_approved(bytes: &[u8]) -> bool {
    bytes.first().is_none_or(|b| b & 1 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_leads_back_to_the_program() {
        let program = Path::new(r"C:\Program Files\Cap Screenshot\cap-snip.exe");
        assert_eq!(program_in(&command(program)).as_deref(), Some(program));
        assert_eq!(program_in("cap-snip.exe"), None);
    }

    #[test]
    fn entries_count_as_allowed_unless_windows_says_otherwise() {
        assert!(is_approved(&[2, 0, 0]) && is_approved(&[6]) && is_approved(&[]));
        assert!(!is_approved(&[3, 0, 0]) && !is_approved(&[7]));
    }
}
