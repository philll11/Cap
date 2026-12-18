//! Asks where to save a screenshot, with the dialog of Windows.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FileSaveDialog, IFileSaveDialog, IShellItem, SHCreateItemFromParsingName,
            SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, Result, w},
};

use crate::app::{App, app};

/// Shows the dialog in front of `owner`, and passes on the chosen file, or `None` after Cancel.
///
/// It runs on its own thread, because Slint does not draw while another window's loop is running.
pub fn ask(owner: Option<HWND>, suggested: PathBuf, done: impl FnOnce(&Rc<App>, Option<PathBuf>) + Send + 'static) {
    let owner = owner.map(|o| o.0 as usize);
    std::thread::spawn(move || {
        let chosen = show(owner.map(|o| HWND(o as *mut _)), &suggested).unwrap_or_else(|error| {
            tracing::error!(%error, "cannot ask where to save");
            None
        });
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(app) = app() {
                done(&app, chosen);
            }
        });
    });
}

/// Initialises COM for one thread.
struct Com;

impl Com {
    fn start() -> Result<Self> {
        // SAFETY: the thread is new, and `drop` balances the call.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: every interface of this thread is gone by now.
        unsafe { CoUninitialize() };
    }
}

fn show(owner: Option<HWND>, suggested: &Path) -> Result<Option<PathBuf>> {
    let _com = Com::start()?;
    let name = suggested.file_name().unwrap_or_default();
    // SAFETY: every text outlives the call that reads it, and the returned path is freed once it is copied.
    unsafe {
        let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("PNG image"), pszSpec: w!("*.png") }])?;
        dialog.SetDefaultExtension(w!("png"))?;
        dialog.SetFileName(&HSTRING::from(name))?;
        if let Some(folder) = suggested.parent() {
            let _ = std::fs::create_dir_all(folder);
            // Without a folder the dialog starts in the one that was used last.
            if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None) {
                let _ = dialog.SetFolder(&folder);
            }
        }
        match dialog.Show(owner) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            shown => shown?,
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let chosen = PathBuf::from(String::from_utf16_lossy(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(chosen))
    }
}
