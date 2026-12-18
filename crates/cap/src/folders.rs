//! Where files go.

use std::{
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Foundation::GetLastError,
        System::{Com::CoTaskMemFree, SystemInformation::GetLocalTime},
        UI::{
            Shell::{
                FOLDERID_LocalAppData, FOLDERID_RoamingAppData, FOLDERID_Screenshots, ILCreateFromPathW, ILFree,
                KF_FLAG_CREATE, KF_FLAG_DONT_VERIFY, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath,
                SHOpenFolderAndSelectItems, ShellExecuteW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{Error, GUID, HSTRING, Result, w},
};

use crate::identity;
use cap_core::filename::Moment;

/// The program's own files.
#[derive(Clone, Debug)]
pub struct Folders {
    pub settings: PathBuf,
    pub logs: PathBuf,
}

impl Folders {
    /// Uses one folder for everything when `data_dir` is given.
    pub fn new(data_dir: Option<&Path>) -> Result<Self> {
        let (roaming, local) = match data_dir {
            Some(folder) => (folder.to_owned(), folder.to_owned()),
            None => (
                known(&FOLDERID_RoamingAppData, KF_FLAG_CREATE)?.join(identity::FULL_NAME),
                known(&FOLDERID_LocalAppData, KF_FLAG_CREATE)?.join(identity::FULL_NAME),
            ),
        };
        Ok(Self { settings: roaming.join("settings.toml"), logs: local.join("logs") })
    }
}

/// The Windows folder for screenshots. The person may have moved it, for example to OneDrive.
///
/// It may not exist yet, or be out of reach. Looking at it could hold up the windows, so that is left to saving.
pub fn screenshots() -> PathBuf {
    known(&FOLDERID_Screenshots, KF_FLAG_DONT_VERIFY)
        .unwrap_or_else(|_| std::env::home_dir().unwrap_or_default().join(r"Pictures\Screenshots"))
}

fn known(folder: &GUID, flag: KNOWN_FOLDER_FLAG) -> Result<PathBuf> {
    // SAFETY: Windows allocates the text, and it is freed once it is copied.
    unsafe {
        let path = SHGetKnownFolderPath(folder, flag, None)?;
        let copy = std::ffi::OsString::from_wide(path.as_wide()).into();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(copy)
    }
}

/// Opens a folder, a file or a web address in the program that Windows uses for it.
pub fn open(what: &Path) -> Result<()> {
    let what = HSTRING::from(what);
    // SAFETY: the text outlives the call.
    let result = unsafe { ShellExecuteW(None, w!("open"), &what, None, None, SW_SHOWNORMAL) };
    // Values above 32 mean success.
    if result.0 as usize > 32 { Ok(()) } else { Err(Error::from_thread()) }
}

/// Opens the folder of `file` with the file selected.
pub fn reveal(file: &Path) -> Result<()> {
    // SAFETY: the list is freed after the call that reads it.
    unsafe {
        let list = ILCreateFromPathW(&HSTRING::from(file));
        if list.is_null() {
            return Err(GetLastError().into());
        }
        let shown = SHOpenFolderAndSelectItems(list, None, 0);
        ILFree(Some(list));
        shown
    }
}

/// The name of the folder that a file is in, for messages. A drive has no name, so there it is the path.
pub fn folder_name(file: &Path) -> String {
    let folder = file.parent().unwrap_or(file);
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
}

/// The local date and time.
pub fn now() -> Moment {
    // SAFETY: a plain query.
    let t = unsafe { GetLocalTime() };
    Moment { year: t.wYear, month: t.wMonth, day: t.wDay, hour: t.wHour, minute: t.wMinute, second: t.wSecond }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_names_the_folder_or_the_drive() {
        let name = |file: &str| folder_name(Path::new(file));
        assert_eq!(name(r"C:\Pictures\Screenshots\a.png"), "Screenshots");
        assert_eq!(name(r"D:\a.png"), r"D:\");
        assert_eq!(name(r"\\server\share\a.png"), r"\\server\share\");
    }
}
