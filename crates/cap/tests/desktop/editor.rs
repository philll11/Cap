//! Marks, and what happens to them.

use std::{fs, thread::sleep, time::Duration};

use crate::driver::*;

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
fn a_cropped_picture_has_the_size_of_the_frame() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("crop", "");
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let editor = cap.editor();
    let (x, y) = editor.middle();
    press(&[u16::from(b'C')]);
    drag((x - 100, y - 50), (x + 100, y + 50));
    let before = copies();
    // Copying takes an open frame along, because it usually hides something.
    press(&[CTRL, ENTER]);
    let cropped = copied_after(before);
    assert_eq!((cropped.width(), cropped.height()), (200, 100));
    // The canvas is in the middle of the window, up to its toolbars, so only the shape of the pattern is known.
    let [left, top, ..] = *pixel(&cropped, 0, 0);
    assert!(Board::is_in(&cropped, left.into(), top.into()), "the picture is not a part of the capture");
    cap.wait_until_gone("Screenshot");
}

#[test]
#[ignore = "takes over the desktop"]
fn two_editors_do_not_mix_their_marks() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("two", "");
    let mut sizes = Vec::new();
    for width in [300, 200] {
        board.focus();
        cap.freeze();
        drag(board.at(0, 0), board.at(width - 1, 199));
        until("the next editor", || (cap.editors().len() > sizes.len()).then_some(()));
        let editor = cap.editor();
        press(&[u16::from(b'N')]);
        click(editor.middle());
        sizes.push(width as u32);
    }
    for width in sizes.into_iter().rev() {
        let left = cap.editors().len();
        let before = copies();
        press(&[CTRL, ENTER]);
        assert_eq!(copied_after(before).width(), width);
        until("the editor closes", || (cap.editors().len() < left).then_some(()));
        if let Some(other) = cap.editors().first() {
            focus(other);
        }
    }
}

#[test]
#[ignore = "takes over the desktop"]
fn the_numeric_keypad_zooms() {
    const NUM_ADD: u16 = 0x6B;
    const NUM_SUBTRACT: u16 = 0x6D;
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("keypad", "");
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let editor = cap.editor();
    let has_its_own_size = || editor.control("Zoom 100%, show at 100%");
    until("the picture shows at its own size", has_its_own_size);
    press(&[CTRL, NUM_ADD]);
    until("the picture grows", || has_its_own_size().is_none().then_some(()));
    press(&[CTRL, NUM_SUBTRACT]);
    until("the picture shrinks again", has_its_own_size);
}

#[test]
#[ignore = "takes over the desktop"]
fn saving_takes_the_copy_of_the_same_capture_along() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("along", "");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let plain = copied_after(before);
    let editor = cap.editor();
    let (x, y) = editor.middle();
    press(&[u16::from(b'N')]);
    click((x, y));
    let before = copies();
    press(&[CTRL, u16::from(b'S')]);
    let marked = copied_after(before);
    let file = cap.saved_file();
    assert!(marked.pixels() != plain.pixels(), "the copy has no mark");
    assert!(
        marked.pixels() == decode(&fs::read(&file).expect("read the file")).pixels(),
        "the copy is another version"
    );
    until("the copy is done", || editor.control("Copied, and saved to shots"));

    let save_again = || {
        let written = || fs::metadata(&file).and_then(|file| file.modified()).ok();
        let (time, before) = (written(), copies());
        press(&[CTRL, u16::from(b'S')]);
        until("the file is new", || written().filter(|now| Some(*now) != time));
        // Asking for the end of the session waits for every copy and save.
        until("the save is done", || cap.lets_the_session_end().then_some(()));
        assert_eq!(copies(), before, "something was copied");
    };
    // The clipboard holds this version.
    save_again();
    // The clipboard belongs to another program.
    empty_the_clipboard();
    click((x + 100, y));
    save_again();
}

#[test]
#[ignore = "takes over the desktop"]
fn a_late_automatic_save_leaves_the_marks_in_the_file() {
    let _turn = desktop();
    let board = Board::open();
    let mut cap = Cap::start("late", "[after-capture]\nopen-editor = true\ncopy = true\nsave = true");
    let held = HeldClipboard::take();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let editor = cap.editor();
    press(&[u16::from(b'N')]);
    click(editor.middle());
    press(&[CTRL, u16::from(b'S')]);
    let has_a_mark = |file| !Board::is_in(&decode(&fs::read(file).expect("read the file")), 0, 0);
    until("the mark in the file", || has_a_mark(cap.saved_file()).then_some(()));
    drop(held);
    // Quitting waits for every copy and save.
    assert!(cap.start_again("--quit"));
    assert!(!cap.is_running());
    assert_eq!(cap.shots().len(), 1, "one capture has one file");
    assert!(has_a_mark(cap.saved_file()), "the file has no mark");
}

#[test]
#[ignore = "takes over the desktop"]
fn a_screen_reader_hears_the_chosen_tool() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("spoken", "");
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    cap.editor();
    press(&[u16::from(b'V')]);
    // Backwards from the canvas to the toolbar.
    for control in ["Copy and close", "Save, Ctrl + S", "Select, V"] {
        press(&[SHIFT, TAB]);
        wait_for_keys(control);
    }
    press(&[RIGHT]);
    wait_for_keys("Number, N");
}

#[test]
#[ignore = "takes over the desktop"]
fn a_copy_that_stays_behind_is_told_after_the_editor_has_closed() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("behind", "");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    copied_after(before);
    let editor = cap.editor();
    press(&[u16::from(b'N')]);
    click(editor.middle());
    let _held = HeldClipboard::take();
    press(&[CTRL, u16::from(b'S')]);
    press(&[CTRL, u16::from(b'W')]);
    cap.wait_until_gone("Screenshot");
    let message = || cap.windows().iter().find_map(|window| window.control("Saved to shots, but not copied"));
    until("the message", message);
}

#[test]
#[ignore = "takes over the desktop"]
fn a_speech_bubble_stays_on_the_picture() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("bubble", "");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let plain = copied_after(before);
    let editor = cap.editor();
    press(&[u16::from(b'S')]);
    // The box opens to the right of the middle, where there is no room for the whole text.
    click(editor.middle());
    type_text("Click here to save it all");
    let before = copies();
    press(&[CTRL, ENTER]);
    let (columns, _) = difference(&plain, &copied_after(before));
    assert!(*columns.start() < 180, "the box did not move to the left: {columns:?}");
    cap.wait_until_gone("Screenshot");
}

#[test]
#[ignore = "takes over the desktop"]
fn another_button_ends_a_drag() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("buttons", "");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let plain = copied_after(before);
    let editor = cap.editor();
    let (x, y) = editor.middle();
    press(&[u16::from(b'O')]);
    point_at((x - 100, y - 80));
    hold();
    point_at((x - 40, y - 40));
    right_click();
    point_at((x + 100, y + 80));
    let_go();
    let before = copies();
    press(&[CTRL, ENTER]);
    let (columns, rows) = difference(&plain, &copied_after(before));
    // Obfuscate covers whole pixels.
    assert!(columns.clone().count() <= 62 && rows.clone().count() <= 42, "{columns:?}, {rows:?}");
    cap.wait_until_gone("Screenshot");
}

#[test]
#[ignore = "takes over the desktop"]
fn losing_the_keyboard_ends_a_drag() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("interrupted", "");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let plain = copied_after(before);
    let editor = cap.editor();
    let (x, y) = editor.middle();
    // Below the board, which shows the same pattern behind the editor.
    let shows_the_pattern = || is_pattern(&look_at((x - 70, y + 40)));
    until("the picture in the editor", || shows_the_pattern().then_some(()));
    press(&[u16::from(b'O')]);
    point_at((x - 100, y + 20));
    hold();
    point_at((x - 40, y + 60));
    // The shortcut can arrive before a movement that came earlier.
    until("the covered area", || (!shows_the_pattern()).then_some(()));
    // The next capture takes the keyboard while the button is still down.
    cap.freeze();
    let_go();
    press(&[ESC]);
    until("the screen is free again", || (!cap.is_frozen()).then_some(()));
    point_at((x + 100, y + 80));
    focus(&editor);
    let before = copies();
    press(&[CTRL, ENTER]);
    let (columns, rows) = difference(&plain, &copied_after(before));
    assert!(columns.clone().count() <= 62 && rows.clone().count() <= 42, "{columns:?}, {rows:?}");
    cap.wait_until_gone("Screenshot");
}

#[test]
#[ignore = "takes over the desktop"]
fn the_copy_key_copies_the_picture_while_typing() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("copy-key", "");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let plain = copied_after(before);
    let editor = cap.editor();
    press(&[u16::from(b'T')]);
    click(editor.middle());
    type_text("Text");
    let before = copies();
    press(&[CTRL, u16::from(b'C')]);
    let written = copied_after(before);
    assert!(plain.pixels() != written.pixels(), "the text is missing");
    // The same in a field, which only copies its number while that is selected.
    press(&[u16::from(b'Z')]);
    until("the options of Resize", || editor.control("75%"));
    editor.click_on("Width in pixels");
    press(&[CTRL, u16::from(b'A')]);
    for digit in *b"200" {
        press(&[u16::from(digit)]);
    }
    let before = copies();
    press(&[CTRL, u16::from(b'C')]);
    assert_eq!(copied_after(before).width(), 200);
    press(&[CTRL, ENTER]);
    cap.wait_until_gone("Screenshot");
}

#[test]
#[ignore = "takes over the desktop"]
fn an_emoji_that_is_typed_in_two_halves_ends_up_in_the_picture() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("emoji", "");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let plain = copied_after(before);
    let editor = cap.editor();
    press(&[u16::from(b'T')]);
    click(editor.middle());
    // Nothing else is typed, because a text without any characters leaves no mark.
    type_text("😀");
    let before = copies();
    press(&[CTRL, ENTER]);
    let written = copied_after(before);
    assert!(plain.pixels() != written.pixels(), "the emoji is missing");
    cap.wait_until_gone("Screenshot");
}

#[test]
#[ignore = "takes over the desktop"]
fn the_delete_button_deletes_the_selected_mark() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("delete", "");
    let before = copies();
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let plain = copied_after(before);
    let editor = cap.editor();
    let (x, y) = editor.middle();
    press(&[u16::from(b'R')]);
    drag((x - 80, y - 60), (x + 80, y + 60));
    editor.click_on("Delete mark, Delete");
    until("the button goes", || editor.control("Delete mark, Delete").is_none().then_some(()));
    let before = copies();
    press(&[CTRL, ENTER]);
    assert!(plain.pixels() == copied_after(before).pixels(), "the mark is still there");
    cap.wait_until_gone("Screenshot");
}

#[test]
#[ignore = "takes over the desktop"]
fn small_turns_of_the_wheel_zoom_by_one_step() {
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("wheel", "");
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let editor = cap.editor();
    let shows = |zoom: u32| editor.control(&format!("Zoom {zoom}%, show at 100%")).map(|_| ());
    until("the picture at its own size", || shows(100));
    point_at(editor.middle());
    turn_wheel_with_ctrl(6, 20);
    until("one step", || shows(150));
    // This only comes out right when the steps before it were right too.
    turn_wheel_with_ctrl(6, 20);
    until("another step", || shows(200));
}

#[test]
#[ignore = "takes over the desktop"]
fn the_next_number_stays_under_the_pointer_while_zooming() {
    const PLUS: u16 = 0xBB;
    const MINUS: u16 = 0xBD;
    let _turn = desktop();
    let board = Board::open();
    let cap = Cap::start("preview", "");
    cap.freeze();
    drag(board.at(0, 0), board.at(399, 299));
    let editor = cap.editor();
    let (x, y) = editor.middle();
    // The first place is below the board, which shows the same pattern behind the editor.
    let (near, far) = ((x - 60, y + 70), (x + 100, y - 40));
    press(&[u16::from(b'N')]);
    point_at(far);
    let small = until("the picture at its own size", || {
        let seen = look_at(near);
        // A window that has just opened can still fade in.
        sleep(Duration::from_millis(100));
        (look_at(near) == seen && is_pattern(&seen)).then_some(seen)
    });
    press(&[CTRL, PLUS]);
    let large = until("a larger picture", || Some(look_at(near)).filter(|seen| *seen != small));
    press(&[CTRL, MINUS]);
    until("the picture at its own size", || (look_at(near) == small).then_some(()));
    point_at(near);
    press(&[CTRL, PLUS]);
    until("the number under the pointer", || {
        // The preview covers the larger picture with 60% red, apart from its white digit.
        let is_red = |now: &[u8; 4], then: &[u8; 4]| {
            let mixed =
                [0x2A, 0x1D, 0xE1].into_iter().zip(then).map(|(red, then)| red as f32 * 0.6 + *then as f32 * 0.4);
            mixed.zip(now).all(|(mixed, now)| (mixed - *now as f32).abs() < 4.0)
        };
        let seen = look_at(near);
        let red = seen.iter().zip(&large).filter(|(now, then)| is_red(now, then)).count();
        (red * 3 > seen.len()).then_some(())
    });
}
