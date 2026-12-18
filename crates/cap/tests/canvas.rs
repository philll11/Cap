//! Checks that the editor window looks the same after a small change as after drawing it from scratch.
//!
//! Slint clears whole pixels around a change, but only repaints what the change overlaps. Two parts that meet in the
//! middle of a pixel would therefore lose a line. This can happen at every scale except 100%, 200% and 300%.

use std::rc::Rc;

use cap::EditorWindow;
use slint::{
    ComponentHandle, Image, Model, PhysicalSize, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer, VecModel,
    platform::{
        Platform, PlatformError, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};

/// Width and height of a tile in physical pixels, as in the program.
const TILE: u32 = 256;

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

/// A colour that differs from its neighbours, for the pixel at `x`, `y` of a tile.
fn grain(tile: usize, version: u32, x: u32, y: u32) -> [u8; 3] {
    let mixed = (tile as u32 * 7 + version * 13 + x * 31 + y * 17).wrapping_mul(2_654_435_761);
    let [red, green, blue, _] = mixed.to_le_bytes();
    [red, green, blue]
}

fn tile(index: usize, version: u32) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(TILE, TILE);
    for (at, pixel) in (0..).zip(buffer.make_mut_slice()) {
        let [r, g, b] = grain(index, version, at % TILE, at / TILE);
        *pixel = Rgba8Pixel { r, g, b, a: 255 };
    }
    Image::from_rgba8(buffer)
}

struct Screen {
    window: Rc<MinimalSoftwareWindow>,
    size: PhysicalSize,
    /// What the person sees, after every change so far.
    pixels: Vec<Rgb8Pixel>,
}

impl Screen {
    fn draw(&mut self) {
        let width = self.size.width as usize;
        self.window.draw_if_needed(|renderer| {
            renderer.render(&mut self.pixels, width);
        });
    }

    /// Draws the changes, and compares the result with a window that is drawn from scratch.
    fn check(&mut self, what: &str) {
        self.draw();
        let width = self.size.width as usize;
        let mut whole = vec![Rgb8Pixel::default(); self.pixels.len()];
        self.window.request_redraw();
        self.window.draw_if_needed(|renderer| {
            renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            renderer.render(&mut whole, width);
            renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
        });
        let wrong: Vec<usize> = (0..whole.len()).filter(|i| whole[*i] != self.pixels[*i]).collect();
        if let (Some(first), Some(last)) = (wrong.first(), wrong.last()) {
            let place = |i: &usize| (i % width, i / width);
            panic!("{what}: {} pixels differ, from {:?} to {:?}", wrong.len(), place(first), place(last));
        }
    }
}

#[test]
fn a_small_change_leaves_no_lines() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
    let ui = EditorWindow::new().unwrap();
    ui.show().unwrap();
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0, 3.5] {
        for text in [1.0, 1.15, 1.6] {
            let case = format!("scale {scale}, text {text}");
            window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
            ui.set_text_size(14.0 * text);
            let size = PhysicalSize::new((900.0 * scale) as u32 + 1, (500.0 * scale) as u32 + 1);
            window.set_size(size);
            let mut screen = Screen {
                window: window.clone(),
                size,
                pixels: vec![Rgb8Pixel::default(); (size.width * size.height) as usize],
            };

            let pixels = |length: f32| (length * scale).round() as u32;
            let (width, height) = (pixels(ui.get_canvas_width()), pixels(ui.get_canvas_height()));
            let (columns, rows) = (width.div_ceil(TILE), height.div_ceil(TILE));
            let tiles = Rc::new(VecModel::from_iter((0..(columns * rows) as usize).map(|i| tile(i, 0))));
            ui.set_tile_columns(columns as i32);
            ui.set_tile_side(TILE as f32 / scale);
            ui.set_tiles(tiles.clone().into());
            window.request_redraw();
            screen.draw();

            // The picture has to be sharp: one pixel of a tile is one pixel of the screen.
            let at = |x: u32, y: u32| screen.pixels[(y * size.width + x) as usize];
            let shows = |x: u32, y: u32, from: (u32, u32)| {
                let [r, g, b] =
                    grain((from.1 / TILE * columns + from.0 / TILE) as usize, 0, from.0 % TILE, from.1 % TILE);
                at(x, y) == Rgb8Pixel { r, g, b }
            };
            let top = (0..size.height - height)
                .find(|top| (0..64).all(|x| shows(x, *top, (x, 0))))
                .unwrap_or_else(|| panic!("{case}: the canvas does not start on a whole pixel"));
            let blurred =
                (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).find(|p| !shows(p.0, top + p.1, *p));
            assert_eq!(blurred, None, "{case}: the canvas of {width} x {height} from {top} differs from its tiles");

            let count = tiles.row_count();
            for index in (0..count).step_by(count / 5 + 1).chain([count - 1]) {
                tiles.set_row_data(index, tile(index, 1));
                screen.check(&format!("{case}, tile {index} of {count}"));
            }
            for step in 1..4 {
                ui.set_tool(step);
                screen.check(&format!("{case}, tool {step}"));
                ui.set_zoom(format!("{step}00%").into());
                ui.invoke_tell("Copied to the clipboard ".repeat(step as usize).into(), false, false);
                screen.check(&format!("{case}, message {step}"));
            }
            ui.invoke_tell("".into(), false, false);
        }
    }
}
