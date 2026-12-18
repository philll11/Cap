//! Keeps one copy of the program running, and lets later copies talk to it.

use std::{
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM},
        System::Threading::{CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW,
        },
    },
    core::{HSTRING, Result},
};

use crate::{identity, launch::Command};

/// How long a copy that is still starting may take to create its window.
const STARTING: Duration = Duration::from_secs(2);
/// How long `--quit` waits. The person may first have to answer a question about unsaved marks.
const QUITTING: Duration = Duration::from_secs(60);

/// The name of the mutex, the window class and the window message. Copies with their own folder do not meet.
pub fn name(data_dir: Option<&Path>) -> String {
    match data_dir {
        None => identity::INSTANCE.to_owned(),
        Some(folder) => {
            // FNV-1a: the standard hasher may give other numbers in another version of the program.
            let folder = folder.as_os_str().to_string_lossy().to_lowercase();
            let hash = folder
                .bytes()
                .fold(0xCBF2_9CE4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3));
            format!("{}.{hash:016x}", identity::INSTANCE)
        }
    }
}

/// Held by the copy that runs.
pub struct Instance(HANDLE);

impl Instance {
    /// Returns `None` when another copy runs already.
    pub fn claim(name: &str) -> Result<Option<Self>> {
        // SAFETY: the handle is closed on every path. `GetLastError` follows the call it belongs to.
        unsafe {
            let mutex = CreateMutexW(None, false, &HSTRING::from(format!("Local\\{name}")))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(mutex);
                return Ok(None);
            }
            Ok(Some(Self(mutex)))
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the handle is ours.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Asks the running copy to do something. Returns whether it got the message, and for `Quit` whether it ended.
pub fn send(name: &str, command: Command) -> bool {
    let wide = HSTRING::from(name);
    let started = Instant::now();
    let window = loop {
        // SAFETY: the text outlives the call.
        match unsafe { FindWindowW(&wide, None) } {
            Ok(window) => break window,
            Err(_) if started.elapsed() < STARTING => sleep(Duration::from_millis(50)),
            Err(_) => return false,
        }
    };
    // SAFETY: the window may have closed in the meantime, and then each call just fails.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        // This copy was started by the person, so it may hand the foreground to the other one.
        let _ = AllowSetForegroundWindow(process);
        let running = OpenProcess(PROCESS_SYNCHRONIZE, false, process);
        let sent = post(window, &wide, command);
        let Ok(running) = running else { return sent };
        let ended =
            command != Command::Quit || WaitForSingleObject(running, QUITTING.as_millis() as u32) == WAIT_OBJECT_0;
        let _ = CloseHandle(running);
        sent && ended
    }
}

/// # Safety
/// A plain message without pointers, so any window will do.
unsafe fn post(window: HWND, name: &HSTRING, command: Command) -> bool {
    // SAFETY: the text outlives the call.
    unsafe {
        let message = RegisterWindowMessageW(name);
        PostMessageW(Some(window), message, WPARAM(command as usize), LPARAM(0)).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_copy_can_claim_a_name() {
        let name = name(Some(Path::new("C:\\a test folder")));
        let first = Instance::claim(&name).unwrap();
        assert!(first.is_some());
        assert!(Instance::claim(&name).unwrap().is_none());
        drop(first);
        assert!(Instance::claim(&name).unwrap().is_some());
    }

    #[test]
    fn copies_with_their_own_folder_have_their_own_name() {
        let named = |folder: &str| name(Some(Path::new(folder)));
        assert_eq!(named("C:\\Temp"), named("c:\\temp"));
        assert_ne!(named("C:\\Temp"), named("C:\\Temp2"));
        assert_ne!(named("C:\\Temp"), name(None));
    }
}
