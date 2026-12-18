//! Draws one monitor of the overlay.

use cap_core::{
    geometry::{Point, PxRect, Rect},
    style::Rgb,
};
use windows::Win32::Graphics::Direct2D::{D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, ID2D1Bitmap1};
use windows_canvas::{ColorF, DrawingSession, Result};
use windows_numerics::{Matrix3x2, Vector2};
use windows_text::{FontWeight, TextFormat, TextLayout, WordWrapping};

use super::scene::{MAGNIFIED, Scene, label_area, magnifier_area};
use crate::render::{canvas_rect, color, draw_bitmap, draw_part, rounded, use_grey_text};

const DIM: ColorF = ColorF::new(0.0, 0.0, 0.0, 0.45);
const LINE: Rgb = Rgb(0x4C, 0xC2, 0xFF);
const LINE_EDGE: ColorF = ColorF::new(0.0, 0.0, 0.0, 0.8);
const PANEL: ColorF = ColorF::new(0.12, 0.12, 0.12, 0.92);

/// Text on a dark panel.
pub struct Tag {
    layout: TextLayout,
    padding: (f32, f32),
    radius: f32,
    /// Size of the panel in pixels.
    pub size: (i32, i32),
}

impl Tag {
    pub fn label(text: &str, scale: f32) -> Self {
        Self::new(text, 12.0 * scale, FontWeight::SEMI_BOLD, (8.0 * scale, 4.0 * scale), 4.0 * scale)
    }

    /// Smaller than `scale` asks for when it would be wider than `widest` pixels.
    pub fn hint(text: &str, scale: f32, widest: i32) -> Self {
        let tag =
            |scale: f32| Self::new(text, 14.0 * scale, FontWeight::NORMAL, (16.0 * scale, 10.0 * scale), 8.0 * scale);
        let full = tag(scale);
        if full.size.0 <= widest { full } else { tag(scale * widest as f32 / full.size.0 as f32) }
    }

    fn new(text: &str, font: f32, weight: FontWeight, padding: (f32, f32), radius: f32) -> Self {
        let format = TextFormat::new("Segoe UI", font).with_weight(weight).with_word_wrapping(WordWrapping::NoWrap);
        let layout = TextLayout::new(text, &format, 10_000.0, 1_000.0);
        let text = layout.metrics();
        let size = ((text.width + 2.0 * padding.0).ceil() as i32, (text.height + 2.0 * padding.1).ceil() as i32);
        Self { layout, padding, radius, size }
    }

    fn paint(&self, s: &DrawingSession<'_>, area: &PxRect) -> Result<()> {
        let area = Rect::from(*area);
        s.fill_rounded_rect(&rounded(&area, self.radius), &s.create_solid_brush(PANEL)?);
        let at = Vector2 { x: area.left + self.padding.0, y: area.top + self.padding.1 };
        s.draw_text_layout(at, &self.layout, &s.create_solid_brush(ColorF::WHITE)?);
        Ok(())
    }
}

/// `image` holds the pixels of `monitor`, and `text` is how much larger the person wants text. `hint` comes with its
/// place on the desktop.
pub fn paint(
    s: &DrawingSession<'_>,
    scene: &Scene,
    image: &ID2D1Bitmap1,
    monitor: &PxRect,
    scale: f32,
    text: f32,
    hint: &(Tag, PxRect),
) -> Result<()> {
    use_grey_text(s);
    s.set_transform(&Matrix3x2::translation(-monitor.left as f32, -monitor.top as f32));
    draw_bitmap(s, image, &Rect::from(*monitor), D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR);

    let dim = s.create_solid_brush(DIM)?;
    for area in around(&scene.bright, monitor) {
        s.fill_rect(&canvas_rect(&Rect::from(area)), &dim);
    }
    if !scene.bright.is_empty() {
        paint_outline(s, &scene.bright, monitor, scale)?;
    }
    if scene.hint {
        hint.0.paint(s, &hint.1)?;
    }
    if let Some(center) = scene.magnifier {
        let area = magnifier_area(center, &scene.bright, monitor, scale);
        let to = Rect::from(area);
        let pixel = to.width() / MAGNIFIED as f32;
        s.fill_rect(&canvas_rect(&to), &s.create_solid_brush(ColorF::BLACK)?);
        let part = PxRect::new(center.x, center.y, center.x + 1, center.y + 1).inflate(MAGNIFIED / 2);
        // Direct2D would stretch what is left of a part that reaches over the edge of the image.
        if let Some(seen) = part.intersect(monitor) {
            let at = |x: i32, y: i32| {
                Point::new(to.left + (x - part.left) as f32 * pixel, to.top + (y - part.top) as f32 * pixel)
            };
            let to = Rect::from_corners(at(seen.left, seen.top), at(seen.right, seen.bottom));
            let seen = Rect::from(seen.offset(-monitor.left, -monitor.top));
            draw_part(s, image, Some(&seen), &to, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR);
        }
        let middle = Rect::around(to.center(), pixel, pixel);
        let (line, edge) = (s.create_solid_brush(color(LINE))?, s.create_solid_brush(LINE_EDGE)?);
        // Lies on whole pixels, just outside the one in the middle.
        let around_middle = canvas_rect(&middle.inflate(1.5 * scale));
        s.draw_rect(&around_middle, &edge, scale * 3.0);
        s.draw_rect(&around_middle, &line, scale);
        s.draw_rect(&canvas_rect(&to.inflate(scale)), &edge, scale * 4.0);
        s.draw_rect(&canvas_rect(&to.inflate(scale)), &line, scale * 2.0);
    }
    if let Some(label) = &scene.label {
        let tag = Tag::label(label, scale * text);
        tag.paint(s, &label_area(&scene.bright, tag.size, monitor, scale))?;
    }
    Ok(())
}

/// A line just outside the bright part, or just inside it along the edges of the monitor.
fn paint_outline(s: &DrawingSession<'_>, bright: &PxRect, monitor: &PxRect, scale: f32) -> Result<()> {
    let (inner, wide) = (Rect::from(*bright), 2.0 * scale);
    let all = Rect::from(*monitor);
    let at = inner.inflate(wide);
    let at = Rect {
        left: at.left.max(all.left + wide),
        top: at.top.max(all.top + wide),
        right: at.right.min(all.right - wide),
        bottom: at.bottom.min(all.bottom - wide),
    };
    s.draw_rect(&canvas_rect(&at), &s.create_solid_brush(LINE_EDGE)?, wide + 2.0 * scale);
    s.draw_rect(&canvas_rect(&at), &s.create_solid_brush(color(LINE))?, wide);
    Ok(())
}

/// The four areas of `all` next to `hole`.
fn around(hole: &PxRect, all: &PxRect) -> Vec<PxRect> {
    if hole.is_empty() {
        return vec![*all];
    }
    let areas = [
        PxRect::new(all.left, all.top, all.right, hole.top),
        PxRect::new(all.left, hole.bottom, all.right, all.bottom),
        PxRect::new(all.left, hole.top, hole.left, hole.bottom),
        PxRect::new(hole.right, hole.top, all.right, hole.bottom),
    ];
    areas.into_iter().filter(|a| !a.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{Renderer, upload_opaque};
    use cap_core::geometry::PxPoint;

    #[test]
    fn the_magnifier_shows_the_pixel_under_the_pointer_at_every_edge() {
        let monitor = PxRect::new(-200, 50, 200, 350);
        let (width, height) = (monitor.width() as u32, monitor.height() as u32);
        let color = |p: PxPoint| {
            let (x, y) = (p.x - monitor.left, p.y - monitor.top);
            [x as u8, y as u8, (x / 256 + 1) as u8, 255]
        };
        let places =
            (monitor.top..monitor.bottom).flat_map(|y| (monitor.left..monitor.right).map(move |x| PxPoint::new(x, y)));
        let pixels: Vec<u8> = places.flat_map(color).collect();
        let renderer = Renderer::new().unwrap();
        let hint = (Tag::hint("", 1.0, 100), PxRect::default());
        for pointer in [(-200, 50), (199, 50), (-200, 349), (199, 349), (-197, 200), (0, 200)] {
            let pointer = PxPoint::new(pointer.0, pointer.1);
            let bright = PxRect::spanning(pointer, pointer);
            let scene = Scene { bright, label: None, magnifier: Some(pointer), hint: false };
            let target = renderer.device().create_render_target(width, height).unwrap();
            let draw = |s: &DrawingSession<'_>| {
                let image = upload_opaque(s, &pixels, width, height)?;
                paint(s, &scene, &image, &monitor, 1.0, 1.0, &hint)
            };
            target.draw(draw).unwrap();
            let drawn = target.read_pixels().unwrap();
            let area = magnifier_area(pointer, &bright, &monitor, 1.0);
            let cell = area.width() / MAGNIFIED;
            for (column, row) in (0..MAGNIFIED).flat_map(|row| (0..MAGNIFIED).map(move |column| (column, row))) {
                let (x, y) = (area.left + column * cell + cell / 2, area.top + row * cell + cell / 2);
                let at = ((y - monitor.top) * monitor.width() + x - monitor.left) as usize;
                let shown = PxPoint::new(pointer.x + column - MAGNIFIED / 2, pointer.y + row - MAGNIFIED / 2);
                let expected = if monitor.contains(shown) { color(shown) } else { [0, 0, 0, 255] };
                assert_eq!(drawn.as_chunks::<4>().0[at], expected, "{shown:?} around {pointer:?}");
            }
            // An edge of one pixel lies between the line and the cell in the middle.
            let (x, y) = (area.left + MAGNIFIED / 2 * cell - 2, area.top + area.height() / 2);
            let at = ((y - monitor.top) * monitor.width() + x - monitor.left) as usize;
            assert_eq!(drawn.as_chunks::<4>().0[at], [LINE.2, LINE.1, LINE.0, 255], "around {pointer:?}");
        }
    }

    #[test]
    fn a_hint_grows_with_the_text_until_the_monitor_is_full() {
        let width = |scale, widest| Tag::hint("Drag an area or click a window.", scale, widest).size.0;
        assert!(width(2.0, 5000) > width(1.0, 5000) * 3 / 2);
        for widest in [150, 400] {
            let shown = width(4.5, widest);
            assert!((widest - 3..=widest + 1).contains(&shown), "{shown} of {widest}");
        }
    }
}
