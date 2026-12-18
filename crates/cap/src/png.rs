//! PNG files. They hold the physical size of the image, so programs can show it as large as it was on the screen.

use std::io::{self, Write};

use cap_core::document::Bitmap;

/// Writes `image` as PNG. `scale` is the scale of the monitor it came from.
pub fn write(image: &Bitmap, scale: f32, to: impl Write) -> io::Result<()> {
    let opaque = image.pixels().as_chunks::<4>().0.iter().all(|p| p[3] == 255);
    let mut png = png::Encoder::new(to, image.width(), image.height());
    png.set_color(if opaque { png::ColorType::Rgb } else { png::ColorType::Rgba });
    png.set_depth(png::BitDepth::Eight);
    png.set_compression(png::Compression::Fast);
    png.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
    let per_metre = (96.0 * scale / 0.0254).round() as u32;
    let size = png::PixelDimensions { xppu: per_metre, yppu: per_metre, unit: png::Unit::Meter };
    png.set_pixel_dims(Some(size));
    let mut png = png.write_header()?;
    png.write_image_data(&straight(image.pixels(), opaque))?;
    Ok(png.finish()?)
}

pub fn encode(image: &Bitmap, scale: f32) -> Vec<u8> {
    let mut bytes = Vec::new();
    write(image, scale, &mut bytes).expect("writing to memory does not fail");
    bytes
}

/// Red, green, blue and, unless `opaque`, alpha, with the colours no longer multiplied by alpha.
fn straight(pixels: &[u8], opaque: bool) -> Vec<u8> {
    let pixels = pixels.as_chunks::<4>().0;
    if opaque {
        return pixels.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    }
    let whole = |c: u8, alpha: u8| match alpha {
        0 => 0,
        255 => c,
        a => ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
    };
    pixels.iter().flat_map(|p| [whole(p[2], p[3]), whole(p[1], p[3]), whole(p[0], p[3]), p[3]]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(bytes: &[u8]) -> (png::Info<'static>, Vec<u8>) {
        let mut reader = png::Decoder::new(io::Cursor::new(bytes)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        (reader.info().clone(), pixels)
    }

    #[test]
    fn opaque_images_come_back_unchanged_without_an_alpha_channel() {
        let image = Bitmap::new(2, 1, vec![1, 2, 3, 255, 4, 5, 6, 255]).unwrap();
        let (info, pixels) = decode(&encode(&image, 1.0));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(pixels, [3, 2, 1, 6, 5, 4]);
    }

    #[test]
    fn transparent_pixels_keep_their_colour() {
        let image = Bitmap::new(2, 1, vec![0, 0, 0, 0, 0, 64, 128, 128]).unwrap();
        let (_, pixels) = decode(&encode(&image, 1.0));
        assert_eq!(pixels, [0, 0, 0, 0, 255, 128, 0, 128]);
    }

    #[test]
    fn the_file_knows_the_scale_of_the_monitor() {
        let image = Bitmap::new(1, 1, vec![0, 0, 0, 255]).unwrap();
        let size = decode(&encode(&image, 2.5)).0.pixel_dims.unwrap();
        assert_eq!((size.xppu as f32 * 0.0254 / 96.0 * 10.0).round() / 10.0, 2.5);
    }
}
