#![windows_subsystem = "windows"]

use std::process::ExitCode;

use cap::{
    app, identity,
    instance::{self, Instance},
    launch::{Command, Launch},
    report,
};
use windows::{Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID, core::HSTRING};

fn main() -> ExitCode {
    let launch = match Launch::parse(std::env::args_os().skip(1)) {
        Ok(launch) => launch,
        Err(argument) => {
            report::say(&format!("{} does not know {}.", identity::NAME, argument.to_string_lossy()));
            return ExitCode::FAILURE;
        }
    };
    let name = instance::name(launch.data_dir.as_deref());
    let claimed = match Instance::claim(&name) {
        Ok(claimed) => claimed,
        Err(error) => {
            report::say(&format!("{} could not start. {error}", identity::NAME));
            return ExitCode::FAILURE;
        }
    };
    let Some(_instance) = claimed else {
        // At sign-in nobody asked for a window.
        let done = launch.autostart || instance::send(&name, launch.command.unwrap_or(Command::Preferences));
        return if done { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    };
    if launch.command == Some(Command::Quit) {
        return ExitCode::SUCCESS;
    }
    // SAFETY: the text outlives the call. Without it, the taskbar groups the windows under the file name.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(identity::APP_USER_MODEL_ID)) };
    match app::run(&launch, &name) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "stopped");
            report::say(&format!("{} could not start. {error}", identity::NAME));
            ExitCode::FAILURE
        }
    }
}
