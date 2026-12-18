//! From the key press to the picture.

use std::{fs, thread::sleep, time::Duration};

use crate::driver::*;

#[test]
#[ignore = "takes over the desktop"]
fn a_dragged_area_has_exactly_its_pixels() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("area", "");
    let before = copies();
    cap.freeze();
    drag(board.at(40, 30), board.at(239, 179));
    let picture = copied_after(before);
    assert_eq!((picture.width(), picture.height()), (200, 150));
    assert!(Board::is_in(&picture, 40, 30), "the picture is not what was on the screen");
    cap.editor();
}

#[test]
#[ignore = "takes over the desktop"]
fn enter_takes_the_focused_window() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("window", COPY_ONLY);
    let (left, top) = board.at(0, 0);
    let before = copies();
    cap.freeze();
    point_at((left + 50, top + 50));
    press(&[ENTER]);
    let with_enter = copied_after(before);
    // The window has its borders around the pattern.
    assert!(with_enter.width() as i32 >= Board::WIDTH && with_enter.height() as i32 > Board::HEIGHT);

    let before = copies();
    press(&[ALT, F20]);
    let directly = copied_after(before);
    assert_eq!((directly.width(), directly.height()), (with_enter.width(), with_enter.height()));
}

#[test]
#[ignore = "takes over the desktop"]
fn pressing_again_takes_the_whole_screen() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("screen", COPY_ONLY);
    let screen =
        cap::capture::monitors().into_iter().find(|m| m.bounds.left == 0 && m.bounds.top == 0).expect("a screen");
    point_at(board.at(10, 10));
    let before = copies();
    cap.freeze();
    cap.press_again();
    let picture = copied_after(before);
    assert_eq!((picture.width() as i32, picture.height() as i32), (screen.bounds.width(), screen.bounds.height()));
    until("the screen is free again", || (!cap.is_frozen()).then_some(()));
}

#[test]
#[ignore = "takes over the desktop"]
fn esc_leaves_everything_as_it_was() {
    let _turn = desktop();
    let _board = Board::open();
    let cap = Cap::start("esc", "");
    let before = copies();
    cap.freeze();
    press(&[ESC]);
    until("the screen is free again", || (!cap.is_frozen()).then_some(()));
    sleep(Duration::from_millis(500));
    assert_eq!(copies(), before, "something was copied");
    assert!(cap.find("Screenshot").is_none(), "the editor opened");
}

#[test]
#[ignore = "takes over the desktop"]
fn a_saved_picture_is_the_copied_picture() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("saving", "[after-capture]\nopen-editor = false\ncopy = true\nsave = true");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(99, 79));
    let copied = copied_after(before);
    let file = until("a file", || cap.shots().into_iter().find(|file| file.extension().is_some_and(|e| e == "png")));
    let saved = decode(&fs::read(file).expect("read the file"));
    assert!(copied.pixels() == saved.pixels(), "the file and the clipboard differ");
}

#[test]
#[ignore = "takes over the desktop"]
fn the_frozen_screen_goes_away_when_the_screen_changes() {
    // Other programs move their windows when the size of the screen changes.
    if std::env::var_os("CI").is_none() {
        return;
    }
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("display", COPY_ONLY);
    cap.freeze();
    let changed = OtherScreenSize::set(1280, 720);
    until("the screen is free again", || (!cap.is_frozen()).then_some(()));
    let before = copies();
    board.focus();
    cap.freeze();
    cap.press_again();
    let picture = copied_after(before);
    assert_eq!((picture.width(), picture.height()), (1280, 720));
    drop(changed);
}

#[test]
#[ignore = "takes over the desktop"]
fn many_captures_leave_nothing_behind() {
    let _turn = desktop();
    let board = Board::open();
    let mut cap = Cap::start("many", "");
    let once = || {
        let before = copies();
        cap.freeze();
        drag(board.at(0, 0), board.at(399, 299));
        copied_after(before);
        cap.editor();
        press(&[CTRL, u16::from(b'W')]);
        cap.wait_until_gone("Screenshot");
        sleep(Duration::from_millis(200));
        cap.usage()
    };
    let after = |captures: u32| {
        for _ in 1..captures {
            once();
        }
        once()
    };
    // The first few fill the caches of Windows.
    let early = after(5);
    let late = after(25);
    assert!(late.gdi <= early.gdi + 5, "drawing objects: {early:?}, then {late:?}");
    assert!(late.user <= early.user + 5, "windows and menus: {early:?}, then {late:?}");
    assert!(late.handles <= early.handles + 20, "handles: {early:?}, then {late:?}");
    assert!(cap.is_running());
}
