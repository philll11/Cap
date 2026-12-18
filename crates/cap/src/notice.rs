//! Short messages in the corner of the screen, for moments when no window of the program is open.

use std::{cell::RefCell, rc::Rc};

use cap_core::{document::Bitmap, geometry::PxRect};
use slint::{ComponentHandle, SharedPixelBuffer};

use crate::{Card, capture::pointer, windowing};

/// Size of the card, as in `card.slint`, and its distance to the edges of the screen.
const WIDTH: f32 = 380.0;
const HEIGHT: f32 = 88.0;
const MARGIN: f32 = 12.0;
/// Size of the small picture.
const PICTURE: (f32, f32) = (96.0, 64.0);

#[derive(Default)]
pub struct Notice {
    pub text: String,
    pub is_error: bool,
    pub picture: Option<slint::Image>,
    pub action: Option<Offer>,
}

/// A button, and what it does.
pub struct Offer {
    pub label: &'static str,
    pub act: Box<dyn FnOnce()>,
}

/// Shows one card at a time: a new one replaces the one before it.
#[derive(Default)]
pub struct Notices {
    open: Rc<RefCell<Option<Card>>>,
}

impl Notices {
    pub fn show(&self, notice: Notice) {
        self.hide();
        if let Err(error) = self.open(notice) {
            tracing::error!(%error, "cannot show a message");
        }
    }

    pub fn hide(&self) {
        if let Some(card) = self.open.take() {
            let _ = card.hide();
        }
    }

    fn open(&self, notice: Notice) -> Result<(), slint::PlatformError> {
        let card = windowing::quietly(Card::new)?;
        card.set_message(notice.text.into());
        card.set_is_error(notice.is_error);
        card.set_text_size(windowing::text_size());
        if let Some(picture) = notice.picture {
            card.set_picture(picture);
            card.set_has_picture(true);
        }
        let dismiss = {
            let open = Rc::downgrade(&self.open);
            move || {
                if let Some(card) = open.upgrade().and_then(|open| open.take()) {
                    let _ = card.hide();
                }
            }
        };
        card.on_dismiss(dismiss.clone());
        if let Some(Offer { label, act }) = notice.action {
            card.set_action(label.into());
            let act = RefCell::new(Some(act));
            card.on_act(move || {
                dismiss();
                if let Some(act) = act.take() {
                    act();
                }
            });
        }
        let area = corner();
        windowing::place(card.window(), &area);
        windowing::quietly(|| card.show())?;
        windowing::style_card(card.window());
        // The window takes over the scale of its monitor when it appears, which changes its size.
        windowing::place(card.window(), &area);
        self.open.replace(Some(card));
        Ok(())
    }
}

/// The bottom right of the monitor that the person is looking at.
fn corner() -> PxRect {
    let windowing::WorkArea { area, scale } = windowing::WorkArea::at(pointer());
    let units = |length: f32| (length * scale).round() as i32;
    let (right, bottom) = (area.right - units(MARGIN), area.bottom - units(MARGIN));
    PxRect::new(right - units(WIDTH), bottom - units(HEIGHT), right, bottom)
}

/// A small copy of an image. It is sharp enough for the scale of every monitor.
pub fn thumbnail(renderer: &crate::render::Renderer, image: &Bitmap) -> Option<slint::Image> {
    let (width, height) = (image.width() as f32, image.height() as f32);
    let shrink = (PICTURE.0 * 2.5 / width).min(PICTURE.1 * 2.5 / height).min(1.0);
    let size = ((width * shrink).round().max(1.0) as u32, (height * shrink).round().max(1.0) as u32);
    Some(to_slint(&renderer.resized(image, size).ok()?))
}

/// Copies an image to the format that Slint draws.
pub fn to_slint(image: &Bitmap) -> slint::Image {
    let mut buffer = SharedPixelBuffer::<slint::Rgba8Pixel>::new(image.width(), image.height());
    for (to, from) in buffer.make_mut_bytes().as_chunks_mut::<4>().0.iter_mut().zip(image.pixels().as_chunks::<4>().0) {
        *to = [from[2], from[1], from[0], from[3]];
    }
    slint::Image::from_rgba8_premultiplied(buffer)
}
