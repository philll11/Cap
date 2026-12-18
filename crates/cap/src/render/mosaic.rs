//! The pattern that covers obfuscated areas.
//!
//! It looks like pixelation, but every block is the average colour of the whole area with random brightness.
//! Real pixelation keeps the average of each block, and from that text can be guessed back.

use cap_core::{document::Bitmap, geometry::PxRect};

/// Block size in logical units.
const BLOCK: f32 = 8.0;
/// The most by which a block is lighter or darker than the average.
const SPREAD: i32 = 26;
/// Enough samples for an average colour.
const MOST_SAMPLES: usize = 20_000;

pub struct Mosaic {
    pub columns: u32,
    pub rows: u32,
    pub block: f32,
    /// One opaque pixel per block: blue, green, red, alpha.
    pub pixels: Vec<u8>,
}

pub fn mosaic(image: &Bitmap, area: &PxRect, scale: f32, seed: u32) -> Mosaic {
    let block = (BLOCK * scale).round().max(1.0);
    let count = |length: i32| (length as f32 / block).ceil().max(1.0) as u32;
    let (columns, rows) = (count(area.width()), count(area.height()));
    let average = average(image, area);
    let mut noise = seed | 1;
    let pixels = (0..columns * rows).flat_map(|_| {
        noise ^= noise << 13;
        noise ^= noise >> 17;
        noise ^= noise << 5;
        let shift = (noise >> 8) as i32 % (2 * SPREAD + 1) - SPREAD;
        let [b, g, r] = average.map(|c| (i32::from(c) + shift).clamp(0, 255) as u8);
        [b, g, r, 255]
    });
    Mosaic { columns, rows, block, pixels: pixels.collect() }
}

/// The average colour of an area, or middle grey where the image is transparent.
pub fn average(image: &Bitmap, area: &PxRect) -> [u8; 3] {
    let Some(area) = area.intersect(&image.bounds()) else { return [128; 3] };
    let step = ((area.area() as f64 / MOST_SAMPLES as f64).sqrt().ceil() as usize).max(1);
    let mut sum = [0u64; 4];
    for y in (area.top..area.bottom).step_by(step) {
        for x in (area.left..area.right).step_by(step) {
            let at = (y as usize * image.width() as usize + x as usize) * 4;
            for (total, value) in sum.iter_mut().zip(&image.pixels()[at..at + 4]) {
                *total += u64::from(*value);
            }
        }
    }
    let [b, g, r, alpha] = sum;
    if alpha == 0 { [128; 3] } else { [b, g, r].map(|c| (c * 255 / alpha).min(255) as u8) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(pixel: impl Fn(u32, u32) -> [u8; 4]) -> Bitmap {
        let pixels = (0..64 * 64).flat_map(|i| pixel(i % 64, i / 64)).collect();
        Bitmap::new(64, 64, pixels).unwrap()
    }

    #[test]
    fn different_content_with_the_same_average_gives_the_same_pattern() {
        let area = PxRect::new(0, 0, 64, 64);
        let columns = image(|x, _| if x % 2 == 0 { [0, 0, 0, 255] } else { [200, 200, 200, 255] });
        let halves = image(|_, y| if y < 32 { [0, 0, 0, 255] } else { [200, 200, 200, 255] });
        assert_eq!(mosaic(&columns, &area, 1.0, 7).pixels, mosaic(&halves, &area, 1.0, 7).pixels);
    }

    #[test]
    fn the_pattern_covers_the_area_and_is_opaque() {
        let m = mosaic(&image(|_, _| [0, 0, 0, 0]), &PxRect::new(3, 3, 60, 20), 2.5, 9);
        assert!(m.columns as f32 * m.block >= 57.0 && m.rows as f32 * m.block >= 17.0);
        assert!(m.pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        assert_eq!(m.pixels.len() as u32, m.columns * m.rows * 4);
    }
}
