//! What the capture overlay selects. Click, drag and Enter each mean one thing, so there is no mode to choose.

use std::time::Duration;

use crate::geometry::{Desktop, PxPoint, PxRect};

/// Movement below this many logical pixels is still a click.
const DRAG_THRESHOLD: f32 = 4.0;

/// A second press of the capture shortcut only counts after the person has had time to see the overlay.
const REPEAT_GUARD: Duration = Duration::from_millis(300);

/// A window that was visible when the screen was frozen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowArea {
    /// The window handle.
    pub id: isize,
    pub bounds: PxRect,
}

/// What ends up in the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Region(PxRect),
    Window(WindowArea),
    /// Index of a monitor.
    Screen(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Nothing,
    Redraw,
    /// Redraw, and put the pointer here.
    MovePointer(PxPoint),
    Capture(Choice),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Enter,
    Escape,
    Arrow { dx: i32, dy: i32 },
    Space { down: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// The focused window is highlighted until the pointer moves away from where it was.
    Ready {
        start: PxPoint,
    },
    Hover,
    Pressed {
        at: PxPoint,
    },
    Dragging {
        anchor: PxPoint,
    },
}

#[derive(Clone, Debug)]
pub struct Picker {
    desktop: Desktop,
    /// Front to back.
    windows: Vec<WindowArea>,
    focused: Option<WindowArea>,
    state: State,
    pointer: PxPoint,
    space_held: bool,
    precise: bool,
}

impl Picker {
    /// `windows` must be ordered front to back.
    pub fn new(desktop: Desktop, windows: Vec<WindowArea>, focused: Option<WindowArea>, pointer: PxPoint) -> Self {
        let visible = |w: WindowArea| desktop.visible_part(&w.bounds).map(|bounds| WindowArea { bounds, ..w });
        let windows = windows.into_iter().filter_map(visible).collect();
        let focused = focused.and_then(visible);
        let state = if focused.is_some() { State::Ready { start: pointer } } else { State::Hover };
        Self { desktop, windows, focused, state, pointer, space_held: false, precise: false }
    }

    pub fn desktop(&self) -> &Desktop {
        &self.desktop
    }

    pub fn pointer(&self) -> PxPoint {
        self.pointer
    }

    /// What the current highlight captures.
    pub fn choice(&self) -> Choice {
        match (self.state, self.focused) {
            (State::Dragging { anchor }, _) => Choice::Region(self.region(anchor)),
            (State::Ready { .. }, Some(focused)) => Choice::Window(focused),
            _ => self.under_pointer(),
        }
    }

    /// The area that is drawn without dimming.
    pub fn highlighted(&self) -> PxRect {
        match self.choice() {
            Choice::Region(r) => r,
            Choice::Window(w) => w.bounds,
            Choice::Screen(i) => self.desktop.monitors()[i].bounds,
        }
    }

    pub fn is_dragging(&self) -> bool {
        matches!(self.state, State::Dragging { .. })
    }

    /// Whether the highlight still shows the focused window, which Enter captures.
    pub fn is_ready(&self) -> bool {
        matches!(self.state, State::Ready { .. })
    }

    pub fn shows_magnifier(&self) -> bool {
        self.is_dragging() || self.precise
    }

    pub fn pointer_moved(&mut self, to: PxPoint) -> Reply {
        let to = self.desktop.clamp(to);
        if to == self.pointer {
            return Reply::Nothing;
        }
        let before = (self.highlighted(), self.shows_magnifier());
        let (dx, dy) = (to.x - self.pointer.x, to.y - self.pointer.y);
        self.pointer = to;
        match &mut self.state {
            State::Ready { start } => {
                if is_drag(*start, to, &self.desktop) {
                    self.state = State::Hover;
                }
            }
            State::Pressed { at } => {
                if is_drag(*at, to, &self.desktop) {
                    self.state = State::Dragging { anchor: *at };
                }
            }
            State::Dragging { anchor } if self.space_held => *anchor = PxPoint::new(anchor.x + dx, anchor.y + dy),
            State::Dragging { .. } | State::Hover => {}
        }
        let after = (self.highlighted(), self.shows_magnifier());
        if before == after && !after.1 { Reply::Nothing } else { Reply::Redraw }
    }

    /// `at` is the position in the press event itself, which can differ from the last move.
    pub fn pressed(&mut self, at: PxPoint) -> Reply {
        self.pointer = self.desktop.clamp(at);
        self.state = State::Pressed { at: self.pointer };
        Reply::Redraw
    }

    pub fn released(&mut self, at: PxPoint) -> Reply {
        if !matches!(self.state, State::Pressed { .. } | State::Dragging { .. }) {
            return Reply::Nothing;
        }
        let _ = self.pointer_moved(at);
        Reply::Capture(self.choice())
    }

    pub fn key(&mut self, key: Key) -> Reply {
        match key {
            Key::Escape => Reply::Cancel,
            Key::Enter => Reply::Capture(self.choice()),
            Key::Arrow { dx, dy } => {
                self.precise = true;
                let to = self.desktop.clamp(PxPoint::new(self.pointer.x + dx, self.pointer.y + dy));
                if self.pointer_moved(to) == Reply::Nothing { Reply::Redraw } else { Reply::MovePointer(to) }
            }
            Key::Space { down } => {
                self.space_held = down;
                Reply::Nothing
            }
        }
    }

    /// The capture shortcut was pressed while the overlay was open for `visible`.
    pub fn shortcut_again(&self, visible: Duration) -> Reply {
        if visible < REPEAT_GUARD || self.is_dragging() {
            Reply::Nothing
        } else {
            Reply::Capture(Choice::Screen(self.desktop.monitor_at(self.pointer)))
        }
    }

    fn under_pointer(&self) -> Choice {
        self.windows
            .iter()
            .find(|w| w.bounds.contains(self.pointer))
            .map_or_else(|| Choice::Screen(self.desktop.monitor_at(self.pointer)), |w| Choice::Window(*w))
    }

    fn region(&self, anchor: PxPoint) -> PxRect {
        let dragged = PxRect::spanning(anchor, self.pointer);
        // Moving the rectangle with Space can push a part of it off the desktop.
        self.desktop.visible_part(&dragged).unwrap_or(dragged)
    }
}

fn is_drag(from: PxPoint, to: PxPoint, desktop: &Desktop) -> bool {
    let threshold = DRAG_THRESHOLD * desktop.monitors()[desktop.monitor_at(from)].scale;
    ((to.x - from.x).abs().max((to.y - from.y).abs())) as f32 >= threshold
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::tests::mixed_desktop;

    const FRONT: WindowArea = WindowArea { id: 1, bounds: PxRect::new(100, 100, 500, 400) };
    const BACK: WindowArea = WindowArea { id: 2, bounds: PxRect::new(300, 200, 900, 800) };
    const OVERHANGING: WindowArea = WindowArea { id: 3, bounds: PxRect::new(2000, 1000, 3000, 2000) };

    fn picker() -> Picker {
        Picker::new(mixed_desktop(), vec![FRONT, BACK, OVERHANGING], Some(BACK), PxPoint::new(120, 120))
    }

    fn at(x: i32, y: i32) -> PxPoint {
        PxPoint::new(x, y)
    }

    #[test]
    fn enter_takes_the_focused_window_until_the_pointer_moves() {
        let mut p = picker();
        assert_eq!(p.key(Key::Enter), Reply::Capture(Choice::Window(BACK)));
        assert_eq!(p.pointer_moved(at(122, 121)), Reply::Nothing);
        assert_eq!(p.choice(), Choice::Window(BACK));
        assert_eq!(p.pointer_moved(at(130, 120)), Reply::Redraw);
        assert_eq!(p.key(Key::Enter), Reply::Capture(Choice::Window(FRONT)));
    }

    #[test]
    fn a_click_takes_the_front_window_even_before_the_pointer_moved() {
        let mut p = picker();
        p.pressed(at(120, 120));
        assert_eq!(p.released(at(121, 120)), Reply::Capture(Choice::Window(FRONT)));
    }

    #[test]
    fn a_click_on_the_desktop_takes_the_screen() {
        let mut p = picker();
        p.pressed(at(-2000, 900));
        assert_eq!(p.released(at(-2000, 900)), Reply::Capture(Choice::Screen(1)));
    }

    #[test]
    fn a_drag_across_monitors_takes_exactly_the_dragged_pixels() {
        let mut p = picker();
        p.pressed(at(-50, 40));
        assert_eq!(p.pointer_moved(at(60, 10)), Reply::Redraw);
        assert!(p.is_dragging() && p.shows_magnifier());
        assert_eq!(p.released(at(99, 9)), Reply::Capture(Choice::Region(PxRect::new(-50, 9, 100, 41))));
    }

    #[test]
    fn a_fast_drag_without_any_move_event_still_counts() {
        let mut p = picker();
        p.pressed(at(10, 10));
        assert_eq!(p.released(at(200, 300)), Reply::Capture(Choice::Region(PxRect::new(10, 10, 201, 301))));
    }

    #[test]
    fn the_click_distance_follows_the_scale_of_the_monitor() {
        let mut p = picker();
        p.pressed(at(-1000, 500));
        p.pointer_moved(at(-991, 500));
        assert!(!p.is_dragging());
        p.pointer_moved(at(-990, 500));
        assert!(p.is_dragging());
    }

    #[test]
    fn space_moves_the_rectangle() {
        let mut p = picker();
        p.pressed(at(100, 100));
        p.pointer_moved(at(200, 200));
        p.key(Key::Space { down: true });
        p.pointer_moved(at(250, 180));
        assert_eq!(p.highlighted(), PxRect::new(150, 80, 251, 181));
        p.key(Key::Space { down: false });
        p.pointer_moved(at(260, 180));
        assert_eq!(p.highlighted(), PxRect::new(150, 80, 261, 181));
    }

    #[test]
    fn a_window_that_sticks_out_is_cut_at_the_edge_of_its_monitor() {
        let mut p = picker();
        p.pointer_moved(at(2100, 1100));
        assert_eq!(p.highlighted(), PxRect::new(2000, 1000, 2560, 1440));
    }

    #[test]
    fn a_focused_window_outside_every_monitor_is_not_offered() {
        let hidden = WindowArea { id: 4, bounds: PxRect::new(100, 1500, 400, 1800) };
        let p = Picker::new(mixed_desktop(), vec![hidden], Some(hidden), at(120, 120));
        assert_eq!(p.choice(), Choice::Screen(0));
    }

    #[test]
    fn a_region_moved_below_the_shorter_monitor_is_cut_there() {
        let mut p = picker();
        p.pressed(at(1200, 1400));
        p.pointer_moved(at(1300, 1000));
        p.key(Key::Space { down: true });
        p.pointer_moved(at(1300, 1300));
        assert_eq!(p.highlighted(), PxRect::new(1200, 1300, 1301, 1440));
    }

    #[test]
    fn a_double_press_of_the_shortcut_is_ignored() {
        let p = picker();
        assert_eq!(p.shortcut_again(Duration::from_millis(200)), Reply::Nothing);
        assert_eq!(p.shortcut_again(Duration::from_millis(400)), Reply::Capture(Choice::Screen(0)));
    }

    #[test]
    fn arrow_keys_move_the_pointer_and_show_the_magnifier() {
        let mut p = picker();
        assert_eq!(p.key(Key::Arrow { dx: 1, dy: 0 }), Reply::MovePointer(at(121, 120)));
        assert!(p.shows_magnifier());
        assert_eq!(p.key(Key::Arrow { dx: 0, dy: -1 }), Reply::MovePointer(at(121, 119)));
        assert_eq!(p.pointer(), at(121, 119));
    }
}
