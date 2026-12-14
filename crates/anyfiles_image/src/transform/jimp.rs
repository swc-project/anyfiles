// Port of @jimp/plugin-resize 0.22.12 src/modules/resize.js, the default
// resizer of `Jimp.resize` (MIT, Copyright (c) 2018 Oliver Moran; the
// resizer is JS-Image-Resizer by Grant Galitz, public domain).

//! The default resizer of jimp 0.22.
//!
//! The port keeps the arithmetic of the JavaScript code: `f64` for the
//! positions, the weights, and the counts of opaque weight, and `f32` for the
//! values that jimp stores in a `Float32Array` (the work benches of both
//! passes and the result of the width pass). Each `+=` on a `Float32Array`
//! element rounds the `f64` sum to `f32`. The height pass stores
//! `Math.round(v)` in a `Uint8Array`, which keeps `v` modulo 256. When only
//! the width changes, jimp copies the `Float32Array` of the width pass with
//! `Buffer.from`, which truncates each value toward zero, modulo 256.
//!
//! A read past the end of a typed array gives `undefined` in JavaScript. The
//! port reads such a value as NaN, which has the same effect in every
//! expression where jimp can read past the end.

use fearless_simd::{Level, Simd};

use crate::error::ImageError;
use crate::simd::dispatch;

/// Reads `buffer[index]`, or NaN (JavaScript `undefined`) past the end.
#[inline]
fn read_u8(buffer: &[u8], index: usize) -> f64 {
    buffer
        .get(index)
        .map_or(f64::NAN, |&value| f64::from(value))
}

/// Reads `buffer[index]`, or NaN (JavaScript `undefined`) past the end.
#[inline]
fn read_f32(buffer: &[f32], index: usize) -> f64 {
    buffer
        .get(index)
        .map_or(f64::NAN, |&value| f64::from(value))
}

/// The truth value of a JavaScript number: false for 0 and NaN.
#[inline]
fn truthy(value: f64) -> bool {
    value != 0.0 && !value.is_nan()
}

/// JavaScript `Math.round`: the nearest integer, and the larger one for a
/// tie.
#[inline]
pub(crate) fn js_round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

/// The JavaScript conversion `ToUint8`: truncate toward zero, then modulo
/// 256. NaN and infinities give 0.
#[inline]
fn to_uint8(value: f64) -> u8 {
    if !value.is_finite() {
        return 0;
    }
    // The values of the resizer are far smaller than 2^63, so `as i64`
    // truncates toward zero and `as u8` keeps the low 8 bits (modulo 256).
    (value as i64) as u8
}

/// Writes `value` to `buffer[index]`. JavaScript ignores a write past the end
/// of a typed array.
#[inline]
fn write<T>(buffer: &mut [T], index: usize, value: T) {
    if let Some(slot) = buffer.get_mut(index) {
        *slot = value;
    }
}

#[cold]
#[inline(never)]
fn alloc_error(len: usize) -> ImageError {
    ImageError::invalid_image(format!(
        "cannot allocate a buffer of {len} values for the resize"
    ))
}

fn alloc<T: Copy>(len: usize, value: T) -> Result<Vec<T>, ImageError> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(len)
        .map_err(|_| alloc_error(len))?;
    buffer.resize(len, value);
    Ok(buffer)
}

/// The sizes of one resize, in the names of jimp.
#[derive(Clone, Copy)]
struct Sizes {
    width_original: usize,
    height_original: usize,
    target_width: usize,
    target_height: usize,
}

impl Sizes {
    /// `targetWidthMultipliedByChannels`.
    fn target_row(self) -> usize {
        self.target_width * 4
    }

    /// `originalWidthMultipliedByChannels`.
    fn original_row(self) -> usize {
        self.width_original * 4
    }

    /// `widthPassResultSize`. It can be larger than the original and the
    /// final sizes, so the product does not always fit in `usize` on a
    /// 32-bit target.
    fn width_pass_size(self) -> Result<usize, ImageError> {
        self.target_row()
            .checked_mul(self.height_original)
            .ok_or_else(|| {
                ImageError::invalid_image("the resize needs more memory than the address space")
            })
    }

    /// `finalResultSize`.
    fn final_size(self) -> usize {
        self.target_row() * self.target_height
    }
}

/// Resizes RGBA pixels as `Jimp.resize(target_width, target_height)` of jimp
/// 0.22 does, with its default mode. Every size must be 1 or more, and
/// `data` must have `width * height * 4` bytes.
pub(crate) fn resize(
    data: &[u8],
    width: u32,
    height: u32,
    target_width: u32,
    target_height: u32,
) -> Result<Vec<u8>, ImageError> {
    let sizes = Sizes {
        width_original: width as usize,
        height_original: height as usize,
        target_width: target_width as usize,
        target_height: target_height as usize,
    };
    if width == target_width {
        if height == target_height {
            return Ok(data.to_vec());
        }
        // Every u8 is exact in f32, so converting here shares one height pass
        // with the width-then-height path without changing any arithmetic.
        let mut floats = Vec::new();
        floats
            .try_reserve_exact(data.len())
            .map_err(|_| alloc_error(data.len()))?;
        floats.extend(data.iter().map(|&value| f32::from(value)));
        return resize_height(&floats, sizes);
    }
    let width_pass = if width > target_width {
        resize_width_area(data, sizes)?
    } else {
        resize_width_interpolated(data, sizes)?
    };
    if height == target_height {
        // `Buffer.from(Float32Array)`.
        let mut out = alloc(width_pass.len(), 0u8)?;
        dispatch!(Level::new(), simd => truncate_row(simd, &width_pass, &mut out));
        return Ok(out);
    }
    resize_height(&width_pass, sizes)
}

fn resize_height(buffer: &[f32], sizes: Sizes) -> Result<Vec<u8>, ImageError> {
    if sizes.height_original > sizes.target_height {
        resize_height_area(buffer, sizes)
    } else {
        resize_height_interpolated(buffer, sizes)
    }
}

/// `_resizeWidthRGBChannels` with four channels: the area average when the
/// width gets smaller.
fn resize_width_area(buffer: &[u8], sizes: Sizes) -> Result<Vec<f32>, ImageError> {
    let ratio_weight = sizes.width_original as f64 / sizes.target_width as f64;
    let ratio_weight_divisor = 1.0 / ratio_weight;
    let original_row = sizes.original_row();
    let target_row = sizes.target_row();
    let rows = sizes.height_original;
    // `outputWidthWorkBench`, `widthBuffer`, and
    // `outputWidthWorkBenchOpaquePixelsCount`.
    let mut output = alloc(rows * 4, 0f32)?;
    let mut output_buffer = alloc(sizes.width_pass_size()?, 0f32)?;
    let mut trustworthy = alloc(rows, 0f64)?;

    let mut actual_position = 0f64;
    let mut current_position = 0f64;
    let mut output_offset = 0usize;
    loop {
        output.fill(0.0);
        trustworthy.fill(0.0);
        let mut weight = ratio_weight;
        loop {
            let amount_to_next = 1.0 + actual_position - current_position;
            let multiplier = weight.min(amount_to_next);
            let start = actual_position as usize;
            for (line, (sums, count)) in output
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(trustworthy.iter_mut())
                .enumerate()
            {
                let offset = start + line * original_row;
                let r = read_u8(buffer, offset);
                let g = read_u8(buffer, offset + 1);
                let b = read_u8(buffer, offset + 2);
                let a = read_u8(buffer, offset + 3);
                let opaque = truthy(a);
                // Ignore r, g, and b of a pixel that is fully transparent.
                for (sum, value) in sums.iter_mut().zip([r, g, b]) {
                    let value = if opaque { value } else { 0.0 };
                    *sum = (f64::from(*sum) + value * multiplier) as f32;
                }
                sums[3] = (f64::from(sums[3]) + a * multiplier) as f32;
                *count += if opaque { multiplier } else { 0.0 };
            }
            if weight >= amount_to_next {
                actual_position += 4.0;
                current_position = actual_position;
                weight -= amount_to_next;
            } else {
                current_position += weight;
                break;
            }
            if !(weight > 0.0 && actual_position < original_row as f64) {
                break;
            }
        }
        for (line, (sums, &count)) in output
            .as_chunks::<4>()
            .0
            .iter()
            .zip(trustworthy.iter())
            .enumerate()
        {
            let offset = output_offset + line * target_row;
            let multiplier = if truthy(count) { 1.0 / count } else { 0.0 };
            for (channel, &sum) in sums[..3].iter().enumerate() {
                write(
                    &mut output_buffer,
                    offset + channel,
                    (f64::from(sum) * multiplier) as f32,
                );
            }
            write(
                &mut output_buffer,
                offset + 3,
                (f64::from(sums[3]) * ratio_weight_divisor) as f32,
            );
        }
        output_offset += 4;
        if output_offset >= target_row {
            break;
        }
    }
    Ok(output_buffer)
}

/// `_resizeHeightRGBChannels` with four channels: the area average when the
/// height gets smaller.
fn resize_height_area(buffer: &[f32], sizes: Sizes) -> Result<Vec<u8>, ImageError> {
    let ratio_weight = sizes.height_original as f64 / sizes.target_height as f64;
    let ratio_weight_divisor = 1.0 / ratio_weight;
    let target_row = sizes.target_row();
    let width_pass_size = sizes.width_pass_size()? as f64;
    let final_size = sizes.final_size();
    // `outputHeightWorkBench`, `heightBuffer`, and
    // `outputHeightWorkBenchOpaquePixelsCount`.
    let mut output = alloc(target_row, 0f32)?;
    let mut output_buffer = alloc(final_size, 0u8)?;
    let mut trustworthy = alloc(sizes.target_width, 0f64)?;
    let level = Level::new();

    let mut actual_position = 0f64;
    let mut current_position = 0f64;
    let mut output_offset = 0usize;
    loop {
        output.fill(0.0);
        trustworthy.fill(0.0);
        let mut weight = ratio_weight;
        loop {
            let amount_to_next = 1.0 + actual_position - current_position;
            let multiplier = weight.min(amount_to_next);
            let start = actual_position as usize;
            for (column, (sums, count)) in output
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(trustworthy.iter_mut())
                .enumerate()
            {
                let caret = start + column * 4;
                let r = read_f32(buffer, caret);
                let g = read_f32(buffer, caret + 1);
                let b = read_f32(buffer, caret + 2);
                let a = read_f32(buffer, caret + 3);
                let opaque = truthy(a);
                for (sum, value) in sums.iter_mut().zip([r, g, b]) {
                    let value = if opaque { value } else { 0.0 };
                    *sum = (f64::from(*sum) + value * multiplier) as f32;
                }
                sums[3] = (f64::from(sums[3]) + a * multiplier) as f32;
                *count += if opaque { multiplier } else { 0.0 };
            }
            if weight >= amount_to_next {
                actual_position += target_row as f64;
                current_position = actual_position;
                weight -= amount_to_next;
            } else {
                current_position += weight;
                break;
            }
            if !(weight > 0.0 && actual_position < width_pass_size) {
                break;
            }
        }
        if let Some(row) = output_buffer.get_mut(output_offset..output_offset + output.len()) {
            dispatch!(level, simd => finish_row_area(
                simd,
                &output,
                &trustworthy,
                ratio_weight_divisor,
                row,
            ));
        } else {
            finish_row_area_fallback(
                &output,
                &trustworthy,
                ratio_weight_divisor,
                &mut output_buffer,
                output_offset,
            );
        }
        output_offset += target_row;
        if output_offset >= final_size {
            break;
        }
    }
    Ok(output_buffer)
}

/// Writes `to_uint8` of each value of `values` to `out`, as
/// `Buffer.from(Float32Array)`. `dispatch!` compiles it for each SIMD level
/// of the CPU, as [`finish_row_area`].
#[inline(always)]
fn truncate_row<S: Simd>(_simd: S, values: &[f32], out: &mut [u8]) {
    for (out, &value) in out.iter_mut().zip(values) {
        *out = to_uint8(f64::from(value));
    }
}

#[inline(always)]
fn finish_pixel_area(sums: &[f32; 4], count: f64, ratio_weight_divisor: f64) -> [u8; 4] {
    let multiplier = if truthy(count) { 1.0 / count } else { 0.0 };
    [
        to_uint8(js_round(f64::from(sums[0]) * multiplier)),
        to_uint8(js_round(f64::from(sums[1]) * multiplier)),
        to_uint8(js_round(f64::from(sums[2]) * multiplier)),
        to_uint8(js_round(f64::from(sums[3]) * ratio_weight_divisor)),
    ]
}

/// Writes the row of the work bench of [`resize_height_area`] to `row`.
/// `dispatch!` compiles it for each SIMD level of the CPU. On x86-64, SSE2
/// has no rounding instruction, so the baseline build calls a function for
/// each `floor`. The AVX2 and AVX-512 levels round with one instruction. The
/// results are the same on each level.
#[inline(always)]
fn finish_row_area<S: Simd>(
    _simd: S,
    output: &[f32],
    trustworthy: &[f64],
    ratio_weight_divisor: f64,
    row: &mut [u8],
) {
    let sums = output.as_chunks::<4>().0;
    for ((pixel, sums), &count) in row
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(sums)
        .zip(trustworthy)
    {
        *pixel = finish_pixel_area(sums, count, ratio_weight_divisor);
    }
}

/// Out-of-bounds fallback for [`finish_row_area`], kept scalar outside
/// `dispatch!`.
#[cold]
#[inline(never)]
fn finish_row_area_fallback(
    output: &[f32],
    trustworthy: &[f64],
    ratio_weight_divisor: f64,
    output_buffer: &mut [u8],
    offset: usize,
) {
    let sums = output.as_chunks::<4>().0;
    for (column, (sums, &count)) in sums.iter().zip(trustworthy).enumerate() {
        for (channel, value) in finish_pixel_area(sums, count, ratio_weight_divisor)
            .into_iter()
            .enumerate()
        {
            write(output_buffer, offset + column * 4 + channel, value);
        }
    }
}

/// Writes `to_uint8(js_round(first * first_weight + second * second_weight))`
/// of each value to `out`, or `to_uint8(js_round(first))` when `second` is
/// `None`. `dispatch!` compiles it for each SIMD level of the CPU, as
/// [`finish_row_area`].
#[inline(always)]
fn interpolate_row<S: Simd>(
    _simd: S,
    first_row: &[f32],
    second: Option<(&[f32], f64, f64)>,
    out: &mut [u8],
) {
    match second {
        None => {
            for (out, &value) in out.iter_mut().zip(first_row) {
                *out = to_uint8(js_round(f64::from(value)));
            }
        }
        Some((second_row, first_weight, second_weight)) => {
            for ((out, &a), &b) in out.iter_mut().zip(first_row).zip(second_row) {
                let value = f64::from(a) * first_weight + f64::from(b) * second_weight;
                *out = to_uint8(js_round(value));
            }
        }
    }
}

/// Out-of-bounds fallback for [`interpolate_row`], kept scalar outside
/// `dispatch!`.
#[cold]
#[inline(never)]
fn interpolate_row_fallback(
    buffer: &[f32],
    first: usize,
    second: Option<(usize, f64, f64)>,
    out: &mut [u8],
) {
    match second {
        None => {
            for (index, out) in out.iter_mut().enumerate() {
                *out = to_uint8(js_round(read_f32(buffer, first + index)));
            }
        }
        Some((second, first_weight, second_weight)) => {
            for (index, out) in out.iter_mut().enumerate() {
                let value = read_f32(buffer, first + index) * first_weight
                    + read_f32(buffer, second + index) * second_weight;
                *out = to_uint8(js_round(value));
            }
        }
    }
}

/// `_resizeWidthInterpolatedRGBChannels` with four channels: linear
/// interpolation when the width gets larger.
fn resize_width_interpolated(buffer: &[u8], sizes: Sizes) -> Result<Vec<f32>, ImageError> {
    let ratio_weight = sizes.width_original as f64 / sizes.target_width as f64;
    let original_row = sizes.original_row();
    let target_row = sizes.target_row();
    let rows = sizes.height_original;
    let mut output_buffer = alloc(sizes.width_pass_size()?, 0f32)?;

    let mut weight = 0f64;
    let mut target_position = 0usize;
    // Only the first source pixel is valid at the start.
    while weight < 1.0 / 3.0 {
        for line in 0..rows {
            let final_offset = target_position + line * target_row;
            let pixel_offset = line * original_row;
            for channel in 0..4 {
                let value = read_u8(buffer, pixel_offset + channel);
                write(&mut output_buffer, final_offset + channel, value as f32);
            }
        }
        target_position += 4;
        weight += ratio_weight;
    }
    weight -= 1.0 / 3.0;
    let stop = sizes.width_original as f64 - 1.0;
    while weight < stop {
        let second_weight = weight % 1.0;
        let first_weight = 1.0 - second_weight;
        let start = weight.floor() as usize * 4;
        for line in 0..rows {
            let final_offset = target_position + line * target_row;
            let pixel_offset = start + line * original_row;
            for channel in 0..4 {
                let value = read_u8(buffer, pixel_offset + channel) * first_weight
                    + read_u8(buffer, pixel_offset + 4 + channel) * second_weight;
                write(&mut output_buffer, final_offset + channel, value as f32);
            }
        }
        target_position += 4;
        weight += ratio_weight;
    }
    // Only the last source pixel is valid at the end.
    let last = original_row - 4;
    while target_position < target_row {
        for line in 0..rows {
            let final_offset = target_position + line * target_row;
            let pixel_offset = last + line * original_row;
            for channel in 0..4 {
                let value = read_u8(buffer, pixel_offset + channel);
                write(&mut output_buffer, final_offset + channel, value as f32);
            }
        }
        target_position += 4;
    }
    Ok(output_buffer)
}

/// `resizeHeightInterpolated`: linear interpolation when the height gets
/// larger.
fn resize_height_interpolated(buffer: &[f32], sizes: Sizes) -> Result<Vec<u8>, ImageError> {
    let ratio_weight = sizes.height_original as f64 / sizes.target_height as f64;
    let target_row = sizes.target_row();
    let final_size = sizes.final_size();
    let mut output_buffer = alloc(final_size, 0u8)?;

    let level = Level::new();
    // Each pass of jimp writes one row of `target_row` values. A row past
    // the end of the buffer is lost, as a write past the end of a typed
    // array. The scratch row takes these writes.
    let mut lost = Vec::new();
    let mut weight = 0f64;
    let mut final_offset = 0usize;
    let mut row = |final_offset: &mut usize, first: usize, second: Option<(usize, f64, f64)>| {
        let out = match output_buffer.get_mut(*final_offset..*final_offset + target_row) {
            Some(out) => out,
            None => {
                lost.resize(target_row, 0);
                &mut lost[..]
            }
        };
        let in_bounds = buffer
            .get(first..first + target_row)
            .and_then(|first_row| match second {
                None => Some((first_row, None)),
                Some((second_offset, first_weight, second_weight)) => buffer
                    .get(second_offset..second_offset + target_row)
                    .map(|second_row| (first_row, Some((second_row, first_weight, second_weight)))),
            });
        if let Some((first_row, second_row)) = in_bounds {
            dispatch!(level, simd => interpolate_row(simd, first_row, second_row, out));
        } else {
            interpolate_row_fallback(buffer, first, second, out);
        }
        *final_offset += target_row;
    };
    while weight < 1.0 / 3.0 {
        row(&mut final_offset, 0, None);
        weight += ratio_weight;
    }
    weight -= 1.0 / 3.0;
    let stop = sizes.height_original - 1;
    while weight < stop as f64 {
        let second_weight = weight % 1.0;
        let first_weight = 1.0 - second_weight;
        let first = weight.floor() as usize * target_row;
        let second = first + target_row;
        row(
            &mut final_offset,
            first,
            Some((second, first_weight, second_weight)),
        );
        weight += ratio_weight;
    }
    while final_offset < final_size {
        row(&mut final_offset, stop * target_row, None);
    }
    Ok(output_buffer)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::palette::test_support::{Kind, test_pixels};

    /// The 32-bit FNV-1a hash, as `fnv1a` of the reference scripts.
    pub(crate) fn fnv1a(data: &[u8]) -> u32 {
        data.iter().fold(0x811c_9dc5, |hash, &byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        })
    }

    pub(crate) fn kind(name: &str) -> Kind {
        match name {
            "photo" => Kind::Photo,
            "alpha" => Kind::Alpha,
            _ => Kind::FewColors,
        }
    }

    pub(crate) fn rgba(name: &str, seed: u32, width: u32, height: u32) -> Vec<u8> {
        test_pixels(seed, width, height, kind(name))
            .iter()
            .flat_map(|color| color.to_rgba())
            .collect()
    }

    /// `tests/palette-reference/jimp_resize.mjs`: `Jimp.resize(w, h)`.
    const RESIZES: &[(&str, u32, u32, u32, u32, u32, u32)] = &[
        ("photo", 1, 37, 23, 12, 7, 0xcb37c30c),
        ("photo", 2, 37, 23, 37, 5, 0xa790d52a),
        ("photo", 3, 37, 23, 5, 23, 0x14dfb92d),
        ("photo", 4, 13, 9, 40, 31, 0xb6eb77f2),
        ("photo", 5, 13, 9, 40, 4, 0xcc87b28a),
        ("photo", 6, 13, 9, 3, 30, 0xb551be26),
        ("photo", 7, 13, 9, 13, 30, 0x2292fbe8),
        ("photo", 8, 13, 9, 40, 9, 0x14c24d12),
        ("alpha", 9, 41, 29, 9, 6, 0xffa33639),
        ("alpha", 10, 41, 29, 41, 3, 0x6f85ed98),
        ("alpha", 11, 41, 29, 3, 29, 0x0d806eb0),
        ("alpha", 12, 10, 8, 33, 27, 0x12adf0d3),
        ("alpha", 13, 64, 48, 63, 47, 0x7a2bce46),
        ("few-colors", 14, 50, 50, 7, 7, 0xc6ec8752),
        ("photo", 15, 1, 1, 1, 3, 0x488d267d),
        ("photo", 16, 1, 1, 4, 1, 0xca354e85),
        ("alpha", 17, 5, 1, 1, 1, 0xc8f36ca6),
        ("alpha", 18, 1, 7, 1, 2, 0xea3a9005),
        ("photo", 19, 100, 3, 3, 100, 0xc9e0df8f),
        ("alpha", 20, 300, 200, 61, 41, 0x5c081783),
    ];

    #[test]
    fn matches_jimp() {
        for &(name, seed, width, height, target_width, target_height, hash) in RESIZES {
            let data = rgba(name, seed, width, height);
            let resized = resize(&data, width, height, target_width, target_height).unwrap();
            assert_eq!(resized.len(), (target_width * target_height * 4) as usize);
            assert_eq!(
                fnv1a(&resized),
                hash,
                "{name} {seed} {width}x{height} -> {target_width}x{target_height}"
            );
        }
    }

    #[test]
    fn rejects_a_width_pass_that_does_not_fit_in_memory() {
        // On a 32-bit target, a 1 x 10,000,000 image resized to 108 x 1 has
        // a final size of 432 bytes and a width pass of 4,320,000,000
        // values.
        let sizes = Sizes {
            width_original: 1,
            height_original: usize::MAX / 2,
            target_width: 108,
            target_height: 1,
        };
        assert!(matches!(
            sizes.width_pass_size(),
            Err(ImageError::InvalidImage { .. })
        ));
        let sizes = Sizes {
            height_original: 5,
            ..sizes
        };
        assert_eq!(sizes.width_pass_size().unwrap(), 2160);
    }

    #[test]
    fn same_size_copies() {
        let data = rgba("alpha", 3, 7, 5);
        assert_eq!(resize(&data, 7, 5, 7, 5).unwrap(), data);
    }

    #[test]
    fn ignores_the_color_of_transparent_pixels() {
        // One opaque pixel and one transparent pixel: the color is the color
        // of the opaque pixel, and the alpha is the mean, 127.5. jimp
        // truncates it when only the width changes, and rounds it when the
        // height changes. The values come from jimp 0.22.12.
        let data = [10, 20, 30, 255, 200, 200, 200, 0];
        assert_eq!(resize(&data, 2, 1, 1, 1).unwrap(), [10, 20, 30, 127]);
        assert_eq!(resize(&data, 1, 2, 1, 1).unwrap(), [10, 20, 30, 128]);
        // No opaque weight: r, g, and b are 0.
        assert_eq!(
            resize(&[9, 9, 9, 0, 7, 7, 7, 0], 2, 1, 1, 1).unwrap(),
            [0; 4]
        );
    }

    #[test]
    fn rounds_like_javascript() {
        assert_eq!(js_round(0.5), 1.0);
        assert_eq!(js_round(-0.5), 0.0);
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert!(js_round(f64::NAN).is_nan());
        assert_eq!(to_uint8(255.9), 255);
        assert_eq!(to_uint8(256.5), 0);
        assert_eq!(to_uint8(-1.0), 255);
        assert_eq!(to_uint8(-0.5), 0);
        assert_eq!(to_uint8(f64::NAN), 0);
    }
}
