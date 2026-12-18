//! The overlay against a model of its rules, with random desktops, windows and input.

use cap_core::{geometry::*, picker::*};
use proptest::prelude::*;
use std::time::Duration;

fn at(x: i32, y: i32) -> PxPoint {
    PxPoint::new(x, y)
}
fn mixed() -> Desktop {
    Desktop::new(vec![
        Monitor { bounds: PxRect::new(0, 0, 2560, 1440), scale: 1.0 },
        Monitor { bounds: PxRect::new(-3456, -234, 0, 1926), scale: 2.5 },
    ])
    .unwrap()
}
fn inside(r: &PxRect, o: &PxRect) -> bool {
    r.left >= o.left && r.top >= o.top && r.right <= o.right && r.bottom <= o.bottom
}

/// The box around the parts of `r` that some monitor shows.
fn visible(d: &Desktop, r: &PxRect) -> Option<PxRect> {
    let parts: Vec<PxRect> = d.monitors().iter().filter_map(|m| m.bounds.intersect(r)).collect();
    Some(PxRect::new(
        parts.iter().map(|p| p.left).min()?,
        parts.iter().map(|p| p.top).min()?,
        parts.iter().map(|p| p.right).max()?,
        parts.iter().map(|p| p.bottom).max()?,
    ))
}

#[derive(Clone, Debug)]
enum Ev {
    Move(i32, i32),
    Near(i32, i32),
    Press,
    Release(i32, i32),
    Enter,
    Arrow(i32, i32),
    Space(bool),
    Again(u64),
}

fn events() -> impl Strategy<Value = Vec<Ev>> {
    let c = -6000i32..6000;
    prop::collection::vec(
        prop_oneof![
            3 => (c.clone(), c.clone()).prop_map(|(x, y)| Ev::Move(x, y)),
            4 => (-12i32..12, -12i32..12).prop_map(|(x, y)| Ev::Near(x, y)),
            3 => Just(Ev::Press),
            2 => (-300i32..300, -300i32..300).prop_map(|(x, y)| Ev::Release(x, y)),
            1 => Just(Ev::Enter),
            2 => prop_oneof![Just((1, 0)), Just((-1, 0)), Just((0, 1)), Just((0, -1))].prop_map(|(x, y)| Ev::Arrow(x, y)),
            2 => any::<bool>().prop_map(Ev::Space),
            1 => (0u64..600).prop_map(Ev::Again),
        ],
        1..60,
    )
}

fn desktops() -> impl Strategy<Value = Desktop> {
    prop_oneof![
        Just(Desktop::new(vec![Monitor { bounds: PxRect::new(0, 0, 1920, 1080), scale: 1.25 }]).unwrap()),
        Just(mixed()),
        Just(
            Desktop::new(vec![
                Monitor { bounds: PxRect::new(0, 0, 1920, 1080), scale: 1.0 },
                Monitor { bounds: PxRect::new(2100, -500, 4660, 940), scale: 1.5 },
                Monitor { bounds: PxRect::new(-1300, 1200, -100, 3120), scale: 2.0 },
            ])
            .unwrap()
        ),
    ]
}

fn window() -> impl Strategy<Value = PxRect> {
    (-5000i32..5000, -3000i32..4000, 1i32..3000, 1i32..2000).prop_map(|(x, y, w, h)| PxRect::new(x, y, x + w, y + h))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 3000, failure_persistence: None, ..Default::default() })]
    #[test]
    fn the_overlay_follows_the_model(d in desktops(), rects in prop::collection::vec(window(), 0..5), focus in prop::option::of(0usize..5), px in -6000i32..6000, py in -6000i32..6000, evs in events()) {
        let windows: Vec<_> = rects.iter().enumerate().map(|(i, r)| WindowArea { id: i as isize, bounds: *r }).collect();
        let focused = focus.and_then(|i| windows.get(i).copied());
        let start = d.clamp(at(px, py));
        let mut p = Picker::new(d.clone(), windows.clone(), focused, start);
        let on_desktop = focused.is_some_and(|w| visible(&d, &w.bounds).is_some());
        let (mut pointer, mut space) = (start, false);
        let mut ready = on_desktop.then_some(start);
        let mut press: Option<PxPoint> = None;
        let mut anchor: Option<PxPoint> = None;
        let far = |a: PxPoint, b: PxPoint| ((a.x - b.x).abs().max((a.y - b.y).abs())) as f32 >= 4.0 * d.monitors()[d.monitor_at(a)].scale;
        macro_rules! model_move { ($to:expr) => {{
            let to = d.clamp($to);
            if let Some(a) = &mut anchor { if space { a.x += to.x - pointer.x; a.y += to.y - pointer.y; } }
            else if let Some(s) = press { if far(s, to) { anchor = Some(s); } }
            else if let Some(s) = ready { if far(s, to) { ready = None; } }
            pointer = to;
        }}}
        let expected = |pointer: PxPoint, anchor: Option<PxPoint>, press: Option<PxPoint>, ready: Option<PxPoint>| -> Choice {
            if let Some(a) = anchor { return Choice::Region(visible(&d, &PxRect::spanning(a, pointer)).unwrap()); }
            if press.is_none() && ready.is_some() { let f = focused.unwrap(); return Choice::Window(WindowArea { id: f.id, bounds: visible(&d, &f.bounds).unwrap() }); }
            match windows.iter().find(|w| w.bounds.contains(pointer)) {
                Some(w) => Choice::Window(WindowArea { id: w.id, bounds: visible(&d, &w.bounds).unwrap() }),
                None => Choice::Screen(d.monitors().iter().position(|m| m.bounds.contains(pointer)).unwrap()),
            }
        };
        for e in evs {
            let mut done = None;
            let mut want = None;
            match e {
                Ev::Move(x, y) => { model_move!(at(x, y)); p.pointer_moved(at(x, y)); }
                Ev::Near(x, y) => { let t = at(pointer.x + x, pointer.y + y); model_move!(t); p.pointer_moved(t); }
                Ev::Press => { if press.is_none() { press = Some(pointer); ready = None; p.pressed(pointer); } }
                Ev::Release(x, y) => {
                    let t = at(pointer.x + x, pointer.y + y);
                    if press.is_some() { model_move!(t); done = Some(p.released(t)); want = Some(expected(pointer, anchor, press, ready)); }
                    else { prop_assert_eq!(p.released(t), Reply::Nothing); }
                }
                Ev::Enter => { done = Some(p.key(Key::Enter)); want = Some(expected(pointer, anchor, press, ready)); }
                Ev::Arrow(dx, dy) => match p.key(Key::Arrow { dx, dy }) {
                    Reply::MovePointer(t) => { prop_assert!(d.monitors().iter().any(|m| m.bounds.contains(t))); model_move!(t); }
                    Reply::Redraw => {}
                    other => prop_assert!(false, "{:?}", other),
                },
                Ev::Space(down) => { space = down; prop_assert_eq!(p.key(Key::Space { down }), Reply::Nothing); }
                Ev::Again(ms) => {
                    let r = p.shortcut_again(Duration::from_millis(ms));
                    if ms < 300 || anchor.is_some() { prop_assert_eq!(r, Reply::Nothing); }
                    else { done = Some(r); want = Some(Choice::Screen(d.monitors().iter().position(|m| m.bounds.contains(pointer)).unwrap())); }
                }
            }
            prop_assert_eq!(p.pointer(), pointer);
            prop_assert_eq!(p.choice(), expected(pointer, anchor, press, ready));
            prop_assert!(!p.highlighted().is_empty() && inside(&p.highlighted(), &d.bounds()));
            if let Some(reply) = done {
                prop_assert_eq!(reply, Reply::Capture(want.unwrap()));
                break;
            }
        }
    }
}
