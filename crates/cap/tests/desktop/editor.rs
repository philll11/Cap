//! Marks, and what happens to them.

use std::{thread::sleep, time::Duration};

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
            click_title(other);
            until("the other editor gets the keyboard", || other.has_focus().then_some(()));
        }
    }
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
    press(&[u16::from(b'O')]);
    point_at((x - 100, y - 80));
    hold();
    point_at((x - 40, y - 40));
    // The next capture takes the keyboard while the button is still down.
    cap.freeze();
    let_go();
    press(&[ESC]);
    until("the screen is free again", || (!cap.is_frozen()).then_some(()));
    point_at((x + 100, y + 80));
    click_title(&editor);
    until("the editor gets the keyboard", || editor.has_focus().then_some(()));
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
    let (near, far) = ((x - 60, y - 40), (x + 100, y + 60));
    press(&[u16::from(b'N')]);
    point_at(far);
    let small = until("the picture at its own size", || {
        // Neighbours differ in the pattern, and not in an empty window.
        Some(look_at(near)).filter(|seen| seen.windows(2).all(|two| two[0] != two[1]))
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
