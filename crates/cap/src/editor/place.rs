//! Where a new editor window opens.

use cap_core::geometry::{PxPoint, PxRect};

use crate::windowing::WorkArea;

/// Space around the canvas inside the window, and the window's smallest size, in logical pixels.
const AROUND: (f32, f32) = (32.0, 48.0 + 40.0 + 32.0 + 2.0 + 32.0);
const SMALLEST: (f32, f32) = (880.0, 560.0);
const TITLE_BAR: f32 = 32.0;
/// Distance between windows that would otherwise cover each other.
const CASCADE: f32 = 32.0;
/// How much of the screen a window uses at most, so that it still looks like a window.
const LARGEST: f32 = 0.92;

/// The area inside the frame of a new window on the monitor that the capture came from.
///
/// It shows the capture at full size if that fits. `others` is the number of editors that are open already.
pub fn opening_area(captured: &PxRect, others: usize) -> PxRect {
    let centre = PxPoint { x: (captured.left + captured.right) / 2, y: (captured.top + captured.bottom) / 2 };
    area_in(&WorkArea::at(centre), (captured.width(), captured.height()), others)
}

fn area_in(WorkArea { area, scale }: &WorkArea, image: (i32, i32), others: usize) -> PxRect {
    let units = |length: f32| length * scale;
    let title = units(TITLE_BAR);
    let (free_width, free_height) = (area.width() as f32, area.height() as f32 - title);
    let side = |image: i32, around: f32, smallest: f32, free: f32| {
        (image as f32 + units(around)).max(units(smallest)).min(free * LARGEST).round()
    };
    let width = side(image.0, AROUND.0, SMALLEST.0, free_width);
    let height = side(image.1, AROUND.1, SMALLEST.1, free_height);
    let step = units(CASCADE) * (others % 5) as f32;
    let left = ((free_width - width) / 2.0 + step).min(free_width - width);
    let top = ((free_height - height) / 2.0 + step).min(free_height - height) + title;
    let (left, top) = (area.left + left as i32, area.top + top as i32);
    PxRect::new(left, top, left + width as i32, top + height as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_window_stays_on_its_monitor_with_its_title_bar() {
        let monitors = [
            WorkArea { area: PxRect::new(0, 0, 2560, 1392), scale: 1.0 },
            WorkArea { area: PxRect::new(-3456, -234, 0, 1806), scale: 2.5 },
            WorkArea { area: PxRect::new(0, 0, 1366, 728), scale: 1.0 },
        ];
        for monitor in monitors {
            for image in [(1, 1), (640, 480), (2560, 1440), (9000, 9000)] {
                for others in 0..12 {
                    let window = area_in(&monitor, image, others);
                    let title = (TITLE_BAR * monitor.scale) as i32;
                    let with_title = PxRect::new(window.left, window.top - title, window.right, window.bottom);
                    assert_eq!(with_title.intersect(&monitor.area), Some(with_title), "{image:?} {others}");
                }
            }
        }
    }

    #[test]
    fn a_capture_that_fits_opens_at_full_size() {
        let monitor = WorkArea { area: PxRect::new(0, 0, 2560, 1392), scale: 1.0 };
        let window = area_in(&monitor, (1280, 720), 0);
        assert!(window.width() >= 1280 + 32 && window.height() >= 720 + 48 + 40 + 32 + 32);
    }
}
