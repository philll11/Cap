//! A captured image and the marks on it.

use std::sync::Arc;

use crate::{
    geometry::{Point, PxRect, Rect},
    numbering::{Label, Numbers},
    style::{ARROW_HEAD_LENGTH, ARROW_HEAD_WIDTH, BADGE_RING, BUBBLE_TAIL_RATIO, Color, Size, TEXT_PADDING_RATIO},
};

pub type MarkId = u32;

/// The longest side a resized image can have.
pub const MAX_SIDE: u32 = 16_384;

/// Pixels in memory order blue, green, red, alpha, with the colours already multiplied by alpha.
#[derive(Debug, PartialEq, Eq)]
pub struct Bitmap {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Bitmap {
    /// Returns `None` when the number of bytes does not match the size, or the image is empty.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        (expected > 0 && pixels.len() == expected).then_some(Self { width, height, pixels })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn bounds(&self) -> PxRect {
        PxRect::new(0, 0, self.width as i32, self.height as i32)
    }
}

/// Measures text exactly as the renderer draws it, so that core can tell where a text box ends.
pub trait TextMeasure {
    /// Width and height of `text` in image pixels. Lines only break at line feeds.
    fn measure(&self, text: &str, font_px: f32) -> (f32, f32);
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Arrow {
        from: Point,
        to: Point,
    },
    Line {
        from: Point,
        to: Point,
    },
    Rectangle(Rect),
    Ellipse(Rect),
    Pen(Vec<Point>),
    /// `origin` is the top left corner of the box around the text.
    Text {
        origin: Point,
        text: String,
    },
    /// A text box with a tail that ends at `tip`.
    Bubble {
        tip: Point,
        origin: Point,
        text: String,
    },
    Highlight(Rect),
    /// The seed fixes the noise, so the canvas and the saved file show the same pattern.
    Obfuscate {
        area: Rect,
        seed: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub id: MarkId,
    pub shape: Shape,
    pub color: Color,
    pub size: Size,
}

impl Mark {
    /// Whether this is a text or speech bubble that nothing was typed in.
    pub fn is_empty_text(&self) -> bool {
        matches!(&self.shape, Shape::Text { text, .. } | Shape::Bubble { text, .. } if text.trim().is_empty())
    }

    /// The box around a text or speech bubble.
    pub fn text_box(&self, scale: f32, measure: &dyn TextMeasure) -> Option<Rect> {
        let (Shape::Text { origin, text } | Shape::Bubble { origin, text, .. }) = &self.shape else { return None };
        let font = self.size.font() * scale;
        let padding = font * TEXT_PADDING_RATIO;
        let (width, height) = measure.measure(text, font);
        let far = origin.offset(width.max(font * 0.5) + 2.0 * padding, height.max(font) + 2.0 * padding);
        Some(Rect::from_corners(*origin, far))
    }

    /// Moves the box around a text as little as needed to lie in `area`. The tip of a speech bubble stays.
    pub fn move_text_into(&mut self, area: &Rect, scale: f32, measure: &dyn TextMeasure) {
        if let Some(text_box) = self.text_box(scale, measure) {
            self.put_text_at(&text_box.moved_into(area));
        }
    }

    /// Gives a text its place after its box changed size. `before` is the box as it was.
    ///
    /// A text grows to the right and down until it meets the edge of `image`, and from there the other way. The box of
    /// a speech bubble also keeps the side that faces the tip, so that it does not cover what the tip points at.
    pub fn place_text(&mut self, before: &Rect, image: &Rect, scale: f32, measure: &dyn TextMeasure) {
        // Always from the same place, so that typing something and deleting it again changes nothing.
        self.put_text_at(before);
        let Some(now) = self.text_box(scale, measure) else { return };
        let (wider, higher) = (now.width() - before.width(), now.height() - before.height());
        let (dx, dy) = match &self.shape {
            Shape::Bubble { tip, .. } if tip.y > before.bottom => (0.0, -higher),
            Shape::Bubble { tip, .. } if tip.x > before.right && tip.y >= before.top => (-wider, 0.0),
            _ => (0.0, 0.0),
        };
        // A text that was partly outside the image may stay there.
        self.put_text_at(&now.offset(dx, dy).moved_into(&image.union(before)));
    }

    fn put_text_at(&mut self, place: &Rect) {
        if let Shape::Text { origin, .. } | Shape::Bubble { origin, .. } = &mut self.shape {
            *origin = Point::new(place.left, place.top);
        }
    }

    /// The area this mark can paint, including line width.
    pub fn painted_bounds(&self, scale: f32, measure: &dyn TextMeasure) -> Rect {
        let stroke = self.size.stroke() * scale;
        let text_box = || self.text_box(scale, measure).unwrap_or_default();
        match &self.shape {
            Shape::Arrow { from, to } => {
                // The head keeps its size on a short arrow, and then reaches back past the start.
                let back = stroke * ARROW_HEAD_LENGTH / from.distance(*to).max(0.01);
                let end = Point::new(to.x - (to.x - from.x) * back, to.y - (to.y - from.y) * back);
                let line = Rect::from_corners(*from, *to);
                line.union(&Rect::from_corners(*to, end)).inflate(stroke * ARROW_HEAD_WIDTH / 2.0)
            }
            Shape::Line { from, to } => Rect::from_corners(*from, *to).inflate(stroke),
            Shape::Rectangle(r) | Shape::Ellipse(r) => {
                let width = self.size.outline() * scale;
                outline(r, width).inflate(width / 2.0)
            }
            Shape::Pen(points) => bounds_of(points).inflate(stroke),
            Shape::Text { .. } => text_box(),
            Shape::Bubble { tip, .. } => {
                text_box().union(&Rect::from_corners(*tip, *tip)).inflate(self.size.font() * scale * BUBBLE_TAIL_RATIO)
            }
            Shape::Highlight(r) | Shape::Obfuscate { area: r, .. } => *r,
        }
        .inflate(1.0)
    }

    pub fn offset(&mut self, dx: f32, dy: f32) {
        match &mut self.shape {
            Shape::Arrow { from, to } | Shape::Line { from, to } => {
                *from = from.offset(dx, dy);
                *to = to.offset(dx, dy);
            }
            Shape::Rectangle(r) | Shape::Ellipse(r) | Shape::Highlight(r) | Shape::Obfuscate { area: r, .. } => {
                *r = r.offset(dx, dy);
            }
            Shape::Pen(points) => points.iter_mut().for_each(|p| *p = p.offset(dx, dy)),
            Shape::Text { origin, .. } => *origin = origin.offset(dx, dy),
            Shape::Bubble { tip, origin, .. } => {
                *tip = tip.offset(dx, dy);
                *origin = origin.offset(dx, dy);
            }
        }
    }

    /// Marks are painted from the lowest layer up. Numbers come after all of them.
    pub fn layer(&self) -> u8 {
        match self.shape {
            Shape::Obfuscate { .. } => 0,
            Shape::Highlight(_) => 1,
            _ => 2,
        }
    }
}

/// The middle of the line around a rectangle or ellipse. The whole line lies inside `area`, so that a shape along the
/// edge of the image keeps it. On an area that is narrower than the line, it runs along the middle.
pub fn outline(area: &Rect, width: f32) -> Rect {
    let (x, y) = (width.min(area.width()) / 2.0, width.min(area.height()) / 2.0);
    Rect { left: area.left + x, top: area.top + y, right: area.right - x, bottom: area.bottom - y }
}

fn bounds_of(points: &[Point]) -> Rect {
    let first = points.first().copied().unwrap_or_default();
    points.iter().fold(Rect::from_corners(first, first), |r, p| r.union(&Rect::from_corners(*p, *p)))
}

/// The area of a badge. Numbers of three digits or more get a pill of the same height.
pub fn badge_rect(label: &Label, scale: f32) -> Rect {
    let diameter = label.size.badge_diameter() * scale;
    let extra_digits = label.number.checked_ilog10().unwrap_or(0).saturating_sub(1) as f32;
    Rect::around(label.center, diameter * (1.0 + 0.34 * extra_digits), diameter)
}

/// Whether the painted shape of a badge comes closer than `reach` to `area`.
pub fn badge_reaches(label: &Label, scale: f32, area: &Rect, reach: f32) -> bool {
    let pill = badge_rect(label, scale);
    let (radius, half) = (pill.height() / 2.0, (pill.width() - pill.height()) / 2.0);
    let Point { x, y } = label.center;
    let dx = (area.left - (x + half)).max(x - half - area.right).max(0.0);
    let dy = (area.top - y).max(y - area.bottom).max(0.0);
    dx.hypot(dy) < radius + reach
}

/// The state that undo goes back to. Cloning is cheap, because the image is shared.
#[derive(Clone, Debug)]
pub struct Document {
    pub image: Arc<Bitmap>,
    /// Scale of the monitor the image came from. Sizes of marks are multiplied by it.
    pub scale: f32,
    /// The part of the image that is kept. Marks stay in coordinates of the whole image.
    pub crop: PxRect,
    /// Size of the saved image as a share of the crop, when it was resized.
    resized: Option<f64>,
    pub marks: Vec<Mark>,
    pub numbers: Numbers,
}

impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.image, &other.image)
            && self.scale == other.scale
            && self.crop == other.crop
            && self.output_size() == other.output_size()
            && self.marks == other.marks
            && self.numbers == other.numbers
    }
}

impl Document {
    pub fn new(image: Arc<Bitmap>, scale: f32) -> Self {
        let crop = image.bounds();
        Self { image, scale, crop, resized: None, marks: Vec::new(), numbers: Numbers::default() }
    }

    /// Width and height of the saved image.
    pub fn output_size(&self) -> (u32, u32) {
        let side = |pixels: i32| ((f64::from(pixels) * self.resized.unwrap_or(1.0)).round() as u32).max(1);
        (side(self.crop.width()), side(self.crop.height()))
    }

    /// Changes the width of the saved image. The height follows.
    pub fn resize_to_width(&mut self, width: u32) {
        self.resize_by(f64::from(width.max(1)) / f64::from(self.crop.width()));
    }

    /// Changes the height of the saved image. The width follows.
    pub fn resize_to_height(&mut self, height: u32) {
        self.resize_by(f64::from(height.max(1)) / f64::from(self.crop.height()));
    }

    fn resize_by(&mut self, factor: f64) {
        let largest = f64::from(MAX_SIDE) / f64::from(self.crop.width().max(self.crop.height()));
        // The original size stays available for a capture that is itself over the limit.
        let factor = factor.min(if factor < 1.0 { largest } else { largest.max(1.0) });
        self.resized = (factor != 1.0).then_some(factor);
    }

    /// Keeps only `area`. Marks completely outside it disappear, and the numbers close up.
    pub fn crop_to(&mut self, area: PxRect, measure: &dyn TextMeasure) {
        let Some(area) = area.intersect(&self.crop) else { return };
        self.crop = area;
        let (kept, scale) = (Rect::from(area), self.scale);
        self.marks.retain(|m| m.painted_bounds(scale, measure).overlaps(&kept));
        // Less than half a badge does not show its number, and would still take one.
        self.numbers.retain(|l| kept.contains(l.center));
    }

    pub fn mark(&self, id: MarkId) -> Option<&Mark> {
        self.marks.iter().find(|m| m.id == id)
    }

    pub fn mark_mut(&mut self, id: MarkId) -> Option<&mut Mark> {
        self.marks.iter_mut().find(|m| m.id == id)
    }

    /// Whether the saved images would be the same. A text without any characters does not show.
    pub fn looks_like(&self, other: &Self) -> bool {
        let shows = |m: &&Mark| !m.is_empty_text();
        Arc::ptr_eq(&self.image, &other.image)
            && self.crop == other.crop
            && self.output_size() == other.output_size()
            && self.marks.iter().filter(shows).eq(other.marks.iter().filter(shows))
            && self.numbers.labels().eq(other.numbers.labels())
    }

    /// Removes a mark or a badge.
    pub fn remove(&mut self, id: MarkId) {
        self.marks.retain(|m| m.id != id);
        self.numbers.remove(id);
    }

    /// Moves a mark or a badge.
    pub fn move_by(&mut self, id: MarkId, dx: f32, dy: f32) {
        if let Some(mark) = self.mark_mut(id) {
            mark.offset(dx, dy);
        }
        if let Some(badge) = self.numbers.get(id) {
            self.numbers.move_to(id, badge.center.offset(dx, dy));
        }
    }

    /// Marks in the order they are painted, without the numbers on top.
    pub fn painted_marks(&self) -> impl DoubleEndedIterator<Item = &Mark> {
        let mut order: Vec<&Mark> = self.marks.iter().collect();
        order.sort_by_key(|m| m.layer());
        order.into_iter()
    }

    /// The areas that look different in `self` than in `before`, or `None` when everything does.
    pub fn damage_since(&self, before: &Self, measure: &dyn TextMeasure) -> Option<Vec<Rect>> {
        if !Arc::ptr_eq(&self.image, &before.image) || self.crop != before.crop || self.scale != before.scale {
            return None;
        }
        let bounds = |m: &Mark| m.painted_bounds(self.scale, measure);
        let mut damage = Vec::new();
        if order_kept(&before.marks, &self.marks) {
            damage.extend(before.marks.iter().filter(|m| self.mark(m.id) != Some(m)).map(bounds));
            damage.extend(self.marks.iter().filter(|m| before.mark(m.id) != Some(m)).map(bounds));
        } else {
            damage.extend(before.marks.iter().chain(&self.marks).map(bounds));
        }

        let badge = |l: &Label| badge_rect(l, self.scale).inflate(BADGE_RING * self.scale + 1.0);
        let old: Vec<Label> = before.numbers.labels().collect();
        let new: Vec<Label> = self.numbers.labels().collect();
        damage.extend(old.iter().filter(|l| !new.contains(l)).map(badge));
        damage.extend(new.iter().filter(|l| !old.contains(l)).map(badge));
        Some(damage)
    }
}

/// Whether the marks present in both lists appear in the same order.
fn order_kept(old: &[Mark], new: &[Mark]) -> bool {
    let shared = |from: &[Mark], other: &[Mark]| -> Vec<MarkId> {
        from.iter().map(|m| m.id).filter(|id| other.iter().any(|m| m.id == *id)).collect()
    };
    shared(old, new) == shared(new, old)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::numbering::Badge;

    /// Half the font size per character, and one font size per line.
    pub struct FixedWidth;
    impl TextMeasure for FixedWidth {
        fn measure(&self, text: &str, font_px: f32) -> (f32, f32) {
            let longest = text.split('\n').map(|l| l.chars().count()).max().unwrap_or(0);
            (longest as f32 * font_px / 2.0, text.split('\n').count() as f32 * font_px)
        }
    }

    pub fn blank(width: u32, height: u32, scale: f32) -> Document {
        let pixels = vec![255; (width * height * 4) as usize];
        Document::new(Arc::new(Bitmap::new(width, height, pixels).unwrap()), scale)
    }

    fn rectangle(id: MarkId, left: f32, top: f32) -> Mark {
        let shape = Shape::Rectangle(Rect { left, top, right: left + 20.0, bottom: top + 20.0 });
        Mark { id, shape, color: Color::Red, size: Size::Small }
    }

    #[test]
    fn a_bitmap_needs_the_right_number_of_bytes() {
        assert!(Bitmap::new(2, 2, vec![0; 16]).is_some());
        assert!(Bitmap::new(2, 2, vec![0; 15]).is_none());
        assert!(Bitmap::new(0, 2, vec![]).is_none());
    }

    #[test]
    fn cropping_removes_marks_outside_and_closes_up_the_numbers() {
        let mut d = blank(400, 400, 1.0);
        d.marks = vec![rectangle(1, 10.0, 10.0), rectangle(2, 300.0, 300.0)];
        for (id, at) in [(3, 20.0), (4, 320.0), (5, 350.0)] {
            d.numbers.add(Badge { id, center: Point::new(at, at) }, Color::Red, Size::Medium);
        }
        d.crop_to(PxRect::new(200, 200, 500, 400), &FixedWidth);
        assert_eq!(d.crop, PxRect::new(200, 200, 400, 400));
        assert_eq!(d.marks.iter().map(|m| m.id).collect::<Vec<_>>(), [2]);
        assert_eq!(d.numbers.labels().map(|l| (l.id, l.number)).collect::<Vec<_>>(), [(4, 1), (5, 2)]);
    }

    #[test]
    fn resizing_keeps_the_ratio_and_survives_a_crop() {
        let mut d = blank(400, 200, 1.0);
        d.resize_to_width(200);
        assert_eq!(d.output_size(), (200, 100));
        d.crop_to(PxRect::new(0, 0, 100, 200), &FixedWidth);
        assert_eq!(d.output_size(), (50, 100));
        d.resize_to_height(200);
        assert_eq!(d.resized, None);
    }

    #[test]
    fn the_typed_side_is_exact_and_a_crop_keeps_the_scale() {
        let mut d = blank(390, 844, 1.0);
        d.resize_to_height(800);
        assert_eq!(d.output_size(), (370, 800));
        let mut d = blank(1000, 1000, 1.0);
        d.resize_to_width(500);
        d.crop_to(PxRect::new(0, 0, 25, 1000), &FixedWidth);
        assert_eq!(d.output_size().1, 500);
    }

    #[test]
    fn a_resized_image_stays_within_the_limit() {
        let mut d = blank(10, 100, 1.0);
        d.resize_to_width(u32::MAX);
        let (w, h) = d.output_size();
        assert!(w <= MAX_SIDE && h <= MAX_SIDE, "{w} x {h}");
        d.resize_to_width(0);
        assert_eq!(d.output_size(), (1, 10));
        let mut d = blank(1000, 1500, 1.0);
        d.resize_to_height(MAX_SIDE);
        assert_eq!(d.output_size().1, MAX_SIDE);
    }

    #[test]
    fn a_capture_over_the_limit_can_go_back_to_its_own_size() {
        let mut d = blank(17_280, 10, 1.0);
        d.resize_to_width(8_640);
        d.resize_to_width(17_280);
        assert_eq!(d.output_size(), (17_280, 10));
    }

    #[test]
    fn a_badge_keeps_its_number_while_its_centre_is_in_the_crop() {
        let mut d = blank(400, 400, 1.0);
        for (id, x) in [(1, 100.0), (2, 200.0), (3, 300.0)] {
            d.numbers.add(Badge { id, center: Point::new(x, 100.0) }, Color::Red, Size::Medium);
        }
        let shown = |d: &Document| d.numbers.labels().map(|l| (l.id, l.number)).collect::<Vec<_>>();
        d.crop_to(PxRect::new(100, 0, 300, 100), &FixedWidth);
        assert_eq!(shown(&d), [(1, 1), (2, 2), (3, 3)], "on the edge");
        d.crop_to(PxRect::new(101, 0, 300, 100), &FixedWidth);
        assert_eq!(shown(&d), [(2, 1), (3, 2)]);
    }

    #[test]
    fn hidden_areas_lie_below_everything_else() {
        let mut d = blank(100, 100, 1.0);
        d.marks = vec![
            rectangle(1, 0.0, 0.0),
            Mark { shape: Shape::Highlight(Rect::default()), ..rectangle(2, 0.0, 0.0) },
            Mark { shape: Shape::Obfuscate { area: Rect::default(), seed: 1 }, ..rectangle(3, 0.0, 0.0) },
        ];
        assert_eq!(d.painted_marks().map(|m| m.id).collect::<Vec<_>>(), [3, 2, 1]);
    }

    #[test]
    fn renumbering_damages_the_badges_that_changed() {
        let mut before = blank(1000, 100, 1.0);
        for id in 1..=3 {
            let center = Point::new(id as f32 * 200.0, 50.0);
            before.numbers.add(Badge { id, center }, Color::Red, Size::Medium);
        }
        let mut after = before.clone();
        after.remove(2);
        let damage = after.damage_since(&before, &FixedWidth).unwrap();
        assert!(damage.iter().any(|r| r.contains(Point::new(400.0, 50.0))));
        assert!(damage.iter().any(|r| r.contains(Point::new(600.0, 50.0))));
        assert!(!damage.iter().any(|r| r.contains(Point::new(200.0, 50.0))));
        assert_eq!(after.damage_since(&after, &FixedWidth), Some(vec![]));
    }

    #[test]
    fn badges_with_three_digits_become_wider_but_not_higher() {
        let label = |number| Label { id: 1, center: Point::default(), number, color: Color::Red, size: Size::Medium };
        assert_eq!(badge_rect(&label(9), 1.0).width(), badge_rect(&label(99), 1.0).width());
        assert!(badge_rect(&label(100), 1.0).width() > 32.0);
        assert_eq!(badge_rect(&label(100), 2.5).height(), 80.0);
        assert_eq!(badge_rect(&label(0), 1.0).width(), 32.0);
    }
}
