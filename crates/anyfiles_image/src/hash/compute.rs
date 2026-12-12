//! Perceptual hash computation kernels and shared image preprocessing.

use fearless_simd::{Level, Simd};

use crate::error::ImageError;
use crate::raw::RawImageRef;
use crate::simd::dispatch;

use super::dct::Dct2;
use super::numpy;
use super::pillow::{Gray, luma, resize_lanczos};
use super::wavelet::{self, Array2};
use super::{HashAlgorithm, ImageHash, MAX_HASH_IMAGE_SIZE, Plan};

/// The grayscale image and its resized copies, made on demand.
pub(super) struct Images<'a> {
    image: RawImageRef<'a>,
    gray: Option<Gray>,
    resized: Vec<Gray>,
    color: Option<ColorCounts>,
}

impl<'a> Images<'a> {
    pub(super) fn new(image: RawImageRef<'a>) -> Self {
        Self {
            image,
            gray: None,
            resized: Vec::new(),
            color: None,
        }
    }

    fn gray(&mut self) -> Result<&Gray, ImageError> {
        let image = self.image;
        if self.gray.is_none() {
            self.gray = Some(luma(image)?);
        }
        Ok(self.gray.as_ref().expect("initialized above"))
    }

    fn resized(&mut self, width: usize, height: usize) -> Result<&Gray, ImageError> {
        let index = match self
            .resized
            .iter()
            .position(|image| image.width == width && image.height == height)
        {
            Some(index) => index,
            None => {
                let resized = resize_lanczos(self.gray()?, width, height)?;
                self.resized.push(resized);
                self.resized.len() - 1
            }
        };
        Ok(&self.resized[index])
    }

    pub(super) fn hash(
        &mut self,
        plan: &Plan,
        algorithm: HashAlgorithm,
    ) -> Result<ImageHash, ImageError> {
        let (rows, columns, bits) = match *plan {
            Plan::Average { hash_size } => {
                let n = hash_size as usize;
                let pixels = &self.resized(n, n)?.data;
                let sum: u64 = pixels.iter().map(|&p| u64::from(p)).sum();
                let count = pixels.len() as u64;
                // `pixels > numpy.mean(pixels)`. The sum is exact, and the
                // mean cannot round to an integer that it is not, so the
                // comparison in integers gives the same bits.
                let bits: Vec<bool> = pixels.iter().map(|&p| u64::from(p) * count > sum).collect();
                (n, n, bits)
            }
            Plan::Difference {
                hash_size,
                vertical,
            } => {
                let n = hash_size as usize;
                let bits: Vec<bool> = if vertical {
                    let pixels = &self.resized(n, n + 1)?.data;
                    (0..n * n).map(|i| pixels[i + n] > pixels[i]).collect()
                } else {
                    let pixels = &self.resized(n + 1, n)?.data;
                    (0..n * n)
                        .map(|i| {
                            let (row, column) = (i / n, i % n);
                            pixels[row * (n + 1) + column + 1] > pixels[row * (n + 1) + column]
                        })
                        .collect()
                };
                (n, n, bits)
            }
            Plan::Perceptual {
                hash_size,
                size,
                simple,
            } => {
                let n = hash_size as usize;
                let pixels = &self.resized(size, size)?.data;
                let bits = if simple {
                    perceptual_simple(pixels, size, n)
                } else {
                    perceptual(pixels, size, n)
                };
                (n, n, bits)
            }
            Plan::Wavelet {
                hash_size,
                image_scale,
                wavelet,
                remove_max_haar_ll,
            } => {
                let scale = match image_scale {
                    Some(scale) => scale,
                    None => {
                        let shorter = self.image.width().min(self.image.height());
                        let natural = 1u32 << (31 - shorter.leading_zeros());
                        let scale = natural.max(hash_size);
                        if scale > MAX_HASH_IMAGE_SIZE {
                            return Err(whash_scale_error(
                                self.image.width(),
                                self.image.height(),
                                scale,
                            ));
                        }
                        scale
                    }
                };
                let s = scale as usize;
                let pixels = &self.resized(s, s)?.data;
                let values = wavelet::from_u8(pixels)?;
                let mut data = Array2 {
                    rows: s,
                    columns: s,
                    data: values,
                };
                let ll_max_level = scale.trailing_zeros();
                let level = hash_size.trailing_zeros();
                if remove_max_haar_ll {
                    data = wavelet::remove_haar_ll(data, ll_max_level)?;
                }
                let low = wavelet::approximation(data, wavelet, ll_max_level - level)?;
                let median = numpy::median(&low.data);
                let bits: Vec<bool> = low.data.iter().map(|&value| value > median).collect();
                (low.rows, low.columns, bits)
            }
            Plan::Color { bin_bits } => {
                if self.color.is_none() {
                    let image = self.image;
                    let counts = ColorCounts::new(image, &self.gray()?.data);
                    self.color = Some(counts);
                }
                let bits = self.color.as_ref().expect("counted above").bits(bin_bits);
                (14, bin_bits as usize, bits)
            }
        };
        Ok(ImageHash::from_bits(algorithm, rows, columns, &bits))
    }
}

#[cold]
#[inline(never)]
fn whash_scale_error(width: u32, height: u32, scale: u32) -> ImageError {
    ImageError::invalid_argument(format!(
        "the image scale of whash for this {width}x{height} image is {scale}, \
         which is more than {MAX_HASH_IMAGE_SIZE}; set the image scale"
    ))
}

/// `phash`: `scipy.fftpack.dct` along the columns, then along the rows, and
/// the `n` x `n` low frequencies compared with their median.
fn perceptual(pixels: &[u8], size: usize, n: usize) -> Vec<bool> {
    let dct = Dct2::new(size);
    let mut scratch = vec![0.0; size];
    // The DCT of each column. `columns[c]` holds column c.
    let mut columns: Vec<Vec<f64>> = (0..size)
        .map(|c| (0..size).map(|r| f64::from(pixels[r * size + c])).collect())
        .collect();
    for column in &mut columns {
        dct.run(column, &mut scratch);
    }
    // The DCT of the first n rows.
    let mut low = Vec::with_capacity(n * n);
    let mut row = vec![0.0; size];
    for r in 0..n {
        for (value, column) in row.iter_mut().zip(&columns) {
            *value = column[r];
        }
        dct.run(&mut row, &mut scratch);
        low.extend_from_slice(&row[..n]);
    }
    let median = numpy::median(&low);
    low.iter().map(|&value| value > median).collect()
}

/// `phash_simple`: `scipy.fftpack.dct` along the rows, and the frequencies
/// 1 to n of the first n rows compared with their mean.
fn perceptual_simple(pixels: &[u8], size: usize, n: usize) -> Vec<bool> {
    let dct = Dct2::new(size);
    let mut scratch = vec![0.0; size];
    let mut low = Vec::with_capacity(n * n);
    let mut row = vec![0.0; size];
    for r in 0..n {
        for (value, pixel) in row.iter_mut().zip(&pixels[r * size..(r + 1) * size]) {
            *value = f64::from(*pixel);
        }
        dct.run(&mut row, &mut scratch);
        low.extend_from_slice(&row[1..=n]);
    }
    let mean = numpy::mean_of_rows(&low, n);
    low.iter().map(|&value| value > mean).collect()
}

pub(super) const CLASS_BLACK: usize = 0;
pub(super) const CLASS_GRAY: usize = 1;
pub(super) const CLASS_FAINT: usize = 2;
pub(super) const CLASS_BRIGHT: usize = 8;
/// A color pixel with a saturation of exactly 170, which is in no bin.
pub(super) const CLASS_NONE: usize = 14;

/// Block size for branchless SIMD classification in [`count_classes`].
///
/// The vectorized loop does not read the alpha bytes, so the compiler runs at
/// least one pixel of the loop without SIMD. With a fixed length of 257 pixels,
/// 256 pixels use SIMD and one does not, and the compiler does not add loops
/// for other lengths to the code of each SIMD level.
const COLOR_CLASS_BLOCK: usize = 257;

/// Classifies one fixed-size block of pixels. Compiled inside `dispatch!` for
/// each SIMD level without tail copies or scalar histogram updates.
#[inline(always)]
fn classify_block<S: Simd>(
    _simd: S,
    pixels: &[u8; COLOR_CLASS_BLOCK * 4],
    intensities: &[u8; COLOR_CLASS_BLOCK],
    block: &mut [u8; COLOR_CLASS_BLOCK],
) {
    for ((class, &[r, g, b, _]), &intensity) in block
        .iter_mut()
        .zip(pixels.as_chunks::<4>().0)
        .zip(intensities)
    {
        *class = color_class(r, g, b, intensity);
    }
}

/// Counts the class of each pixel of `rgba` in `classes`.
fn count_classes(rgba: &[u8], luma: &[u8], classes: &mut [u64; 256]) {
    let (pixel_blocks, pixel_rest) = rgba.as_chunks::<{ COLOR_CLASS_BLOCK * 4 }>();
    let (luma_blocks, luma_rest) = luma.as_chunks::<COLOR_CLASS_BLOCK>();
    let mut last = ([0u8; COLOR_CLASS_BLOCK * 4], [0u8; COLOR_CLASS_BLOCK]);
    last.0[..pixel_rest.len()].copy_from_slice(pixel_rest);
    last.1[..luma_rest.len()].copy_from_slice(luma_rest);
    let mut block = [0u8; COLOR_CLASS_BLOCK];
    let level = Level::new();
    for index in 0..luma.len().div_ceil(COLOR_CLASS_BLOCK) {
        let (pixels, intensities, len) = match (pixel_blocks.get(index), luma_blocks.get(index)) {
            (Some(pixels), Some(intensities)) => (pixels, intensities, COLOR_CLASS_BLOCK),
            _ => (&last.0, &last.1, luma_rest.len()),
        };
        dispatch!(level, simd => classify_block(simd, pixels, intensities, &mut block));
        for &class in &block[..len] {
            classes[usize::from(class)] += 1;
        }
    }
}

/// The class of a pixel in [`ColorCounts`]. The same as [`hsv_of`] and the
/// checks of `colorhash`, with integers and without branches.
///
/// imagehash compares `trunc(h * 255)` and `trunc(s * 255)` of the HSV
/// conversion of Pillow with integer bounds. For a value `v` that is not
/// negative, `trunc(v) >= n` is `v >= n`. The exact saturation is
/// `cr / maxc`, and the exact hue is `n / (6 * cr)`. When an exact value
/// is not equal to a bound, it differs from the bound by at least
/// `1 / (6 * 255 * 255)`. This is much more than the rounding errors of
/// the `float` and `double` arithmetic of Pillow, so the comparison of the
/// exact value gives the same result. When an exact value is equal to a
/// bound, the value of Pillow is not less than the bound. The comparisons
/// here multiply both sides by the denominators. The test
/// `color_class_matches_the_reference_for_every_color` checks every color.
#[inline(always)]
pub(super) fn color_class(r: u8, g: u8, b: u8, intensity: u8) -> u8 {
    let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
    let maxc = r.max(g).max(b);
    let cr = maxc - r.min(g).min(b);
    // `h * 6 * cr`, with `h` from 0 to 1 as in `rgb2hsv_row`.
    let n = if r == maxc {
        if g >= b { g - b } else { 6 * cr + g - b }
    } else if g == maxc {
        2 * cr + b - r
    } else {
        4 * cr + r - g
    };
    // `h * 255 >= bound` for the bounds of the 6 hue bins.
    let at_least = |bound: i32| u8::from(255 * n >= 6 * cr * bound);
    let bin = at_least(43) + at_least(85) + at_least(128) + at_least(170) + at_least(213);
    // `s * 255 < 170` and `s * 255 >= 171`.
    let class = if 3 * cr < 2 * maxc {
        CLASS_FAINT as u8 + bin
    } else if 255 * cr >= 171 * maxc {
        CLASS_BRIGHT as u8 + bin
    } else {
        CLASS_NONE as u8
    };
    // A gray pixel has a saturation of 0. Otherwise, `s * 255 < 85`.
    let class = if cr == 0 || 3 * cr < maxc {
        CLASS_GRAY as u8
    } else {
        class
    };
    if u32::from(intensity) < 256 / 8 {
        CLASS_BLACK as u8
    } else {
        class
    }
}

/// The pixel counts of `colorhash`, which do not depend on `bin_bits`.
struct ColorCounts {
    pixels: u64,
    black: u64,
    gray: u64,
    colors: u64,
    faint: [u64; 6],
    bright: [u64; 6],
}

impl ColorCounts {
    /// Counts the pixels of `image`. `luma` is the grayscale of the image.
    fn new(image: RawImageRef<'_>, luma: &[u8]) -> Self {
        let mut counts = Self {
            pixels: luma.len() as u64,
            black: 0,
            gray: 0,
            colors: 0,
            faint: [0; 6],
            bright: [0; 6],
        };
        // One count for each value of a byte, so that counting a class
        // needs no bounds check.
        let mut classes = [0u64; 256];
        count_classes(image.data(), luma, &mut classes);
        counts.black = classes[CLASS_BLACK];
        counts.gray = classes[CLASS_GRAY];
        counts
            .faint
            .copy_from_slice(&classes[CLASS_FAINT..CLASS_FAINT + 6]);
        counts
            .bright
            .copy_from_slice(&classes[CLASS_BRIGHT..CLASS_BRIGHT + 6]);
        counts.colors = counts.pixels - counts.black - counts.gray;
        counts
    }

    /// `colorhash`: the bits of 14 values of `bin_bits` bits each.
    fn bits(&self, bin_bits: u32) -> Vec<bool> {
        let pixels = self.pixels as f64;
        let max_value = 1u64 << bin_bits;
        let scaled = |fraction: f64| ((fraction * max_value as f64) as u64).min(max_value - 1);
        let c = self.colors.max(1);
        let mut values = [0u64; 14];
        values[0] = scaled(self.black as f64 / pixels);
        values[1] = scaled(self.gray as f64 / pixels);
        for (slot, count) in values[2..]
            .iter_mut()
            .zip(self.faint.iter().chain(&self.bright))
        {
            let value = ((count * max_value) as f64 / c as f64) as u64;
            *slot = value.min(max_value - 1);
        }
        let mut bits = Vec::with_capacity(14 * bin_bits as usize);
        for value in values {
            for i in 0..bin_bits {
                // `v // 2**(binbits - i - 1) % 2**(binbits - i) > 0`
                bits.push(!(value >> (bin_bits - i - 1)).is_multiple_of(1u64 << (bin_bits - i)));
            }
        }
        bits
    }
}
