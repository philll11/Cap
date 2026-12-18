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

#[test]
#[ignore = "takes over the desktop"]
fn the_keyboard_stays_in_the_row_whose_button_disappears() {
    let _turn = desktop();
    let cap = Cap::start("row", COPY_ONLY);
    assert!(cap.start_again("--preferences"));
    let preferences = cap.window("Preferences");
    preferences.click_on("Shortcuts");
    preferences.click_on("Capture, shortcut F20");
    wait_for_keys("Press the new shortcut for Capture");
    press(&[ESC]);
    wait_for_keys("Capture, shortcut F20");
    press(&[TAB]);
    wait_for_keys("Reset to Print Screen");
    press(&[TAB]);
    wait_for_keys("Remove shortcut of Capture");
    press(&[ENTER]);
    wait_for_keys("Capture, shortcut none");
    press(&[ESC]);
    cap.wait_until_gone("Preferences");
}

#[test]
#[ignore = "takes over the desktop"]
fn the_reason_for_a_refused_key_is_in_view() {
    let _turn = desktop();
    let cap = Cap::start("refused", COPY_ONLY);
    assert!(cap.start_again("--preferences"));
    let preferences = cap.window("Preferences");
    preferences.click_on("Shortcuts");
    // Backwards from the button below the list to the field in its last row.
    for control in ["Reset all shortcuts", "Remove shortcut of Close editor", "Close editor, shortcut Ctrl + W"] {
        press(&[SHIFT, TAB]);
        wait_for_keys(control);
    }
    press(&[ENTER]);
    wait_for_keys("Press the new shortcut for Close editor");
    press(&[u16::from(b'5')]);
    let below = preferences.control("Reset all shortcuts").expect("the button below the list");
    until("the reason is above the button", || {
        let reason = preferences.control("Digits set the number of a badge. Choose another.")?;
        (reason.bottom > reason.top && reason.bottom <= below.top).then_some(())
    });
}

#[test]
#[ignore = "takes over the desktop"]
fn the_question_before_a_reset_gives_the_keyboard_back() {
    let _turn = desktop();
    let cap = Cap::start("reset", COPY_ONLY);
    assert!(cap.start_again("--preferences"));
    let preferences = cap.window("Preferences");
    preferences.click_on("Shortcuts");
    preferences.click_on("Reset all shortcuts");
    wait_for_keys("Reset all");
    press(&[ESC]);
    wait_for_keys("Reset all shortcuts");
    assert!(cap.find("Preferences").is_some(), "Esc closed the window");
}
