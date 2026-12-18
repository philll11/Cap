//! What each monitor shows while the person picks: which part is bright, and where the labels go.

use cap_core::{
    geometry::{PxPoint, PxRect},
    picker::Picker,
};

/// Distances in logical units.
const LABEL_GAP: f32 = 8.0;
const MAGNIFIER_SIDE: f32 = 120.0;
const MAGNIFIER_GAP: f32 = 24.0;
const HINT_TOP: f32 = 24.0;

/// Pixels of the screen along one side of the magnifier. Odd, so that one pixel is in the middle.
pub const MAGNIFIED: i32 = 15;

#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// The part of the desktop that is not dimmed.
    pub bright: PxRect,
    /// Shown by the monitor that holds the bottom right corner of the bright part.
    pub label: Option<String>,
    /// The pixel in the middle of the magnifier.
    pub magnifier: Option<PxPoint>,
    pub hint: bool,
}

/// `hint` is the area of the hint bar on this monitor.
pub fn scene(picker: &Picker, monitor: usize, hint: &PxRect) -> Scene {
    let desktop = picker.desktop();
    let here = |p: PxPoint| desktop.monitor_at(p) == monitor;
    let bright = picker.highlighted();
    let size = format!("{} × {}", bright.width(), bright.height());
    let label = if picker.is_ready() { format!("{size}  -  Enter to capture") } else { size };
    let pointer = picker.pointer();
    let is_near_hint = hint.inflate(24).contains(pointer);
    Scene {
        label: here(PxPoint::new(bright.right - 1, bright.bottom - 1)).then_some(label),
        magnifier: (picker.shows_magnifier() && here(pointer)).then_some(pointer),
        hint: here(pointer) && !picker.is_dragging() && !is_near_hint,
        bright: bright.intersect(&desktop.monitors()[monitor].bounds).unwrap_or_default(),
    }
}

/// Below the bottom right corner of the bright part, or inside it when there is no room.
pub fn label_area(bright: &PxRect, (width, height): (i32, i32), monitor: &PxRect, scale: f32) -> PxRect {
    let gap = (LABEL_GAP * scale).round() as i32;
    let below = bright.bottom + gap;
    let (right, top) = if below + height <= monitor.bottom {
        (bright.right, below)
    } else {
        (bright.right.min(monitor.right) - gap, bright.bottom.min(monitor.bottom) - gap - height)
    };
    at(right - width, top, width, height, monitor)
}

/// Diagonally away from the picked region, so that it never covers what is being picked.
pub fn magnifier_area(pointer: PxPoint, region: &PxRect, monitor: &PxRect, scale: f32) -> PxRect {
    // A multiple of the magnified pixels keeps all of them the same size.
    let side = (MAGNIFIER_SIDE * scale / MAGNIFIED as f32).round() as i32 * MAGNIFIED;
    let gap = (MAGNIFIER_GAP * scale).round() as i32;
    let place = |at: i32, start: i32, end: i32, low: i32, high: i32| {
        let (before, after) = (at - gap - side, at + gap);
        // The pointer is on the side of the region that is moving.
        let first = if at - start < end - at { (before, after) } else { (after, before) };
        if first.0 >= low && first.0 + side <= high { first.0 } else { first.1 }
    };
    let left = place(pointer.x, region.left, region.right, monitor.left, monitor.right);
    let top = place(pointer.y, region.top, region.bottom, monitor.top, monitor.bottom);
    at(left, top, side, side, monitor)
}

pub fn hint_area((width, height): (i32, i32), monitor: &PxRect, scale: f32) -> PxRect {
    let left = monitor.left + (monitor.width() - width) / 2;
    at(left, monitor.top + (HINT_TOP * scale).round() as i32, width, height, monitor)
}

/// Keeps a rectangle of the given size on the monitor.
fn at(left: i32, top: i32, width: i32, height: i32, monitor: &PxRect) -> PxRect {
    let left = left.min(monitor.right - width).max(monitor.left);
    let top = top.min(monitor.bottom - height).max(monitor.top);
    PxRect::new(left, top, left + width, top + height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cap_core::{
        geometry::{Desktop, Monitor},
        picker::WindowArea,
    };

    const DESK: PxRect = PxRect::new(0, 0, 2560, 1440);
    const LAPTOP: PxRect = PxRect::new(-3456, -234, 0, 1926);

    fn picker(focused: Option<PxRect>) -> Picker {
        let monitors = vec![Monitor { bounds: DESK, scale: 1.0 }, Monitor { bounds: LAPTOP, scale: 2.5 }];
        let focused = focused.map(|bounds| WindowArea { id: 1, bounds });
        Picker::new(Desktop::new(monitors).unwrap(), focused.into_iter().collect(), focused, PxPoint::new(900, 700))
    }

    #[test]
    fn a_region_across_two_monitors_has_one_label() {
        let mut p = picker(None);
        p.pressed(PxPoint::new(-500, 100));
        p.pointer_moved(PxPoint::new(400, 900));
        let (desk, laptop) = (scene(&p, 0, &PxRect::default()), scene(&p, 1, &PxRect::default()));
        assert_eq!(desk.label.as_deref(), Some("901 × 801"));
        assert_eq!(laptop.label, None);
        assert!(desk.magnifier.is_some() && laptop.magnifier.is_none());
        assert_eq!((desk.bright.left, laptop.bright.right), (0, 0));
    }

    #[test]
    fn the_focused_window_says_that_enter_captures_it() {
        let label = scene(&picker(Some(PxRect::new(100, 100, 700, 500))), 0, &PxRect::default()).label.unwrap();
        assert_eq!(label, "600 × 400  -  Enter to capture");
    }

    #[test]
    fn the_hint_makes_way_for_the_pointer() {
        let hint = hint_area((600, 40), &DESK, 1.0);
        assert_eq!(hint, PxRect::new(980, 24, 1580, 64));
        let mut p = picker(None);
        assert!(scene(&p, 0, &hint).hint);
        assert!(!scene(&p, 1, &hint).hint);
        p.pointer_moved(PxPoint::new(1200, 50));
        assert!(!scene(&p, 0, &hint).hint);
    }

    #[test]
    fn labels_and_magnifier_stay_on_the_monitor() {
        for bright in
            [DESK, PxRect::new(0, 0, 5, 5), PxRect::new(2550, 1430, 2560, 1440), PxRect::new(10, 900, 900, 1438)]
        {
            let label = label_area(&bright, (120, 26), &DESK, 1.0);
            assert_eq!(label.intersect(&DESK), Some(label), "{bright:?}");
            for corner in [(bright.left, bright.top), (bright.right - 1, bright.bottom - 1)] {
                let magnifier = magnifier_area(PxPoint::new(corner.0, corner.1), &bright, &DESK, 1.0);
                assert_eq!(magnifier.intersect(&DESK), Some(magnifier), "{bright:?}");
                assert_eq!((magnifier.width(), magnifier.height()), (120, 120));
            }
        }
    }

    #[test]
    fn a_label_inside_the_region_is_as_far_from_both_edges() {
        let label = label_area(&DESK, (120, 26), &DESK, 1.0);
        assert_eq!((DESK.right - label.right, DESK.bottom - label.bottom), (8, 8));
    }

    #[test]
    fn the_magnifier_is_outside_the_region() {
        let region = PxRect::new(500, 500, 600, 560);
        for corner in [(500, 500), (599, 500), (500, 559), (599, 559)] {
            let magnifier = magnifier_area(PxPoint::new(corner.0, corner.1), &region, &DESK, 1.0);
            assert_eq!(magnifier.intersect(&region), None, "{corner:?}");
        }
    }
}
