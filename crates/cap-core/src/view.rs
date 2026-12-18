//! Which part of the image the canvas shows, and how large.
//!
//! The canvas is measured in physical screen pixels. At a zoom of 1 every image pixel fills one of them.

use crate::geometry::{Point, PxRect, Rect};

/// Free space around an image that fills the canvas, so that its edges can be seen and grabbed.
const MARGIN: f32 = 16.0;
const STEPS: [f32; 15] = [0.05, 0.1, 0.17, 0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The part of the image that exists for the person: what is left after cropping.
    area: PxRect,
    /// Width and height of the canvas.
    canvas: (f32, f32),
    /// Screen pixels per logical pixel, for the margin.
    unit: f32,
    zoom: f32,
    /// Where the top left corner of `area` is on the canvas, in whole pixels.
    corner: (f32, f32),
    /// Keeps the whole image visible when the window changes size.
    fits: bool,
}

impl View {
    /// Starts at 100%, or smaller when the image does not fit.
    pub fn new(area: PxRect, canvas: (f32, f32), unit: f32) -> Self {
        let mut view = Self { area, canvas, unit, zoom: 1.0, corner: (0.0, 0.0), fits: true };
        view.fit();
        view
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn area(&self) -> PxRect {
        self.area
    }

    /// Whether the zoom follows the size of the window.
    pub fn fits(&self) -> bool {
        self.fits
    }

    pub fn to_image(&self, p: Point) -> Point {
        Point::new(
            (p.x - self.corner.0) / self.zoom + self.area.left as f32,
            (p.y - self.corner.1) / self.zoom + self.area.top as f32,
        )
    }

    pub fn to_canvas(&self, p: Point) -> Point {
        Point::new(
            (p.x - self.area.left as f32) * self.zoom + self.corner.0,
            (p.y - self.area.top as f32) * self.zoom + self.corner.1,
        )
    }

    pub fn rect_to_canvas(&self, r: &Rect) -> Rect {
        let (a, b) = (Point::new(r.left, r.top), Point::new(r.right, r.bottom));
        Rect::from_corners(self.to_canvas(a), self.to_canvas(b))
    }

    /// The image on the canvas. It can reach outside.
    pub fn image_on_canvas(&self) -> Rect {
        self.rect_to_canvas(&Rect::from(self.area))
    }

    /// Shows the whole image, but never larger than it is.
    pub fn fit(&mut self) {
        self.fits = true;
        self.zoom = self.fitting_zoom();
        self.settle((self.canvas.0 / 2.0, self.canvas.1 / 2.0), self.middle());
    }

    fn fitting_zoom(&self) -> f32 {
        let room = |canvas: f32| (canvas - 2.0 * MARGIN * self.unit).max(1.0);
        let across = room(self.canvas.0) / self.area.width() as f32;
        let down = room(self.canvas.1) / self.area.height() as f32;
        across.min(down).min(1.0)
    }

    fn middle(&self) -> Point {
        Rect::from(self.area).center()
    }

    /// Changes the zoom and keeps the image still under `anchor`, or under the middle of the canvas.
    pub fn zoom_to(&mut self, zoom: f32, anchor: Option<Point>) {
        let anchor = anchor.unwrap_or(Point::new(self.canvas.0 / 2.0, self.canvas.1 / 2.0));
        let still = self.to_image(anchor);
        self.zoom = zoom.clamp(STEPS[0].min(self.fitting_zoom()), STEPS[STEPS.len() - 1]);
        self.fits = false;
        self.settle((anchor.x, anchor.y), still);
    }

    /// One step larger or smaller.
    pub fn zoom_step(&mut self, larger: bool, anchor: Option<Point>) {
        // Steps that are nearly the same as the current zoom would seem to do nothing.
        let next = if larger {
            STEPS.into_iter().find(|s| *s > self.zoom * 1.01)
        } else {
            STEPS.into_iter().rev().find(|s| *s < self.zoom * 0.99)
        };
        if let Some(zoom) = next {
            self.zoom_to(zoom, anchor);
        }
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.place(self.corner.0 + dx, self.corner.1 + dy);
    }

    /// The canvas got another size, or the window moved to a monitor with another scale.
    pub fn resize(&mut self, canvas: (f32, f32), unit: f32) {
        let middle = self.to_image(Point::new(self.canvas.0 / 2.0, self.canvas.1 / 2.0));
        self.canvas = canvas;
        self.unit = unit;
        if self.fits {
            self.fit();
        } else {
            self.settle((canvas.0 / 2.0, canvas.1 / 2.0), middle);
        }
    }

    /// The image was cropped, or a crop was undone.
    pub fn set_area(&mut self, area: PxRect) {
        if area != self.area {
            self.area = area;
            if self.fits {
                self.fit();
            } else {
                self.settle((self.canvas.0 / 2.0, self.canvas.1 / 2.0), self.middle());
            }
        }
    }

    /// Moves the image so that its point `of` lies at `at` on the canvas.
    fn settle(&mut self, at: (f32, f32), of: Point) {
        self.place(at.0 - (of.x - self.area.left as f32) * self.zoom, at.1 - (of.y - self.area.top as f32) * self.zoom);
    }

    /// Puts the image at whole pixels, or it would look blurred at 100%. It cannot be lost outside the canvas.
    fn place(&mut self, x: f32, y: f32) {
        let margin = MARGIN * self.unit;
        let along = |at: f32, size: f32, canvas: f32| {
            let room = canvas - size;
            // An image with room to spare stays in the middle.
            let at = if room >= 2.0 * margin { room / 2.0 } else { at.clamp((room - margin).min(margin), margin) };
            at.round()
        };
        self.corner = (
            along(x, self.area.width() as f32 * self.zoom, self.canvas.0),
            along(y, self.area.height() as f32 * self.zoom, self.canvas.1),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: (f32, f32) = (1000.0, 600.0);

    fn view(width: i32, height: i32) -> View {
        View::new(PxRect::new(0, 0, width, height), CANVAS, 1.0)
    }

    fn near(a: Point, b: Point) -> bool {
        a.distance(b) <= 1.0
    }

    #[test]
    fn small_images_open_at_full_size_in_the_middle() {
        let view = view(400, 200);
        assert_eq!(view.zoom(), 1.0);
        assert_eq!(view.image_on_canvas(), Rect { left: 300.0, top: 200.0, right: 700.0, bottom: 400.0 });
    }

    #[test]
    fn large_images_open_with_every_edge_visible() {
        for (width, height) in [(3456, 2160), (200, 5000), (9000, 40)] {
            let r = view(width, height).image_on_canvas();
            assert!(r.left >= 15.0 && r.top >= 15.0 && r.right <= 986.0 && r.bottom <= 586.0, "{r:?}");
        }
    }

    #[test]
    fn the_point_under_the_pointer_stays_still_while_zooming() {
        let mut view = view(3456, 2160);
        let pointer = Point::new(420.0, 310.0);
        view.zoom_to(1.0, Some(pointer));
        let before = view.to_image(pointer);
        for zoom in [2.0, 8.0, 3.0, 1.0] {
            view.zoom_to(zoom, Some(pointer));
            assert!(near(view.to_image(pointer), before), "at {zoom}");
        }
    }

    #[test]
    fn converting_there_and_back_changes_nothing() {
        let mut view = View::new(PxRect::new(100, 50, 2100, 1250), CANVAS, 2.5);
        view.zoom_to(1.5, None);
        view.pan(-300.0, 40.0);
        let p = Point::new(812.0, 401.5);
        assert!(view.to_image(view.to_canvas(p)).distance(p) < 0.01);
    }

    #[test]
    fn image_pixels_meet_screen_pixels() {
        let mut view = view(1501, 901);
        view.zoom_to(1.0, Some(Point::new(333.3, 211.7)));
        view.pan(-10.4, 7.7);
        let r = view.image_on_canvas();
        assert_eq!((r.left, r.top), (r.left.round(), r.top.round()));
        assert_eq!((r.width(), r.height()), (1501.0, 901.0));
    }

    #[test]
    fn the_image_cannot_be_lost() {
        let mut view = view(3000, 2000);
        view.zoom_to(1.0, None);
        view.pan(1e6, 1e6);
        assert_eq!((view.image_on_canvas().left, view.image_on_canvas().top), (16.0, 16.0));
        view.pan(-1e6, -1e6);
        assert_eq!((view.image_on_canvas().right, view.image_on_canvas().bottom), (984.0, 584.0));
    }

    #[test]
    fn steps_go_all_the_way_and_stop() {
        let mut view = view(3000, 2000);
        for _ in 0..30 {
            view.zoom_step(true, None);
        }
        assert_eq!(view.zoom(), 8.0);
        for _ in 0..30 {
            view.zoom_step(false, None);
        }
        assert_eq!(view.zoom(), 0.05);
        // From a zoom between two steps, the next one is always visibly different.
        view.fit();
        let fitted = view.zoom();
        view.zoom_step(true, None);
        assert!(view.zoom() > fitted * 1.01 && !view.fits());
    }

    #[test]
    fn a_larger_window_shows_more_only_while_fitting() {
        let mut fitting = view(3000, 2000);
        let mut fixed = fitting;
        fixed.zoom_to(0.5, None);
        fitting.resize((2000.0, 1200.0), 1.0);
        fixed.resize((2000.0, 1200.0), 1.0);
        assert!(fitting.zoom() > 0.5);
        assert_eq!(fixed.zoom(), 0.5);
    }

    #[test]
    fn a_crop_is_shown_whole() {
        let mut view = view(3000, 2000);
        view.set_area(PxRect::new(500, 500, 700, 600));
        assert_eq!(view.zoom(), 1.0);
        assert!(near(view.to_canvas(Point::new(600.0, 550.0)), Point::new(500.0, 300.0)));
    }
}
