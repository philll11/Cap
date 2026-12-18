//! Compares every tool's drawing with a reference image.
//!
//! After a wanted change, run with `UPDATE_REFERENCES=1` and look at the new images before committing them.

use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use cap::{
    png,
    render::{MarkText, Renderer},
};
use cap_core::{
    action::Tool,
    document::{Bitmap, Document},
    editor::{Editor, Pointer},
    geometry::Point,
    settings::Styles,
    style::{Color, Rgb, Size},
};

/// The largest difference per channel, for rounding that differs between processors.
const TOLERANCE: u8 = 3;

/// A page with text-like stripes: light on the left, dark on the right.
fn page(width: u32, height: u32, scale: f32) -> Document {
    let unit = (4.0 * scale) as u32;
    let pixels = (0..width * height).flat_map(|i| {
        let (x, y) = (i % width, i / width);
        let is_line = y / unit % 4 == 1 && !(x / unit).is_multiple_of(7);
        let grey = match (x < width / 2, is_line) {
            (true, false) => 250,
            (true, true) => 90,
            (false, false) => 32,
            (false, true) => 190,
        };
        [grey, grey, grey, 255]
    });
    Document::new(Arc::new(Bitmap::new(width, height, pixels.collect()).unwrap()), scale)
}

struct Script {
    editor: Editor,
    scale: f32,
}

impl Script {
    fn new(doc: Document) -> Self {
        Self { scale: doc.scale, editor: Editor::new(doc, Styles::default()) }
    }

    fn style(&mut self, tool: Tool, color: Color, size: Size) -> &mut Self {
        // Clears the selection, which would otherwise take the new style.
        self.editor.set_tool(Tool::Select, &MarkText, Duration::ZERO);
        self.editor.set_tool(tool, &MarkText, Duration::ZERO);
        self.editor.set_color(color, Duration::ZERO);
        self.editor.set_size(size, &MarkText, Duration::ZERO);
        self
    }

    fn drag(&mut self, path: &[(f32, f32)]) -> &mut Self {
        let at = |&(x, y): &(f32, f32)| Pointer {
            at: Point::new(x * self.scale, y * self.scale),
            shift: false,
            unit: self.scale,
        };
        let points: Vec<Pointer> = path.iter().map(at).collect();
        let (first, last) = (points[0], points[points.len() - 1]);
        self.editor.pressed(first, &MarkText, Duration::ZERO);
        for p in &points {
            self.editor.moved(*p, &MarkText);
        }
        self.editor.released(last, &MarkText, Duration::ZERO);
        self
    }

    fn write(&mut self, text: &str) -> &mut Self {
        self.editor.set_text(text, &MarkText);
        self.editor.finish_text(Duration::ZERO);
        self
    }
}

fn every_tool(scale: f32) -> Document {
    let mut s = Script::new(page((640.0 * scale) as u32, (400.0 * scale) as u32, scale));
    for (i, (color, size)) in
        [(Color::Red, Size::Small), (Color::Blue, Size::Medium), (Color::Green, Size::Large)].into_iter().enumerate()
    {
        let y = i as f32 * 34.0;
        s.style(Tool::Arrow, color, size).drag(&[(20.0, 24.0 + y), (120.0, 14.0 + y)]);
        s.style(Tool::Line, color, size).drag(&[(140.0, 24.0 + y), (220.0, 14.0 + y)]);
        let x = i as f32 * 100.0;
        s.style(Tool::Rectangle, color, size).drag(&[(20.0 + x, 120.0), (90.0 + x, 160.0)]);
        s.style(Tool::Ellipse, color, size).drag(&[(340.0 + x, 120.0), (410.0 + x, 160.0)]);
        let wave: Vec<(f32, f32)> =
            (0..30).map(|t| (340.0 + x + t as f32 * 2.6, 60.0 + (t as f32 * 0.45).sin() * 24.0)).collect();
        s.style(Tool::Pen, color, size).drag(&wave);
    }
    s.style(Tool::Text, Color::Red, Size::Small).drag(&[(24.0, 190.0)]).write("Small text");
    s.style(Tool::Text, Color::Yellow, Size::Medium).drag(&[(150.0, 190.0)]).write("Two lines\nwith gjpq");
    s.style(Tool::Text, Color::White, Size::Large).drag(&[(340.0, 200.0)]).write("Large");
    s.style(Tool::Bubble, Color::Blue, Size::Medium).drag(&[(205.0, 278.0), (70.0, 240.0)]).write("Look here");
    s.style(Tool::Bubble, Color::Purple, Size::Small).drag(&[(560.0, 260.0), (520.0, 210.0)]).write("Above");
    s.style(Tool::Highlight, Color::Yellow, Size::Medium).drag(&[(20.0, 290.0), (150.0, 330.0)]);
    s.drag(&[(340.0, 290.0), (460.0, 330.0)]);
    s.style(Tool::Obfuscate, Color::Red, Size::Medium).drag(&[(170.0, 290.0), (300.0, 330.0)]);
    s.drag(&[(490.0, 290.0), (620.0, 330.0)]);
    s.editor.document().clone()
}

fn numbers(scale: f32) -> Document {
    let mut s = Script::new(page((640.0 * scale) as u32, (240.0 * scale) as u32, scale));
    for (row, size) in Size::ALL.into_iter().enumerate() {
        for (column, (number, color)) in [1, 9, 99, 10, 100, 47, 888, 2].into_iter().zip(Color::ALL).enumerate() {
            s.editor.set_tool(Tool::Number, &MarkText, Duration::ZERO);
            s.editor.type_number(number, Duration::ZERO);
            s.style(Tool::Number, color, size);
            s.drag(&[(50.0 + column as f32 * 76.0, 40.0 + row as f32 * 70.0)]);
        }
    }
    s.editor.document().clone()
}

fn compare(name: &str, image: &Bitmap, scale: f32) {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/references");
    let file = folder.join(format!("{name}.png"));
    if std::env::var_os("UPDATE_REFERENCES").is_some() {
        fs::create_dir_all(&folder).unwrap();
        fs::write(&file, png::encode(image, scale)).unwrap();
        return;
    }
    let (size, expected) = decode(&fs::read(&file).expect("a reference image"));
    let (_, actual) = decode(&png::encode(image, scale));
    assert_eq!(size, (image.width(), image.height()), "{name}: size");
    let different = expected.iter().zip(&actual).filter(|(a, b)| a.abs_diff(**b) > TOLERANCE).count();
    if different > 0 {
        let actual_file = std::env::temp_dir().join(format!("cap-{name}-actual.png"));
        fs::write(&actual_file, png::encode(image, scale)).unwrap();
        panic!("{name}: {different} values differ from the reference. See {}", actual_file.display());
    }
}

fn decode(bytes: &[u8]) -> ((u32, u32), Vec<u8>) {
    let mut reader = ::png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    ((reader.info().width, reader.info().height), pixels)
}

#[test]
fn every_tool_looks_like_its_reference() {
    let renderer = Renderer::new().unwrap();
    for (scale, name) in [(1.0, "tools-100"), (2.5, "tools-250")] {
        compare(name, &renderer.export(&every_tool(scale)).unwrap(), scale);
    }
}

#[test]
fn numbers_look_like_their_reference() {
    let renderer = Renderer::new().unwrap();
    for (scale, name) in [(1.0, "numbers-100"), (2.5, "numbers-250")] {
        compare(name, &renderer.export(&numbers(scale)).unwrap(), scale);
    }
}

#[test]
fn a_resized_image_looks_like_its_reference() {
    let mut doc = every_tool(2.5);
    doc.resize_to_width(640);
    compare("tools-resized", &Renderer::new().unwrap().export(&doc).unwrap(), 1.0);
}

#[test]
fn an_image_without_marks_is_copied_exactly() {
    let doc = page(333, 77, 1.0);
    assert_eq!(Renderer::new().unwrap().export(&doc).unwrap(), *doc.image);
}

/// Draws one shape over a white picture, and tells which pixels have its colour.
fn touched(tool: Tool, size: Size, scale: f32, from: (f32, f32), to: (f32, f32)) -> impl Fn(u32, u32) -> bool {
    let (width, height) = (200, 120);
    let white = Bitmap::new(width, height, vec![255; (width * height * 4) as usize]).unwrap();
    let mut s = Script::new(Document::new(Arc::new(white), scale));
    let at = |(x, y): (f32, f32)| (x / scale, y / scale);
    s.style(tool, Color::Red, size).drag(&[at(from), at(to)]);
    let image = Renderer::new().unwrap().export(s.editor.document()).unwrap();
    let Rgb(r, g, b) = Color::Red.fill();
    // Direct2D draws a curve as short lines, which can leave up to a quarter of its outermost pixel free.
    let is_close = |(a, b): (&u8, u8)| a.abs_diff(b) < 64;
    move |x, y| image.pixels()[((y * width + x) * 4) as usize..].iter().zip([b, g, r]).all(is_close)
}

#[test]
fn a_drag_from_corner_to_corner_frames_the_picture() {
    for (size, scale) in [(Size::Small, 1.0), (Size::Medium, 1.0), (Size::Large, 2.5)] {
        let line = (size.outline() * scale) as u32;
        for tool in [Tool::Rectangle, Tool::Ellipse] {
            let is_red = touched(tool, size, scale, (0.0, 0.0), (200.0, 120.0));
            let case = format!("{} of {size:?} at {scale}", tool.name());
            for depth in 0..line {
                assert!(is_red(depth, 60) && is_red(199 - depth, 60), "{case}: {depth} from the side");
                assert!(is_red(100, depth) && is_red(100, 119 - depth), "{case}: {depth} from the top");
            }
            assert!(!is_red(line + 1, 60) && !is_red(100, line + 1), "{case}: the line is too wide");
        }
    }
}

#[test]
fn a_shape_that_is_narrower_than_its_line_can_be_seen() {
    for tool in [Tool::Rectangle, Tool::Ellipse] {
        for height in [0.0, 1.0, 4.0, 9.0] {
            let is_red = touched(tool, Size::Large, 1.0, (40.0, 50.0), (160.0, 50.0 + height));
            let rows = (0..120).filter(|y| is_red(100, *y)).count();
            assert!((5..=10).contains(&rows), "{} of height {height}: {rows} rows", tool.name());
        }
    }
}
