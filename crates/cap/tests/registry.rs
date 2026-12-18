//! What the program changes in the registry of the person, tried on a registry file that only this test program sees.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use cap::{app::undo_windows_changes, autostart, identity::RUN_VALUE, launch::Launch, print_screen};
use windows::{
    Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_ALL_ACCESS, REG_PROCESS_APPKEY, RegLoadAppKeyW, RegOverridePredefKey,
    },
    core::HSTRING,
};
use windows_registry::CURRENT_USER;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Puts an empty registry in the place of the real one, for one test at a time.
fn registry() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let name = format!("registry-{:?}", std::thread::current().id()).replace(['(', ')'], "-");
    let file = folder(&name).join("user.dat");
    let mut root = HKEY::default();
    // SAFETY: the text and `root` outlive the calls. The key stays open, because the program uses it from now on.
    unsafe {
        RegLoadAppKeyW(&HSTRING::from(file.as_path()), &mut root, KEY_ALL_ACCESS.0, REG_PROCESS_APPKEY, None)
            .ok()
            .expect("load the file");
        RegOverridePredefKey(HKEY_CURRENT_USER, Some(root)).ok().expect("use the file in place of the real registry");
    }
    assert!(CURRENT_USER.open("Software").is_err(), "this is the real registry");
    turn
}

fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("registry").join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("make the folder");
    folder
}

/// Does what the uninstaller asks for, and returns what the settings say afterwards.
fn uninstalled(name: &str, settings: Option<&str>) -> Option<String> {
    let folder = folder(name);
    let file = folder.join("settings.toml");
    if let Some(settings) = settings {
        fs::write(&file, settings).expect("write the settings");
    }
    undo_windows_changes(&Launch { uninstall: true, data_dir: Some(folder), ..Launch::default() });
    fs::read_to_string(&file).ok()
}

#[test]
fn uninstalling_gives_print_screen_back_and_lets_the_next_installation_ask() {
    let _turn = registry();
    for (name, damage) in [("fine", ""), ("damaged", "styles = 5\n")] {
        print_screen::set_windows_has_it(false).unwrap();
        let settings = format!("{damage}welcomed = true\ntook-print-screen = true\nfolder = \"D:/Shots\"\n");
        let left = uninstalled(name, Some(&settings)).unwrap();
        assert!(print_screen::windows_has_it(), "{name}");
        for line in ["welcomed = false", "took-print-screen = false", "folder = \"D:/Shots\""] {
            assert!(left.contains(line), "{name}: {line} is missing from:\n{left}");
        }
    }
}

#[test]
fn uninstalling_changes_only_what_the_program_changed() {
    let _turn = registry();
    print_screen::set_windows_has_it(false).unwrap();
    let left = uninstalled("untaken", Some("welcomed = true\n")).unwrap();
    assert!(!print_screen::windows_has_it() && left.contains("welcomed = false"), "{left}");
    assert_eq!(uninstalled("unused", None), None);
}

#[test]
fn the_entry_for_the_sign_in_follows_the_program() {
    let _turn = registry();
    let entry = || CURRENT_USER.open(RUN).and_then(|key| key.get_string(RUN_VALUE)).ok();
    let write = |program: &Path| {
        let text = format!("\"{}\" --autostart", program.display());
        CURRENT_USER.create(RUN).and_then(|key| key.set_string(RUN_VALUE, text)).unwrap();
    };
    let here = std::env::current_exe().unwrap();

    autostart::repair(true);
    assert_eq!(entry(), None, "nobody asked for an entry");

    write(&here.with_extension("gone"));
    autostart::repair(false);
    assert!(entry().unwrap().contains(&here.display().to_string()));

    // Windows starts the old copy of somebody who has two, and the old copy must not push the new one out.
    let other = here.parent().unwrap();
    write(other);
    autostart::repair(false);
    assert!(entry().unwrap().contains(&format!("\"{}\"", other.display())));
}
