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
