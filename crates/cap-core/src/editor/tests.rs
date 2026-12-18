use super::*;
use crate::document::tests::{FixedWidth, blank};

const T0: Duration = Duration::ZERO;
const M: &FixedWidth = &FixedWidth;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn editor_of(width: u32, height: u32, tool: Tool, scale: f32) -> Editor {
    let mut e = Editor::new(blank(width, height, scale), Styles::default());
    e.set_tool(tool, M, T0);
    e
}

fn editor(tool: Tool) -> Editor {
    editor_of(1000, 800, tool, 1.0)
}

fn at(x: f32, y: f32, unit: f32) -> Pointer {
    Pointer { at: Point::new(x, y), shift: false, unit }
}

fn pointer(x: f32, y: f32) -> Pointer {
    at(x, y, 1.0)
}

fn click(e: &mut Editor, x: f32, y: f32) {
    e.pressed(pointer(x, y), M, T0);
    e.released(pointer(x, y), M, T0);
}

fn drag(e: &mut Editor, from: (f32, f32), to: (f32, f32)) {
    e.pressed(pointer(from.0, from.1), M, T0);
    e.moved(pointer((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), M);
    e.released(pointer(to.0, to.1), M, T0);
}

fn numbers(e: &Editor) -> Vec<(f32, u32)> {
    e.view().numbers.labels().map(|l| (l.center.x, l.number)).collect()
}

fn has_marks(e: &Editor) -> bool {
    !e.document().marks.is_empty() || !e.document().numbers.is_empty()
}

fn text(e: &Editor) -> Option<String> {
    e.document().marks.iter().find_map(|m| match &m.shape {
        Shape::Text { text, .. } | Shape::Bubble { text, .. } => Some(text.clone()),
        _ => None,
    })
}

fn rect(e: &Editor) -> Rect {
    match e.document().marks[0].shape {
        Shape::Rectangle(r) | Shape::Ellipse(r) | Shape::Highlight(r) | Shape::Obfuscate { area: r, .. } => r,
        _ => panic!("not an area"),
    }
}

#[test]
fn clicking_drops_the_next_number() {
    let mut e = editor(Tool::Number);
    for x in [100.0, 200.0, 300.0, 400.0] {
        click(&mut e, x, 100.0);
    }
    assert_eq!(numbers(&e), [(100.0, 1), (200.0, 2), (300.0, 3), (400.0, 4)]);
    assert_eq!(e.options().number, Some(NumberField::Next(5)));
}

#[test]
fn deleting_a_number_closes_the_gap_and_undo_brings_it_back() {
    let mut e = editor(Tool::Number);
    for x in [100.0, 200.0, 300.0, 400.0] {
        click(&mut e, x, 100.0);
    }
    click(&mut e, 200.0, 100.0);
    e.delete(T0);
    assert_eq!(numbers(&e), [(100.0, 1), (300.0, 2), (400.0, 3)]);
    e.undo();
    assert_eq!(numbers(&e), [(100.0, 1), (200.0, 2), (300.0, 3), (400.0, 4)]);
    for _ in 0..4 {
        e.undo();
    }
    assert!(numbers(&e).is_empty());
    for _ in 0..4 {
        e.redo();
    }
    assert_eq!(numbers(&e).len(), 4);
}

#[test]
fn a_pressed_number_follows_the_pointer_and_lands_on_release() {
    let mut e = editor(Tool::Number);
    e.pressed(pointer(100.0, 100.0), M, T0);
    e.moved(pointer(150.0, 120.0), M);
    assert!(e.is_placing());
    assert_eq!(e.ghost().map(|g| (g.center.x, g.number)), Some((150.0, 1)));
    e.released(pointer(160.0, 120.0), M, T0);
    assert_eq!(numbers(&e), [(160.0, 1)]);
}

#[test]
fn pressing_a_number_moves_it_instead_of_stacking_another() {
    let mut e = editor(Tool::Number);
    click(&mut e, 100.0, 100.0);
    drag(&mut e, (105.0, 100.0), (305.0, 200.0));
    assert_eq!(numbers(&e), [(300.0, 1)]);
}

#[test]
fn the_ghost_hides_over_a_badge_and_outside_the_image() {
    let mut e = editor(Tool::Number);
    click(&mut e, 100.0, 100.0);
    e.hovered(Some(pointer(300.0, 300.0)));
    assert_eq!(e.ghost().map(|g| g.number), Some(2));
    e.hovered(Some(pointer(100.0, 100.0)));
    assert_eq!(e.ghost(), None);
    e.hovered(Some(pointer(-5.0, 100.0)));
    assert_eq!(e.ghost(), None);
    e.hovered(None);
    assert_eq!(e.ghost(), None);
}

#[test]
fn digits_set_the_number_of_the_selected_badge() {
    let mut e = editor(Tool::Number);
    assert!(!e.type_digit(4, T0));
    click(&mut e, 100.0, 100.0);
    click(&mut e, 200.0, 100.0);
    assert!(!e.type_digit(4, T0), "a new badge is not selected, so digits must not change it");
    click(&mut e, 100.0, 100.0);
    assert!(e.type_digit(1, T0));
    assert!(e.type_digit(2, Duration::from_millis(400)));
    assert_eq!(numbers(&e), [(100.0, 12), (200.0, 13)]);
    assert!(e.type_digit(7, Duration::from_secs(9)));
    assert_eq!(numbers(&e), [(100.0, 7), (200.0, 8)]);
}

#[test]
fn the_next_number_field_restarts() {
    let mut e = editor(Tool::Number);
    click(&mut e, 100.0, 100.0);
    click(&mut e, 200.0, 100.0);
    e.type_number(1, T0);
    click(&mut e, 300.0, 100.0);
    assert_eq!(numbers(&e), [(100.0, 1), (200.0, 2), (300.0, 1)]);
}

#[test]
fn a_colour_changes_the_current_series_while_numbering() {
    let mut e = editor(Tool::Number);
    click(&mut e, 100.0, 100.0);
    e.set_color(Color::Blue, T0);
    click(&mut e, 200.0, 100.0);
    assert!(e.view().numbers.labels().all(|l| l.color == Color::Blue));
    assert_eq!(e.styles().color, Color::Blue);
}

#[test]
fn a_drawn_arrow_stays_selected_and_can_be_adjusted() {
    let mut e = editor(Tool::Arrow);
    drag(&mut e, (100.0, 100.0), (300.0, 200.0));
    assert_eq!(e.selection_handles().len(), 2);
    drag(&mut e, (300.0, 200.0), (400.0, 250.0));
    assert_eq!(e.document().marks.len(), 1);
    let Shape::Arrow { from, to } = e.document().marks[0].shape else { panic!() };
    assert_eq!((from, to), (Point::new(100.0, 100.0), Point::new(400.0, 250.0)));
}

#[test]
fn a_click_with_a_drawing_tool_leaves_nothing_behind() {
    for tool in [Tool::Arrow, Tool::Line, Tool::Rectangle, Tool::Ellipse, Tool::Pen, Tool::Highlight, Tool::Obfuscate] {
        let mut e = editor(tool);
        click(&mut e, 100.0, 100.0);
        assert!(!has_marks(&e), "{}", tool.name());
        assert!(!e.can_undo(), "{}", tool.name());
    }
}

#[test]
fn every_drawing_tool_leaves_one_mark_and_one_undo_step() {
    for tool in [Tool::Arrow, Tool::Line, Tool::Rectangle, Tool::Ellipse, Tool::Pen, Tool::Highlight, Tool::Obfuscate] {
        let mut e = editor(tool);
        drag(&mut e, (100.0, 100.0), (300.0, 200.0));
        assert_eq!(e.document().marks.len(), 1, "{}", tool.name());
        assert_eq!(hit_test::tool_for(&e.document().marks[0].shape), tool);
        e.undo();
        assert!(!has_marks(&e));
    }
}

#[test]
fn a_drawing_tool_draws_over_marks_of_another_kind() {
    let mut e = editor(Tool::Rectangle);
    drag(&mut e, (100.0, 100.0), (300.0, 300.0));
    e.set_tool(Tool::Arrow, M, T0);
    drag(&mut e, (100.0, 200.0), (250.0, 250.0));
    assert_eq!(e.document().marks.len(), 2);
}

#[test]
fn select_takes_hold_of_anything_numbers_first() {
    let mut e = editor(Tool::Rectangle);
    drag(&mut e, (100.0, 100.0), (300.0, 300.0));
    e.set_tool(Tool::Number, M, T0);
    click(&mut e, 100.0, 200.0);
    e.set_tool(Tool::Select, M, T0);
    click(&mut e, 100.0, 200.0);
    assert!(matches!(e.options().number, Some(NumberField::Selected(1))));
    click(&mut e, 200.0, 200.0);
    assert_eq!(e.options().number, None);
    assert_eq!(e.selection_handles().len(), 8);
    click(&mut e, 600.0, 600.0);
    assert!(e.selection_handles().is_empty());
    assert_eq!(e.options(), Options::default());
}

#[test]
fn text_is_typed_kept_and_edited_again() {
    let mut e = editor(Tool::Text);
    click(&mut e, 100.0, 100.0);
    assert!(e.typing().is_some());
    e.set_text("Hello", M);
    assert!(!e.is_saved());
    click(&mut e, 500.0, 500.0);
    assert!(e.typing().is_none(), "a click outside only ends the text");
    assert_eq!(e.document().marks.len(), 1);
    click(&mut e, 110.0, 100.0);
    assert!(e.typing().is_some(), "a click with the Text tool opens the text again");
    e.set_text("Bye", M);
    e.finish_text(T0);
    e.undo();
    assert!(matches!(&e.document().marks[0].shape, Shape::Text { text, .. } if text == "Hello"));
}

#[test]
fn empty_text_disappears_without_an_undo_step() {
    let mut e = editor(Tool::Text);
    click(&mut e, 100.0, 100.0);
    e.set_text("  \n ", M);
    e.finish_text(T0);
    assert!(!has_marks(&e));
    assert!(!e.can_undo());
}

#[test]
fn a_bubble_points_at_the_press_and_types_at_the_release() {
    let mut e = editor(Tool::Bubble);
    drag(&mut e, (100.0, 400.0), (300.0, 200.0));
    e.set_text("Look", M);
    e.finish_text(T0);
    let mark = &e.document().marks[0];
    let Shape::Bubble { tip, .. } = mark.shape else { panic!() };
    assert_eq!(tip, Point::new(100.0, 400.0));
    assert!(mark.text_box(1.0, M).unwrap().contains(Point::new(300.0, 200.0)));
}

#[test]
fn a_bubble_also_works_with_a_click() {
    let mut e = editor(Tool::Bubble);
    click(&mut e, 100.0, 400.0);
    e.set_text("Look", M);
    e.finish_text(T0);
    assert_eq!(e.document().marks.len(), 1);
}

#[test]
fn cropping_is_one_step_and_returns_to_the_last_tool() {
    let mut e = editor(Tool::Number);
    click(&mut e, 100.0, 100.0);
    click(&mut e, 700.0, 500.0);
    e.set_tool(Tool::Crop, M, T0);
    assert_eq!(e.crop_frame(), Some(PxRect::new(0, 0, 1000, 800)));
    drag(&mut e, (500.0, 300.0), (900.0, 700.0));
    assert_eq!(e.crop_frame(), Some(PxRect::new(500, 300, 900, 700)));
    e.apply_crop(M, T0);
    assert_eq!(e.tool(), Tool::Number);
    assert_eq!(numbers(&e), [(700.0, 1)]);
    assert_eq!(e.document().output_size(), (400, 400));
    e.undo();
    assert_eq!(numbers(&e), [(100.0, 1), (700.0, 2)]);
    assert_eq!(e.document().output_size(), (1000, 800));
}

#[test]
fn the_crop_frame_can_be_moved_and_never_leaves_the_image() {
    let mut e = editor(Tool::Crop);
    drag(&mut e, (500.0, 300.0), (900.0, 700.0));
    drag(&mut e, (700.0, 500.0), (2000.0, 400.0));
    assert_eq!(e.crop_frame(), Some(PxRect::new(600, 200, 1000, 600)));
    drag(&mut e, (600.0, 300.0), (-500.0, 300.0));
    assert_eq!(e.crop_frame(), Some(PxRect::new(0, 200, 1000, 600)));
}

#[test]
fn escape_steps_back_one_level_at_a_time() {
    let mut e = editor(Tool::Arrow);
    drag(&mut e, (100.0, 100.0), (300.0, 200.0));
    e.pressed(pointer(500.0, 500.0), M, T0);
    e.moved(pointer(600.0, 600.0), M);
    assert_eq!(e.escape(T0), Escape::SteppedBack);
    assert_eq!(e.view().marks.len(), 1);
    e.set_tool(Tool::Crop, M, T0);
    assert_eq!(e.escape(T0), Escape::SteppedBack);
    assert_eq!(e.tool(), Tool::Arrow);
    assert_eq!(e.escape(T0), Escape::Close);
}

#[test]
fn escape_keeps_typed_text() {
    let mut e = editor(Tool::Text);
    click(&mut e, 100.0, 100.0);
    e.set_text("Kept", M);
    assert_eq!(e.escape(T0), Escape::SteppedBack);
    assert_eq!(e.document().marks.len(), 1);
}

#[test]
fn changing_the_tool_keeps_an_unfinished_text() {
    let mut e = editor(Tool::Text);
    click(&mut e, 100.0, 100.0);
    e.set_text("Kept", M);
    e.set_tool(Tool::Number, M, T0);
    assert_eq!(e.document().marks.len(), 1);
    assert!(e.typing().is_none());
}

#[test]
fn quick_nudges_are_one_step() {
    let mut e = editor(Tool::Rectangle);
    drag(&mut e, (100.0, 100.0), (300.0, 300.0));
    for i in 0..5 {
        assert!(e.nudge(1.0, 0.0, Duration::from_millis(i * 50)));
    }
    e.undo();
    assert!(matches!(e.document().marks[0].shape, Shape::Rectangle(r) if r.left == 100.0));
    assert!(has_marks(&e));
}

#[test]
fn a_duplicate_of_a_number_gets_the_next_number() {
    let mut e = editor(Tool::Number);
    click(&mut e, 100.0, 100.0);
    click(&mut e, 200.0, 100.0);
    click(&mut e, 100.0, 100.0);
    e.duplicate(M, T0);
    assert_eq!(numbers(&e), [(100.0, 1), (200.0, 2), (112.0, 3)]);
}

#[test]
fn a_fresh_capture_counts_as_saved() {
    let mut e = editor(Tool::Number);
    assert!(e.is_saved());
    click(&mut e, 100.0, 100.0);
    assert!(!e.is_saved());
    e.mark_saved();
    assert!(e.is_saved());
}

#[test]
fn marks_from_a_scaled_monitor_offer_their_size_on_screen() {
    let mut e = Editor::new(blank(1000, 500, 2.5), Styles::default());
    assert_eq!(e.width_on_screen(), Some(400));
    e.resize_to_width(400, T0);
    assert_eq!(e.document().output_size(), (400, 200));
    assert_eq!(editor(Tool::Number).width_on_screen(), None);
}

#[test]
fn a_click_near_a_handle_changes_nothing() {
    let mut e = editor(Tool::Rectangle);
    drag(&mut e, (100.0, 100.0), (300.0, 300.0));
    click(&mut e, 307.0, 306.0);
    assert_eq!(rect(&e), Rect { left: 100.0, top: 100.0, right: 300.0, bottom: 300.0 });
}

#[test]
fn a_click_near_the_crop_edge_changes_nothing() {
    let mut e = editor(Tool::Crop);
    click(&mut e, 992.0, 400.0);
    assert_eq!(e.crop_frame(), Some(PxRect::new(0, 0, 1000, 800)));
}

#[test]
fn redo_brings_back_text_that_undo_took_away() {
    let mut e = editor(Tool::Text);
    click(&mut e, 100.0, 100.0);
    e.set_text("A long explanation", M);
    e.undo();
    assert_eq!(text(&e), None);
    assert!(e.can_redo());
    e.redo();
    assert_eq!(text(&e).as_deref(), Some("A long explanation"));
}

#[test]
fn a_tool_chosen_during_a_text_click_works_at_once() {
    let mut e = editor(Tool::Text);
    e.pressed(pointer(100.0, 100.0), M, T0);
    e.set_tool(Tool::Arrow, M, T0);
    e.released(pointer(100.0, 100.0), M, T0);
    drag(&mut e, (300.0, 300.0), (500.0, 400.0));
    assert_eq!(e.document().marks.len(), 1);
}

#[test]
fn a_drag_without_a_release_is_kept_by_the_next_press() {
    let mut e = editor(Tool::Rectangle);
    drag(&mut e, (100.0, 100.0), (300.0, 300.0));
    e.set_tool(Tool::Select, M, T0);
    // The release of this drag never arrives, for example because another window took the pointer.
    e.pressed(pointer(100.0, 150.0), M, T0);
    e.moved(pointer(400.0, 150.0), M);
    click(&mut e, 900.0, 700.0);
    let shown = e.view().clone();
    e.finish(M, T0);
    assert_eq!(e.document().marks, shown.marks);
}

#[test]
fn a_crop_drag_without_a_release_is_not_applied() {
    let mut e = editor(Tool::Crop);
    e.pressed(pointer(200.0, 200.0), M, T0);
    e.moved(pointer(800.0, 600.0), M);
    click(&mut e, 500.0, 400.0);
    assert_eq!(e.document().output_size(), (1000, 800));
    assert_eq!(e.crop_frame(), Some(PxRect::new(200, 200, 800, 600)));
}

#[test]
fn another_tool_does_not_apply_the_crop() {
    let mut e = editor(Tool::Crop);
    drag(&mut e, (200.0, 200.0), (800.0, 600.0));
    e.set_tool(Tool::Arrow, M, T0);
    assert_eq!(e.document().output_size(), (1000, 800));
}

#[test]
fn finish_keeps_a_drag_while_the_pointer_is_outside_the_canvas() {
    let mut e = editor(Tool::Arrow);
    e.pressed(pointer(100.0, 100.0), M, T0);
    e.moved(pointer(300.0, 200.0), M);
    e.hovered(None);
    assert_eq!(e.view().marks.len(), 1);
    e.finish(M, T0);
    assert_eq!(e.document().marks.len(), 1);
}

#[test]
fn a_colour_chosen_during_a_move_stays() {
    let mut e = editor(Tool::Rectangle);
    drag(&mut e, (100.0, 100.0), (300.0, 300.0));
    e.pressed(pointer(100.0, 150.0), M, T0);
    e.moved(pointer(200.0, 150.0), M);
    e.set_color(Color::Blue, T0);
    e.released(pointer(200.0, 150.0), M, T0);
    assert_eq!(e.document().marks[0].color, Color::Blue);
}

#[test]
fn a_small_slip_while_clicking_keeps_the_crop_frame() {
    for unit in [0.25, 0.4, 1.0, 2.5] {
        let mut e = editor(Tool::Crop);
        drag(&mut e, (200.0, 200.0), (800.0, 600.0));
        e.pressed(at(100.0, 100.0, unit), M, T0);
        e.released(at(100.0 + 2.0 * unit, 100.0 + unit, unit), M, T0);
        assert_eq!(e.crop_frame(), Some(PxRect::new(200, 200, 800, 600)), "unit {unit}");
    }
}

#[test]
fn a_copy_respects_the_crop_frame() {
    let mut e = editor(Tool::Crop);
    drag(&mut e, (200.0, 200.0), (800.0, 600.0));
    e.finish(M, T0);
    assert_eq!(e.document().output_size(), (600, 400));
}

#[test]
fn a_badge_dragged_off_the_image_leaves_no_gap() {
    let mut e = editor(Tool::Number);
    for x in [100.0, 200.0, 300.0] {
        click(&mut e, x, 100.0);
    }
    drag(&mut e, (200.0, 100.0), (200.0, -300.0));
    let image = Rect::from(e.document().crop);
    let seen: Vec<u32> =
        e.document().numbers.labels().filter(|l| badge_rect(l, 1.0).overlaps(&image)).map(|l| l.number).collect();
    assert_eq!(seen, (1..=seen.len() as u32).collect::<Vec<_>>());
}

#[test]
fn a_badge_moves_to_the_edge_of_a_crop_and_survives_the_next_one() {
    let mut e = editor(Tool::Number);
    e.set_tool(Tool::Crop, M, T0);
    drag(&mut e, (200.0, 100.0), (900.0, 700.0));
    e.apply_crop(M, T0);
    click(&mut e, 890.1, 300.0);
    click(&mut e, 890.1, 300.0);
    assert!(e.nudge(15.0, 1.0, T0));
    assert_eq!(e.document().numbers.get(1).map(|l| l.center), Some(Point::new(900.0, 301.0)));
    assert!(!e.nudge(1.0, 0.0, T0), "it is at the edge already");
    e.set_tool(Tool::Crop, M, T0);
    drag(&mut e, (300.0, 200.0), (950.0, 600.0));
    e.apply_crop(M, T0);
    assert_eq!(numbers(&e), [(900.0, 1)]);
}

#[test]
fn digits_that_form_one_number_are_one_step() {
    let mut e = editor(Tool::Number);
    click(&mut e, 100.0, 100.0);
    click(&mut e, 100.0, 100.0);
    e.type_digit(4, ms(0));
    e.type_digit(2, ms(900));
    assert_eq!(numbers(&e), [(100.0, 42)]);
    e.undo();
    assert_eq!(numbers(&e), [(100.0, 1)]);
}

#[test]
fn a_number_typed_later_is_its_own_step() {
    let mut e = editor(Tool::Number);
    click(&mut e, 100.0, 100.0);
    click(&mut e, 100.0, 100.0);
    e.type_digit(4, ms(0));
    e.type_digit(4, ms(60_000));
    e.type_digit(2, ms(60_300));
    assert_eq!(numbers(&e), [(100.0, 42)]);
    e.undo();
    assert_eq!(numbers(&e), [(100.0, 4)]);
}

#[test]
fn an_ellipse_does_not_hide_the_rectangle_behind_its_corner() {
    let mut e = editor(Tool::Rectangle);
    drag(&mut e, (50.0, 50.0), (900.0, 700.0));
    e.set_tool(Tool::Ellipse, M, T0);
    drag(&mut e, (100.0, 100.0), (500.0, 500.0));
    e.set_tool(Tool::Select, M, T0);
    click(&mut e, 950.0, 750.0);
    click(&mut e, 115.0, 115.0);
    assert_eq!(e.describe_selection().as_deref(), Some("Rectangle selected"));
}

#[test]
fn a_click_beside_a_round_badge_places_the_next() {
    let mut e = editor_of(1000, 800, Tool::Number, 2.5);
    click(&mut e, 400.0, 400.0);
    // The badge is a circle with a radius of 40 and a ring of 5. This is 53 pixels from its middle.
    click(&mut e, 437.5, 437.5);
    assert_eq!(numbers(&e).len(), 2);
}

#[test]
fn a_click_on_the_ring_takes_the_badge() {
    for angle in [0.0f32, 0.8, 1.57] {
        let mut e = editor_of(1000, 800, Tool::Number, 2.5);
        click(&mut e, 400.0, 400.0);
        click(&mut e, 400.0 + 43.0 * angle.cos(), 400.0 + 43.0 * angle.sin());
        assert_eq!(numbers(&e).len(), 1, "angle {angle}");
    }
}

#[test]
fn retyping_the_number_a_badge_already_has_changes_nothing() {
    let mut e = editor(Tool::Number);
    for i in 1..=12 {
        click(&mut e, i as f32 * 60.0, 100.0);
    }
    click(&mut e, 720.0, 100.0);
    e.type_digit(1, T0);
    e.type_digit(2, T0);
    click(&mut e, 60.0, 100.0);
    e.delete(T0);
    assert_eq!(numbers(&e).last().map(|n| n.1), Some(11));
}

#[test]
fn a_double_click_on_a_badge_does_not_open_the_text_below() {
    let mut e = editor(Tool::Text);
    click(&mut e, 100.0, 100.0);
    e.set_text("Covered text", M);
    e.set_tool(Tool::Number, M, T0);
    click(&mut e, 130.0, 100.0);
    e.set_tool(Tool::Select, M, T0);
    click(&mut e, 130.0, 100.0);
    e.pressed(pointer(130.0, 100.0), M, T0);
    e.double_clicked(pointer(130.0, 100.0), M);
    assert!(e.typing().is_none());
}

#[test]
fn a_clicked_bubble_lies_inside_the_image() {
    for (w, h, x, y) in [
        (1000, 800, 100.0, 400.0),
        (1000, 800, 990.0, 400.0),
        (1000, 800, 500.0, 10.0),
        (1000, 800, 990.0, 10.0),
        (1000, 100, 500.0, 50.0),
        (100, 1000, 50.0, 500.0),
        (100, 100, 50.0, 50.0),
    ] {
        let mut e = editor_of(w, h, Tool::Bubble, 1.0);
        click(&mut e, x, y);
        let b = e.typing().unwrap().text_box(1.0, M).unwrap();
        let image = Rect { left: 0.0, top: 0.0, right: w as f32, bottom: h as f32 }.inflate(0.01);
        assert!(image.contains(Point::new(b.left, b.top)) && image.contains(Point::new(b.right, b.bottom)), "{b:?}");
    }
    let mut e = editor_of(10, 10, Tool::Bubble, 2.5);
    click(&mut e, 5.0, 5.0);
    assert!(e.typing().is_some(), "an image smaller than the box");
}

#[test]
fn nudging_there_and_back_is_not_a_change() {
    let mut e = editor(Tool::Rectangle);
    drag(&mut e, (100.0, 100.0), (300.0, 300.0));
    e.mark_saved();
    e.nudge(1.0, 0.0, T0);
    e.nudge(-1.0, 0.0, T0);
    let before = e.document().clone();
    e.undo();
    assert!(e.document() != &before, "undo did nothing");
}

#[test]
fn a_level_drag_leaves_no_invisible_mark() {
    for tool in [Tool::Highlight, Tool::Obfuscate] {
        let mut e = editor(tool);
        drag(&mut e, (100.0, 100.0), (400.0, 100.0));
        assert!(e.document().marks.is_empty(), "{} of no height: {:?}", tool.name(), e.document().marks);
    }
}

#[test]
fn covers_on_neighbouring_lines_stay_apart() {
    for tool in [Tool::Highlight, Tool::Obfuscate] {
        let mut e = editor(tool);
        // The second one starts next to the first, and the third one inside the second.
        for (top, bottom) in [(100.0, 118.0), (120.0, 140.0), (136.0, 158.0)] {
            drag(&mut e, (50.0, top), (300.0, bottom));
        }
        let areas: Vec<_> = e.document().marks.iter().map(|m| m.painted_bounds(1.0, M)).collect();
        assert_eq!(areas.len(), 3, "{}", tool.name());
        assert!(areas.iter().all(|r| r.width() > 250.0), "{}: {areas:?}", tool.name());
    }
}

#[test]
fn a_small_mark_can_be_moved_by_its_middle() {
    let mut e = editor(Tool::Highlight);
    drag(&mut e, (100.0, 100.0), (120.0, 120.0));
    e.set_tool(Tool::Select, M, T0);
    click(&mut e, 110.0, 110.0);
    drag(&mut e, (110.0, 110.0), (210.0, 160.0));
    assert_eq!(rect(&e), Rect { left: 200.0, top: 150.0, right: 220.0, bottom: 170.0 });
    drag(&mut e, (220.0, 170.0), (260.0, 190.0));
    assert_eq!(rect(&e), Rect { left: 200.0, top: 150.0, right: 260.0, bottom: 190.0 });
}

#[test]
fn undo_takes_back_the_crop_frame_before_any_mark() {
    let mut e = editor(Tool::Number);
    e.set_tool(Tool::Crop, M, T0);
    assert!(!e.can_undo());
    e.set_tool(Tool::Number, M, T0);
    click(&mut e, 100.0, 100.0);
    e.set_tool(Tool::Crop, M, T0);
    drag(&mut e, (200.0, 200.0), (400.0, 400.0));
    e.undo();
    assert_eq!(e.crop_frame(), Some(PxRect::new(0, 0, 1000, 800)));
    assert_eq!(numbers(&e), [(100.0, 1)]);
    e.undo();
    assert!(numbers(&e).is_empty());
    drag(&mut e, (200.0, 200.0), (400.0, 400.0));
    assert!(e.can_undo(), "only a frame");
}

#[test]
fn an_image_that_looks_the_same_counts_as_saved() {
    let mut e = editor(Tool::Text);
    click(&mut e, 100.0, 100.0);
    assert!(e.typing().is_some() && e.is_saved(), "an empty text");
    e.set_text("a", M);
    assert!(!e.is_saved(), "a text that is being typed");
    e.set_text("", M);
    e.set_tool(Tool::Number, M, T0);
    e.type_number(5, T0);
    assert!(e.is_saved(), "another next number");
    click(&mut e, 100.0, 100.0);
    assert!(!e.is_saved());
    click(&mut e, 100.0, 100.0);
    e.delete(T0);
    assert!(e.is_saved(), "a number that was deleted again");
    e.set_tool(Tool::Crop, M, T0);
    drag(&mut e, (200.0, 200.0), (400.0, 400.0));
    assert!(!e.is_saved(), "a crop frame");
    e.escape(T0);
    assert!(e.is_saved(), "a crop frame that was taken back");
    e.set_tool(Tool::Crop, M, T0);
    drag(&mut e, (200.0, 200.0), (400.0, 400.0));
    e.apply_crop(M, T0);
    assert!(!e.is_saved(), "a crop");
    e.resize_to_width(50, T0);
    e.mark_saved();
    e.resize_to_width(60, T0);
    assert!(!e.is_saved(), "another size");
}

#[test]
fn a_number_typed_digit_by_digit_leaves_later_numbers_alone() {
    let mut e = editor(Tool::Number);
    for x in [100.0, 200.0, 300.0, 400.0] {
        click(&mut e, x, 100.0);
    }
    click(&mut e, 300.0, 100.0);
    e.type_digit(7, ms(0));
    click(&mut e, 100.0, 100.0);
    e.type_digit(5, ms(5_000));
    e.type_digit(0, ms(5_500));
    assert_eq!(numbers(&e), [(100.0, 50), (200.0, 51), (300.0, 7), (400.0, 8)]);
}

#[test]
fn a_length_typed_slowly_is_one_step_from_the_original_size() {
    let mut e = editor_of(1600, 900, Tool::Number, 1.0);
    e.set_tool(Tool::Resize, M, T0);
    for (at, width) in [(0, 8), (700, 80), (1400, 800)] {
        e.type_width(width, ms(at));
    }
    assert_eq!(e.document().output_size(), (800, 450));
    e.finish_number();
    e.type_height(90, ms(1500));
    assert_eq!(e.document().output_size(), (160, 90));
    e.undo();
    assert_eq!(e.document().output_size(), (800, 450));
    e.undo();
    assert_eq!(e.document().output_size(), (1600, 900));
    assert!(!e.can_undo());
}

#[test]
fn a_cover_cannot_shrink_to_nothing() {
    let mut e = editor(Tool::Obfuscate);
    drag(&mut e, (100.0, 100.0), (200.0, 150.0));
    e.set_tool(Tool::Select, M, T0);
    click(&mut e, 150.0, 125.0);
    drag(&mut e, (100.0, 125.0), (200.0, 125.0));
    let area = rect(&e);
    assert!(area.width() >= 1.0, "{area:?}");
}

#[test]
fn the_whole_head_of_an_arrow_takes_a_click() {
    let mut e = editor(Tool::Arrow);
    e.set_size(Size::Large, M, T0);
    drag(&mut e, (100.0, 100.0), (300.0, 100.0));
    e.set_tool(Tool::Select, M, T0);
    for (x, y, is_head) in [(270.0, 112.0, true), (270.0, 88.0, true), (290.0, 120.0, false), (250.0, 115.0, false)] {
        e.escape(T0);
        click(&mut e, x, y);
        assert_eq!(!e.selection_handles().is_empty(), is_head, "at {x}, {y}");
    }
}

#[test]
fn redo_waits_while_a_crop_frame_is_drawn() {
    let mut e = editor(Tool::Number);
    click(&mut e, 100.0, 100.0);
    e.undo();
    e.set_tool(Tool::Crop, M, T0);
    drag(&mut e, (50.0, 50.0), (150.0, 150.0));
    assert!(!e.can_redo());
    e.redo();
    assert!(numbers(&e).is_empty());
    e.undo();
    e.redo();
    assert_eq!(numbers(&e), [(100.0, 1)]);
}

fn typed_box(e: &Editor) -> Rect {
    e.typing().unwrap().text_box(e.view().scale, M).unwrap()
}

fn image(e: &Editor) -> Rect {
    e.document().crop.into()
}

/// Whether the box lies on the image, except for rounding.
fn is_inside(text: &Rect, image: &Rect) -> bool {
    image.inflate(0.01).union(text) == image.inflate(0.01)
}

#[test]
fn a_text_stays_on_the_image_while_it_fits() {
    for tool in [Tool::Text, Tool::Bubble] {
        for scale in [1.0, 2.5] {
            for (x, y) in [(0.0, 0.0), (500.0, 1.0), (999.0, 400.0), (998.0, 799.0), (2.0, 795.0), (500.0, 400.0)] {
                let mut e = editor_of(1000, 800, tool, scale);
                click(&mut e, x, y);
                assert!(is_inside(&typed_box(&e), &image(&e)), "{} at {x}, {y}", tool.name());
                let empty = typed_box(&e);
                for text in ["A", "A longer line", "A longer line\nand more", "One\nTwo\nThree\nFour"] {
                    e.set_text(text, M);
                    assert!(is_inside(&typed_box(&e), &image(&e)), "{} at {x}, {y}: {text}", tool.name());
                }
                e.set_text("", M);
                assert_eq!(typed_box(&e), empty, "{} at {x}, {y}", tool.name());
            }
        }
    }
}

#[test]
fn a_text_that_is_too_large_shows_its_beginning() {
    let mut e = editor_of(200, 100, Tool::Text, 1.0);
    click(&mut e, 150.0, 80.0);
    e.set_text("A line that is wider than the image\n\n\n\n\n", M);
    let text = typed_box(&e);
    assert_eq!((text.left, text.top), (0.0, 0.0));
}

#[test]
fn a_larger_text_stays_on_the_image() {
    let mut e = editor(Tool::Text);
    click(&mut e, 900.0, 780.0);
    e.set_text("Twelve words", M);
    let small = typed_box(&e);
    e.set_size(Size::Large, M, T0);
    assert!(is_inside(&typed_box(&e), &image(&e)), "while typing");
    e.set_size(Size::Medium, M, T0);
    assert_eq!(typed_box(&e), small);
    e.finish_text(T0);
    e.set_size(Size::Large, M, T0);
    let text = e.document().marks[0].text_box(1.0, M).unwrap();
    assert!(is_inside(&text, &image(&e)), "while selected: {text:?}");
}

#[test]
fn a_text_placed_partly_outside_stays_there_when_it_is_opened() {
    let mut e = editor(Tool::Text);
    click(&mut e, 500.0, 400.0);
    e.set_text("Some words", M);
    e.finish_text(T0);
    drag(&mut e, (510.0, 400.0), (960.3, 400.0));
    let placed = e.document().clone();
    click(&mut e, 970.0, 400.0);
    let before = typed_box(&e);
    assert!(before.right > 1000.0);
    e.set_text("Some words", M);
    assert_eq!(typed_box(&e), before);
    e.set_text("Some more words", M);
    let grown = typed_box(&e);
    assert!((grown.right - before.right).abs() < 0.01 && grown.left < before.left, "{before:?} {grown:?}");
    e.set_text("Some words", M);
    e.finish_text(T0);
    assert!(e.document() == &placed, "nothing was changed");
}

#[test]
fn a_bubble_does_not_cover_what_it_points_at() {
    // Clicks in the middle and near the right side, then drags to the left, the right, up and down.
    for (from, to) in [
        ((320.0, 200.0), None),
        ((600.0, 200.0), None),
        ((500.0, 200.0), Some((440.0, 200.0))),
        ((300.0, 200.0), Some((360.0, 200.0))),
        ((300.0, 300.0), Some((250.0, 240.0))),
        ((300.0, 100.0), Some((300.0, 160.0))),
    ] {
        let mut e = editor_of(640, 400, Tool::Bubble, 1.0);
        match to {
            None => click(&mut e, from.0, from.1),
            Some(to) => drag(&mut e, from, to),
        }
        for text in ["Click here", "Click here\nthen wait", "Click here\nthen wait\nfor it\nto end"] {
            e.set_text(text, M);
            let Shape::Bubble { tip, .. } = e.typing().unwrap().shape else { panic!() };
            assert_eq!(tip, Point::new(from.0, from.1));
            assert!(!typed_box(&e).contains(tip), "from {from:?} to {to:?}: {text}");
            assert!(is_inside(&typed_box(&e), &image(&e)), "from {from:?} to {to:?}: {text}");
        }
    }
}

#[test]
fn a_digit_too_many_leaves_the_number_as_it_is() {
    let mut e = editor(Tool::Number);
    click(&mut e, 100.0, 100.0);
    click(&mut e, 200.0, 100.0);
    click(&mut e, 100.0, 100.0);
    for (n, digit) in [1, 0, 0, 0, 7].into_iter().enumerate() {
        assert!(e.type_digit(digit, ms(n as u64 * 300)));
    }
    assert_eq!(numbers(&e), [(100.0, 100), (200.0, 101)]);
    e.undo();
    assert_eq!(numbers(&e), [(100.0, 1), (200.0, 2)]);
}

#[test]
fn a_mark_cannot_be_dragged_off_the_image() {
    for to in [(1500.0, -400.0), (-300.0, 2000.0)] {
        let mut e = editor(Tool::Rectangle);
        drag(&mut e, (100.0, 100.0), (300.0, 200.0));
        e.set_tool(Tool::Select, M, T0);
        drag(&mut e, (200.0, 150.0), to);
        let held = Point::new(to.0.clamp(0.0, 1000.0), to.1.clamp(0.0, 800.0));
        assert_eq!(rect(&e).center(), held);
    }
}

#[test]
fn copies_stay_on_the_image() {
    let mut e = editor(Tool::Rectangle);
    drag(&mut e, (900.0, 700.0), (960.0, 760.0));
    for _ in 0..20 {
        e.duplicate(M, T0);
    }
    assert_eq!(e.document().marks.len(), 21);
    let seen = image(&e).inflate(-10.0);
    let bounds = |m: &Mark| m.painted_bounds(1.0, M);
    assert!(e.document().marks.iter().all(|m| bounds(m).overlaps(&seen)), "{:?}", e.document().marks);

    let mut e = editor(Tool::Number);
    click(&mut e, 1000.0, 800.0);
    click(&mut e, 1000.0, 800.0);
    e.duplicate(M, T0);
    assert_eq!(numbers(&e), [(1000.0, 1), (988.0, 2)], "the copy does not hide the original");
}

#[test]
fn copies_stay_on_a_small_image() {
    for (width, height) in [(200, 4), (5, 200), (30, 30)] {
        let (right, bottom) = (width as f32, height as f32);
        for start in [0.0, 0.3, 0.6] {
            let mut e = editor_of(width, height, Tool::Obfuscate, 2.5);
            let along = |share: f32| at(right * share, bottom * share, 0.01);
            e.pressed(along(start), M, T0);
            e.moved(along(start + 0.3), M);
            e.released(along(start + 0.3), M, T0);
            e.set_tool(Tool::Select, M, T0);
            e.pressed(along(start + 0.1), M, T0);
            e.released(along(start + 0.1), M, T0);
            e.duplicate(M, T0);
            let [_, copy] = &e.document().marks[..] else { panic!("no copy on {width} x {height} from {start}") };
            assert!(copy.painted_bounds(2.5, M).overlaps(&image(&e)), "{width} x {height} from {start}: {copy:?}");
        }
    }
}

#[test]
fn the_first_crop_frame_can_start_close_to_the_edge() {
    for unit in [0.5, 1.0, 2.5] {
        for (from, to, kept) in [
            ((9.0, 9.0), (300.0, 200.0), PxRect::new(9, 9, 300, 200)),
            ((200.0, 8.0), (300.0, 200.0), PxRect::new(200, 8, 300, 200)),
            ((992.0, 791.0), (500.0, 400.0), PxRect::new(500, 400, 992, 791)),
        ] {
            let mut e = editor(Tool::Crop);
            assert_eq!(e.cursor(at(from.0, from.1, unit), M), Cursor::Cross);
            e.pressed(at(from.0, from.1, unit), M, T0);
            e.released(at(to.0, to.1, unit), M, T0);
            assert_eq!(e.crop_frame(), Some(kept), "unit {unit}");
        }
    }
}

#[test]
fn the_edges_of_the_image_and_of_a_crop_frame_can_be_dragged() {
    for start in [(0.5, 300.0), (-8.0, 300.0)] {
        let mut e = editor(Tool::Crop);
        assert_eq!(e.cursor(pointer(start.0, start.1), M), Cursor::Resize(Edge { x: -1, y: 0 }));
        drag(&mut e, start, (start.0 + 100.0, 300.0));
        assert_eq!(e.crop_frame(), Some(PxRect::new(100, 0, 1000, 800)));
        // With a frame, its edges are easier to take hold of.
        assert_eq!(e.cursor(pointer(108.0, 300.0), M), Cursor::Resize(Edge { x: -1, y: 0 }));
        drag(&mut e, (108.0, 300.0), (208.0, 300.0));
        assert_eq!(e.crop_frame(), Some(PxRect::new(200, 0, 1000, 800)));
    }
}

#[test]
fn a_drag_that_was_ended_does_not_follow_the_pointer() {
    let mut e = editor(Tool::Obfuscate);
    e.pressed(pointer(100.0, 100.0), M, T0);
    e.moved(pointer(200.0, 150.0), M);
    e.finish_gesture(M, T0);
    e.moved(pointer(500.0, 350.0), M);
    // The release can still arrive.
    e.released(pointer(500.0, 350.0), M, T0);
    assert_eq!(rect(&e), Rect { left: 100.0, top: 100.0, right: 200.0, bottom: 150.0 });
    assert_eq!(e.document().marks.len(), 1);
}

#[test]
fn ending_a_drag_leaves_a_text_open() {
    let mut e = editor(Tool::Text);
    click(&mut e, 100.0, 100.0);
    e.set_text("Not finished", M);
    e.finish_gesture(M, T0);
    assert!(e.typing().is_some());
}

#[test]
fn an_abandoned_drag_leaves_nothing_behind() {
    for tool in [Tool::Number, Tool::Text, Tool::Arrow] {
        let mut e = editor(tool);
        e.pressed(pointer(100.0, 100.0), M, T0);
        e.moved(pointer(130.0, 100.0), M);
        e.abandon_gesture();
        e.released(pointer(130.0, 100.0), M, T0);
        assert!(!has_marks(&e) && e.typing().is_none() && !e.can_undo(), "{}", tool.name());
    }
    let mut e = editor(Tool::Text);
    click(&mut e, 100.0, 100.0);
    e.set_text("Not finished", M);
    e.abandon_gesture();
    assert!(e.typing().is_some(), "a text is not a drag");
}
