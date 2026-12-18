//! Uses the real program the way a person does: with keys, the pointer, the screen and the clipboard.
//!
//! The tests take over the desktop and overwrite the clipboard, so they only run when asked for:
//! `cargo test --package cap --test desktop -- --ignored`

mod driver;

use std::{fs, thread::sleep, time::Duration};

use driver::*;

/// Only copies, so that no editor opens.
const COPY_ONLY: &str = "[after-capture]\nopen-editor = false\ncopy = true\nsave = false";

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
    press(&[F20]);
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
    assert!(cap.windows().is_empty(), "a window opened: {:?}", cap.windows());
}

#[test]
#[ignore = "takes over the desktop"]
fn numbers_are_in_the_copied_picture() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("numbers", "");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let plain = copied_after(before);
    let editor = cap.editor();
    let (x, y) = editor.middle();
    press(&[u16::from(b'N')]);
    for step in [-100, 0, 100] {
        click((x + step, y));
    }
    let before = copies();
    press(&[CTRL, ENTER]);
    let numbered = copied_after(before);
    cap.wait_until_gone("Screenshot");
    assert_eq!((numbered.width(), numbered.height()), (plain.width(), plain.height()));
    // The three marks are the only difference, side by side with clean picture between them.
    let columns: Vec<bool> = (0..plain.width())
        .map(|x| (0..plain.height()).any(|y| pixel(&plain, x, y) != pixel(&numbered, x, y)))
        .collect();
    assert_eq!(columns.chunk_by(|a, b| a == b).filter(|group| group[0]).count(), 3);
}

#[test]
#[ignore = "takes over the desktop"]
fn closing_with_marks_asks_first() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("closing", "");
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let editor = cap.editor();
    press(&[u16::from(b'R')]);
    let (x, y) = editor.middle();
    drag((x - 80, y - 60), (x + 80, y + 60));
    press(&[CTRL, u16::from(b'W')]);
    until("the question", || editor.control("Discard"));
    press(&[ESC]);
    sleep(Duration::from_millis(300));
    assert!(cap.find("Screenshot").is_some(), "Esc closed the window");
    press(&[CTRL, u16::from(b'W')]);
    editor.click_on("Discard");
    cap.wait_until_gone("Screenshot");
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
fn text_ends_up_in_the_picture() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("text", "");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let plain = copied_after(before);
    let editor = cap.editor();
    press(&[u16::from(b'T')]);
    click(editor.middle());
    type_text("Grüße, 你好");
    let before = copies();
    press(&[CTRL, ENTER]);
    let written = copied_after(before);
    assert!(plain.pixels() != written.pixels(), "the text is missing");
    cap.wait_until_gone("Screenshot");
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

fn pixel(picture: &cap_core::document::Bitmap, x: u32, y: u32) -> &[u8; 4] {
    &picture.pixels().as_chunks::<4>().0[(y * picture.width() + x) as usize]
}
