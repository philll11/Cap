//! Asks for a file or a folder, with the dialogs of Windows.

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
            Common::COMDLG_FILTERSPEC, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog,
            IFileDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, Result, w},
};

use crate::app::{App, app};

/// Asks where to save a screenshot. `done` gets `None` after Cancel.
pub fn save_as(owner: Option<HWND>, suggested: PathBuf, done: impl FnOnce(&Rc<App>, Option<PathBuf>) + Send + 'static) {
    ask(owner, move |owner| save_dialog(owner, &suggested), done);
}

pub fn choose_folder(
    owner: Option<HWND>,
    current: PathBuf,
    done: impl FnOnce(&Rc<App>, Option<PathBuf>) + Send + 'static,
) {
    ask(owner, move |owner| folder_dialog(owner, &current), done);
}

/// Shows a dialog on its own thread, because Slint does not draw while another window's loop is running.
fn ask(
    owner: Option<HWND>,
    show: impl FnOnce(Option<HWND>) -> Result<Option<PathBuf>> + Send + 'static,
    done: impl FnOnce(&Rc<App>, Option<PathBuf>) + Send + 'static,
) {
    let owner = owner.map(|o| o.0 as usize);
    std::thread::spawn(move || {
        let chosen = Com::start().and_then(|_com| show(owner.map(|o| HWND(o as *mut _)))).unwrap_or_else(|error| {
            tracing::error!(%error, "cannot show the dialog");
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

fn save_dialog(owner: Option<HWND>, suggested: &Path) -> Result<Option<PathBuf>> {
    let name = suggested.file_name().unwrap_or_default();
    // SAFETY: every text outlives the call that reads it.
    unsafe {
        let dialog: IFileDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("PNG image"), pszSpec: w!("*.png") }])?;
        dialog.SetDefaultExtension(w!("png"))?;
        dialog.SetFileName(&HSTRING::from(name))?;
        show(&dialog, owner, suggested.parent())
    }
}

fn folder_dialog(owner: Option<HWND>, current: &Path) -> Result<Option<PathBuf>> {
    // SAFETY: plain calls on an interface of this thread.
    unsafe {
        let dialog: IFileDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(w!("Screenshots folder"))?;
        show(&dialog, owner, Some(current))
    }
}

/// Starts in `folder`, or in the folder that was used last when it does not exist.
fn show(dialog: &IFileDialog, owner: Option<HWND>, folder: Option<&Path>) -> Result<Option<PathBuf>> {
    // SAFETY: every text outlives the call that reads it, and the returned path is freed once it is copied.
    unsafe {
        if let Some(folder) = folder
            && let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None)
        {
            let _ = dialog.SetFolder(&folder);
        }
        match dialog.Show(owner) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            shown => shown?,
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let chosen = PathBuf::from(HSTRING::from_wide(path.as_wide()).to_os_string());
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(chosen))
    }
}
