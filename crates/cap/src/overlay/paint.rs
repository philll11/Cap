//! Draws one monitor of the overlay.

use cap_core::{
    geometry::{PxRect, Rect},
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

    pub fn hint(text: &str, scale: f32) -> Self {
        Self::new(text, 14.0 * scale, FontWeight::NORMAL, (16.0 * scale, 10.0 * scale), 8.0 * scale)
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

/// `image` holds the pixels of `monitor`. `hint` comes with its place on the desktop.
pub fn paint(
    s: &DrawingSession<'_>,
    scene: &Scene,
    image: &ID2D1Bitmap1,
    monitor: &PxRect,
    scale: f32,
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
        let half = MAGNIFIED / 2;
        let (left, top) = (center.x - half - monitor.left, center.y - half - monitor.top);
        let part = Rect::from(PxRect::new(left, top, left + MAGNIFIED, top + MAGNIFIED));
        let to = Rect::from(area);
        s.fill_rect(&canvas_rect(&to), &s.create_solid_brush(ColorF::BLACK)?);
        draw_part(s, image, Some(&part), &to, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR);
        let pixel = to.width() / MAGNIFIED as f32;
        let middle = Rect::around(to.center(), pixel, pixel);
        let (line, edge) = (s.create_solid_brush(color(LINE))?, s.create_solid_brush(LINE_EDGE)?);
        s.draw_rect(&canvas_rect(&middle.inflate(scale)), &edge, scale * 3.0);
        s.draw_rect(&canvas_rect(&middle.inflate(scale)), &line, scale);
        s.draw_rect(&canvas_rect(&to.inflate(scale)), &edge, scale * 4.0);
        s.draw_rect(&canvas_rect(&to.inflate(scale)), &line, scale * 2.0);
    }
    if let Some(text) = &scene.label {
        let tag = Tag::label(text, scale);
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
