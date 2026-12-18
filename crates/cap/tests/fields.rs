//! Uses the controls of the editor window, without a screen.

use std::{cell::RefCell, rc::Rc};

use cap::{CloseAnswer, EditorWindow, PointerStep};
use slint::{
    ComponentHandle, LogicalPosition, PhysicalSize, SharedString,
    platform::{
        Key, Platform, PlatformError, PointerEventButton, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

struct Headless;

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

fn open() -> EditorWindow {
    // This fails when another test on the same thread has done it already.
    let _ = slint::platform::set_platform(Box::new(Headless));
    let ui = EditorWindow::new().unwrap();
    ui.show().unwrap();
    ui.window().set_size(PhysicalSize::new(1000, 600));
    ui.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
    ui
}

fn press(ui: &EditorWindow, key: impl Into<SharedString>) {
    let text = key.into();
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text });
}

/// Shows the number field, and goes there with the Tab key.
fn go_to_number(ui: &EditorWindow) {
    ui.set_has_number(true);
    ui.set_number("7".into());
    for _ in 0..30 {
        if ui.get_field_has_keys() {
            break;
        }
        press(ui, Key::Tab);
    }
    assert!(ui.get_field_has_keys(), "the Tab key never reaches the field");
    // The field selects its number when it gets the keyboard.
    slint::platform::update_timers_and_animations();
}

#[test]
fn a_field_does_not_keep_a_number_that_is_too_large() {
    let ui = open();
    let typed = Rc::new(RefCell::new(Vec::new()));
    let (me, seen) = (ui.as_weak(), typed.clone());
    // As the program does: a number above the limit changes nothing.
    ui.on_number_typed(move |text| {
        if text.parse::<u32>().is_ok_and(|n| n <= 999) {
            me.unwrap().set_number(text.clone());
        }
        seen.borrow_mut().push(text.to_string());
    });
    go_to_number(&ui);
    for key in ["1", "0", "0", "0", "5"] {
        press(&ui, key);
    }
    press(&ui, Key::Backspace);
    assert_eq!(*typed.borrow(), ["1", "10", "100", "1000", "1005", "10"]);
}

#[test]
fn the_copy_key_belongs_to_a_field_only_while_its_number_is_selected() {
    let ui = open();
    assert!(!ui.get_has_selected_text());
    go_to_number(&ui);
    assert!(ui.get_has_selected_text());
    press(&ui, "1");
    assert!(!ui.get_has_selected_text());
}

#[test]
fn the_question_keeps_the_mouse_and_the_keyboard_to_itself() {
    let ui = open();
    let (steps, answers) = (Rc::new(RefCell::new(Vec::new())), Rc::new(RefCell::new(Vec::new())));
    let (seen, given) = (steps.clone(), answers.clone());
    ui.on_pointer(move |step, _, _, _, _, _| seen.borrow_mut().push(step));
    ui.on_answered(move |answer| given.borrow_mut().push(answer));
    let (position, button) = (LogicalPosition::new(50.0, 400.0), PointerEventButton::Left);
    let pressed = || ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
    let released = || ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });

    pressed();
    ui.invoke_ask_to_close();
    released();
    pressed();
    released();
    steps.borrow_mut().retain(|step| *step != PointerStep::Move);
    assert_eq!(*steps.borrow(), [PointerStep::Down, PointerStep::Cancel]);
    press(&ui, Key::Return);
    assert_eq!(*answers.borrow(), [CloseAnswer::CopyAndClose]);
}

#[test]
fn the_window_fits_on_a_small_screen() {
    // 1280 pixels at 150%.
    let width = open().get_least_width();
    assert!(width <= 853.0, "the controls need {width}");
}
