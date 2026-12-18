//! Two coordinate systems meet here.
//!
//! `Px*` types are physical pixels of the virtual desktop. They may be negative, and they are never scaled.
//! `Point` and `Rect` are positions inside a captured image, measured in image pixels.

/// A physical pixel on the virtual desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PxPoint {
    pub x: i32,
    pub y: i32,
}

impl PxPoint {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// A rectangle of physical pixels. `right` and `bottom` are exclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PxRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PxRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    /// The rectangle a drag selects. The pixels under both ends belong to it.
    pub fn spanning(a: PxPoint, b: PxPoint) -> Self {
        Self { left: a.x.min(b.x), top: a.y.min(b.y), right: a.x.max(b.x) + 1, bottom: a.y.max(b.y) + 1 }
    }

    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub const fn centre(&self) -> PxPoint {
        PxPoint { x: self.left + self.width() / 2, y: self.top + self.height() / 2 }
    }

    pub const fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub const fn contains(&self, p: PxPoint) -> bool {
        p.x >= self.left && p.x < self.right && p.y >= self.top && p.y < self.bottom
    }

    pub fn area(&self) -> i64 {
        if self.is_empty() { 0 } else { i64::from(self.width()) * i64::from(self.height()) }
    }

    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let r = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (!r.is_empty()).then_some(r)
    }

    pub fn union(&self, other: &Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Grows every side by `by` pixels.
    pub const fn inflate(&self, by: i32) -> Self {
        Self::new(self.left - by, self.top - by, self.right + by, self.bottom + by)
    }

    pub const fn offset(&self, dx: i32, dy: i32) -> Self {
        Self { left: self.left + dx, top: self.top + dy, right: self.right + dx, bottom: self.bottom + dy }
    }

    /// The point inside the rectangle closest to `p`. The rectangle must not be empty.
    pub fn nearest(&self, p: PxPoint) -> PxPoint {
        PxPoint::new(p.x.max(self.left).min(self.right - 1), p.y.max(self.top).min(self.bottom - 1))
    }
}

/// One display. `scale` is 1.0 at 96 DPI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub bounds: PxRect,
    pub scale: f32,
}

/// All displays together. There is always at least one.
#[derive(Clone, Debug, PartialEq)]
pub struct Desktop {
    monitors: Vec<Monitor>,
}

impl Desktop {
    pub fn new(monitors: Vec<Monitor>) -> Option<Self> {
        (!monitors.is_empty() && monitors.iter().all(|m| !m.bounds.is_empty())).then_some(Self { monitors })
    }

    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    pub fn bounds(&self) -> PxRect {
        self.monitors.iter().skip(1).fold(self.monitors[0].bounds, |all, m| all.union(&m.bounds))
    }

    /// The smallest box around the parts of `area` that are on a monitor, or `None` when no part is.
    pub fn visible_part(&self, area: &PxRect) -> Option<PxRect> {
        self.monitors.iter().filter_map(|m| m.bounds.intersect(area)).reduce(|all, part| all.union(&part))
    }

    /// The monitor that shows `p`, or the closest one when `p` lies in a gap.
    pub fn monitor_at(&self, p: PxPoint) -> usize {
        let distance = |m: &Monitor| {
            let n = m.bounds.nearest(p);
            let (dx, dy) = (i64::from(n.x) - i64::from(p.x), i64::from(n.y) - i64::from(p.y));
            dx * dx + dy * dy
        };
        (0..self.monitors.len()).min_by_key(|&i| distance(&self.monitors[i])).unwrap_or(0)
    }

    /// Moves a point out of a gap between monitors of different heights.
    pub fn clamp(&self, p: PxPoint) -> PxPoint {
        self.monitors[self.monitor_at(p)].bounds.nearest(p)
    }

    /// The scale of the monitor that shows the largest part of `area`.
    pub fn scale_for(&self, area: &PxRect) -> f32 {
        let shared = |m: &Monitor| m.bounds.intersect(area).map_or(0, |r| r.area());
        self.monitors.iter().reduce(|best, m| if shared(m) > shared(best) { m } else { best }).map_or(1.0, |m| m.scale)
    }
}

/// A position in a captured image.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn offset(self, dx: f32, dy: f32) -> Self {
        Self::new(self.x + dx, self.y + dy)
    }

    pub fn distance(self, other: Self) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }

    /// Distance to the line segment between `a` and `b`.
    pub fn distance_to_segment(self, a: Self, b: Self) -> f32 {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let length_squared = dx * dx + dy * dy;
        if length_squared == 0.0 {
            return self.distance(a);
        }
        let t = (((self.x - a.x) * dx + (self.y - a.y) * dy) / length_squared).clamp(0.0, 1.0);
        self.distance(Self::new(a.x + t * dx, a.y + t * dy))
    }

    /// Turns the direction from `origin` to the nearest multiple of 45 degrees and keeps the length.
    pub fn snapped_to_45(self, origin: Self) -> Self {
        let (dx, dy) = (self.x - origin.x, self.y - origin.y);
        let step = std::f32::consts::FRAC_PI_4;
        let angle = (dy.atan2(dx) / step).round() * step;
        let length = dx.hypot(dy);
        Self::new(origin.x + length * angle.cos(), origin.y + length * angle.sin())
    }

    /// Moves the point so that it spans a square with `origin`, using the longer side.
    pub fn squared_with(self, origin: Self) -> Self {
        let (dx, dy) = (self.x - origin.x, self.y - origin.y);
        let side = dx.abs().max(dy.abs());
        Self::new(origin.x + side.copysign(dx), origin.y + side.copysign(dy))
    }
}

/// An area of a captured image, always with `left <= right` and `top <= bottom`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn from_corners(a: Point, b: Point) -> Self {
        Self { left: a.x.min(b.x), top: a.y.min(b.y), right: a.x.max(b.x), bottom: a.y.max(b.y) }
    }

    pub fn around(center: Point, width: f32, height: f32) -> Self {
        Self {
            left: center.x - width / 2.0,
            top: center.y - height / 2.0,
            right: center.x + width / 2.0,
            bottom: center.y + height / 2.0,
        }
    }

    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    pub fn center(&self) -> Point {
        Point::new((self.left + self.right) / 2.0, (self.top + self.bottom) / 2.0)
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.left && p.x <= self.right && p.y >= self.top && p.y <= self.bottom
    }

    pub fn inflate(&self, by: f32) -> Self {
        Self { left: self.left - by, top: self.top - by, right: self.right + by, bottom: self.bottom + by }
    }

    pub fn offset(&self, dx: f32, dy: f32) -> Self {
        Self { left: self.left + dx, top: self.top + dy, right: self.right + dx, bottom: self.bottom + dy }
    }

    /// Moves the area as little as needed to lie in `around`. What is too large for it sticks out at the right and bottom.
    pub fn moved_into(&self, around: &Self) -> Self {
        let along = |low: f32, high: f32, first: f32, last: f32| (last - high).min(0.0).max(first - low);
        let dx = along(self.left, self.right, around.left, around.right);
        self.offset(dx, along(self.top, self.bottom, around.top, around.bottom))
    }

    pub fn union(&self, other: &Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Whether the two areas share more than an edge.
    pub fn overlaps(&self, other: &Self) -> bool {
        self.left < other.right && other.left < self.right && self.top < other.bottom && other.top < self.bottom
    }
}

impl From<PxRect> for Rect {
    fn from(r: PxRect) -> Self {
        Self { left: r.left as f32, top: r.top as f32, right: r.right as f32, bottom: r.bottom as f32 }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A 100% monitor with a 250% laptop panel to its left, at negative coordinates.
    pub fn mixed_desktop() -> Desktop {
        Desktop::new(vec![
            Monitor { bounds: PxRect::new(0, 0, 2560, 1440), scale: 1.0 },
            Monitor { bounds: PxRect::new(-3456, -234, 0, 1926), scale: 2.5 },
        ])
        .unwrap()
    }

    #[test]
    fn a_drag_includes_the_pixels_at_both_ends_in_every_direction() {
        let expected = PxRect::new(-10, -20, 6, 8);
        for (a, b) in [((-10, -20), (5, 7)), ((5, 7), (-10, -20)), ((-10, 7), (5, -20)), ((5, -20), (-10, 7))] {
            assert_eq!(PxRect::spanning(PxPoint::new(a.0, a.1), PxPoint::new(b.0, b.1)), expected);
        }
        assert_eq!(PxRect::spanning(PxPoint::new(3, 3), PxPoint::new(3, 3)).area(), 1);
    }

    #[test]
    fn the_desktop_spans_negative_coordinates() {
        assert_eq!(mixed_desktop().bounds(), PxRect::new(-3456, -234, 2560, 1926));
    }

    #[test]
    fn points_in_a_gap_belong_to_the_nearest_monitor() {
        let d = mixed_desktop();
        assert_eq!(d.monitor_at(PxPoint::new(-1, 0)), 1);
        assert_eq!(d.monitor_at(PxPoint::new(0, 0)), 0);
        let gap = PxPoint::new(1200, 1800);
        assert_eq!(d.monitor_at(gap), 0);
        assert_eq!(d.clamp(gap), PxPoint::new(1200, 1439));
    }

    #[test]
    fn a_region_across_monitors_uses_the_scale_of_the_larger_part() {
        let d = mixed_desktop();
        assert_eq!(d.scale_for(&PxRect::new(-100, 0, 300, 100)), 1.0);
        assert_eq!(d.scale_for(&PxRect::new(-300, 0, 100, 100)), 2.5);
    }

    #[test]
    fn shift_snaps_lines_to_45_degrees_and_boxes_to_squares() {
        let o = Point::new(10.0, 10.0);
        let p = Point::new(110.0, 14.0).snapped_to_45(o);
        assert!((p.y - 10.0).abs() < 0.01);
        assert_eq!(Point::new(30.0, -40.0).squared_with(o), Point::new(60.0, -40.0));
    }
}
