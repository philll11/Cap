//! Starting, stopping and starting again.

use std::{fs, thread::sleep, time::Duration};

use crate::driver::*;

/// Opens an editor with one mark that is neither copied nor saved.
fn leave_a_mark(board: &Board, cap: &Cap) {
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let editor = cap.editor();
    press(&[u16::from(b'N')]);
    click(editor.middle());
    until("the mark counts", || (!cap.lets_the_session_end()).then_some(()));
}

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
fn a_capture_takes_quit_back() {
    let _turn = desktop();
    let board = Board::open();
    let mut cap = Cap::start("used", "");
    leave_a_mark(&board, &cap);
    let editor = cap.editor();
    let quit = cap.ask_to_quit();
    until("the question", || editor.control("Discard"));
    cap.freeze();
    press(&[ESC]);
    assert!(!quit.wait(), "the program is in use");
    editor.click_on("Discard");
    cap.wait_until_gone("Screenshot");
    cap.freeze();
    press(&[ESC]);
    assert!(cap.is_running());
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
    cap.wait_until_it_says("Some settings could not be read. The old file was kept as settings.damaged.toml.");
}

#[test]
#[ignore = "takes over the desktop"]
fn damaged_settings_are_told_before_a_shortcut_that_does_not_work() {
    let _turn = desktop();
    let _taken = Taken::new(F20);
    let cap = Cap::start("damaged-taken", "styles = 5\n");
    cap.wait_until_it_says("Some settings could not be read. The old file was kept as settings.damaged.toml.");
}

#[test]
#[ignore = "takes over the desktop"]
fn damaged_settings_stay_told_at_sign_in() {
    let _turn = desktop();
    let _taken = Taken::new(F20);
    let cap = Cap::start_at_sign_in("damaged-sign-in", "styles = 5\n");
    let text = "Some settings could not be read. The old file was kept as settings.damaged.toml.";
    cap.wait_until_it_says(text);
    // The shortcuts have had their last try at the start.
    sleep(Duration::from_secs(6));
    cap.wait_until_it_says(text);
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

#[test]
#[ignore = "takes over the desktop"]
fn marks_are_saved_when_windows_does_not_wait() {
    let _turn = desktop();
    let board = Board::open();
    let mut cap = Cap::start("forced", "");
    leave_a_mark(&board, &cap);
    cap.end_the_session();
    cap.wait_until_ended();
    assert_eq!(cap.shots().len(), 1);
}

#[test]
#[ignore = "takes over the desktop"]
fn marks_are_saved_when_every_window_is_closed() {
    let _turn = desktop();
    let board = Board::open();
    let mut cap = Cap::start("closed", "");
    leave_a_mark(&board, &cap);
    cap.close_all_windows();
    cap.wait_until_ended();
    assert_eq!(cap.shots().len(), 1);
    until("the shortcut is free again", || is_free(F20).then_some(()));
}

#[test]
#[ignore = "takes over the desktop"]
fn a_shortcut_works_once_the_other_program_lets_go() {
    let _turn = desktop();
    let taken = Taken::new(F20);
    let cap = Cap::start("taken", COPY_ONLY);
    cap.wait_until_it_says("Another app is using F20. Close that app or choose another shortcut.");
    drop(taken);
    until("the program takes its shortcut", || (!is_free(F20)).then_some(()));
    cap.freeze();
    press(&[ESC]);
}

#[test]
#[ignore = "takes over the desktop"]
fn a_start_by_hand_replaces_another_version() {
    let _turn = desktop();
    let mut old = Cap::start("version", "");
    old.pose_as_another_version();
    let mut new = old.start_by_hand();
    old.wait_until_ended();
    until("the new version takes the shortcut", || (!is_free(F20)).then_some(()));
    assert!(new.is_running());
}

#[test]
#[ignore = "takes over the desktop"]
fn a_script_does_not_replace_another_version() {
    let _turn = desktop();
    let mut cap = Cap::start("script", "");
    cap.pose_as_another_version();
    assert!(cap.start_again("--autostart"));
    assert!(cap.start_again("--preferences"));
    cap.window("Preferences");
    assert!(cap.is_running());
}
