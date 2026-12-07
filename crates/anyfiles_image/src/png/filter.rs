//! The scanline filters of the PNG encoder.

use fearless_simd::{Level, Simd, dispatch};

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
    let mut rows = Rows::new(stride, mode == FilterMode::Adaptive);
    dispatch!(Level::new(), simd => filter_rows(simd, data, stride, bpp, mode, &mut rows, &mut out));
    out
}

/// The scratch buffers of [`filter_image`]. Allocated outside `dispatch!` so
/// that the allocation code is not duplicated for each SIMD level.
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

/// Filters all rows of `data` into `out`. `dispatch!` compiles the loops for
/// each SIMD level of the CPU, and the compiler vectorizes them. All
/// operations are on integers, so each level gives the same bytes.
#[inline(always)]
fn filter_rows<S: Simd>(
    _simd: S,
    data: &[u8],
    stride: usize,
    bpp: usize,
    mode: FilterMode,
    rows: &mut Rows,
    out: &mut [u8],
) {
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
                apply_row(filter, bpp, previous, current, dst);
                *kind = filter as u8;
            }
            FilterMode::Adaptive => {
                let mut best_filter = RowFilter::None;
                let mut best_cost = cost_slice(current);
                if best_cost > 0 {
                    for filter in [
                        RowFilter::Up,
                        RowFilter::Sub,
                        RowFilter::Average,
                        RowFilter::Paeth,
                    ] {
                        if let Some(cost) = apply_row_within(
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
}

/// The chunk size for adaptive filtering. 256 bytes fit in L1 cache and
/// `256 * 128` fits in `u16` without overflow.
const CHUNK: usize = 256;

/// The sum of the absolute values of the bytes as signed bytes, for a chunk
/// of at most [`CHUNK`] bytes.
#[inline(always)]
fn cost_chunk(chunk: &[u8]) -> u64 {
    let mut sum = 0u16;
    for &byte in chunk {
        sum += u16::from((byte as i8).unsigned_abs());
    }
    u64::from(sum)
}

/// The sum of the absolute values of the bytes as signed bytes.
#[inline(always)]
fn cost_slice(row: &[u8]) -> u64 {
    let mut total = 0u64;
    for chunk in row.chunks(CHUNK) {
        total += cost_chunk(chunk);
    }
    total
}

/// Applies `filter` to the first `bpp` bytes of `current` (where the left
/// pixel is zero).
#[inline(always)]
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
/// Each filtered byte depends only on the bytes of `tail`, `left`, `up`, and
/// `up_left`, so the compiler vectorizes the loops for every value of `bpp`.
#[inline(always)]
fn apply_tail(
    filter: RowFilter,
    tail: &[u8],
    left: &[u8],
    up: &[u8],
    up_left: &[u8],
    out: &mut [u8],
) {
    match filter {
        RowFilter::None => out.copy_from_slice(tail),
        RowFilter::Sub => {
            for ((out, &x), &a) in out.iter_mut().zip(tail).zip(left) {
                *out = x.wrapping_sub(a);
            }
        }
        RowFilter::Up => {
            for ((out, &x), &b) in out.iter_mut().zip(tail).zip(up) {
                *out = x.wrapping_sub(b);
            }
        }
        RowFilter::Average => {
            for (((out, &x), &a), &b) in out.iter_mut().zip(tail).zip(left).zip(up) {
                // The average of two bytes without overflow.
                *out = x.wrapping_sub((a & b) + ((a ^ b) >> 1));
            }
        }
        RowFilter::Paeth => {
            for ((((out, &x), &a), &b), &c) in
                out.iter_mut().zip(tail).zip(left).zip(up).zip(up_left)
            {
                *out = x.wrapping_sub(paeth(a, b, c));
            }
        }
    }
}

/// Writes the filtered bytes of `current` into `out`.
#[inline(always)]
fn apply_row(filter: RowFilter, bpp: usize, previous: &[u8], current: &[u8], out: &mut [u8]) {
    if filter == RowFilter::Up {
        for ((out, &x), &b) in out.iter_mut().zip(current).zip(previous) {
            *out = x.wrapping_sub(b);
        }
        return;
    }
    let len = current.len();
    let prefix = bpp.min(len);
    let (first, rest) = out.split_at_mut(prefix);
    apply_first(filter, previous, current, first);
    apply_tail(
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
#[inline(always)]
fn apply_row_within(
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
    let mut total = cost_slice(first);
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
            filter,
            &tail[offset..end],
            &left[offset..end],
            &up[offset..end],
            &up_left[offset..end],
            out_chunk,
        );
        total += cost_chunk(out_chunk);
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
