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

/// Corrects the entry after the program was moved. The copy that the person opens takes the entry over from another
/// one, such as the version before it in another folder.
pub fn repair(is_by_hand: bool) {
    let Ok(entry) = CURRENT_USER.open(RUN).and_then(|key| key.get_string(RUN_VALUE)) else { return };
    let Ok(program) = std::env::current_exe() else { return };
    // A build from the source must not take the place of the installed program.
    let takes_over = is_by_hand && !cfg!(debug_assertions);
    if leads_astray(&entry, &program, takes_over) {
        let _ = CURRENT_USER.create(RUN).and_then(|key| key.set_string(RUN_VALUE, command(&program)));
    }
}

fn leads_astray(entry: &str, program: &Path, takes_over: bool) -> bool {
    program_in(entry).is_some_and(|started| {
        !started.exists() || (takes_over && !started.as_os_str().eq_ignore_ascii_case(program.as_os_str()))
    })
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
    fn an_entry_follows_the_copy_that_the_person_opens() {
        let here = std::env::current_exe().unwrap();
        let other = here.parent().unwrap();
        let same = PathBuf::from(here.to_string_lossy().to_uppercase());
        assert!(leads_astray(&command(other), &here, true));
        assert!(!leads_astray(&command(other), &here, false));
        assert!(!leads_astray(&command(&same), &here, true));
        assert!(leads_astray(&command(&here.with_extension("gone")), &here, false));
        assert!(!leads_astray("something else", &here, true));
    }

    #[test]
    fn entries_count_as_allowed_unless_windows_says_otherwise() {
        assert!(is_approved(&[2, 0, 0]) && is_approved(&[6]) && is_approved(&[]));
        assert!(!is_approved(&[3, 0, 0]) && !is_approved(&[7]));
    }
}
