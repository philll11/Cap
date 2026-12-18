//! Types into the fields of the editor window, without a screen.

use std::{cell::RefCell, rc::Rc};

use cap::EditorWindow;
use slint::{
    ComponentHandle, PhysicalSize,
    platform::{
        Key, Platform, PlatformError, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn a_field_does_not_keep_a_number_that_is_too_large() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
    let ui = EditorWindow::new().unwrap();
    ui.show().unwrap();
    window.set_size(PhysicalSize::new(1000, 600));
    window.dispatch_event(WindowEvent::WindowActiveChanged(true));
    ui.set_has_number(true);
    ui.set_number("7".into());
    let typed = Rc::new(RefCell::new(Vec::new()));
    let (me, seen) = (ui.as_weak(), typed.clone());
    // As the program does: a number above the limit changes nothing.
    ui.on_number_typed(move |text| {
        if text.parse::<u32>().is_ok_and(|n| n <= 999) {
            me.unwrap().set_number(text.clone());
        }
        seen.borrow_mut().push(text.to_string());
    });

    let press = |text: slint::SharedString| {
        window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        window.dispatch_event(WindowEvent::KeyReleased { text });
    };
    for _ in 0..30 {
        if ui.get_field_has_keys() {
            break;
        }
        press(Key::Tab.into());
    }
    assert!(ui.get_field_has_keys(), "the Tab key never reaches the field");
    // The field selects its number when it gets the keyboard.
    slint::platform::update_timers_and_animations();
    for key in ["1", "0", "0", "0", "5"] {
        press(key.into());
    }
    press(Key::Backspace.into());
    assert_eq!(*typed.borrow(), ["1", "10", "100", "1000", "1005", "10"]);
}
