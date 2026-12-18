//! Random input, checked against what must hold whatever a person does.

use std::sync::LazyLock;

use proptest::prelude::*;

use super::*;
use crate::document::tests::{FixedWidth, blank};

const M: &FixedWidth = &FixedWidth;
static BLANKS: LazyLock<[Document; 5]> = LazyLock::new(|| {
    [(300, 200, 1.0), (300, 200, 2.5), (1, 1, 1.0), (1, 1, 2.5), (200, 2, 1.0)].map(|(w, h, scale)| blank(w, h, scale))
});

#[derive(Clone, Debug)]
enum Op {
    Press(Pointer),
    Move(Pointer),
    Release(Pointer),
    /// The release of a drag does not arrive.
    LoseRelease,
    Abandon,
    Drag(Pointer, Pointer),
    /// Presses on a handle or another place of an existing mark.
    PressMark(prop::sample::Index, prop::sample::Index, f32, f32, f32),
    Hover(Option<Pointer>),
    Double(Pointer),
    SetTool(Tool),
    Finish,
    Escape,
    Color(Color),
    Size(Size),
    Number(u32),
    Digit(u32),
    Text(&'static str),
    FinishText,
    ApplyCrop,
    Width(u32),
    Height(u32),
    ResizeTo(u32),
    Undo,
    Redo,
    Delete,
    Duplicate,
    Nudge(f32, f32),
    Saved,
}

fn pointers() -> impl Strategy<Value = Pointer> {
    let x = prop_oneof![(-2i32..16).prop_map(|n| n as f32 * 25.0), -60.0f32..360.0, -1.0f32..3.0];
    let y = prop_oneof![(-2i32..11).prop_map(|n| n as f32 * 25.0), -60.0f32..260.0, -1.0f32..3.0];
    (x, y, prop::bool::weighted(0.2), prop::sample::select(vec![0.25, 1.0, 2.5]))
        .prop_map(|(x, y, shift, unit)| Pointer { at: Point::new(x, y), shift, unit })
}

fn ops() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => pointers().prop_map(Op::Press),
        6 => pointers().prop_map(Op::Move),
        6 => pointers().prop_map(Op::Release),
        8 => (pointers(), pointers()).prop_map(|(a, b)| Op::Drag(a, b)),
        6 => (any::<prop::sample::Index>(), any::<prop::sample::Index>(), -9.0f32..9.0, -9.0f32..9.0, prop::sample::select(vec![0.25, 1.0, 2.5]))
            .prop_map(|(m, h, x, y, unit)| Op::PressMark(m, h, x * unit, y * unit, unit)),
        1 => prop::option::of(pointers()).prop_map(Op::Hover),
        1 => pointers().prop_map(Op::Double),
        5 => prop::sample::select(Tool::ALL.to_vec()).prop_map(Op::SetTool),
        1 => Just(Op::Finish),
        1 => Just(Op::Escape),
        1 => prop::sample::select(Color::ALL.to_vec()).prop_map(Op::Color),
        1 => prop::sample::select(Size::ALL.to_vec()).prop_map(Op::Size),
        1 => (0u32..1200).prop_map(Op::Number),
        1 => (0u32..10).prop_map(Op::Digit),
        4 => prop::sample::select(vec!["", " ", "Hi", "Two\nlines"]).prop_map(Op::Text),
        1 => Just(Op::FinishText),
        1 => Just(Op::ApplyCrop),
        1 => (0u32..700).prop_map(Op::Width),
        1 => (0u32..700).prop_map(Op::Height),
        1 => (0u32..700).prop_map(Op::ResizeTo),
        1 => Just(Op::LoseRelease),
        1 => Just(Op::Abandon),
        2 => Just(Op::Undo),
        2 => Just(Op::Redo),
        1 => Just(Op::Delete),
        1 => Just(Op::Duplicate),
        1 => (-3i32..4, -3i32..4).prop_map(|(x, y)| Op::Nudge(x as f32, y as f32)),
        1 => Just(Op::Saved),
    ]
}

fn runs() -> impl Strategy<Value = (usize, Tool, Vec<(Op, u64)>)> {
    let gap = prop::sample::select(vec![0u64, 100, 700, 1300]);
    (0..BLANKS.len(), prop::sample::select(Tool::ALL.to_vec()), prop::collection::vec((ops(), gap), 1..40))
}

fn apply(e: &mut Editor, op: &Op, now: Duration) {
    match op {
        Op::Press(p) => e.pressed(*p, M, now),
        Op::Move(p) => e.moved(*p, M),
        Op::Release(p) => e.released(*p, M, now),
        Op::LoseRelease => e.finish_gesture(M, now),
        Op::Abandon => e.abandon_gesture(),
        Op::Drag(a, b) => {
            e.pressed(*a, M, now);
            e.moved(*b, M);
            e.released(*b, M, now);
        }
        Op::PressMark(m, h, x, y, unit) => {
            let d = e.document();
            let mut spots: Vec<Vec<Point>> = d.numbers.labels().map(|l| vec![l.center]).collect();
            spots.extend(d.marks.iter().map(|m| {
                let mut at: Vec<Point> = hit_test::handles(m).into_iter().map(|(_, p)| p).collect();
                at.extend(m.text_box(d.scale, M).map(|b| b.center()));
                if let Shape::Pen(points) = &m.shape {
                    at.push(points[0]);
                }
                at
            }));
            if spots.is_empty() {
                return;
            }
            let at = *h.get(m.get(&spots));
            e.pressed(Pointer { at: at.offset(*x, *y), shift: false, unit: *unit }, M, now);
        }
        Op::Hover(p) => e.hovered(*p),
        Op::Double(p) => e.double_clicked(*p, M),
        Op::SetTool(t) => e.set_tool(*t, M, now),
        Op::Finish => e.finish(M, now),
        Op::Escape => drop(e.escape(now)),
        Op::Color(c) => e.set_color(*c, now),
        Op::Size(s) => e.set_size(*s, M, now),
        Op::Number(n) => e.type_number(*n, now),
        Op::Digit(d) => drop(e.type_digit(*d, now)),
        Op::Text(t) => e.set_text(t, M),
        Op::FinishText => drop(e.finish_text(now)),
        Op::ApplyCrop => e.apply_crop(M, now),
        Op::Width(w) => e.type_width(*w, now),
        Op::Height(h) => e.type_height(*h, now),
        Op::ResizeTo(w) => e.resize_to_width(*w, now),
        Op::Undo => e.undo(),
        Op::Redo => e.redo(),
        Op::Delete => e.delete(now),
        Op::Duplicate => e.duplicate(M, now),
        Op::Nudge(x, y) => drop(e.nudge(*x, *y, now)),
        Op::Saved => e.mark_saved(),
    }
    // The canvas asks all of these after every event.
    let p = e.hover.unwrap_or(Pointer { at: Point::new(5.0, 5.0), shift: false, unit: 1.0 });
    let _ = (e.options(), e.ghost(), e.cursor(p, M), e.selection_handles(), e.selection_outline(M));
    let _ = (e.describe_selection(), e.crop_frame(), e.width_on_screen(), e.can_undo(), e.can_redo(), e.is_saved());
}

/// Plays a run and calls `check` with the editor before and after every step.
fn play(
    (image, tool, steps): &(usize, Tool, Vec<(Op, u64)>),
    mut check: impl FnMut(&Editor, &Document, &Document, &Op, bool) -> Result<(), TestCaseError>,
) -> Result<Editor, TestCaseError> {
    let mut e = Editor::new(BLANKS[*image].clone(), Styles::default());
    let mut now = Duration::ZERO;
    e.set_tool(*tool, M, now);
    for (op, gap) in steps {
        now += Duration::from_millis(*gap);
        let (doc, view, typing) = (e.document().clone(), e.view().clone(), e.typing().is_some());
        apply(&mut e, op, now);
        check(&e, &doc, &view, op, typing)?;
    }
    Ok(e)
}

fn ids(d: &Document) -> Vec<MarkId> {
    d.marks.iter().map(|m| m.id).chain(d.numbers.labels().map(|l| l.id)).collect()
}

fn text_of(d: &Document, id: MarkId) -> Option<String> {
    match &d.mark(id)?.shape {
        Shape::Text { text, .. } | Shape::Bubble { text, .. } => Some(text.clone()),
        _ => None,
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1_000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn ids_are_unique(run in runs()) {
        play(&run, |e, _, _, _, _| {
            for d in [e.view(), e.document()] {
                let mut all = ids(d);
                let n = all.len();
                all.sort_unstable();
                all.dedup();
                prop_assert_eq!(all.len(), n);
            }
            Ok(())
        })?;
    }

    /// A hidden badge would still take a number.
    #[test]
    fn badges_stay_on_the_image(run in runs()) {
        play(&run, |e, _, _, _, _| {
            for d in [e.view(), e.document()] {
                let image = Rect::from(d.crop);
                prop_assert!(d.numbers.labels().all(|l| image.contains(l.center)), "{:?} in {:?}", d.numbers, image);
            }
            Ok(())
        })?;
    }

    #[test]
    fn the_selection_exists(run in runs()) {
        play(&run, |e, _, _, _, _| {
            prop_assert!(e.selection.is_none_or(|id| exists(e.view(), id)), "selection {:?}", e.selection);
            Ok(())
        })?;
    }

    #[test]
    fn typed_text_has_a_mark(run in runs()) {
        play(&run, |e, _, _, _, _| {
            prop_assert_eq!(e.typing.is_some(), e.typing().is_some());
            Ok(())
        })?;
    }

    #[test]
    fn the_canvas_shows_the_document_when_nothing_is_in_progress(run in runs()) {
        play(&run, |e, _, _, _, _| {
            if e.gesture == Gesture::None && e.typing.is_none() {
                prop_assert!(e.draft.is_none(), "hidden draft");
            }
            Ok(())
        })?;
    }

    #[test]
    fn undo_and_redo_are_exact(run in runs()) {
        let mut e = play(&run, |_, _, _, _, _| Ok(()))?;
        e.finish(M, Duration::from_secs(1_000_000));
        let last = e.document().clone();
        let mut seen = vec![last.clone()];
        while e.can_undo() {
            e.undo();
            prop_assert!(Some(e.document()) != seen.last(), "an undo step that does nothing");
            seen.push(e.document().clone());
        }
        prop_assert!(e.document() == &BLANKS[run.0], "start differs");
        for expected in seen.iter().rev().skip(1) {
            prop_assert!(e.can_redo());
            e.redo();
            prop_assert!(e.document() == expected, "redo differs");
        }
        // Earlier undone steps can still be ahead of `last`.
        prop_assert!(e.document() == &last, "end differs");
    }

    #[test]
    fn the_crop_frame_fits(run in runs()) {
        play(&run, |e, _, _, _, _| {
            let (f, c) = (e.crop_frame, e.document().crop);
            prop_assert!(!f.is_empty() && f.intersect(&c) == Some(f), "{:?} in {:?}", f, c);
            prop_assert!(e.tool == Tool::Crop || f == c);
            Ok(())
        })?;
    }

    /// Only Delete and Undo take a mark away from the image. A crop takes what lies outside it.
    #[test]
    fn no_mark_disappears_by_itself(run in runs()) {
        play(&run, |e, doc, view, op, _| {
            if matches!(op, Op::Undo | Op::Redo | Op::Delete) { return Ok(()) }
            let (now, image) = (e.document(), Rect::from(e.document().crop));
            for m in doc.marks.iter().filter(|m| now.mark(m.id).is_none()) {
                let is_outside = !m.painted_bounds(doc.scale, M).overlaps(&image);
                let is_emptied = view.mark(m.id).is_some_and(Mark::is_empty_text);
                prop_assert!(is_outside || is_emptied, "{:?} lost by {:?}", m, op);
            }
            for l in doc.numbers.labels().filter(|l| now.numbers.get(l.id).is_none()) {
                prop_assert!(!image.contains(l.center), "{:?} lost by {:?}", l, op);
            }
            Ok(())
        })?;
    }

    #[test]
    fn every_position_is_a_number(run in runs()) {
        play(&run, |e, _, _, _, _| {
            for d in [e.view(), e.document()] {
                for m in &d.marks {
                    let b = m.painted_bounds(d.scale, M);
                    prop_assert!([b.left, b.top, b.right, b.bottom].iter().all(|v| v.is_finite()), "{:?}", m);
                    if let Shape::Rectangle(r) | Shape::Ellipse(r) | Shape::Highlight(r) | Shape::Obfuscate { area: r, .. } = &m.shape {
                        prop_assert!(r.left <= r.right && r.top <= r.bottom, "{:?}", m);
                    }
                }
                let (w, h) = d.output_size();
                prop_assert!(w >= 1 && h >= 1 && w <= crate::document::MAX_SIDE && h <= crate::document::MAX_SIDE);
            }
            Ok(())
        })?;
    }

    /// Whatever ends typing keeps the text, exactly once.
    #[test]
    fn text_is_never_lost(run in runs()) {
        let mut typed: Option<(MarkId, String)> = None;
        play(&run, |e, _, _, op, _| {
            if let Some((id, text)) = &typed && e.typing().is_none() && !text.trim().is_empty() && !matches!(op, Op::Undo) {
                prop_assert_eq!(text_of(e.document(), *id), Some(text.clone()), "lost by {:?}", op);
            }
            typed = e.typing().map(|m| (m.id, text_of(e.view(), m.id).unwrap_or_default()));
            Ok(())
        })?;
    }

    /// The same for Undo: Redo must bring it back.
    #[test]
    fn text_survives_undo_and_redo(run in runs()) {
        let mut e = play(&run, |_, _, _, _, _| Ok(()))?;
        let Some(mark) = e.typing() else { return Ok(()) };
        let (id, text) = (mark.id, text_of(e.view(), mark.id).unwrap_or_default());
        if text.trim().is_empty() || text_of(e.document(), id).as_ref() == Some(&text) { return Ok(()) }
        e.undo();
        e.redo();
        prop_assert_eq!(text_of(e.view(), id), Some(text));
    }

    /// Ending a text or a gesture never takes back a number or a size that was set meanwhile.
    #[test]
    fn no_change_is_swallowed(run in runs()) {
        play(&run, |e, doc, _, op, typing| {
            if typing && matches!(op, Op::FinishText | Op::Finish | Op::Escape | Op::Press(_) | Op::PressMark(..) | Op::SetTool(_)) {
                prop_assert_eq!(&e.document().numbers, &doc.numbers, "numbers changed by {:?}", op);
                prop_assert_eq!(e.document().output_size(), doc.output_size(), "size changed by {:?}", op);
            }
            Ok(())
        })?;
    }

    /// A colour given to the selected mark is still there once everything is finished.
    #[test]
    fn a_colour_stays(run in runs(), color in prop::sample::select(Color::ALL.to_vec())) {
        let mut e = play(&run, |_, _, _, _, _| Ok(()))?;
        let Some(id) = e.selection else { return Ok(()) };
        e.set_color(color, Duration::from_secs(99));
        e.finish(M, Duration::from_secs(99));
        if let Some(m) = e.document().mark(id) {
            prop_assert_eq!(m.color, color);
        }
        if let Some(l) = e.document().numbers.get(id) {
            prop_assert_eq!(l.color, color);
        }
    }

    /// Copy writes what the canvas shows, for drags that already show a result.
    #[test]
    fn a_copy_keeps_what_is_shown(run in runs()) {
        let mut e = play(&run, |_, _, _, _, _| Ok(()))?;
        let empty_text = e.typing().is_some_and(|m| text_of(e.view(), m.id).is_some_and(|t| t.trim().is_empty()));
        let bubble = matches!(e.gesture, Gesture::Draw { .. }) && e.tool == Tool::Bubble;
        if e.draft.is_none() || empty_text || bubble { return Ok(()) }
        let shown = e.view().clone();
        e.finish(M, Duration::from_secs(99));
        let flat = |m: &Mark| matches!(m.shape, Shape::Highlight(r) | Shape::Obfuscate { area: r, .. } if r.width() < 1.0 || r.height() < 1.0);
        let shapes = |d: &Document| d.marks.iter().filter(|m| !flat(m)).map(|m| (m.id, m.shape.clone())).collect::<Vec<_>>();
        let badges = |d: &Document| d.numbers.labels().map(|l| (l.id, l.center)).collect::<Vec<_>>();
        prop_assert!(shapes(e.document()) == shapes(&shown) && badges(e.document()) == badges(&shown), "shown {:?} {:?} kept {:?} {:?}", shown.marks, shown.numbers, e.document().marks, e.document().numbers);
    }

    /// A press and release on one spot selects, places or opens, but never changes an existing mark.
    #[test]
    fn a_click_changes_no_existing_mark(run in runs(), p in pointers()) {
        let mut e = play(&run, |_, _, _, _, _| Ok(()))?;
        let now = Duration::from_secs(99);
        e.finish(M, now);
        e.finish(M, now);
        let before = e.document().clone();
        let frame = e.crop_frame;
        e.pressed(p, M, now);
        e.released(p, M, now);
        for m in &before.marks {
            prop_assert_eq!(e.document().mark(m.id), Some(m), "clicked at {:?}", p);
        }
        prop_assert_eq!(e.crop_frame, frame, "clicked at {:?}", p);
    }
}
