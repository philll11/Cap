//! Where a new editor window opens.

use cap_core::geometry::PxRect;

use crate::windowing::WorkArea;

/// Space around the canvas inside the window, and the size for small captures, in logical pixels.
const AROUND: (f32, f32) = (32.0, 48.0 + 40.0 + 32.0 + 2.0 + 32.0);
const SMALLEST: (f32, f32) = (880.0, 560.0);
const TITLE_BAR: f32 = 32.0;
/// Distance between windows that would otherwise cover each other.
const CASCADE: f32 = 32.0;
/// How much of the screen a window uses at most, so that it still looks like a window.
const LARGEST: f32 = 0.92;

/// The area inside the frame of a new window on the monitor that the capture came from.
///
/// It shows the capture at full size if that fits. `least` is the size in logical pixels that the window needs at least,
/// and `others` is the number of editors that are open already.
pub fn opening_area(captured: &PxRect, least: (f32, f32), others: usize) -> PxRect {
    area_in(&WorkArea::at(captured.centre()), (captured.width(), captured.height()), least, others)
}

fn area_in(WorkArea { area, scale }: &WorkArea, image: (i32, i32), least: (f32, f32), others: usize) -> PxRect {
    let units = |length: f32| length * scale;
    let title = units(TITLE_BAR);
    let (free_width, free_height) = (area.width() as f32, area.height() as f32 - title);
    let side = |image: i32, around: f32, smallest: f32, least: f32, free: f32| {
        (image as f32 + units(around)).max(units(smallest)).min(free * LARGEST).max(units(least)).ceil()
    };
    let width = side(image.0, AROUND.0, SMALLEST.0, least.0, free_width);
    let height = side(image.1, AROUND.1, SMALLEST.1, least.1, free_height);
    let step = units(CASCADE) * (others % 5) as f32;
    // On a screen that is too small for the window, the buttons on the right and the title bar stay in sight.
    let left = ((free_width - width) / 2.0 + step).min(free_width - width);
    let top = ((free_height - height) / 2.0 + step).min(free_height - height).max(0.0) + title;
    let (left, top) = (area.left + left as i32, area.top + top as i32);
    PxRect::new(left, top, left + width as i32, top + height as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAST: (f32, f32) = (820.0, 420.0);

    #[test]
    fn every_window_stays_on_its_monitor_with_its_title_bar() {
        let monitors = [
            WorkArea { area: PxRect::new(0, 0, 2560, 1392), scale: 1.0 },
            WorkArea { area: PxRect::new(-3456, -234, 0, 1806), scale: 2.5 },
            WorkArea { area: PxRect::new(0, 0, 1366, 728), scale: 1.0 },
            WorkArea { area: PxRect::new(0, 0, 1080, 1860), scale: 1.25 },
            WorkArea { area: PxRect::new(0, 0, 1280, 728), scale: 1.5 },
        ];
        for monitor in monitors {
            for image in [(1, 1), (640, 480), (2560, 1440), (9000, 9000)] {
                for others in 0..12 {
                    let window = area_in(&monitor, image, LEAST, others);
                    assert!(window.width() as f32 >= LEAST.0 * monitor.scale, "{image:?} {others}");
                    let title = (TITLE_BAR * monitor.scale) as i32;
                    let with_title = PxRect::new(window.left, window.top - title, window.right, window.bottom);
                    assert_eq!(with_title.intersect(&monitor.area), Some(with_title), "{image:?} {others}");
                }
            }
        }
    }

    #[test]
    fn a_window_that_is_larger_than_the_screen_shows_its_buttons() {
        let monitor = WorkArea { area: PxRect::new(100, 50, 868, 450), scale: 1.0 };
        for others in 0..3 {
            let window = area_in(&monitor, (640, 480), LEAST, others);
            assert_eq!((window.right, window.top), (868, 50 + TITLE_BAR as i32));
        }
    }

    #[test]
    fn a_capture_that_fits_opens_at_full_size() {
        let monitor = WorkArea { area: PxRect::new(0, 0, 2560, 1392), scale: 1.0 };
        let window = area_in(&monitor, (1280, 720), LEAST, 0);
        assert!(window.width() >= 1280 + 32 && window.height() >= 720 + 48 + 40 + 32 + 32);
    }
}
