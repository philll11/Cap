//! Starting, stopping and starting again.

use std::fs;

use crate::driver::*;

#[test]
#[ignore = "takes over the desktop"]
fn quitting_with_marks_asks_first() {
    let _turn = desktop();
    let board = Board::open();
    let mut cap = Cap::start("quitting", "");
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let editor = cap.editor();
    press(&[u16::from(b'N')]);
    click(editor.middle());
    let quit = cap.ask_to_quit();
    editor.click_on("Cancel");
    assert!(!quit.wait(), "the answer was Cancel");
    assert!(cap.is_running() && cap.find("Screenshot").is_some());
    let quit = cap.ask_to_quit();
    editor.click_on("Discard");
    assert!(quit.wait(), "the answer was Discard");
    assert!(!cap.is_running());
}

#[test]
#[ignore = "takes over the desktop"]
fn windows_does_not_shut_down_over_marks() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("shutdown", "");
    assert!(cap.lets_the_session_end(), "nothing would be lost");
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let editor = cap.editor();
    assert!(cap.lets_the_session_end(), "the picture is on the clipboard");
    press(&[u16::from(b'N')]);
    click(editor.middle());
    until("the mark counts", || (!cap.lets_the_session_end()).then_some(()));
}

#[test]
#[ignore = "takes over the desktop"]
fn damaged_settings_are_set_aside() {
    let _turn = desktop();
    let cap = Cap::start("damaged", "styles = 5\n");
    // The shortcuts in the file still work, or `start` would have waited in vain.
    let kept = fs::read_to_string(cap.folder().join("settings.damaged.toml")).expect("the old file is there");
    assert!(kept.contains("styles = 5"), "{kept}");
    until("the icon next to the clock", || cap.has_icon().then_some(()));
}

#[test]
#[ignore = "takes over the desktop"]
fn a_second_start_opens_the_preferences() {
    let _turn = desktop();
    let mut cap = Cap::start("second", "");
    assert!(cap.start_again("--preferences"));
    cap.window("Preferences");
    assert!(cap.start_again("--quit"));
    assert!(!cap.is_running());
    until("the shortcut is free again", || is_free(F20).then_some(()));
}
