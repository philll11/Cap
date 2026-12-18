//! Preferences.

use std::fs;

use crate::driver::*;

#[test]
#[ignore = "takes over the desktop"]
fn a_new_shortcut_works_at_once() {
    const F19: u16 = 0x82;
    let _turn = desktop();
    let cap = Cap::start("shortcut", COPY_ONLY);
    assert!(cap.start_again("--preferences"));
    let preferences = cap.window("Preferences");
    preferences.click_on("Shortcuts");
    preferences.click_on("Capture, shortcut F20");
    press(&[F19]);
    until("the new shortcut is taken", || (!is_free(F19)).then_some(()));
    until("the old shortcut is free", || is_free(F20).then_some(()));
    press(&[F19]);
    until("the screen freezes", || cap.is_frozen().then_some(()));
    press(&[ESC]);
    let settings = fs::read_to_string(cap.folder().join("settings.toml")).expect("read the settings");
    assert!(settings.contains("F19"), "{settings}");
}

#[test]
#[ignore = "takes over the desktop"]
fn a_change_that_cannot_be_saved_is_told() {
    let _turn = desktop();
    let cap = Cap::start("unsaved", COPY_ONLY);
    // A folder with the name of the file that the program writes first.
    fs::create_dir(cap.folder().join("settings.toml.new")).expect("make the folder");
    assert!(cap.start_again("--preferences"));
    cap.window("Preferences").click_on("Open the editor");
    cap.wait_until_it_says("The settings could not be saved. Changes are lost when Cap closes.");
}
