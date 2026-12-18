//! Repainting only the damaged areas must give the same picture as painting everything.

use std::sync::Arc;

use cap_core::{
    document::{Bitmap, Document, Mark, MarkId, Shape, TextMeasure, badge_rect},
    geometry::{Point, Rect},
    numbering::{Badge, Label},
    style::{BADGE_RING, BUBBLE_TAIL_RATIO, Color, Size},
};
use proptest::prelude::*;

struct M;
impl TextMeasure for M {
    fn measure(&self, t: &str, f: f32) -> (f32, f32) {
        let longest = t.split('\n').map(|l| l.chars().count()).max().unwrap_or(0);
        (longest as f32 * f / 2.0, t.split('\n').count() as f32 * f)
    }
}

fn in_triangle(p: Point, a: Point, b: Point, c: Point) -> bool {
    let s = |a: Point, b: Point| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let (x, y, z) = (s(a, b), s(b, c), s(c, a));
    (x >= 0.0 && y >= 0.0 && z >= 0.0) || (x <= 0.0 && y <= 0.0 && z <= 0.0)
}
/// A triangle with its point at `tip`, whose base of `width` lies `length` back towards `from`.
fn wedge(p: Point, from: Point, tip: Point, length: f32, width: f32) -> bool {
    let d = from.distance(tip);
    if length <= 0.0 {
        return false;
    }
    let (ux, uy) = if d == 0.0 { (1.0, 0.0) } else { ((tip.x - from.x) / d, (tip.y - from.y) / d) };
    let back = tip.offset(-ux * length, -uy * length);
    let h = width / 2.0;
    in_triangle(p, tip, back.offset(-uy * h, ux * h), back.offset(uy * h, -ux * h))
}
fn in_ellipse(r: &Rect, p: Point) -> bool {
    let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
    let c = r.center();
    rx > 0.0 && ry > 0.0 && ((p.x - c.x) / rx).powi(2) + ((p.y - c.y) / ry).powi(2) <= 1.0
}
fn strictly(r: &Rect, p: Point) -> bool {
    p.x > r.left && p.x < r.right && p.y > r.top && p.y < r.bottom
}

/// The middle of a line of twice `half` that touches the sides of `r` from the inside.
fn line_inside(r: &Rect, half: f32) -> Rect {
    let c = r.center();
    Rect::around(c, (r.width() - 2.0 * half).max(0.0), (r.height() - 2.0 * half).max(0.0))
}

/// What a renderer puts at `p`, written down without the code under test.
fn paints(m: &Mark, scale: f32, p: Point) -> bool {
    let stroke = m.size.stroke() * scale;
    let o = m.size.outline() * scale / 2.0;
    match &m.shape {
        Shape::Arrow { from, to } => {
            p.distance_to_segment(*from, *to) <= stroke / 2.0
                || (from != to && wedge(p, *from, *to, 4.4 * stroke, 4.0 * stroke))
        }
        Shape::Line { from, to } => p.distance_to_segment(*from, *to) <= stroke / 2.0,
        Shape::Rectangle(r) => {
            let line = line_inside(r, o);
            line.inflate(o).contains(p) && !strictly(&line.inflate(-o), p)
        }
        Shape::Ellipse(r) => {
            let line = line_inside(r, o);
            in_ellipse(&line.inflate(o), p) && !in_ellipse(&line.inflate(-o), p)
        }
        Shape::Pen(v) => {
            v.iter().any(|q| q.distance(p) <= stroke / 2.0)
                || v.windows(2).any(|w| p.distance_to_segment(w[0], w[1]) <= stroke / 2.0)
        }
        Shape::Text { .. } => m.text_box(scale, &M).unwrap().contains(p),
        Shape::Bubble { tip, .. } => {
            let b = m.text_box(scale, &M).unwrap();
            let c = b.center();
            b.inflate(o).contains(p) || wedge(p, c, *tip, c.distance(*tip), m.size.font() * scale * BUBBLE_TAIL_RATIO)
        }
        Shape::Highlight(r) | Shape::Obfuscate { area: r, .. } => {
            // Whole pixels that the area touches.
            Rect { left: r.left.floor(), top: r.top.floor(), right: r.right.ceil(), bottom: r.bottom.ceil() }
                .contains(p)
        }
    }
}
fn badge_paints(l: &Label, scale: f32, p: Point) -> bool {
    let r = badge_rect(l, scale);
    let radius = r.height() / 2.0;
    let half = r.width() / 2.0 - radius;
    let (a, b) = (l.center.offset(-half, 0.0), l.center.offset(half, 0.0));
    p.distance_to_segment(a, b) <= radius + BADGE_RING * scale
}

#[derive(Clone, Debug, PartialEq)]
enum Paint {
    Mark(Mark),
    Badge(Label),
}
fn stack(d: &Document, marks: &[&Mark], labels: &[Label], p: Point) -> Vec<Paint> {
    let mut v: Vec<Paint> = marks.iter().filter(|m| paints(m, d.scale, p)).map(|m| Paint::Mark((*m).clone())).collect();
    v.extend(labels.iter().filter(|l| badge_paints(l, d.scale, p)).map(|l| Paint::Badge(*l)));
    // Identity does not show.
    for x in &mut v {
        match x {
            Paint::Mark(m) => m.id = 0,
            Paint::Badge(l) => l.id = 0,
        }
    }
    v
}

fn point() -> impl Strategy<Value = Point> {
    (0.0f32..200.0, 0.0f32..150.0).prop_map(|(x, y)| Point::new(x, y))
}
fn rect() -> impl Strategy<Value = Rect> {
    (point(), point()).prop_map(|(a, b)| Rect::from_corners(a, b))
}
fn shape() -> impl Strategy<Value = Shape> {
    let text = prop_oneof![Just(String::new()), "[a-c]{1,8}", Just("ab\nabcde\n".to_owned())];
    let text2 = prop_oneof![Just(String::new()), "[a-c]{1,8}"];
    prop_oneof![
        (point(), point()).prop_map(|(from, to)| Shape::Arrow { from, to }),
        (point(), -6.0f32..6.0, -6.0f32..6.0).prop_map(|(from, x, y)| Shape::Arrow { from, to: from.offset(x, y) }),
        (point(), point()).prop_map(|(from, to)| Shape::Line { from, to }),
        rect().prop_map(Shape::Rectangle),
        rect().prop_map(Shape::Ellipse),
        prop::collection::vec(point(), 1..5).prop_map(Shape::Pen),
        (point(), text).prop_map(|(origin, text)| Shape::Text { origin, text }),
        (point(), point(), text2).prop_map(|(tip, origin, text)| Shape::Bubble { tip, origin, text }),
        rect().prop_map(Shape::Highlight),
        (rect(), any::<u32>()).prop_map(|(area, seed)| Shape::Obfuscate { area, seed }),
    ]
}
fn size() -> impl Strategy<Value = Size> {
    prop::sample::select(&Size::ALL[..])
}
fn color() -> impl Strategy<Value = Color> {
    prop::sample::select(&Color::ALL[..])
}

#[derive(Clone, Debug)]
enum Op {
    Push(Shape, Color, Size),
    Insert(usize, Shape, Color, Size),
    Reshape(usize, Shape),
    Restyle(usize, Option<Color>, Option<Size>),
    Swap(usize, usize),
    Remove(usize),
    Move(usize, f32, f32),
    Badge(Point),
    SetNumber(usize, u32),
    Restart(u32),
    Text(usize, String),
}
fn op() -> impl Strategy<Value = Op> {
    let start = prop::sample::select(vec![0u32, 1, 8, 9, 98, 99, 100, 998, 999]);
    let start2 = prop::sample::select(vec![0u32, 1, 9, 98, 99, 100, 999]);
    prop_oneof![
        3 => (shape(), color(), size()).prop_map(|(a, b, c)| Op::Push(a, b, c)),
        1 => (0usize..9, shape(), color(), size()).prop_map(|(i, a, b, c)| Op::Insert(i, a, b, c)),
        2 => (0usize..9, shape()).prop_map(|(i, s)| Op::Reshape(i, s)),
        2 => (0usize..20, prop::option::of(color()), prop::option::of(size())).prop_map(|(i, c, s)| Op::Restyle(i, c, s)),
        2 => (0usize..9, 0usize..9).prop_map(|(a, b)| Op::Swap(a, b)),
        2 => (0usize..20).prop_map(Op::Remove),
        2 => (0usize..20, -40.0f32..40.0, -40.0f32..40.0).prop_map(|(i, x, y)| Op::Move(i, x, y)),
        4 => point().prop_map(Op::Badge),
        2 => (0usize..20, start).prop_map(|(i, n)| Op::SetNumber(i, n)),
        1 => start2.prop_map(Op::Restart),
        1 => (0usize..9, "[a-c]{0,12}").prop_map(|(i, t)| Op::Text(i, t)),
    ]
}
fn ids(d: &Document) -> Vec<MarkId> {
    d.marks.iter().map(|m| m.id).chain(d.numbers.labels().map(|l| l.id)).collect()
}
fn apply(d: &mut Document, op: Op, id: &mut MarkId) {
    let all = ids(d);
    let pick = |i: usize| all.get(i % all.len().max(1)).copied().unwrap_or(0);
    let n = d.marks.len();
    *id += 1;
    match op {
        Op::Push(shape, color, size) => d.marks.push(Mark { id: *id, shape, color, size }),
        Op::Insert(i, shape, color, size) => d.marks.insert(i % (n + 1), Mark { id: *id, shape, color, size }),
        Op::Reshape(i, s) if n > 0 => d.marks[i % n].shape = s,
        Op::Restyle(i, c, s) => {
            let id = pick(i);
            d.numbers.restyle(id, c, s);
            if let Some(m) = d.mark_mut(id) {
                m.color = c.unwrap_or(m.color);
                m.size = s.unwrap_or(m.size);
            }
        }
        Op::Swap(a, b) if n > 0 => d.marks.swap(a % n, b % n),
        Op::Remove(i) => d.remove(pick(i)),
        Op::Move(i, x, y) => d.move_by(pick(i), x, y),
        Op::Badge(center) => d.numbers.add(Badge { id: *id, center }, Color::Red, Size::Medium),
        Op::SetNumber(i, v) => d.numbers.set_number(pick(i), v),
        Op::Restart(v) => d.numbers.restart_at(v, Color::Blue, Size::Large),
        Op::Text(i, new) if n > 0 => {
            if let Shape::Text { text, .. } | Shape::Bubble { text, .. } = &mut d.marks[i % n].shape {
                *text = new;
            }
        }
        _ => {}
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 100, failure_persistence: None, max_shrink_iters: 300, ..Default::default() })]
    #[test]
    fn damage_covers_every_difference(
        scale in prop::sample::select(vec![1.0f32, 1.25, 2.5]),
        first in prop::collection::vec(op(), 0..14),
        then in prop::collection::vec(op(), 1..5),
        phase in (0.0f32..4.0, 0.0f32..4.0),
    ) {
        let image = Arc::new(Bitmap::new(200, 150, vec![255; 200 * 150 * 4]).unwrap());
        let mut before = Document::new(image, scale);
        let mut id = 0;
        for op in first { apply(&mut before, op, &mut id); }
        let mut after = before.clone();
        for op in then { apply(&mut after, op, &mut id); }
        let damage = after.damage_since(&before, &M).unwrap();
        let back = before.damage_since(&after, &M).unwrap();
        let (om, nm): (Vec<_>, Vec<_>) = (before.painted_marks().collect(), after.painted_marks().collect());
        let (ol, nl): (Vec<_>, Vec<_>) = (before.numbers.labels().collect(), after.numbers.labels().collect());
        let mut y = -80.0 + phase.1;
        while y < 230.0 {
            let mut x = -80.0 + phase.0;
            while x < 280.0 {
                let p = Point::new(x, y);
                if stack(&before, &om, &ol, p) != stack(&after, &nm, &nl, p) {
                    prop_assert!(damage.iter().any(|r| r.contains(p)), "{:?} differs outside the damage", p);
                    prop_assert!(back.iter().any(|r| r.contains(p)), "{:?} differs outside the damage, undone", p);
                }
                for m in &nm {
                    if paints(m, scale, p) {
                        prop_assert!(m.painted_bounds(scale, &M).contains(p), "{:?} paints {:?} outside its bounds", m, p);
                    }
                }
                x += 4.0;
            }
            y += 4.0;
        }
    }
}
