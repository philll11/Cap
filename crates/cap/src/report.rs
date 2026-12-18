//! Keeps a log, and tells the person when the program has to stop.
//!
//! The log never holds window titles, file names or anything else from the screen.

use std::{
    fs,
    panic::PanicHookInfo,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use tracing_appender::rolling::{RollingFileAppender, Rotation};
use windows::{
    Win32::{
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MESSAGEBOX_STYLE, MessageBoxW},
    },
    core::HSTRING,
};

use crate::{folders, identity};

const LOGS_KEPT: usize = 7;

/// Writes to one file per day in `folder`. Without a working folder the program runs without a log.
pub fn start(folder: &Path) {
    let _ = fs::create_dir_all(folder);
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("cap")
        .filename_suffix("log")
        .max_log_files(LOGS_KEPT)
        .build(folder);
    if let Ok(file) = file {
        let _ = tracing_subscriber::fmt().with_writer(file).with_ansi(false).with_target(false).try_init();
    }
    let folder = folder.to_owned();
    std::panic::set_hook(Box::new(move |info| crashed(&folder, info)));
    tracing::info!(version = identity::VERSION, "started");
}

fn crashed(folder: &Path, info: &PanicHookInfo<'_>) {
    // A fault while reporting a fault, or in several threads at once, must not open more windows.
    static REPORTED: AtomicBool = AtomicBool::new(false);
    if REPORTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let trace = std::backtrace::Backtrace::force_capture();
    // The symbols of a release are in a file of their own, so the report needs addresses, and where they count from.
    // SAFETY: a plain query about this program.
    let base = unsafe { GetModuleHandleW(None) }.map_or(0, |program| program.0 as usize);
    let report = write_report(folder, &format!("{info}\nLoaded at {base:#x}\n\n{trace:#}\n"));
    let place = report.map(|p| format!("\n\nThe details are in {}", p.display())).unwrap_or_default();
    say(&format!("{} found a fault in itself and has to stop.{place}", identity::NAME));
}

fn write_report(folder: &Path, details: &str) -> Option<PathBuf> {
    let at = folders::now();
    let name = format!(
        "crash {:04}-{:02}-{:02} {:02}{:02}{:02}.txt",
        at.year, at.month, at.day, at.hour, at.minute, at.second
    );
    let path = folder.join(name);
    fs::create_dir_all(folder).ok()?;
    fs::write(&path, format!("{} {}\n{details}", identity::FULL_NAME, identity::VERSION)).ok()?;
    Some(path)
}

/// Shows a message box and waits until it is closed.
pub fn say(text: &str) {
    let text = HSTRING::from(text);
    // On its own thread: a message box on the interface thread would run the program's window procedures again.
    let shown = std::thread::spawn(move || {
        let style = MESSAGEBOX_STYLE(MB_OK.0 | MB_ICONERROR.0 | MB_SETFOREGROUND.0 | MB_TOPMOST.0);
        // SAFETY: the texts outlive the call.
        unsafe { MessageBoxW(None, &text, &HSTRING::from(identity::FULL_NAME), style) };
    });
    let _ = shown.join();
}
