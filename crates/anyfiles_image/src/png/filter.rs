//! The scanline filters of the PNG encoder.

use fearless_simd::{Level, prelude::*};

use crate::simd::dispatch;

/// A filter type of the PNG specification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowFilter {
    None = 0,
    Sub = 1,
    Up = 2,
    Average = 3,
    Paeth = 4,
}

/// How the encoder selects the filter of each row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FilterMode {
    /// The same filter for every row.
    Fixed(RowFilter),
    /// For each row, the filter with the smallest sum of the absolute
    /// values of the filtered bytes as signed bytes. This is the heuristic
    /// of libpng and of the `png` crate.
    Adaptive,
}

/// Filters the rows of `data`. Each output row is the filter type byte
/// followed by `stride` filtered bytes. `bpp` is the number of bytes of one
/// pixel, at least 1.
pub(super) fn filter_image(data: &[u8], stride: usize, bpp: usize, mode: FilterMode) -> Vec<u8> {
    let height = data.len() / stride;
    let mut out = vec![0; height * (stride + 1)];
    if mode == FilterMode::Fixed(RowFilter::None) {
        for (y, out) in out.chunks_exact_mut(stride + 1).enumerate() {
            out[0] = RowFilter::None as u8;
            out[1..].copy_from_slice(&data[y * stride..(y + 1) * stride]);
        }
        return out;
    }
    let adaptive = mode == FilterMode::Adaptive;
    let mut rows = Rows::new(stride, adaptive);
    let level = Level::new();
    for (y, out_row) in out.chunks_exact_mut(stride + 1).enumerate() {
        let previous = y.checked_sub(1).map_or(rows.zero.as_slice(), |y| {
            &data[y * stride..(y + 1) * stride]
        });
        let current = &data[y * stride..(y + 1) * stride];
        let (kind, dst) = out_row
            .split_first_mut()
            .expect("a row has a filter type byte");
        match mode {
            FilterMode::Fixed(filter) => {
                apply_row(level, filter, bpp, previous, current, dst);
                *kind = filter as u8;
            }
            FilterMode::Adaptive => {
                let mut best_filter = RowFilter::None;
                let mut best_cost = cost_slice(level, current);
                if best_cost > 0 {
                    for filter in [
                        RowFilter::Up,
                        RowFilter::Sub,
                        RowFilter::Average,
                        RowFilter::Paeth,
                    ] {
                        if let Some(cost) = apply_row_within(
                            level,
                            filter,
                            bpp,
                            previous,
                            current,
                            &mut rows.candidate,
                            best_cost,
                        ) {
                            best_filter = filter;
                            best_cost = cost;
                            std::mem::swap(&mut rows.best, &mut rows.candidate);
                            if best_cost == 0 {
                                break;
                            }
                        }
                    }
                }
                if best_filter == RowFilter::None {
                    dst.copy_from_slice(current);
                } else {
                    dst.copy_from_slice(&rows.best);
                }
                *kind = best_filter as u8;
            }
        }
    }
    out
}

/// The scratch buffers of [`filter_image`].
struct Rows {
    zero: Vec<u8>,
    best: Vec<u8>,
    candidate: Vec<u8>,
}

impl Rows {
    fn new(stride: usize, adaptive: bool) -> Self {
        Self {
            zero: vec![0; stride],
            best: if adaptive {
                vec![0; stride]
            } else {
                Vec::new()
            },
            candidate: if adaptive {
                vec![0; stride]
            } else {
                Vec::new()
            },
        }
    }
}

/// The chunk size for adaptive filtering. 256 bytes fit in L1 cache and
/// `256 * 128` fits in `u16` without overflow.
const CHUNK: usize = 256;

/// The sum of the absolute values of the bytes as signed bytes, for a chunk
/// of at most [`CHUNK`] bytes.
///
/// Each byte `b` contributes `(b as i8).unsigned_abs()`. Those magnitudes are
/// added in `u16` lanes and then reduced to one `u16`. `CHUNK * 128` fits in
/// `u16`, and wrapping `u16` addition is associative, so the total matches a
/// scalar `u16` accumulator.
#[inline(always)]
fn cost_chunk_with<S: Simd>(simd: S, chunk: &[u8]) -> u64 {
    let width = vector_len::<S>();
    let mut pieces = chunk.chunks_exact(width);
    let mut sum = 0u16;
    if chunk.len() >= width {
        // Each widened lane receives one byte from each vector. A full chunk
        // puts at most `CHUNK / width` values in a lane, so the lane sum fits
        // in `u16`.
        let mut low = S::u16s::splat(simd, 0);
        let mut high = S::u16s::splat(simd, 0);
        for piece in pieces.by_ref() {
            let bytes = S::u8s::from_slice(simd, piece);
            // `unsigned_abs` of `i8::MIN` is 128. The bit pattern matches
            // `(byte as i8).unsigned_abs()`.
            let magnitude: S::u8s = bytes.cast_signed().unsigned_abs();
            let (part_low, part_high) = magnitude.widen();
            low += part_low;
            high += part_high;
        }
        sum += low.reduce_sum() + high.reduce_sum();
    }
    for &byte in pieces.remainder() {
        sum += u16::from((byte as i8).unsigned_abs());
    }
    u64::from(sum)
}

#[inline(never)]
fn cost_chunk(level: Level, chunk: &[u8]) -> u64 {
    dispatch!(level, simd => cost_chunk_with(simd, chunk))
}

/// The sum of the absolute values of the bytes as signed bytes.
fn cost_slice(level: Level, row: &[u8]) -> u64 {
    let mut total = 0u64;
    for chunk in row.chunks(CHUNK) {
        total += cost_chunk(level, chunk);
    }
    total
}

/// Applies `filter` to the first `bpp` bytes of `current` (where the left
/// pixel is zero). Only 1 to 4 bytes per row, so kept scalar outside
/// `dispatch!`.
fn apply_first(filter: RowFilter, previous: &[u8], current: &[u8], first: &mut [u8]) {
    match filter {
        RowFilter::None | RowFilter::Sub => first.copy_from_slice(&current[..first.len()]),
        RowFilter::Up | RowFilter::Paeth => {
            for ((out, &x), &b) in first.iter_mut().zip(current).zip(previous) {
                *out = x.wrapping_sub(b);
            }
        }
        RowFilter::Average => {
            for ((out, &x), &b) in first.iter_mut().zip(current).zip(previous) {
                *out = x.wrapping_sub(b / 2);
            }
        }
    }
}

/// Applies `filter` to a slice of bytes after the first pixel.
///
/// Each filtered byte depends only on the bytes at the same index of `tail`,
/// `left`, `up`, and `up_left`. Full vectors use `simd`. The bytes after the
/// last full vector use the same scalar formulas.
#[inline(always)]
fn apply_tail_with<S: Simd>(
    simd: S,
    filter: RowFilter,
    tail: &[u8],
    left: &[u8],
    up: &[u8],
    up_left: &[u8],
    out: &mut [u8],
) {
    match filter {
        RowFilter::None => unreachable!(),
        RowFilter::Sub => sub_bytes(simd, tail, left, out),
        RowFilter::Up => sub_bytes(simd, tail, up, out),
        RowFilter::Average => average_bytes(simd, tail, left, up, out),
        RowFilter::Paeth => paeth_bytes(simd, tail, left, up, up_left, out),
    }
}

/// The number of bytes in one native vector of `S`.
#[inline(always)]
fn vector_len<S: Simd>() -> usize {
    S::u8s::LEN
}

/// Writes `x.wrapping_sub(predictor)` for each byte.
#[inline(always)]
fn sub_bytes<S: Simd>(simd: S, current: &[u8], predictor: &[u8], out: &mut [u8]) {
    let width = vector_len::<S>();
    let mut current_chunks = current.chunks_exact(width);
    let mut predictor_chunks = predictor.chunks_exact(width);
    let mut out_chunks = out.chunks_exact_mut(width);
    for ((x, p), dst) in (&mut current_chunks)
        .zip(&mut predictor_chunks)
        .zip(&mut out_chunks)
    {
        let xv = S::u8s::from_slice(simd, x);
        let pv = S::u8s::from_slice(simd, p);
        (xv - pv).store_slice(dst);
    }
    for ((dst, &x), &p) in out_chunks
        .into_remainder()
        .iter_mut()
        .zip(current_chunks.remainder())
        .zip(predictor_chunks.remainder())
    {
        *dst = x.wrapping_sub(p);
    }
}

/// Writes the Average predictor. `(a & b) + ((a ^ b) >> 1)` is `floor((a + b) / 2)`
/// and the sum fits in one byte.
#[inline(always)]
fn average_bytes<S: Simd>(simd: S, current: &[u8], left: &[u8], up: &[u8], out: &mut [u8]) {
    let width = vector_len::<S>();
    let mut current_chunks = current.chunks_exact(width);
    let mut left_chunks = left.chunks_exact(width);
    let mut up_chunks = up.chunks_exact(width);
    let mut out_chunks = out.chunks_exact_mut(width);
    for (((x, a), b), dst) in (&mut current_chunks)
        .zip(&mut left_chunks)
        .zip(&mut up_chunks)
        .zip(&mut out_chunks)
    {
        let xv = S::u8s::from_slice(simd, x);
        let av = S::u8s::from_slice(simd, a);
        let bv = S::u8s::from_slice(simd, b);
        let average = (av & bv) + ((av ^ bv) >> 1);
        (xv - average).store_slice(dst);
    }
    for (((dst, &x), &a), &b) in out_chunks
        .into_remainder()
        .iter_mut()
        .zip(current_chunks.remainder())
        .zip(left_chunks.remainder())
        .zip(up_chunks.remainder())
    {
        *dst = x.wrapping_sub((a & b) + ((a ^ b) >> 1));
    }
}

/// The Paeth predictor for one vector. The comparisons use the same order as
/// [`paeth`], so equal distances select the same neighbor.
#[inline(always)]
fn paeth_vector<S: Simd>(simd: S, a: S::u8s, b: S::u8s, c: S::u8s) -> S::u8s {
    let pa = b.max(c) - b.min(c);
    let pb = a.max(c) - a.min(c);
    let same_side = a.simd_lt(c).simd_eq(c.simd_lt(b));
    let near = pa.max(pb) - pa.min(pb);
    let pc = same_side.select(near, S::u8s::splat(simd, 255));
    let choose_a = pa.simd_le(pb) & pa.simd_le(pc);
    let choose_b = pb.simd_le(pc);
    choose_a.select(a, choose_b.select(b, c))
}

/// Writes the Paeth predictor.
#[inline(always)]
fn paeth_bytes<S: Simd>(
    simd: S,
    current: &[u8],
    left: &[u8],
    up: &[u8],
    up_left: &[u8],
    out: &mut [u8],
) {
    let width = vector_len::<S>();
    let mut current_chunks = current.chunks_exact(width);
    let mut left_chunks = left.chunks_exact(width);
    let mut up_chunks = up.chunks_exact(width);
    let mut up_left_chunks = up_left.chunks_exact(width);
    let mut out_chunks = out.chunks_exact_mut(width);
    for ((((x, a), b), c), dst) in (&mut current_chunks)
        .zip(&mut left_chunks)
        .zip(&mut up_chunks)
        .zip(&mut up_left_chunks)
        .zip(&mut out_chunks)
    {
        let xv = S::u8s::from_slice(simd, x);
        let av = S::u8s::from_slice(simd, a);
        let bv = S::u8s::from_slice(simd, b);
        let cv = S::u8s::from_slice(simd, c);
        (xv - paeth_vector(simd, av, bv, cv)).store_slice(dst);
    }
    for ((((dst, &x), &a), &b), &c) in out_chunks
        .into_remainder()
        .iter_mut()
        .zip(current_chunks.remainder())
        .zip(left_chunks.remainder())
        .zip(up_chunks.remainder())
        .zip(up_left_chunks.remainder())
    {
        *dst = x.wrapping_sub(paeth(a, b, c));
    }
}

#[inline(never)]
fn apply_tail(
    level: Level,
    filter: RowFilter,
    tail: &[u8],
    left: &[u8],
    up: &[u8],
    up_left: &[u8],
    out: &mut [u8],
) {
    dispatch!(level, simd => apply_tail_with(simd, filter, tail, left, up, up_left, out));
}

/// Writes the filtered bytes of `current` into `out`.
fn apply_row(
    level: Level,
    filter: RowFilter,
    bpp: usize,
    previous: &[u8],
    current: &[u8],
    out: &mut [u8],
) {
    let len = current.len();
    let prefix = bpp.min(len);
    let (first, rest) = out.split_at_mut(prefix);
    apply_first(filter, previous, current, first);
    apply_tail(
        level,
        filter,
        &current[prefix..],
        &current[..len - prefix],
        &previous[prefix..],
        &previous[..len - prefix],
        rest,
    );
}

/// Applies `filter` to `current` into `out` and returns its cost if it is
/// strictly less than `limit`. Stops early once the running cost reaches
/// `limit`.
fn apply_row_within(
    level: Level,
    filter: RowFilter,
    bpp: usize,
    previous: &[u8],
    current: &[u8],
    out: &mut [u8],
    limit: u64,
) -> Option<u64> {
    let len = current.len();
    let prefix = bpp.min(len);
    let (first, rest) = out.split_at_mut(prefix);
    apply_first(filter, previous, current, first);
    let mut total: u64 = first
        .iter()
        .map(|&byte| u64::from((byte as i8).unsigned_abs()))
        .sum();
    if total >= limit {
        return None;
    }
    let tail = &current[prefix..];
    let left = &current[..len - prefix];
    let up = &previous[prefix..];
    let up_left = &previous[..len - prefix];
    let mut offset = 0;
    while offset < rest.len() {
        let end = (offset + CHUNK).min(rest.len());
        let out_chunk = &mut rest[offset..end];
        apply_tail(
            level,
            filter,
            &tail[offset..end],
            &left[offset..end],
            &up[offset..end],
            &up_left[offset..end],
            out_chunk,
        );
        total += cost_chunk(level, out_chunk);
        if total >= limit {
            return None;
        }
        offset = end;
    }
    Some(total)
}

/// The Paeth predictor, in the form of FPNGE by Luca Versari, which uses
/// only 8-bit operations and vectorizes well. The result is the same as the
/// predictor of the PNG specification.
#[inline(always)]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let pa = b.max(c) - b.min(c);
    let pb = a.max(c) - a.min(c);
    let pc = if (a < c) == (c < b) {
        pa.max(pb) - pa.min(pb)
    } else {
        255
    };
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Paeth predictor as the PNG specification defines it.
    fn reference_paeth(a: u8, b: u8, c: u8) -> u8 {
        let p = i16::from(a) + i16::from(b) - i16::from(c);
        let pa = (p - i16::from(a)).abs();
        let pb = (p - i16::from(b)).abs();
        let pc = (p - i16::from(c)).abs();
        if pa <= pb && pa <= pc {
            a
        } else if pb <= pc {
            b
        } else {
            c
        }
    }

    #[test]
    fn adaptive_selects_none_when_it_costs_least() {
        // The second row costs 32 with None and more with the other filters.
        let stride = 64;
        let mut data = vec![128; stride];
        data.extend((0..stride).map(|i| u8::from(i % 8 >= 4)));
        let out = filter_image(&data, stride, 4, FilterMode::Adaptive);
        assert_eq!(out[stride + 1], RowFilter::None as u8);
        // A row of zeros costs 0 with None.
        let out = filter_image(&[0; 8], 4, 4, FilterMode::Adaptive);
        assert_eq!((out[0], out[5]), (0, 0));
    }

    #[test]
    fn paeth_matches_the_specification() {
        for a in 0..=255 {
            for b in 0..=255 {
                for c in (0..=255).step_by(3) {
                    assert_eq!(paeth(a, b, c), reference_paeth(a, b, c), "{a} {b} {c}");
                }
            }
        }
    }

    /// Reverses the filters, as a decoder does.
    fn unfilter(filtered: &[u8], stride: usize, bpp: usize) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        for (y, row) in filtered.chunks_exact(stride + 1).enumerate() {
            for (i, &value) in row[1..].iter().enumerate() {
                let a = if i >= bpp {
                    out[y * stride + i - bpp]
                } else {
                    0
                };
                let b = if y > 0 { out[(y - 1) * stride + i] } else { 0 };
                let c = if y > 0 && i >= bpp {
                    out[(y - 1) * stride + i - bpp]
                } else {
                    0
                };
                let predictor = match row[0] {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                    4 => reference_paeth(a, b, c),
                    kind => panic!("filter type {kind}"),
                };
                out.push(value.wrapping_add(predictor));
            }
        }
        out
    }

    /// Scalar reference implementation of [`filter_image`], for testing.
    fn reference_filter_image(data: &[u8], stride: usize, bpp: usize, mode: FilterMode) -> Vec<u8> {
        let height = data.len() / stride;
        let zero = vec![0u8; stride];
        let mut out = vec![0u8; height * (stride + 1)];
        let apply_ref = |filter: RowFilter, prev: &[u8], cur: &[u8]| -> Vec<u8> {
            (0..stride)
                .map(|i| {
                    let x = cur[i];
                    let a = if i >= bpp { cur[i - bpp] } else { 0 };
                    let b = prev[i];
                    let c = if i >= bpp { prev[i - bpp] } else { 0 };
                    let p = match filter {
                        RowFilter::None => 0,
                        RowFilter::Sub => a,
                        RowFilter::Up => b,
                        RowFilter::Average => ((u16::from(a) + u16::from(b)) / 2) as u8,
                        RowFilter::Paeth => reference_paeth(a, b, c),
                    };
                    x.wrapping_sub(p)
                })
                .collect()
        };
        for (y, out_row) in out.chunks_exact_mut(stride + 1).enumerate() {
            let prev = y
                .checked_sub(1)
                .map_or(zero.as_slice(), |y| &data[y * stride..(y + 1) * stride]);
            let cur = &data[y * stride..(y + 1) * stride];
            match mode {
                FilterMode::Fixed(filter) => {
                    out_row[0] = filter as u8;
                    out_row[1..].copy_from_slice(&apply_ref(filter, prev, cur));
                }
                FilterMode::Adaptive => {
                    let mut best_filter = RowFilter::None;
                    let mut best_cost = u64::MAX;
                    let mut best_row = Vec::new();
                    for filter in [
                        RowFilter::None,
                        RowFilter::Up,
                        RowFilter::Sub,
                        RowFilter::Average,
                        RowFilter::Paeth,
                    ] {
                        let cand = apply_ref(filter, prev, cur);
                        let cost: u64 = cand
                            .iter()
                            .map(|&byte| u64::from((byte as i8).unsigned_abs()))
                            .sum();
                        if cost < best_cost {
                            best_filter = filter;
                            best_cost = cost;
                            best_row = cand;
                            if cost == 0 {
                                break;
                            }
                        }
                    }
                    out_row[0] = best_filter as u8;
                    out_row[1..].copy_from_slice(&best_row);
                }
            }
        }
        out
    }

    #[test]
    fn filters_are_reversible() {
        let mut state = 1u32;
        for (width, height, bpp) in [
            (1, 1, 1),
            (7, 5, 3),
            (33, 9, 4),
            (5, 3000, 2),
            (300, 900, 4),
        ] {
            let stride = width * bpp;
            let data: Vec<u8> = (0..stride * height)
                .map(|i| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    // Smooth areas and noise, so that every filter wins on
                    // some rows.
                    if (i / stride) % 3 == 0 {
                        (i % 7) as u8
                    } else {
                        (state >> 24) as u8
                    }
                })
                .collect();
            for mode in [
                FilterMode::Adaptive,
                FilterMode::Fixed(RowFilter::None),
                FilterMode::Fixed(RowFilter::Sub),
                FilterMode::Fixed(RowFilter::Up),
                FilterMode::Fixed(RowFilter::Average),
                FilterMode::Fixed(RowFilter::Paeth),
            ] {
                let filtered = filter_image(&data, stride, bpp, mode);
                assert_eq!(filtered.len(), height * (stride + 1));
                assert_eq!(
                    filtered,
                    reference_filter_image(&data, stride, bpp, mode),
                    "reference mismatch {width}x{height} {mode:?}"
                );
                assert_eq!(
                    unfilter(&filtered, stride, bpp),
                    data,
                    "{width}x{height} {mode:?}"
                );
            }
        }
    }
}
