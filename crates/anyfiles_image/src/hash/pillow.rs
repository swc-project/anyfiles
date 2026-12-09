//! The Pillow operations that imagehash uses: `convert("L")`,
//! `convert("HSV")`, and `resize` with the `LANCZOS` filter on an `L` image.
//!
//! The code follows `Convert.c` and `Resample.c` of Pillow 13.0, including
//! the fixed-point arithmetic of the 8-bit resampling, so that the results
//! are the same, byte for byte.

use std::f64::consts::PI;

use fearless_simd::{Level, Simd};

use crate::error::ImageError;
use crate::raw::RawImageRef;
use crate::simd::dispatch;

/// A grayscale image with one byte for each pixel, row by row.
#[derive(Clone, Debug)]
pub(crate) struct Gray {
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) data: Vec<u8>,
}

fn allocation_error() -> ImageError {
    ImageError::invalid_image("cannot allocate memory for image hashing")
}

fn buffer<T>(len: usize) -> Result<Vec<T>, ImageError> {
    let mut data = Vec::new();
    data.try_reserve_exact(len)
        .map_err(|_| allocation_error())?;
    Ok(data)
}

fn filled<T: Clone>(len: usize, value: T) -> Result<Vec<T>, ImageError> {
    let mut data = buffer(len)?;
    data.resize(len, value);
    Ok(data)
}

/// `convert("L")` of an RGBA image: ITU-R 601-2 luma with the fixed-point
/// weights of Pillow. The alpha channel has no effect.
pub(crate) fn luma(image: RawImageRef<'_>) -> Result<Gray, ImageError> {
    let width = image.width() as usize;
    let height = image.height() as usize;
    // Reserve the full output before the SIMD loop writes each pixel.
    let mut data = buffer(image.data().len() / 4)?;
    dispatch!(Level::new(), simd => luma_into(simd, image.data(), &mut data));
    Ok(Gray {
        width,
        height,
        data,
    })
}

// The loops below are plain scalar code. `dispatch!` compiles each of them
// for every SIMD level that the CPU can have, for example SSE2 and AVX2 on
// x86-64, and runs the best level of the CPU. The compiler vectorizes the
// loops with the instructions of that level. The loops use integer
// arithmetic, so the results are the same on every level.
//
// The functions must be `#[inline(always)]`, so that their code is compiled
// inside `dispatch!` with the target features of the level.

/// The loop of [`luma`]: the luma of each RGBA pixel of `rgba` in `out`.
#[inline(always)]
fn luma_into<S: Simd>(_simd: S, rgba: &[u8], out: &mut Vec<u8>) {
    out.extend(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .map(|&[r, g, b, _]| luma_of(r, g, b)),
    );
}

/// The `L24` macro of Pillow, shifted right by 16 bits.
#[inline]
pub(crate) fn luma_of(r: u8, g: u8, b: u8) -> u8 {
    ((u32::from(r) * 19595 + u32::from(g) * 38470 + u32::from(b) * 7471 + 0x8000) >> 16) as u8
}

/// `rgb2hsv_row` of Pillow: the hue, the saturation, and the value of a
/// color. The function mixes `float` and `double` arithmetic as the C code
/// does.
#[cfg(test)]
pub(crate) fn hsv_of(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let maxc = r.max(g).max(b);
    let minc = r.min(g).min(b);
    if minc == maxc {
        return (0, 0, maxc);
    }
    let cr = f32::from(maxc - minc);
    let s = cr / f32::from(maxc);
    let rc = f32::from(maxc - r) / cr;
    let gc = f32::from(maxc - g) / cr;
    let bc = f32::from(maxc - b) / cr;
    let h: f32 = if r == maxc {
        bc - gc
    } else if g == maxc {
        (2.0 + f64::from(rc) - f64::from(bc)) as f32
    } else {
        (4.0 + f64::from(gc) - f64::from(rc)) as f32
    };
    let h = ((f64::from(h) / 6.0 + 1.0) % 1.0) as f32;
    let clip8 = |value: i32| value.clamp(0, 255) as u8;
    let uh = clip8((f64::from(h) * 255.0) as i32);
    let us = clip8((f64::from(s) * 255.0) as i32);
    (uh, us, maxc)
}

/// The number of fractional bits of the 8-bit resampling coefficients.
const PRECISION_BITS: u32 = 32 - 8 - 2;

/// The coefficients of one resampling pass.
struct Coefficients {
    /// The number of coefficients for each output pixel.
    ksize: usize,
    /// The first input pixel and the number of input pixels of each output
    /// pixel.
    bounds: Vec<(usize, usize)>,
    /// `ksize` fixed-point coefficients for each output pixel.
    kk: Vec<i32>,
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    let x = x * PI;
    super::trig::sin(x) / x
}

fn lanczos(x: f64) -> f64 {
    if (-3.0..3.0).contains(&x) {
        sinc(x) * sinc(x / 3.0)
    } else {
        0.0
    }
}

/// A small open-addressing map from finite `f64` bit patterns to `f64`,
/// avoiding `std::collections::HashMap` (SipHash + hashbrown). `u64::MAX` is
/// a quiet NaN and never appears as a finite filter argument.
struct LanczosCache {
    entries: Vec<(u64, f64)>,
    len: usize,
    shift: u32,
}

impl LanczosCache {
    const EMPTY: u64 = u64::MAX;

    fn new() -> Result<Self, ImageError> {
        Ok(Self {
            entries: filled(64, (Self::EMPTY, 0.0))?,
            len: 0,
            shift: 64 - 6,
        })
    }

    fn slot(key: u64, shift: u32) -> usize {
        (key.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> shift) as usize
    }

    #[cold]
    #[inline(never)]
    fn grow(&mut self) -> Result<(), ImageError> {
        let new_len = self.entries.len() * 2;
        let new_shift = self.shift - 1;
        let mask = new_len - 1;
        let mut next = filled(new_len, (Self::EMPTY, 0.0))?;
        for &(k, v) in &self.entries {
            if k != Self::EMPTY {
                let mut i = Self::slot(k, new_shift);
                while next[i].0 != Self::EMPTY {
                    i = (i + 1) & mask;
                }
                next[i] = (k, v);
            }
        }
        self.entries = next;
        self.shift = new_shift;
        Ok(())
    }

    fn get_or_insert(&mut self, argument: f64) -> Result<f64, ImageError> {
        let key = argument.to_bits();
        if self.len * 2 >= self.entries.len() {
            self.grow()?;
        }
        let mask = self.entries.len() - 1;
        let mut i = Self::slot(key, self.shift);
        loop {
            let (k, v) = self.entries[i];
            if k == key {
                return Ok(v);
            }
            if k == Self::EMPTY {
                let value = lanczos(argument);
                self.entries[i] = (key, value);
                self.len += 1;
                return Ok(value);
            }
            i = (i + 1) & mask;
        }
    }
}

/// `precompute_coeffs` and `normalize_coeffs_8bpc` of Pillow, for the box
/// `(0, in_size)`.
fn coefficients(in_size: usize, out_size: usize) -> Result<Coefficients, ImageError> {
    // Pillow keeps the box in `float`.
    let in1 = in_size as f32;
    let in0 = 0.0f32;
    let scale = f64::from(in1 - in0) / out_size as f64;
    let filterscale = scale.max(1.0);
    let support = 3.0 * filterscale;
    let ksize = (support.ceil() as usize)
        .checked_mul(2)
        .and_then(|n| n.checked_add(1))
        .ok_or_else(allocation_error)?;
    let inv_filterscale = 1.0 / filterscale;

    let coefficient_count = out_size.checked_mul(ksize).ok_or_else(allocation_error)?;
    let mut bounds = buffer(out_size)?;
    let mut kk = filled(coefficient_count, 0i32)?;
    let mut weights = filled(ksize, 0.0f64)?;
    // The exact `sin` of `lanczos` is slow, and the output pixels share most
    // of the filter arguments. For example, when the scale is an exact binary
    // fraction, the arguments repeat after a few output pixels. Keep the
    // result for each argument. The key is the bits of the argument, so a
    // kept value is the value that a new call gives.
    let mut lanczos_values = LanczosCache::new()?;
    for xx in 0..out_size {
        let center = f64::from(in0) + (xx as f64 + 0.5) * scale;
        // `(int)` truncates toward zero.
        let xmin = ((center - support + 0.5) as i64).max(0);
        let xmax = ((center + support + 0.5) as i64).min(in_size as i64) - xmin;
        let xmax = xmax.max(0) as usize;
        let xmin = xmin as usize;
        let mut ww = 0.0;
        for (x, weight) in weights.iter_mut().enumerate().take(xmax) {
            let argument = ((x + xmin) as f64 - center + 0.5) * inv_filterscale;
            let w = lanczos_values.get_or_insert(argument)?;
            *weight = w;
            ww += w;
        }
        let k = &mut kk[xx * ksize..(xx + 1) * ksize];
        for (x, weight) in weights.iter().enumerate().take(xmax) {
            let w = if ww == 0.0 { *weight } else { *weight / ww };
            let scaled = w * f64::from(1u32 << PRECISION_BITS);
            k[x] = if w < 0.0 {
                (-0.5 + scaled) as i32
            } else {
                (0.5 + scaled) as i32
            };
        }
        bounds.push((xmin, xmax));
    }
    Ok(Coefficients { ksize, bounds, kk })
}

#[inline]
fn clip8(sum: i32) -> u8 {
    (sum >> PRECISION_BITS).clamp(0, 255) as u8
}

/// The horizontal pass over the rows `first_row..first_row + out_height`.
fn resample_horizontal(
    src: &Gray,
    first_row: usize,
    out_height: usize,
    coefficients: &Coefficients,
) -> Result<Gray, ImageError> {
    let out_width = coefficients.bounds.len();
    let len = out_width
        .checked_mul(out_height)
        .ok_or_else(allocation_error)?;
    let mut data = filled(len, 0u8)?;
    let rows = &src.data[first_row * src.width..(first_row + out_height) * src.width];
    dispatch!(Level::new(), simd => resample_horizontal_into(
        simd,
        rows,
        src.width,
        coefficients,
        &mut data,
    ));
    Ok(Gray {
        width: out_width,
        height: out_height,
        data,
    })
}

/// The loop of [`resample_horizontal`]. `rows` holds the input rows with
/// `width` pixels each, and `out` the output rows.
#[inline(always)]
fn resample_horizontal_into<S: Simd>(
    _simd: S,
    rows: &[u8],
    width: usize,
    coefficients: &Coefficients,
    out: &mut [u8],
) {
    let out_width = coefficients.bounds.len();
    for (row, out_row) in rows
        .chunks_exact(width)
        .zip(out.chunks_exact_mut(out_width))
    {
        for (xx, out) in out_row.iter_mut().enumerate() {
            let (xmin, count) = coefficients.bounds[xx];
            let k = &coefficients.kk[xx * coefficients.ksize..];
            let mut ss: i32 = 1 << (PRECISION_BITS - 1);
            for (pixel, weight) in row[xmin..xmin + count].iter().zip(k) {
                ss = ss.wrapping_add(i32::from(*pixel).wrapping_mul(*weight));
            }
            *out = clip8(ss);
        }
    }
}

/// The vertical pass. `shift` is subtracted from the first input row of
/// each output row.
fn resample_vertical(
    src: &Gray,
    coefficients: &Coefficients,
    shift: usize,
) -> Result<Gray, ImageError> {
    let width = src.width;
    let out_height = coefficients.bounds.len();
    let len = width.checked_mul(out_height).ok_or_else(allocation_error)?;
    let mut data = filled(len, 0u8)?;
    let mut sums = filled(width, 0i32)?;
    dispatch!(Level::new(), simd => resample_vertical_into(
        simd,
        src,
        coefficients,
        shift,
        &mut sums,
        &mut data,
    ));
    Ok(Gray {
        width,
        height: out_height,
        data,
    })
}

/// The loop of [`resample_vertical`]. `sums` is scratch space of `src.width`
/// values.
#[inline(always)]
fn resample_vertical_into<S: Simd>(
    _simd: S,
    src: &Gray,
    coefficients: &Coefficients,
    shift: usize,
    sums: &mut [i32],
    out: &mut [u8],
) {
    let width = src.width;
    // The sums are integers, so the order of the additions does not change
    // them. Add row by row, which reads the memory in order.
    for (yy, out_row) in out.chunks_exact_mut(width).enumerate() {
        let (ymin, count) = coefficients.bounds[yy];
        let ymin = ymin - shift;
        let k = &coefficients.kk[yy * coefficients.ksize..];
        sums.fill(1 << (PRECISION_BITS - 1));
        for (y, weight) in k.iter().enumerate().take(count) {
            let row = &src.data[(y + ymin) * width..(y + ymin + 1) * width];
            for (sum, pixel) in sums.iter_mut().zip(row) {
                *sum = sum.wrapping_add(i32::from(*pixel).wrapping_mul(*weight));
            }
        }
        for (out, sum) in out_row.iter_mut().zip(sums.iter()) {
            *out = clip8(*sum);
        }
    }
}

/// `Image.resize((width, height), Image.Resampling.LANCZOS)` of an `L`
/// image: `ImagingResampleInner` with the 8-bit passes.
pub(crate) fn resize_lanczos(src: &Gray, width: usize, height: usize) -> Result<Gray, ImageError> {
    if src.width == width && src.height == height {
        let mut data = buffer(src.data.len())?;
        data.extend_from_slice(&src.data);
        return Ok(Gray {
            width,
            height,
            data,
        });
    }
    let need_horizontal = width != src.width;
    let need_vertical = height != src.height;
    // Pillow runs the vertical pass first when the height shrinks more than
    // twice as much as the width.
    let dy = src.height as i64 - height as i64;
    let dx = src.width as i64 - width as i64;
    let horizontal_first = !(dy > 0 && dy > dx * 2);

    let vertical = ((need_horizontal && horizontal_first) || need_vertical)
        .then(|| coefficients(src.height, height))
        .transpose()?;
    if horizontal_first {
        let mut image = None;
        let mut shift = 0;
        if need_horizontal {
            let vertical = vertical.as_ref().expect("computed above");
            let first = vertical.bounds[0].0;
            let (last_min, last_count) = vertical.bounds[height - 1];
            let last = last_min + last_count;
            shift = first;
            let horizontal = coefficients(src.width, width)?;
            image = Some(resample_horizontal(src, first, last - first, &horizontal)?);
        }
        if need_vertical {
            let vertical = vertical.as_ref().expect("computed above");
            return resample_vertical(image.as_ref().unwrap_or(src), vertical, shift);
        }
        Ok(image.expect("resampled horizontally"))
    } else {
        let mut image = None;
        if need_vertical {
            let vertical = vertical.as_ref().expect("computed above");
            image = Some(resample_vertical(src, vertical, 0)?);
        }
        if need_horizontal {
            let horizontal = coefficients(src.width, width)?;
            let image = image.as_ref().unwrap_or(src);
            return resample_horizontal(image, 0, image.height, &horizontal);
        }
        Ok(image.expect("resampled vertically"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_to_luma() {
        assert_eq!(luma_of(0, 0, 0), 0);
        assert_eq!(luma_of(255, 255, 255), 255);
        assert_eq!(luma_of(255, 0, 0), 76);
        assert_eq!(luma_of(0, 255, 0), 150);
        assert_eq!(luma_of(0, 0, 255), 29);
    }

    #[test]
    fn converts_to_hsv() {
        assert_eq!(hsv_of(10, 10, 10), (0, 0, 10));
        assert_eq!(hsv_of(255, 0, 0), (0, 255, 255));
        assert_eq!(hsv_of(0, 255, 0), (85, 255, 255));
        assert_eq!(hsv_of(0, 0, 255), (170, 255, 255));
        // The pixel of the RGBA image in the module test of imagehash.
        assert_eq!(hsv_of(10, 200, 30), (89, 242, 200));
    }

    /// Checks every RGB color against `convert("L")` and `convert("HSV")` of
    /// Pillow 13.0. The expected values are weighted sums of the results of
    /// Pillow, color `i = r << 16 | g << 8 | b` with the weight
    /// `i * 0x9E3779B97F4A7C15 + 1`, and the channels of HSV at `3 * i + c`.
    #[test]
    fn converts_every_color_as_pillow() {
        const K: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut luma_sum = 0u64;
        let mut hsv_sum = 0u64;
        for i in 0..1u64 << 24 {
            let (r, g, b) = ((i >> 16) as u8, (i >> 8) as u8, i as u8);
            let weight = i.wrapping_mul(K).wrapping_add(1);
            luma_sum = luma_sum.wrapping_add(u64::from(luma_of(r, g, b)).wrapping_mul(weight));
            let (h, s, v) = hsv_of(r, g, b);
            for (c, value) in [h, s, v].into_iter().enumerate() {
                let weight = (3 * i + c as u64).wrapping_mul(K).wrapping_add(1);
                hsv_sum = hsv_sum.wrapping_add(u64::from(value).wrapping_mul(weight));
            }
        }
        assert_eq!(luma_sum, 0x177c_466b_3e7f_fb1a);
        assert_eq!(hsv_sum, 0x5c87_df64_baff_3e57);
    }

    #[test]
    fn rejects_a_coefficient_table_that_cannot_fit() {
        assert!(coefficients(10, usize::MAX / 7).is_err());
    }

    #[test]
    fn keeps_a_constant_image() {
        let src = Gray {
            width: 37,
            height: 23,
            data: vec![77; 37 * 23],
        };
        for (width, height) in [(8, 8), (9, 8), (8, 9), (32, 32), (64, 50), (3, 40)] {
            let out = resize_lanczos(&src, width, height).unwrap();
            assert_eq!((out.width, out.height), (width, height));
            assert!(out.data.iter().all(|&value| value == 77));
        }
    }

    #[test]
    fn lanczos_cache_distributes_past_65536_entries() {
        let mut cache = LanczosCache::new().unwrap();
        for i in 0..70_000u32 {
            let arg = f64::from(i) * (3.0 / 70_000.0);
            let value = cache.get_or_insert(arg).unwrap();
            assert_eq!(value.to_bits(), lanczos(arg).to_bits());
        }
        assert!(cache.entries.len() > 65_536);
        assert!(
            cache.entries[65_536..]
                .iter()
                .any(|&(k, _)| k != LanczosCache::EMPTY)
        );
    }
}
