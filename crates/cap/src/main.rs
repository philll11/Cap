#![windows_subsystem = "windows"]

use std::process::ExitCode;

use cap::{
    app, identity,
    instance::{self, Start},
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
    let ends = launch.uninstall || launch.command == Some(Command::Quit);
    let command = if ends { Command::Quit } else { launch.command.unwrap_or(Command::Preferences) };
    let mut start = instance::start(&name);
    // Only a start by hand replaces another version. A forgotten script or an old entry for the sign-in must not.
    if let Ok(Start::Ask(window)) = start
        && launch.is_by_hand()
        && instance::is_other_version(window)
    {
        if !instance::send(&name, window, Command::Quit) {
            report::say(&format!(
                "Another version of {} did not close. It may have a screenshot with marks that are not saved. \
                 Close it, and then start this one again.",
                identity::NAME
            ));
            return ExitCode::FAILURE;
        }
        start = instance::start(&name);
    }
    let _instance = match start {
        Ok(Start::Run(instance)) => instance,
        // At sign-in nobody asked for a window.
        Ok(_) if launch.autostart => return ExitCode::SUCCESS,
        Ok(Start::Ask(window)) => {
            if !instance::send(&name, window, command) {
                return ExitCode::FAILURE;
            }
            if launch.uninstall {
                app::undo_windows_changes(&launch);
            }
            return ExitCode::SUCCESS;
        }
        Ok(Start::Busy) => {
            if !ends {
                report::say(&format!("{} is still saving a screenshot. Try again in a moment.", identity::NAME));
            }
            return ExitCode::FAILURE;
        }
        Err(error) => {
            report::say(&format!("{} could not start. {error}", identity::NAME));
            return ExitCode::FAILURE;
        }
    };
    if launch.uninstall {
        app::undo_windows_changes(&launch);
    }
    if ends {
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
