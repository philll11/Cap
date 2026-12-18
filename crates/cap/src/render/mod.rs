//! Draws a document with Direct2D. The canvas, the clipboard and saved files all use this code.
//!
//! Drawing happens on the processor (WARP), so every machine gives the same picture.

mod mosaic;
mod text;

use std::sync::atomic::{AtomicU64, Ordering};

use cap_core::{
    document::{Bitmap, Document, Mark, Shape, badge_rect, outline},
    geometry::{Point, PxRect, Rect},
    numbering::Label,
    style::{
        ARROW_HEAD_LENGTH, ARROW_HEAD_WIDTH, BADGE_FONT_RATIO, BADGE_RING, BUBBLE_TAIL_RATIO, CORNER_RADIUS, Color,
        Rgb, TEXT_PADDING_RATIO,
    },
};
use windows::{
    Win32::Graphics::{
        Direct2D::{
            self as d2,
            Common::{
                D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE, D2D1_ALPHA_MODE_IGNORE, D2D1_ALPHA_MODE_PREMULTIPLIED,
                D2D1_PIXEL_FORMAT,
            },
        },
        Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice3},
    },
    core::Interface,
};
use windows_canvas::{
    Brush, CapStyle, ColorF, DrawingSession, Ellipse, GpuDevice, LineJoin, Path, PathBuilder, Result, RoundedRect,
    StrokeStyle, StrokeStyleBuilder,
};
use windows_numerics::{Matrix3x2, Vector2};

pub use text::MarkText;

/// The largest side of a Direct2D bitmap. Larger images are drawn in parts.
const MOST_SIDE: i32 = 16_384;

pub struct Renderer {
    /// Differs for every renderer. What one of them made is of no use to another.
    id: u64,
    device: GpuDevice,
    round: StrokeStyle,
}

impl Renderer {
    pub fn new() -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let device = GpuDevice::new_warp()?;
        let style = StrokeStyleBuilder::new().caps(CapStyle::Round).line_join(LineJoin::Round);
        let round = device.create_stroke_style(&style)?;
        Ok(Self { id: NEXT.fetch_add(1, Ordering::Relaxed), device, round })
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn device(&self) -> &GpuDevice {
        &self.device
    }

    /// Gives back the memory of earlier drawings, which the graphics device would keep until the next one.
    ///
    /// For when the program goes idle, because the next drawing takes a little longer.
    pub fn trim(&self) {
        if let Ok(device) = self.device.d3d_device().cast::<IDXGIDevice3>() {
            // SAFETY: a plain call. It does not touch anything that is still in use.
            unsafe { device.Trim() };
        }
    }

    /// The finished image: cropped, with its marks, at the chosen size.
    pub fn export(&self, doc: &Document) -> Result<Bitmap> {
        let crop = doc.crop;
        let (width, height) = (crop.width() as u32, crop.height() as u32);
        let mut pixels = Vec::new();
        for part in parts(&crop) {
            let drawn = self.draw(&part, |s| {
                let source = upload(s, &doc.image, &part)?;
                draw_bitmap(s, &source, &Rect::from(part), d2::D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR);
                self.paint_marks(s, doc, &Rect::from(part))
            })?;
            place(&mut pixels, &crop, &part, drawn);
        }
        let full = Bitmap::new(width, height, pixels).expect("the parts cover the crop");
        let size = doc.output_size();
        if size == (width, height) { Ok(full) } else { self.resized(&full, size) }
    }

    /// Scales a finished image with a filter that keeps text readable.
    pub fn resized(&self, image: &Bitmap, (width, height): (u32, u32)) -> Result<Bitmap> {
        let target = self.device.create_render_target(width, height)?;
        target.draw(|s| {
            s.clear(ColorF::TRANSPARENT);
            let (sx, sy) = (width as f32 / image.width() as f32, height as f32 / image.height() as f32);
            for part in parts(&image.bounds()) {
                let source = upload(s, image, &part)?;
                let r = Rect::from(part);
                let to = Rect { left: r.left * sx, top: r.top * sy, right: r.right * sx, bottom: r.bottom * sy };
                draw_bitmap(s, &source, &to, d2::D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC);
            }
            Ok(())
        })?;
        Ok(Bitmap::new(width, height, target.read_pixels()?).expect("the target has the requested size"))
    }

    /// Runs `paint` in image coordinates and returns the pixels of `area`.
    fn draw(&self, area: &PxRect, paint: impl FnOnce(&DrawingSession<'_>) -> Result<()>) -> Result<Vec<u8>> {
        let target = self.device.create_render_target(area.width() as u32, area.height() as u32)?;
        target.draw(|s| {
            s.clear(ColorF::TRANSPARENT);
            s.set_transform(&Matrix3x2::translation(-area.left as f32, -area.top as f32));
            paint(s)
        })?;
        target.read_pixels()
    }

    /// Paints the marks that touch `visible`, in image coordinates under the session's transform.
    pub fn paint_marks(&self, s: &DrawingSession<'_>, doc: &Document, visible: &Rect) -> Result<()> {
        use_grey_text(s);
        for mark in doc.painted_marks() {
            if mark.painted_bounds(doc.scale, &MarkText).overlaps(visible) {
                self.paint_mark(s, doc, mark)?;
            }
        }
        for label in doc.numbers.labels() {
            if badge_rect(&label, doc.scale).inflate(BADGE_RING * doc.scale + 1.0).overlaps(visible) {
                self.paint_badge(s, &label, doc.scale)?;
            }
        }
        Ok(())
    }

    fn paint_mark(&self, s: &DrawingSession<'_>, doc: &Document, mark: &Mark) -> Result<()> {
        let scale = doc.scale;
        let fill = s.create_solid_brush(color(mark.color.fill()))?;
        let (stroke, width) = (mark.size.stroke() * scale, mark.size.outline() * scale);
        match &mark.shape {
            Shape::Arrow { from, to } => self.paint_arrow(s, *from, *to, stroke, &fill)?,
            Shape::Line { from, to } => s.draw_line_styled(v(*from), v(*to), &fill, stroke, &self.round),
            Shape::Rectangle(r) => {
                s.draw_rounded_rect(&rounded(&outline(r, width), CORNER_RADIUS * scale), &fill, width);
            }
            Shape::Ellipse(r) => {
                let line = outline(r, width);
                let ellipse = Ellipse::new(v(line.center()), line.width() / 2.0, line.height() / 2.0);
                s.draw_ellipse(&ellipse, &fill, width);
            }
            Shape::Pen(points) => {
                if let Some(path) = self.smooth_path(points)? {
                    s.draw_path_styled(&path, &fill, stroke, &self.round);
                }
            }
            Shape::Text { origin, text } => self.paint_text(s, mark, *origin, text, None, scale, &fill)?,
            Shape::Bubble { tip, origin, text } => {
                self.paint_text(s, mark, *origin, text, Some(*tip), scale, &fill)?;
            }
            Shape::Highlight(r) => paint_highlight(s, doc, r, mark.color)?,
            Shape::Obfuscate { area, seed } => paint_mosaic(s, doc, area, *seed)?,
        }
        Ok(())
    }

    fn paint_arrow(&self, s: &DrawingSession<'_>, from: Point, to: Point, stroke: f32, fill: &Brush) -> Result<()> {
        let length = from.distance(to).max(0.01);
        let along = Vector2 { x: (to.x - from.x) / length, y: (to.y - from.y) / length };
        let at = |back: f32, side: f32| Vector2 {
            x: to.x - along.x * back - along.y * side,
            y: to.y - along.y * back + along.x * side,
        };
        // The head's corners are rounded by a stroke, which the head is made smaller for.
        let rounding = stroke * 0.3;
        let (head, half) = (stroke * ARROW_HEAD_LENGTH, stroke * ARROW_HEAD_WIDTH / 2.0);
        if length > head * 0.7 {
            s.draw_line_styled(v(from), at(head * 0.7, 0.0), fill, stroke, &self.round);
        }
        let corners = [at(rounding, 0.0), at(head - rounding, half - rounding), at(head - rounding, rounding - half)];
        let path = PathBuilder::new(&self.device)?.polygon(corners)?;
        s.fill_path(&path, fill);
        s.draw_path_styled(&path, fill, rounding * 2.0, &self.round);
        Ok(())
    }

    /// Joins the middles of neighbouring points with curves, which takes the corners out of a hand-drawn line.
    fn smooth_path(&self, points: &[Point]) -> Result<Option<Path>> {
        let [first, rest @ ..] = points else { return Ok(None) };
        let Some(last) = rest.last() else { return Ok(None) };
        let towards = |a: Point, b: Point, t: f32| Vector2 { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
        let mut figure = PathBuilder::new(&self.device)?.begin_hollow(v(*first));
        let mut start = *first;
        for pair in rest.windows(2) {
            let (corner, next) = (pair[0], pair[1]);
            let end = towards(corner, next, 0.5);
            let end_point = Point::new(end.x, end.y);
            figure = figure.bezier_to(towards(start, corner, 2.0 / 3.0), towards(end_point, corner, 2.0 / 3.0), end);
            start = end_point;
        }
        Ok(Some(figure.line_to(v(*last)).end_open().build()?))
    }

    #[expect(clippy::too_many_arguments, reason = "one call site per kind of text")]
    fn paint_text(
        &self,
        s: &DrawingSession<'_>,
        mark: &Mark,
        origin: Point,
        text: &str,
        tip: Option<Point>,
        scale: f32,
        fill: &Brush,
    ) -> Result<()> {
        let Some(area) = mark.text_box(scale, &MarkText) else { return Ok(()) };
        let font = mark.size.font() * scale;
        if let Some(tail) = tip.and_then(|tip| tail(&area, tip, font * BUBBLE_TAIL_RATIO, CORNER_RADIUS * scale)) {
            s.fill_path(&PathBuilder::new(&self.device)?.polygon(tail.map(v))?, fill);
        }
        s.fill_rounded_rect(&rounded(&area, CORNER_RADIUS * scale), fill);
        let ink = s.create_solid_brush(color(mark.color.ink()))?;
        let padding = font * TEXT_PADDING_RATIO;
        s.draw_text_layout(v(origin.offset(padding, padding)), &MarkText::layout(text, font), &ink);
        Ok(())
    }

    /// Paints a badge with its number.
    pub fn paint_badge(&self, s: &DrawingSession<'_>, label: &Label, scale: f32) -> Result<()> {
        let area = badge_rect(label, scale);
        let ring = area.inflate(BADGE_RING * scale);
        let ink = s.create_solid_brush(color(label.color.ink()))?;
        let fill = s.create_solid_brush(color(label.color.fill()))?;
        s.fill_rounded_rect(&rounded(&ring, ring.height() / 2.0), &ink);
        s.fill_rounded_rect(&rounded(&area, area.height() / 2.0), &fill);
        let font = label.size.badge_diameter() * scale * BADGE_FONT_RATIO;
        let (digits, middle) = MarkText::digits(label.number, font, area.width());
        s.draw_text_layout(Vector2 { x: area.left, y: label.center.y - middle }, &digits, &ink);
        Ok(())
    }
}

/// Keeps dark text readable on a light background, and light text on a dark one.
fn paint_highlight(s: &DrawingSession<'_>, doc: &Document, area: &Rect, tint: Color) -> Result<()> {
    let [b, g, r] = mosaic::average(&doc.image, &covering(area)).map(f32::from);
    let is_light = 0.2126 * r + 0.7152 * g + 0.0722 * b > 110.0;
    let Rgb(r, g, b) = if tint == Color::Yellow { Rgb(0xFF, 0xE6, 0x00) } else { tint.fill() };
    let (blend, towards, share) =
        if is_light { (d2::D2D1_PRIMITIVE_BLEND_MIN, 255.0, 0.35) } else { (d2::D2D1_PRIMITIVE_BLEND_MAX, 0.0, 0.55) };
    let mix = |c: u8| (f32::from(c) * (1.0 - share) + towards * share) / 255.0;
    let brush = s.create_solid_brush(ColorF::rgb(mix(r), mix(g), mix(b)))?;
    let context: &d2::ID2D1DeviceContext = s.as_interface();
    // SAFETY: the context belongs to the running session, and the blend mode is restored before the session goes on.
    unsafe { context.SetPrimitiveBlend(blend) };
    s.fill_rect(&canvas_rect(&Rect::from(covering(area))), &brush);
    // SAFETY: as above.
    unsafe { context.SetPrimitiveBlend(d2::D2D1_PRIMITIVE_BLEND_SOURCE_OVER) };
    Ok(())
}

fn paint_mosaic(s: &DrawingSession<'_>, doc: &Document, area: &Rect, seed: u32) -> Result<()> {
    // Whole pixels, so that no edge mixes with what is underneath.
    let Some(area) = covering(area).intersect(&doc.crop) else { return Ok(()) };
    let m = mosaic::mosaic(&doc.image, &area, doc.scale, seed);
    let blocks = bitmap(s, &m.pixels, m.columns, m.rows, D2D1_ALPHA_MODE_PREMULTIPLIED)?;
    let Rect { left, top, .. } = Rect::from(area);
    let all = Rect { left, top, right: left + m.columns as f32 * m.block, bottom: top + m.rows as f32 * m.block };
    s.with_clip(&canvas_rect(&Rect::from(area)), || {
        draw_bitmap(s, &blocks, &all, d2::D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR);
    });
    Ok(())
}

/// The three corners of a speech bubble's tail, or `None` when it points into the box.
fn tail(area: &Rect, tip: Point, width: f32, corner: f32) -> Option<[Point; 3]> {
    let beyond = |at: f32, low: f32, high: f32| (low - at).max(at - high);
    let (dx, dy) = (beyond(tip.x, area.left, area.right), beyond(tip.y, area.top, area.bottom));
    if dx.max(dy) <= 0.0 {
        return None;
    }
    // The tail starts on the side that faces the tip, between the rounded corners and a little inside the box.
    let base = |at: f32, low: f32, high: f32| {
        let half = (width / 2.0).min((high - low) / 2.0 - corner).max(1.0);
        let middle =
            at.clamp((low + corner + half).min((low + high) / 2.0), (high - corner - half).max((low + high) / 2.0));
        (middle - half, middle + half)
    };
    let inside = |at: f32, low: f32, high: f32| if at < low { low + 1.0 } else { high - 1.0 };
    Some(if dy >= dx {
        let (y, (a, b)) = (inside(tip.y, area.top, area.bottom), base(tip.x, area.left, area.right));
        [tip, Point::new(a, y), Point::new(b, y)]
    } else {
        let (x, (a, b)) = (inside(tip.x, area.left, area.right), base(tip.y, area.top, area.bottom));
        [tip, Point::new(x, a), Point::new(x, b)]
    })
}

/// ClearType's coloured edges are made for one screen, and an image can end up on any.
pub fn use_grey_text(s: &DrawingSession<'_>) {
    let context: &d2::ID2D1DeviceContext = s.as_interface();
    // SAFETY: the context belongs to the running session.
    unsafe { context.SetTextAntialiasMode(d2::D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE) };
}

pub fn draw_bitmap(s: &DrawingSession<'_>, from: &d2::ID2D1Bitmap1, to: &Rect, mode: d2::D2D1_INTERPOLATION_MODE) {
    draw_part(s, from, None, to, mode);
}

/// Draws `part` of a bitmap, or all of it, over `to`.
pub fn draw_part(
    s: &DrawingSession<'_>,
    from: &d2::ID2D1Bitmap1,
    part: Option<&Rect>,
    to: &Rect,
    mode: d2::D2D1_INTERPOLATION_MODE,
) {
    let plain = |r: &Rect| D2D_RECT_F { left: r.left, top: r.top, right: r.right, bottom: r.bottom };
    let (to, part) = (plain(to), part.map(plain));
    let context: &d2::ID2D1DeviceContext = s.as_interface();
    let part = part.as_ref().map(std::ptr::from_ref);
    // SAFETY: both objects belong to the same device, and the rectangles outlive the call.
    unsafe { context.DrawBitmap(from, Some(&to), 1.0, mode, part, None) };
}

/// Copies a part of an image to a Direct2D bitmap. Its sides may not be longer than `MOST_SIDE`.
pub fn upload(s: &DrawingSession<'_>, image: &Bitmap, part: &PxRect) -> Result<d2::ID2D1Bitmap1> {
    let (width, height) = (part.width() as u32, part.height() as u32);
    if *part == image.bounds() {
        return bitmap(s, image.pixels(), width, height, D2D1_ALPHA_MODE_PREMULTIPLIED);
    }
    let (row, stride) = (width as usize * 4, image.width() as usize * 4);
    let rows = image.pixels().chunks_exact(stride).skip(part.top as usize).take(height as usize);
    let pixels: Vec<u8> = rows.flat_map(|r| &r[part.left as usize * 4..][..row]).copied().collect();
    bitmap(s, &pixels, width, height, D2D1_ALPHA_MODE_PREMULTIPLIED)
}

/// Copies pixels without a meaningful alpha value, such as those of the screen.
pub fn upload_opaque(s: &DrawingSession<'_>, pixels: &[u8], width: u32, height: u32) -> Result<d2::ID2D1Bitmap1> {
    bitmap(s, pixels, width, height, D2D1_ALPHA_MODE_IGNORE)
}

fn bitmap(
    s: &DrawingSession<'_>,
    pixels: &[u8],
    width: u32,
    height: u32,
    alpha: D2D1_ALPHA_MODE,
) -> Result<d2::ID2D1Bitmap1> {
    assert_eq!(pixels.len(), width as usize * height as usize * 4);
    let properties = d2::D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha },
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    let context: &d2::ID2D1DeviceContext = s.as_interface();
    // SAFETY: `pixels` holds `height` rows of `width` pixels, checked above, and Direct2D copies them.
    unsafe { context.CreateBitmap(D2D_SIZE_U { width, height }, Some(pixels.as_ptr().cast()), width * 4, &properties) }
}

/// Splits an area into pieces that Direct2D can hold.
pub fn parts(area: &PxRect) -> impl Iterator<Item = PxRect> + use<> {
    let area = *area;
    let starts = |low: i32, high: i32| (low..high).step_by(MOST_SIDE as usize);
    starts(area.top, area.bottom).flat_map(move |top| {
        starts(area.left, area.right).map(move |left| {
            PxRect::new(left, top, (left + MOST_SIDE).min(area.right), (top + MOST_SIDE).min(area.bottom))
        })
    })
}

/// Puts the pixels of one part into the whole image.
fn place(whole: &mut Vec<u8>, area: &PxRect, part: &PxRect, pixels: Vec<u8>) {
    if part == area {
        *whole = pixels;
        return;
    }
    let (stride, row) = (area.width() as usize * 4, part.width() as usize * 4);
    whole.resize(stride * area.height() as usize, 0);
    let first = (part.top - area.top) as usize * stride + (part.left - area.left) as usize * 4;
    for (y, line) in pixels.chunks_exact(row).enumerate() {
        whole[first + y * stride..][..row].copy_from_slice(line);
    }
}

/// The whole pixels that an area touches.
fn covering(r: &Rect) -> PxRect {
    PxRect::new(r.left.floor() as i32, r.top.floor() as i32, r.right.ceil() as i32, r.bottom.ceil() as i32)
}

fn v(p: Point) -> Vector2 {
    Vector2 { x: p.x, y: p.y }
}

pub fn canvas_rect(r: &Rect) -> windows_canvas::Rect {
    windows_canvas::Rect::from_xywh(r.left, r.top, r.width(), r.height())
}

pub fn rounded(r: &Rect, radius: f32) -> RoundedRect {
    RoundedRect::uniform(canvas_rect(r), radius.min(r.width() / 2.0).min(r.height() / 2.0))
}

pub fn color(Rgb(r, g, b): Rgb) -> ColorF {
    ColorF::rgb(f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0)
}
