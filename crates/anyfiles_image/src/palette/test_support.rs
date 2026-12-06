//! Deterministic test images. `tests/palette-reference/test_image.mjs` and
//! `test_image.py` make the same pixels for the reference packages.

use super::color::Color;
use super::sample::Sample;

/// The xorshift32 generator.
pub(crate) struct XorShift(u32);

impl XorShift {
    pub(crate) fn new(seed: u32) -> Self {
        Self(if seed == 0 { 0x9e37_79b9 } else { seed })
    }

    pub(crate) fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
}

/// The kind of a test image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Gradients with noise and solid blocks, opaque.
    Photo,
    /// As `Photo`, with alpha 0, 64, 128, 200, or 255 in bands and noise.
    Alpha,
    /// At most 12 distinct colors in blocks, opaque.
    FewColors,
}

/// Returns the pixels of a test image, row-major.
pub(crate) fn test_pixels(seed: u32, width: u32, height: u32, kind: Kind) -> Vec<Color> {
    let mut rng = XorShift::new(seed);
    let palette: Vec<Color> = (0..12)
        .map(|_| {
            let v = rng.next();
            Color::rgb(v as u8, (v >> 8) as u8, (v >> 16) as u8)
        })
        .collect();
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let noise = rng.next();
            let block = ((x / 8) + (y / 8) * 7) % 12;
            if kind == Kind::FewColors {
                pixels.push(palette[block as usize]);
                continue;
            }
            let pixel = if (x / 8 + y / 8) % 5 == 0 {
                palette[block as usize]
            } else {
                let gx = x * 255 / (width - 1).max(1);
                let gy = y * 255 / (height - 1).max(1);
                let n = |shift: u32| ((noise >> shift) & 31) as i32 - 16;
                let clamp = |v: i32| v.clamp(0, 255) as u8;
                Color::rgb(
                    clamp(gx as i32 + n(0)),
                    clamp(gy as i32 + n(5)),
                    clamp(((gx + gy) / 2) as i32 + n(10)),
                )
            };
            let a = match kind {
                Kind::Alpha => {
                    let band = [0, 64, 128, 200, 255][((x * 5 / width.max(1)) % 5) as usize];
                    if (noise >> 20) & 7 == 0 { 255 } else { band }
                }
                _ => 255,
            };
            pixels.push(Color::new(pixel.r, pixel.g, pixel.b, a));
        }
    }
    pixels
}

/// Returns a test image as a [`Sample`].
pub(crate) fn test_image(seed: u32, width: u32, height: u32, kind: Kind) -> Sample {
    Sample {
        width,
        height,
        pixels: test_pixels(seed, width, height, kind),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_images_are_stable() {
        // The reference scripts print the same values.
        let image = test_image(1, 16, 16, Kind::Alpha);
        let sum: u64 = image
            .pixels
            .iter()
            .map(|c| u64::from(c.r) + 3 * u64::from(c.g) + 7 * u64::from(c.b) + 11 * u64::from(c.a))
            .sum();
        assert_eq!(image.pixels.len(), 256);
        assert_eq!(sum, CHECKSUM);
    }

    const CHECKSUM: u64 = 723_961;
}
