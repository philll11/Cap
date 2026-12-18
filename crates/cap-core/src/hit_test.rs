//! Finding marks under the pointer, and changing them by their handles.

use crate::{
    action::Tool,
    document::{Document, Mark, MarkId, Shape, TextMeasure, badge_reaches, outline},
    geometry::{Point, Rect},
    style::{ARROW_HEAD_LENGTH, ARROW_HEAD_WIDTH, BADGE_RING, BUBBLE_TAIL_RATIO},
};

/// A place where a mark can be grabbed to change its form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// The start of an arrow or line.
    From,
    /// The end of an arrow or line.
    To,
    /// The point of a speech bubble.
    Tip,
    Edge(Edge),
}

/// Which sides of an area move with the pointer. -1 is left or top, 1 is right or bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub x: i8,
    pub y: i8,
}

impl Edge {
    /// Corners first, because they are what people reach for on a small area.
    pub const ALL: [Self; 8] = [
        Self { x: -1, y: -1 },
        Self { x: 1, y: -1 },
        Self { x: 1, y: 1 },
        Self { x: -1, y: 1 },
        Self { x: 0, y: -1 },
        Self { x: 1, y: 0 },
        Self { x: 0, y: 1 },
        Self { x: -1, y: 0 },
    ];

    pub fn position(self, r: &Rect) -> Point {
        let along = |side: i8, low: f32, high: f32| match side {
            -1 => low,
            1 => high,
            _ => (low + high) / 2.0,
        };
        Point::new(along(self.x, r.left, r.right), along(self.y, r.top, r.bottom))
    }

    /// Moves the sides of `r` to `to`. Dragging past the opposite side turns the area over.
    pub fn drag(self, r: &Rect, to: Point, square: bool) -> Rect {
        if square && self.x != 0 && self.y != 0 {
            let opposite = Self { x: -self.x, y: -self.y }.position(r);
            return Rect::from_corners(opposite, to.squared_with(opposite));
        }
        let mut moved = *r;
        match self.x {
            -1 => moved.left = to.x,
            1 => moved.right = to.x,
            _ => {}
        }
        match self.y {
            -1 => moved.top = to.y,
            1 => moved.bottom = to.y,
            _ => {}
        }
        Rect::from_corners(Point::new(moved.left, moved.top), Point::new(moved.right, moved.bottom))
    }
}

/// The handles of a mark. Marks that can only be moved have none.
pub fn handles(mark: &Mark) -> Vec<(Handle, Point)> {
    match &mark.shape {
        Shape::Arrow { from, to } | Shape::Line { from, to } => vec![(Handle::To, *to), (Handle::From, *from)],
        Shape::Rectangle(r) | Shape::Ellipse(r) | Shape::Highlight(r) | Shape::Obfuscate { area: r, .. } => {
            Edge::ALL.map(|e| (Handle::Edge(e), e.position(r))).to_vec()
        }
        Shape::Bubble { tip, .. } => vec![(Handle::Tip, *tip)],
        Shape::Pen(_) | Shape::Text { .. } => Vec::new(),
    }
}

/// The handle closest to `p` within `reach`. Inside an area the handles leave the middle free, where it is moved.
pub fn handle_at(mark: &Mark, p: Point, reach: f32) -> Option<Handle> {
    let reach = match &mark.shape {
        Shape::Rectangle(r) | Shape::Ellipse(r) | Shape::Highlight(r) | Shape::Obfuscate { area: r, .. }
            if r.contains(p) =>
        {
            reach.min(r.width().min(r.height()) / 4.0)
        }
        _ => reach,
    };
    handles(mark)
        .into_iter()
        .map(|(handle, at)| (handle, at.distance(p)))
        .filter(|(_, distance)| *distance <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(handle, _)| handle)
}

/// Applies a drag to the form the mark had when the drag began.
pub fn drag_handle(mark: &mut Mark, handle: Handle, p: Point, constrain: bool) {
    match (&mut mark.shape, handle) {
        (Shape::Arrow { from, to } | Shape::Line { from, to }, Handle::From) => {
            *from = if constrain { p.snapped_to_45(*to) } else { p };
        }
        (Shape::Arrow { from, to } | Shape::Line { from, to }, Handle::To) => {
            *to = if constrain { p.snapped_to_45(*from) } else { p };
        }
        (
            Shape::Rectangle(r) | Shape::Ellipse(r) | Shape::Highlight(r) | Shape::Obfuscate { area: r, .. },
            Handle::Edge(edge),
        ) => *r = edge.drag(r, p, constrain),
        (Shape::Bubble { tip, .. }, Handle::Tip) => *tip = p,
        _ => {}
    }
}

/// The tool that draws a mark of this shape.
pub fn tool_for(shape: &Shape) -> Tool {
    match shape {
        Shape::Arrow { .. } => Tool::Arrow,
        Shape::Line { .. } => Tool::Line,
        Shape::Rectangle(_) => Tool::Rectangle,
        Shape::Ellipse(_) => Tool::Ellipse,
        Shape::Pen(_) => Tool::Pen,
        Shape::Text { .. } => Tool::Text,
        Shape::Bubble { .. } => Tool::Bubble,
        Shape::Highlight(_) => Tool::Highlight,
        Shape::Obfuscate { .. } => Tool::Obfuscate,
    }
}

fn is_on_arrow_head(p: Point, from: Point, to: Point, stroke: f32, reach: f32) -> bool {
    let length = from.distance(to).max(0.01);
    let (x, y) = ((from.x - to.x) / length, (from.y - to.y) / length);
    let (dx, dy) = (p.x - to.x, p.y - to.y);
    // How far behind the tip, and how far beside the line.
    let (back, beside) = (dx * x + dy * y, (dx * y - dy * x).abs());
    let head = stroke * ARROW_HEAD_LENGTH;
    let half = stroke * ARROW_HEAD_WIDTH / 2.0 * (back / head).clamp(0.0, 1.0);
    (-reach..=head + reach).contains(&back) && beside <= half + reach
}

/// Whether `p` touches what the mark paints. The inside of an outline does not count.
pub fn touches(mark: &Mark, p: Point, reach: f32, scale: f32, measure: &dyn TextMeasure) -> bool {
    let stroke = mark.size.stroke() * scale / 2.0 + reach;
    let width = mark.size.outline() * scale;
    let beside = width / 2.0 + reach;
    let in_text_box = || mark.text_box(scale, measure).is_some_and(|b| b.inflate(reach).contains(p));
    match &mark.shape {
        Shape::Arrow { from, to } => {
            p.distance_to_segment(*from, *to) <= stroke
                || is_on_arrow_head(p, *from, *to, mark.size.stroke() * scale, reach)
        }
        Shape::Line { from, to } => p.distance_to_segment(*from, *to) <= stroke,
        Shape::Pen(points) => match points.as_slice() {
            [] => false,
            [only] => p.distance(*only) <= stroke,
            many => many.windows(2).any(|w| p.distance_to_segment(w[0], w[1]) <= stroke),
        },
        Shape::Rectangle(r) => {
            let line = outline(r, width);
            line.inflate(beside).contains(p) && !strictly_inside(&line.inflate(-beside), p)
        }
        Shape::Ellipse(r) => {
            let line = outline(r, width);
            in_ellipse(&line.inflate(beside), p) && !in_ellipse(&line.inflate(-beside), p)
        }
        Shape::Text { .. } => in_text_box(),
        Shape::Bubble { tip, .. } => {
            in_text_box()
                || mark.text_box(scale, measure).is_some_and(|b| {
                    p.distance_to_segment(b.center(), *tip) <= mark.size.font() * scale * BUBBLE_TAIL_RATIO / 2.0
                })
        }
        Shape::Highlight(r) | Shape::Obfuscate { area: r, .. } => r.inflate(reach).contains(p),
    }
}

fn strictly_inside(r: &Rect, p: Point) -> bool {
    p.x > r.left && p.x < r.right && p.y > r.top && p.y < r.bottom
}

fn in_ellipse(r: &Rect, p: Point) -> bool {
    let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
    if rx <= 0.0 || ry <= 0.0 {
        return false;
    }
    let c = r.center();
    ((p.x - c.x) / rx).powi(2) + ((p.y - c.y) / ry).powi(2) <= 1.0
}

/// The badge painted on top at `p`.
pub fn badge_at(doc: &Document, p: Point, reach: f32) -> Option<MarkId> {
    let point = Rect::from_corners(p, p);
    let reach = BADGE_RING * doc.scale + reach;
    doc.numbers.labels().rev().find(|l| badge_reaches(l, doc.scale, &point, reach)).map(|l| l.id)
}

/// The mark painted on top at `p`, among those drawn with `only` if that is given.
pub fn mark_at(doc: &Document, p: Point, reach: f32, only: Option<Tool>, measure: &dyn TextMeasure) -> Option<MarkId> {
    doc.painted_marks()
        .rev()
        .filter(|m| only.is_none_or(|tool| tool_for(&m.shape) == tool))
        .find(|m| touches(m, p, reach, doc.scale, measure))
        .map(|m| m.id)
}

/// The smallest outline that has `p` inside it. This makes the empty middle of a shape selectable.
pub fn outline_around(doc: &Document, p: Point) -> Option<MarkId> {
    doc.marks
        .iter()
        .rev()
        .filter_map(|m| match &m.shape {
            Shape::Rectangle(r) if r.contains(p) => Some((m.id, r.width() * r.height())),
            Shape::Ellipse(r) if in_ellipse(r, p) => Some((m.id, r.width() * r.height())),
            _ => None,
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        document::tests::{FixedWidth, blank},
        style::{Color, Size},
    };

    fn mark(id: MarkId, shape: Shape) -> Mark {
        Mark { id, shape, color: Color::Red, size: Size::Small }
    }

    const AREA: Rect = Rect { left: 100.0, top: 100.0, right: 200.0, bottom: 200.0 };

    #[test]
    fn the_middle_of_an_outline_is_empty_but_still_selectable() {
        let mut d = blank(400, 400, 1.0);
        d.marks = vec![mark(1, Shape::Rectangle(AREA)), mark(2, Shape::Ellipse(AREA.inflate(-20.0)))];
        let middle = AREA.center();
        assert_eq!(mark_at(&d, middle, 3.0, None, &FixedWidth), None);
        assert_eq!(outline_around(&d, middle), Some(2));
        assert_eq!(mark_at(&d, Point::new(100.0, 150.0), 3.0, None, &FixedWidth), Some(1));
        assert_eq!(mark_at(&d, Point::new(120.0, 150.0), 3.0, None, &FixedWidth), Some(2));
    }

    #[test]
    fn a_tool_only_finds_marks_of_its_own_kind() {
        let mut d = blank(400, 400, 1.0);
        d.marks = vec![mark(1, Shape::Highlight(AREA)), mark(2, Shape::Obfuscate { area: AREA, seed: 0 })];
        let p = AREA.center();
        assert_eq!(mark_at(&d, p, 0.0, None, &FixedWidth), Some(1));
        assert_eq!(mark_at(&d, p, 0.0, Some(Tool::Obfuscate), &FixedWidth), Some(2));
        assert_eq!(mark_at(&d, p, 0.0, Some(Tool::Arrow), &FixedWidth), None);
    }

    #[test]
    fn dragging_a_corner_past_the_other_side_turns_the_area_over() {
        let edge = Edge { x: 1, y: 1 };
        let r = edge.drag(&AREA, Point::new(50.0, 250.0), false);
        assert_eq!(r, Rect { left: 50.0, top: 100.0, right: 100.0, bottom: 250.0 });
        let square = edge.drag(&AREA, Point::new(160.0, 110.0), true);
        assert_eq!((square.width(), square.height()), (60.0, 60.0));
    }

    #[test]
    fn side_handles_change_one_direction() {
        let r = Edge { x: 0, y: -1 }.drag(&AREA, Point::new(0.0, 90.0), true);
        assert_eq!(r, Rect { top: 90.0, ..AREA });
    }
}
