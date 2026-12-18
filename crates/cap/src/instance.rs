//! Keeps one copy of the program running, and lets later copies talk to it.

use std::{
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WAIT_OBJECT_0,
            WPARAM,
        },
        System::Threading::{
            CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, OpenProcess, PROCESS_SYNCHRONIZE, SetEvent,
            WaitForMultipleObjects,
        },
        UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, FindWindowW, GetWindowTextW, GetWindowThreadProcessId, PostMessageW,
            RegisterWindowMessageW,
        },
    },
    core::{HSTRING, Result},
};

use crate::{identity, launch::Command};

/// How long to wait for a copy that does not listen. It is still starting, or finishes its last saves.
const BETWEEN: Duration = Duration::from_secs(10);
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

/// The title of the window that other copies find. It tells them which version runs. The installer looks for it too.
pub fn title() -> String {
    format!("{} {}", identity::FULL_NAME, identity::VERSION)
}

/// The title of that window once the program only finishes its last saves and handles no more messages.
pub const STOPPING: &str = "Cap Screenshot is stopping";

fn title_of(window: HWND) -> String {
    let mut text = [0; 64];
    // SAFETY: the buffer outlives the call. Windows reads the title of another program without asking that program.
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..length as usize])
}

/// Whether the copy with this window is another version. Version 0.1.0 has no title.
pub fn is_other_version(window: HWND) -> bool {
    title_of(window) != title()
}

/// Held by the copy that runs.
pub struct Instance(HANDLE);

impl Instance {
    /// Returns `None` when another copy runs already.
    pub fn claim(name: &str) -> Result<Option<Self>> {
        // SAFETY: the handle is closed on every path. `GetLastError` follows the call it belongs to.
        unsafe {
            let mutex = match CreateMutexW(None, false, &HSTRING::from(format!("Local\\{name}"))) {
                // The other copy runs as administrator, and this one does not.
                Err(error) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => return Ok(None),
                created => created?,
            };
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

/// What a copy that just started has to do.
pub enum Start {
    /// No other copy runs.
    Run(Instance),
    /// Another copy runs, and its window takes messages.
    Ask(HWND),
    /// Another copy runs, but does not listen.
    Busy,
}

/// Claims `name`, or finds the copy that has it.
pub fn start(name: &str) -> Result<Start> {
    let started = Instant::now();
    loop {
        if let Some(instance) = Instance::claim(name)? {
            return Ok(Start::Run(instance));
        }
        // SAFETY: the text outlives the call.
        if let Ok(window) = unsafe { FindWindowW(&HSTRING::from(name), None) }
            && title_of(window) != STOPPING
        {
            return Ok(Start::Ask(window));
        }
        if started.elapsed() > BETWEEN {
            return Ok(Start::Busy);
        }
        sleep(Duration::from_millis(50));
    }
}

/// The event that tells a waiting `Quit` that the person wants to keep the program open.
fn stays(name: &str) -> HSTRING {
    HSTRING::from(format!("Local\\{name}.Stays"))
}

/// Answers whoever waits for this copy to quit.
pub fn stay(name: &str) {
    // SAFETY: the handle is closed again. Without anyone waiting, there is no event.
    unsafe {
        if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, &stays(name)) {
            let _ = SetEvent(event);
            let _ = CloseHandle(event);
        }
    }
}

/// Asks the running copy to do something. Returns whether it got the message, and for `Quit` whether it ended.
pub fn send(name: &str, window: HWND, command: Command) -> bool {
    let wide = HSTRING::from(name);
    // SAFETY: the window may have closed in the meantime, and then each call just fails.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        // This copy was started by the person, so it may hand the foreground to the other one.
        let _ = AllowSetForegroundWindow(process);
        if command != Command::Quit {
            return post(window, &wide, command);
        }
        let (Ok(running), Ok(stays)) =
            (OpenProcess(PROCESS_SYNCHRONIZE, false, process), CreateEventW(None, true, false, &stays(name)))
        else {
            return post(window, &wide, command);
        };
        let sent = post(window, &wide, command);
        let ended =
            sent && WaitForMultipleObjects(&[running, stays], false, QUITTING.as_millis() as u32) == WAIT_OBJECT_0;
        let _ = CloseHandle(running);
        let _ = CloseHandle(stays);
        ended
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
    fn a_copy_that_runs_as_administrator_counts_as_running() {
        use windows::Win32::Security::{
            ACL, ACL_REVISION, InitializeAcl, InitializeSecurityDescriptor, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
            SECURITY_DESCRIPTOR, SetSecurityDescriptorDacl,
        };
        let name = name(Some(Path::new("C:\\an administrator")));
        let (mut nobody, mut descriptor) = (ACL::default(), SECURITY_DESCRIPTOR::default());
        let pointer = PSECURITY_DESCRIPTOR((&raw mut descriptor).cast());
        // SAFETY: the structures outlive the calls, and the list that lets nobody in has room for no entries.
        let mutex = unsafe {
            InitializeAcl(&mut nobody, size_of::<ACL>() as u32, ACL_REVISION).unwrap();
            InitializeSecurityDescriptor(pointer, 1).unwrap();
            SetSecurityDescriptorDacl(pointer, true, Some(&nobody), false).unwrap();
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: pointer.0,
                bInheritHandle: false.into(),
            };
            CreateMutexW(Some(&attributes), false, &HSTRING::from(format!("Local\\{name}"))).unwrap()
        };
        assert!(Instance::claim(&name).unwrap().is_none());
        // SAFETY: the handle comes from the call above.
        unsafe { CloseHandle(mutex).unwrap() };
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
