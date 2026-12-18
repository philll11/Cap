//! Text as it appears on the image. Measuring and drawing share one layout, so boxes always fit.

use cap_core::document::TextMeasure;
use windows_text::{FontCollection, FontStyle, FontWeight, TextAlignment, TextFormat, TextLayout, WordWrapping};

const FAMILY: &str = "Segoe UI";
/// Height of digits and capitals in Segoe UI as a share of the font size.
const CAP_HEIGHT: f32 = 0.7;
/// Large enough that text never reaches it, so lines only break at line feeds.
const UNLIMITED: f32 = 100_000.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct MarkText;

impl MarkText {
    /// The text of a text box or speech bubble, starting at the top left corner.
    pub fn layout(text: &str, font_px: f32) -> TextLayout {
        let format = TextFormat::new(FAMILY, font_px)
            .with_weight(FontWeight::SEMI_BOLD)
            .with_word_wrapping(WordWrapping::NoWrap);
        TextLayout::new(text, &format, UNLIMITED, UNLIMITED)
    }

    /// A badge's number, and the distance from its top to the middle of the digits.
    pub fn digits(number: u32, font_px: f32, width: f32) -> (TextLayout, f32) {
        let format = TextFormat::new(FAMILY, font_px)
            .with_weight(FontWeight::BOLD)
            .with_alignment(TextAlignment::Center)
            .with_word_wrapping(WordWrapping::NoWrap);
        let layout = TextLayout::new(&number.to_string(), &format, width, font_px * 2.0);
        let baseline = layout.line_metrics().first().map_or(font_px, |line| line.baseline);
        (layout, baseline - font_px * cap_height() / 2.0)
    }
}

fn cap_height() -> f32 {
    thread_local!(static RATIO: f32 = {
        let face = FontCollection::system().find(FAMILY, FontWeight::BOLD, FontStyle::Normal);
        face.map(|f| f.metrics()).map_or(CAP_HEIGHT, |m| f32::from(m.cap_height) / f32::from(m.design_units_per_em))
    });
    RATIO.with(|r| *r)
}

impl TextMeasure for MarkText {
    fn measure(&self, text: &str, font_px: f32) -> (f32, f32) {
        let size = Self::layout(text, font_px).metrics();
        (size.width_including_trailing_whitespace.ceil(), size.height.ceil())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_only_break_at_line_feeds() {
        let one = MarkText.measure(&"word ".repeat(400), 22.0);
        let two = MarkText.measure("a\nb", 22.0);
        assert!(one.0 > 5_000.0);
        assert!(two.1 > one.1 * 1.8);
    }

    #[test]
    fn a_space_or_line_feed_at_the_end_counts() {
        assert!(MarkText.measure("word ", 22.0).0 > MarkText.measure("word", 22.0).0);
        assert!(MarkText.measure("word\n", 22.0).1 > MarkText.measure("word", 22.0).1 * 1.8);
    }
}
