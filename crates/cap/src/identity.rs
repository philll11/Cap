//! Every name the program gives itself, in one place.

/// Shown in windows and in the tray.
pub const NAME: &str = "Cap";
/// Folders, the Start menu and the list of installed apps. "Cap" alone belongs to another program.
pub const FULL_NAME: &str = "Cap Screenshot";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
/// The licences of everything inside the program. The installer and the archive put it next to the program.
pub const NOTICES: &str = "THIRD-PARTY-NOTICES.html";
/// Groups the windows on the taskbar. The installer gives its shortcut the same value.
pub const APP_USER_MODEL_ID: &str = "philll11.CapScreenshot";
/// The value under the Run key that starts the program at sign-in.
pub const RUN_VALUE: &str = "CapScreenshot";
/// Mutex, window class and window message of the running program.
pub const INSTANCE: &str = "CapScreenshot.Instance";
