//! Paints the image with its marks, and everything around them that does not end up in a file.
//!
//! The picture is handed to Slint in square tiles. Only tiles that changed are replaced, so drawing stays smooth on
//! large screens.

use std::rc::Rc;

use cap_core::{
    document::{Document, Mark, Shape},
    editor::Editor,
    geometry::{Point, PxRect, Rect},
    hit_test::Edge,
    numbering::Label,
    style::{BADGE_RING, TEXT_PADDING_RATIO},
    view::View,
};
use slint::{Image, Model, SharedPixelBuffer, VecModel};
use windows::{
    Win32::Graphics::{
        Direct2D::{
            self as d2,
            Common::{
                D2D_POINT_2U, D2D_RECT_F, D2D_RECT_U, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
            },
        },
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
    core::Interface,
};
use windows_canvas::{ColorF, DrawingSession, Ellipse, RenderTarget, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::render::{MarkText, Renderer, canvas_rect, color, draw_part, parts, upload};

/// Width and height of a tile in physical pixels.
pub const TILE: i32 = 256;

const GHOST_OPACITY: f32 = 0.6;
/// Sizes in logical pixels.
const HANDLE: f32 = 5.0;
const LINE: f32 = 1.5;
/// How far anything around a selection reaches.
const REACH: f32 = HANDLE + 2.0;

const ACCENT: ColorF = ColorF::rgb(0.0, 0x5F as f32 / 255.0, 0xB8 as f32 / 255.0);
const WHITE: ColorF = ColorF::rgb(1.0, 1.0, 1.0);
const SHADE: ColorF = ColorF { r: 0.0, g: 0.0, b: 0.0, a: 0.5 };

/// Where the person is typing, in bytes of the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caret {
    pub at: usize,
    /// The other end of the selection.
    pub anchor: usize,
    pub visible: bool,
}

/// What the canvas shows besides the document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extras {
    /// The badge that a click would place, and whether the button is down already.
    pub ghost: Option<(Label, bool)>,
    pub handles: Vec<Point>,
    pub outline: Option<Rect>,
    pub crop: Option<PxRect>,
    pub typing: Option<(Mark, Caret)>,
    pub dark: bool,
}

impl Extras {
    pub fn of(editor: &Editor, caret: Caret, dark: bool) -> Self {
        let typing = editor.typing().cloned();
        Self {
            ghost: editor.ghost().map(|g| (g, editor.is_placing())),
            handles: editor.selection_handles(),
            // The box that is being typed in shows a caret, so it needs no outline.
            outline: if typing.is_some() { None } else { editor.selection_outline(&MarkText) },
            crop: editor.crop_frame(),
            typing: typing.map(|mark| (mark, caret)),
            dark,
        }
    }

    /// The areas on the canvas that these cover.
    fn bounds(&self, doc: &Document, view: &View, unit: f32) -> Vec<Rect> {
        let ghost = self.ghost.iter().map(|(label, _)| {
            view.rect_to_canvas(&cap_core::document::badge_rect(label, doc.scale).inflate(BADGE_RING * doc.scale + 1.0))
        });
        let handles = self.handles.iter().map(|p| {
            let p = view.to_canvas(*p);
            Rect { left: p.x, top: p.y, right: p.x, bottom: p.y }.inflate(REACH * unit)
        });
        let outline = self.outline.iter().map(|r| view.rect_to_canvas(r).inflate(REACH * unit));
        let typing = self.typing.iter().filter_map(|(mark, _)| mark.text_box(doc.scale, &MarkText));
        ghost.chain(handles).chain(outline).chain(typing.map(|r| view.rect_to_canvas(&r).inflate(1.0))).collect()
    }
}

/// What the tiles show at the moment.
struct Painted {
    doc: Document,
    view: View,
    extras: Extras,
}

pub struct Canvas {
    /// The renderer whose graphics device holds everything below.
    renderer: u64,
    size: (i32, i32),
    /// Physical pixels per logical pixel.
    unit: f32,
    target: RenderTarget,
    /// Memory that both Direct2D and this program can read.
    readable: d2::ID2D1Bitmap1,
    /// The image, in parts that Direct2D can hold.
    image: Vec<(PxRect, d2::ID2D1Bitmap1)>,
    /// The visible part of the image at a zoom below 1. Scaling it well takes too long for every frame.
    reduced: Option<Reduced>,
    tiles: Rc<VecModel<Image>>,
    painted: Option<Painted>,
}

struct Reduced {
    area: PxRect,
    size: (u32, u32),
    picture: d2::ID2D1Bitmap1,
}

impl Canvas {
    pub fn new(renderer: &Renderer, doc: &Document, size: (i32, i32), unit: f32) -> Result<Self> {
        let size = (size.0.max(1), size.1.max(1));
        let target = renderer.device().create_render_target(size.0 as u32, size.1 as u32)?;
        let mut image = Vec::new();
        let mut readable = None;
        target.draw(|s| {
            for part in parts(&doc.image.bounds()) {
                image.push((part, upload(s, &doc.image, &part)?));
            }
            readable = Some(readable_bitmap(s, size)?);
            Ok(())
        })?;
        let readable = readable.expect("drawing ran");
        let tiles = Rc::new(VecModel::from(vec![Image::default(); tile_count(size)]));
        Ok(Self { renderer: renderer.id(), size, unit, target, readable, image, reduced: None, tiles, painted: None })
    }

    /// The tiles, row by row.
    pub fn tiles(&self) -> Rc<VecModel<Image>> {
        self.tiles.clone()
    }

    pub fn columns(&self) -> i32 {
        self.size.0.div_euclid(TILE) + i32::from(self.size.0 % TILE != 0)
    }

    /// Changes the size, for example when the window does. `paint` has to follow.
    pub fn resize(&mut self, renderer: &Renderer, size: (i32, i32), unit: f32) -> Result<()> {
        let size = (size.0.max(1), size.1.max(1));
        if size != self.size {
            self.target = renderer.device().create_render_target(size.0 as u32, size.1 as u32)?;
            let mut readable = None;
            self.target.draw(|s| {
                readable = Some(readable_bitmap(s, size)?);
                Ok(())
            })?;
            self.readable = readable.expect("drawing ran");
            self.size = size;
            self.tiles = Rc::new(VecModel::from(vec![Image::default(); tile_count(size)]));
        }
        self.unit = unit;
        self.painted = None;
        Ok(())
    }

    /// Brings the tiles up to date.
    pub fn paint(&mut self, renderer: &Renderer, doc: &Document, view: &View, extras: Extras) -> Result<()> {
        if self.renderer != renderer.id() {
            let tiles = self.tiles.clone();
            *self = Self { tiles, ..Self::new(renderer, doc, self.size, self.unit)? };
        }
        let all = PxRect::new(0, 0, self.size.0, self.size.1);
        let changed = self.painted.as_ref().map_or(Some(all), |p| self.changed(p, doc, view, &extras));
        if let Some(area) = changed.and_then(|c| c.intersect(&all)) {
            // Whole tiles, because a tile is only ever replaced as a whole.
            let area = PxRect::new(
                area.left.div_euclid(TILE) * TILE,
                area.top.div_euclid(TILE) * TILE,
                (area.right + TILE - 1).div_euclid(TILE) * TILE,
                (area.bottom + TILE - 1).div_euclid(TILE) * TILE,
            );
            let area = area.intersect(&all).expect("the area touches the canvas");
            if view.zoom() < 1.0 {
                self.reduce(renderer, doc, view)?;
            }
            self.draw(renderer, doc, view, &extras, &area)?;
            self.read(&area)?;
        }
        self.painted = Some(Painted { doc: doc.clone(), view: *view, extras });
        Ok(())
    }

    /// The area that looks different from what is on the tiles.
    fn changed(&self, before: &Painted, doc: &Document, view: &View, extras: &Extras) -> Option<PxRect> {
        let all = PxRect::new(0, 0, self.size.0, self.size.1);
        if before.view != *view || before.extras.crop != extras.crop || before.extras.dark != extras.dark {
            return Some(all);
        }
        let Some(damage) = doc.damage_since(&before.doc, &MarkText) else { return Some(all) };
        let mut areas: Vec<Rect> = damage.iter().map(|r| view.rect_to_canvas(r)).collect();
        if before.extras != *extras {
            areas.extend(before.extras.bounds(&before.doc, view, self.unit));
            areas.extend(extras.bounds(doc, view, self.unit));
        }
        let covering = |r: Rect| {
            let r = r.inflate(1.0);
            PxRect::new(r.left.floor() as i32, r.top.floor() as i32, r.right.ceil() as i32, r.bottom.ceil() as i32)
        };
        areas.into_iter().map(covering).reduce(|a, b| a.union(&b))
    }

    /// Prepares the image for a zoom below 1.
    fn reduce(&mut self, renderer: &Renderer, doc: &Document, view: &View) -> Result<()> {
        let on_canvas = view.image_on_canvas();
        let size = (on_canvas.width().round().max(1.0) as u32, on_canvas.height().round().max(1.0) as u32);
        if self.reduced.as_ref().is_some_and(|r| r.area == doc.crop && r.size == size) {
            return Ok(());
        }
        let target = renderer.device().create_render_target(size.0, size.1)?;
        let zoom = view.zoom();
        let mut picture = None;
        target.draw(|s| {
            s.clear(ColorF::TRANSPARENT);
            let at = Matrix3x2::translation(-doc.crop.left as f32, -doc.crop.top as f32) * Matrix3x2::scale(zoom, zoom);
            s.set_transform(&at);
            for (part, bitmap) in &self.image {
                draw_part(s, bitmap, None, &Rect::from(*part), d2::D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC);
            }
            let context: &d2::ID2D1DeviceContext = s.as_interface();
            // SAFETY: the session draws to a bitmap, which outlives the target that made it.
            picture = Some(unsafe { context.GetTarget() }?.cast()?);
            Ok(())
        })?;
        self.reduced = picture.map(|picture| Reduced { area: doc.crop, size, picture });
        Ok(())
    }

    fn draw(&self, renderer: &Renderer, doc: &Document, view: &View, extras: &Extras, area: &PxRect) -> Result<()> {
        let mut result = Ok(());
        self.target.draw(|s| {
            s.with_clip(&canvas_rect(&Rect::from(*area)), || {
                result = self.draw_area(s, renderer, doc, view, extras, area);
            });
            Ok(())
        })?;
        result
    }

    fn draw_area(
        &self,
        s: &DrawingSession<'_>,
        renderer: &Renderer,
        doc: &Document,
        view: &View,
        extras: &Extras,
        area: &PxRect,
    ) -> Result<()> {
        let (background, border) = if extras.dark {
            (ColorF::rgb(0.094, 0.094, 0.094), ColorF { r: 1.0, g: 1.0, b: 1.0, a: 0.16 })
        } else {
            (ColorF::rgb(0.902, 0.902, 0.902), ColorF { r: 0.0, g: 0.0, b: 0.0, a: 0.16 })
        };
        s.clear(background);
        let image = view.image_on_canvas();
        // Keeps a white screenshot apart from the canvas.
        s.draw_rect(&canvas_rect(&image.inflate(0.5)), &s.create_solid_brush(border)?, 1.0);

        let mut result = Ok(());
        s.with_clip(&canvas_rect(&image), || {
            result = self.draw_image(s, renderer, doc, view, extras, area);
            s.set_transform(&Matrix3x2::identity());
        });
        result?;
        self.draw_selection(s, view, extras)?;
        if let Some(frame) = extras.crop {
            self.draw_crop_frame(s, &image, &view.rect_to_canvas(&Rect::from(frame)))?;
        }
        Ok(())
    }

    /// Draws what lies on the image itself.
    fn draw_image(
        &self,
        s: &DrawingSession<'_>,
        renderer: &Renderer,
        doc: &Document,
        view: &View,
        extras: &Extras,
        area: &PxRect,
    ) -> Result<()> {
        let zoom = view.zoom();
        let nearest = d2::D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR;
        match &self.reduced {
            Some(Reduced { size, picture, .. }) if zoom < 1.0 => {
                let Rect { left, top, .. } = view.image_on_canvas();
                let to = Rect { left, top, right: left + size.0 as f32, bottom: top + size.1 as f32 };
                draw_part(s, picture, None, &to, nearest);
            }
            _ => {
                for (part, bitmap) in &self.image {
                    draw_part(s, bitmap, None, &view.rect_to_canvas(&Rect::from(*part)), nearest);
                }
            }
        }
        let origin = view.to_canvas(Point::new(0.0, 0.0));
        s.set_transform(&(Matrix3x2::scale(zoom, zoom) * Matrix3x2::translation(origin.x, origin.y)));
        let corner = |x: i32, y: i32| view.to_image(Point::new(x as f32, y as f32));
        let visible = Rect::from_corners(corner(area.left, area.top), corner(area.right, area.bottom));
        renderer.paint_marks(s, doc, &visible.inflate(1.0 / zoom))?;
        if let Some((mark, caret)) = &extras.typing {
            draw_caret(s, mark, caret, doc.scale, LINE * self.unit / zoom)?;
        }
        if let Some((ghost, is_placing)) = &extras.ghost {
            let opacity = if *is_placing { 1.0 } else { GHOST_OPACITY };
            with_opacity(s, opacity, || renderer.paint_badge(s, ghost, doc.scale))?;
        }
        Ok(())
    }

    fn draw_selection(&self, s: &DrawingSession<'_>, view: &View, extras: &Extras) -> Result<()> {
        let (accent, white) = (s.create_solid_brush(ACCENT)?, s.create_solid_brush(WHITE)?);
        let line = LINE * self.unit;
        if let Some(outline) = &extras.outline {
            let around = view.rect_to_canvas(outline).inflate(3.0 * self.unit);
            s.draw_rect(&canvas_rect(&around), &white, line * 2.0);
            s.draw_rect(&canvas_rect(&around), &accent, line);
        }
        for handle in &extras.handles {
            draw_handle(s, view.to_canvas(*handle), self.unit, &white, &accent);
        }
        Ok(())
    }

    fn draw_crop_frame(&self, s: &DrawingSession<'_>, image: &Rect, frame: &Rect) -> Result<()> {
        let (shade, accent, white) =
            (s.create_solid_brush(SHADE)?, s.create_solid_brush(ACCENT)?, s.create_solid_brush(WHITE)?);
        let outside = [
            Rect { bottom: frame.top, ..*image },
            Rect { top: frame.bottom, ..*image },
            Rect { top: frame.top, bottom: frame.bottom, left: image.left, right: frame.left },
            Rect { top: frame.top, bottom: frame.bottom, left: frame.right, right: image.right },
        ];
        for r in outside.iter().filter(|r| r.width() > 0.0 && r.height() > 0.0) {
            s.fill_rect(&canvas_rect(r), &shade);
        }
        let line = LINE * self.unit;
        s.draw_rect(&canvas_rect(frame), &white, line * 2.0);
        s.draw_rect(&canvas_rect(frame), &accent, line);
        for edge in Edge::ALL {
            draw_handle(s, edge.position(frame), self.unit, &white, &accent);
        }
        Ok(())
    }

    /// Copies an area of whole tiles to the images that Slint shows.
    fn read(&self, area: &PxRect) -> Result<()> {
        let (left, top, right, bottom) = (area.left as u32, area.top as u32, area.right as u32, area.bottom as u32);
        let mut copied = Ok(());
        self.target.draw(|s| {
            let context: &d2::ID2D1DeviceContext = s.as_interface();
            // SAFETY: both bitmaps have the size of the canvas, and the area lies inside it.
            copied = unsafe {
                context.GetTarget().and_then(|target| target.cast::<d2::ID2D1Bitmap>()).and_then(|target| {
                    let from = D2D_RECT_U { left, top, right, bottom };
                    self.readable.CopyFromBitmap(Some(&D2D_POINT_2U { x: left, y: top }), &target, Some(&from))
                })
            };
            Ok(())
        })?;
        copied?;
        // SAFETY: the bitmap was made for reading. The mapping ends after the last use of `pixels`.
        unsafe {
            let map = self.readable.Map(d2::D2D1_MAP_OPTIONS_READ)?;
            let pitch = map.pitch as usize;
            let pixels = std::slice::from_raw_parts(map.bits, pitch * self.size.1 as usize);
            for row in area.top / TILE..(area.bottom + TILE - 1) / TILE {
                for column in area.left / TILE..(area.right + TILE - 1) / TILE {
                    let tile = self.tile(pixels, pitch, column, row);
                    self.tiles.set_row_data((row * self.columns() + column) as usize, tile);
                }
            }
            self.readable.Unmap()
        }
    }

    fn tile(&self, pixels: &[u8], pitch: usize, column: i32, row: i32) -> Image {
        let side = TILE as usize;
        let mut buffer = SharedPixelBuffer::<slint::Rgba8Pixel>::new(TILE as u32, TILE as u32);
        let (x, y) = (column as usize * side, row as usize * side);
        let width = side.min(self.size.0 as usize - x);
        let lines = buffer.make_mut_bytes().chunks_exact_mut(side * 4);
        for (line, to) in lines.enumerate().take(self.size.1 as usize - y) {
            let from = &pixels[(y + line) * pitch + x * 4..][..width * 4];
            for (to, from) in to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
                *to = [from[2], from[1], from[0], from[3]];
            }
        }
        Image::from_rgba8_premultiplied(buffer)
    }
}

fn tile_count(size: (i32, i32)) -> usize {
    ((size.0 + TILE - 1) / TILE * ((size.1 + TILE - 1) / TILE)) as usize
}

fn readable_bitmap(s: &DrawingSession<'_>, size: (i32, i32)) -> Result<d2::ID2D1Bitmap1> {
    let properties = d2::D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: d2::D2D1_BITMAP_OPTIONS_CPU_READ | d2::D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        ..Default::default()
    };
    let context: &d2::ID2D1DeviceContext = s.as_interface();
    // SAFETY: no pixels are passed, so there is nothing to outlive the call.
    unsafe { context.CreateBitmap(D2D_SIZE_U { width: size.0 as u32, height: size.1 as u32 }, None, 0, &properties) }
}

fn draw_handle(
    s: &DrawingSession<'_>,
    at: Point,
    unit: f32,
    white: &windows_canvas::Brush,
    accent: &windows_canvas::Brush,
) {
    let circle = |radius: f32| Ellipse::circle(Vector2 { x: at.x, y: at.y }, radius * unit);
    s.fill_ellipse(&circle(HANDLE), accent);
    s.fill_ellipse(&circle(HANDLE - LINE), white);
}

fn draw_caret(s: &DrawingSession<'_>, mark: &Mark, caret: &Caret, scale: f32, width: f32) -> Result<()> {
    let (Shape::Text { origin, text } | Shape::Bubble { origin, text, .. }) = &mark.shape else { return Ok(()) };
    let font = mark.size.font() * scale;
    let padding = font * TEXT_PADDING_RATIO;
    let layout = MarkText::layout(text, font);
    let on_boundary = |at: usize| text.floor_char_boundary(at.min(text.len()));
    let (at, anchor) = (on_boundary(caret.at), on_boundary(caret.anchor));
    let moved = |r: windows_canvas::Rect| Rect {
        left: r.left + origin.x + padding,
        top: r.top + origin.y + padding,
        right: r.right + origin.x + padding,
        bottom: r.bottom + origin.y + padding,
    };
    let ink = color(mark.color.ink());
    if at != anchor {
        let tint = s.create_solid_brush(ColorF { a: 0.35, ..ink })?;
        for r in layout.range_bounds(at.min(anchor)..at.max(anchor)) {
            s.fill_rect(&canvas_rect(&moved(r)), &tint);
        }
    } else if caret.visible {
        let r = moved(layout.caret_bounds(at, false));
        let r = Rect { left: r.left - width / 2.0, right: r.left + width / 2.0, ..r };
        s.fill_rect(&canvas_rect(&r), &s.create_solid_brush(ink)?);
    }
    Ok(())
}

/// Draws a group as if it were one picture, so that nothing shows through its layers.
fn with_opacity(s: &DrawingSession<'_>, opacity: f32, draw: impl FnOnce() -> Result<()>) -> Result<()> {
    if opacity >= 1.0 {
        return draw();
    }
    const FAR: f32 = 1e6;
    let layer = d2::D2D1_LAYER_PARAMETERS1 {
        contentBounds: D2D_RECT_F { left: -FAR, top: -FAR, right: FAR, bottom: FAR },
        maskAntialiasMode: d2::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2::identity(),
        opacity,
        ..Default::default()
    };
    let context: &d2::ID2D1DeviceContext = s.as_interface();
    // SAFETY: every push is followed by one pop, and the layer has no brush or mask to keep alive.
    unsafe { context.PushLayer(&layer, None) };
    let drawn = draw();
    // SAFETY: as above.
    unsafe { context.PopLayer() };
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use cap_core::{
        action::Tool,
        document::Bitmap,
        editor::Pointer,
        settings::Styles,
        style::{Color, Size},
    };
    use std::{sync::Arc, time::Duration};

    const SIZE: (i32, i32) = (900, 700);

    fn image(width: u32, height: u32) -> Document {
        let pixel = |x: u32, y: u32| [(x * 7) as u8, (y * 5) as u8, ((x ^ y) * 3) as u8, 255];
        let pixels = (0..height).flat_map(|y| (0..width).flat_map(move |x| pixel(x, y))).collect();
        Document::new(Arc::new(Bitmap::new(width, height, pixels).unwrap()), 1.0)
    }

    /// All tiles next to each other.
    fn picture(canvas: &Canvas) -> Vec<u8> {
        let columns = canvas.columns();
        let mut all = vec![0; (SIZE.0 * SIZE.1 * 4) as usize];
        for (index, tile) in canvas.tiles.iter().enumerate() {
            let (column, row) = (index as i32 % columns, index as i32 / columns);
            let tile = tile.to_rgba8_premultiplied().expect("every tile is painted");
            for y in 0..TILE.min(SIZE.1 - row * TILE) {
                let width = TILE.min(SIZE.0 - column * TILE) as usize * 4;
                let to = (((row * TILE + y) * SIZE.0 + column * TILE) * 4) as usize;
                let from = (y * TILE * 4) as usize;
                all[to..to + width].copy_from_slice(&tile.as_bytes()[from..from + width]);
            }
        }
        all
    }

    /// Plays a session and checks after every step that repainting parts gives the same as repainting everything.
    fn check(zoom: Option<f32>, image_size: (u32, u32)) {
        let renderer = Renderer::new().unwrap();
        let doc = image(image_size.0, image_size.1);
        let mut view = View::new(doc.crop, (SIZE.0 as f32, SIZE.1 as f32), 1.0);
        if let Some(zoom) = zoom {
            view.zoom_to(zoom, None);
        }
        let mut canvas = Canvas::new(&renderer, &doc, SIZE, 1.0).unwrap();
        let mut editor = Editor::new(doc.clone(), Styles::default());
        let mut clock = 0;
        let mut now = || {
            clock += 5;
            Duration::from_secs(clock)
        };
        let mut step = |editor: &Editor, name: &str| {
            let extras = Extras::of(editor, Caret { at: 2, anchor: 2, visible: true }, false);
            canvas.paint(&renderer, editor.view(), &view, extras.clone()).unwrap();
            let partial = picture(&canvas);
            let mut fresh = Canvas::new(&renderer, &doc, SIZE, 1.0).unwrap();
            fresh.paint(&renderer, editor.view(), &view, extras).unwrap();
            let difference = partial.iter().zip(picture(&fresh)).map(|(a, b)| a.abs_diff(b)).max().unwrap();
            assert!(difference <= 1, "{name}: off by {difference}");
        };
        let at =
            |x: f32, y: f32| Pointer { at: view.to_image(Point::new(x, y)), shift: false, unit: 1.0 / view.zoom() };

        step(&editor, "opening");
        editor.hovered(Some(at(300.0, 300.0)));
        step(&editor, "hovering");
        editor.hovered(Some(at(520.0, 260.0)));
        step(&editor, "hovering elsewhere");
        for n in 0..3 {
            editor.pressed(at(300.0 + 60.0 * n as f32, 330.0), &MarkText, now());
            step(&editor, "pressing a badge");
            editor.released(at(310.0 + 60.0 * n as f32, 330.0), &MarkText, now());
            step(&editor, "placing a badge");
        }
        for tool in [Tool::Arrow, Tool::Rectangle, Tool::Pen, Tool::Highlight, Tool::Obfuscate, Tool::Bubble] {
            editor.set_tool(tool, &MarkText, now());
            step(&editor, "choosing a tool");
            editor.pressed(at(260.0, 260.0), &MarkText, now());
            for n in 1..5 {
                editor.moved(at(260.0 + 70.0 * n as f32, 260.0 + 40.0 * n as f32), &MarkText);
                step(&editor, tool.name());
            }
            editor.released(at(540.0, 420.0), &MarkText, now());
            step(&editor, tool.name());
        }
        editor.set_text("Wide words\nin two lines", &MarkText);
        step(&editor, "typing");
        editor.set_text("Less", &MarkText);
        step(&editor, "typing less");
        editor.set_size(Size::Large, &MarkText, now());
        editor.set_color(Color::White, now());
        step(&editor, "changing the style");
        editor.finish_text(now());
        step(&editor, "ending the text");
        editor.set_tool(Tool::Select, &MarkText, now());
        editor.pressed(at(300.0, 330.0), &MarkText, now());
        editor.released(at(300.0, 330.0), &MarkText, now());
        step(&editor, "selecting a badge");
        editor.delete(now());
        step(&editor, "deleting a badge");
        for _ in 0..12 {
            editor.undo();
            step(&editor, "undo");
        }
        editor.redo();
        step(&editor, "redo");
        editor.set_tool(Tool::Crop, &MarkText, now());
        step(&editor, "cropping");
        editor.pressed(at(280.0, 290.0), &MarkText, now());
        editor.moved(at(500.0, 400.0), &MarkText);
        step(&editor, "dragging the frame");
    }

    #[test]
    fn partial_repaints_at_full_size() {
        check(None, (700, 500));
    }

    #[test]
    fn partial_repaints_when_the_image_is_reduced() {
        check(None, (2000, 1500));
    }

    #[test]
    fn partial_repaints_when_the_image_is_enlarged() {
        check(Some(3.0), (700, 500));
    }

    #[test]
    fn a_new_graphics_device_paints_the_same() {
        let doc = image(700, 500);
        let view = View::new(doc.crop, (SIZE.0 as f32, SIZE.1 as f32), 1.0);
        let (first, second) = (Renderer::new().unwrap(), Renderer::new().unwrap());
        let mut canvas = Canvas::new(&first, &doc, SIZE, 1.0).unwrap();
        canvas.paint(&first, &doc, &view, Extras::default()).unwrap();
        let before = picture(&canvas);
        let tiles = canvas.tiles();
        tiles.set_row_data(0, Image::default());
        canvas.paint(&second, &doc, &view, Extras::default()).unwrap();
        assert!(Rc::ptr_eq(&tiles, &canvas.tiles()), "the window shows these tiles");
        assert!(picture(&canvas) == before);
    }

    #[test]
    fn at_full_size_the_canvas_shows_the_exact_pixels() {
        let renderer = Renderer::new().unwrap();
        let doc = image(300, 200);
        let view = View::new(doc.crop, (SIZE.0 as f32, SIZE.1 as f32), 1.0);
        let mut canvas = Canvas::new(&renderer, &doc, SIZE, 1.0).unwrap();
        canvas.paint(&renderer, &doc, &view, Extras::default()).unwrap();
        let shown = picture(&canvas);
        let corner = view.image_on_canvas();
        for (x, y) in [(0, 0), (299, 199), (17, 150), (256, 31)] {
            let on_canvas = ((corner.top as i32 + y) * SIZE.0 + corner.left as i32 + x) as usize * 4;
            let in_image = (y * 300 + x) as usize * 4;
            let [b, g, r, _] = doc.image.pixels()[in_image..][..4] else { unreachable!() };
            assert_eq!(shown[on_canvas..][..3], [r, g, b], "at {x}, {y}");
        }
    }
}
