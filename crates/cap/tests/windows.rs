//! Looks at the small windows, without a screen.

use std::{cell::Cell, rc::Rc};

use cap::{Card, WelcomeWindow};
use slint::{
    ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer,
    platform::{
        Key, Platform, PlatformError, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

struct Headless;

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

/// The height of a card before it is shown, when its place is chosen, and after that.
fn card_heights(message: &str, (width, height): (u32, u32)) -> (f32, f32) {
    let _ = slint::platform::set_platform(Box::new(Headless));
    let card = Card::new().unwrap();
    card.set_message(message.into());
    card.set_picture(Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(width, height)));
    card.set_has_picture(true);
    let expected = card.get_card_height();
    card.show().unwrap();
    (expected, card.get_card_height())
}

#[test]
fn a_card_is_as_tall_for_every_shape_of_picture() {
    for picture in [(240, 135), (160, 160), (60, 160), (240, 4)] {
        assert_eq!(card_heights("Copied to the clipboard", picture), (88.0, 88.0), "{picture:?}");
    }
}

#[test]
fn a_card_with_a_long_message_knows_its_height_before_it_is_shown() {
    let (expected, shown) = card_heights(&"The screenshot could not be saved. ".repeat(4), (240, 135));
    assert!(shown > 88.0);
    assert_eq!(expected, shown);
}

#[test]
fn the_space_bar_changes_a_check_box() {
    let _ = slint::platform::set_platform(Box::new(Headless));
    let ui = WelcomeWindow::new().unwrap();
    ui.show().unwrap();
    ui.window().dispatch_event(WindowEvent::WindowActiveChanged(true));
    let chosen = Rc::new(Cell::new(None));
    let seen = chosen.clone();
    ui.on_done(move |starts_at_sign_in| seen.set(Some(starts_at_sign_in)));
    // To the box, and then to the button that closes the window.
    for key in [Key::Tab, Key::Space, Key::Tab, Key::Space] {
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    }
    assert_eq!(chosen.get(), Some(false));
}
