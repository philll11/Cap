//! Colours and sizes of marks. Sizes are logical units: multiply them by the scale of the captured monitor.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Color {
    #[default]
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Black,
    White,
}

const INK_DARK: Rgb = Rgb(0x1A, 0x1A, 0x1A);
const INK_LIGHT: Rgb = Rgb(0xFF, 0xFF, 0xFF);

impl Color {
    pub const ALL: [Self; 8] =
        [Self::Red, Self::Orange, Self::Yellow, Self::Green, Self::Blue, Self::Purple, Self::Black, Self::White];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Purple => "Purple",
            Self::Black => "Black",
            Self::White => "White",
        }
    }

    pub const fn fill(self) -> Rgb {
        match self {
            Self::Red => Rgb(0xE1, 0x1D, 0x2A),
            Self::Orange => Rgb(0xF9, 0x73, 0x16),
            Self::Yellow => Rgb(0xFA, 0xCC, 0x15),
            Self::Green => Rgb(0x16, 0x80, 0x3C),
            Self::Blue => Rgb(0x1D, 0x6F, 0xE0),
            Self::Purple => Rgb(0x8B, 0x3F, 0xE0),
            Self::Black => INK_DARK,
            Self::White => INK_LIGHT,
        }
    }

    /// Text and outlines on top of `fill`. Every pair has a contrast of at least 4.5 to 1.
    pub const fn ink(self) -> Rgb {
        match self {
            Self::Orange | Self::Yellow | Self::White => INK_DARK,
            Self::Red | Self::Green | Self::Blue | Self::Purple | Self::Black => INK_LIGHT,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Size {
    Small,
    #[default]
    Medium,
    Large,
}

impl Size {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    const fn pick(self, sizes: [f32; 3]) -> f32 {
        sizes[self as usize]
    }

    pub const fn badge_diameter(self) -> f32 {
        self.pick([24.0, 32.0, 44.0])
    }

    /// Line width of arrows, lines and the pen.
    pub const fn stroke(self) -> f32 {
        self.pick([3.0, 5.0, 8.0])
    }

    /// Line width of rectangles and ellipses.
    pub const fn outline(self) -> f32 {
        self.pick([2.0, 4.0, 6.0])
    }

    pub const fn font(self) -> f32 {
        self.pick([16.0, 22.0, 32.0])
    }
}

/// Font size of a badge's digits as a share of the badge diameter. Two bold digits fit inside the ring.
pub const BADGE_FONT_RATIO: f32 = 0.56;
/// Width of the line around badges, which keeps them visible on a background of the same colour.
pub const BADGE_RING: f32 = 2.0;
/// Space between text and the edge of its box, as a share of the font size.
pub const TEXT_PADDING_RATIO: f32 = 0.36;
/// Corner radius of rectangles and text boxes.
pub const CORNER_RADIUS: f32 = 4.0;
/// Width of a speech bubble's tail where it meets the box, as a share of the font size.
pub const BUBBLE_TAIL_RATIO: f32 = 0.9;
/// Size of the head of an arrow, as shares of the width of its line.
pub const ARROW_HEAD_LENGTH: f32 = 4.4;
pub const ARROW_HEAD_WIDTH: f32 = 4.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(Rgb(r, g, b): Rgb) -> f64 {
        let channel = |c: u8| {
            let c = f64::from(c) / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    }

    #[test]
    fn text_is_readable_on_every_colour() {
        for color in Color::ALL {
            let (a, b) = (luminance(color.fill()), luminance(color.ink()));
            let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(contrast >= 4.5, "{} has a contrast of {contrast:.2}", color.name());
        }
    }
}
