//! The scanline filters of the PNG encoder.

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
    let mut rows = Rows::new(stride);
    for (y, out) in out.chunks_exact_mut(stride + 1).enumerate() {
        let previous = y
            .checked_sub(1)
            .map(|y| &data[y * stride..(y + 1) * stride]);
        let current = &data[y * stride..(y + 1) * stride];
        match bpp {
            1 => rows.filter::<1>(previous, current, mode, out),
            2 => rows.filter::<2>(previous, current, mode, out),
            3 => rows.filter::<3>(previous, current, mode, out),
            4 => rows.filter::<4>(previous, current, mode, out),
            _ => unreachable!("8-bit samples have 1 to 4 bytes in a pixel"),
        }
    }
    out
}

/// The buffers of the adaptive filter.
struct Rows {
    zero: Vec<u8>,
    best: Vec<u8>,
    candidate: Vec<u8>,
}

impl Rows {
    fn new(stride: usize) -> Self {
        Self {
            zero: vec![0; stride],
            best: vec![0; stride],
            candidate: vec![0; stride],
        }
    }

    fn filter<const BPP: usize>(
        &mut self,
        previous: Option<&[u8]>,
        current: &[u8],
        mode: FilterMode,
        out: &mut [u8],
    ) {
        let previous = previous.unwrap_or(&self.zero);
        let (kind, out) = out.split_first_mut().expect("a row has a filter type byte");
        match mode {
            FilterMode::Fixed(filter) => {
                apply::<BPP>(filter, previous, current, out);
                *kind = filter as u8;
            }
            FilterMode::Adaptive => {
                let mut best = (RowFilter::None, u64::MAX);
                for filter in [
                    RowFilter::None,
                    RowFilter::Up,
                    RowFilter::Sub,
                    RowFilter::Average,
                    RowFilter::Paeth,
                ] {
                    apply::<BPP>(filter, previous, current, &mut self.candidate);
                    let cost = cost(&self.candidate);
                    if cost < best.1 {
                        best = (filter, cost);
                        std::mem::swap(&mut self.best, &mut self.candidate);
                        if cost == 0 {
                            break;
                        }
                    }
                }
                out.copy_from_slice(&self.best);
                *kind = best.0 as u8;
            }
        }
    }
}

/// The sum of the absolute values of the bytes as signed bytes.
fn cost(row: &[u8]) -> u64 {
    row.chunks(64)
        .map(|chunk| {
            let sum: u32 = chunk
                .iter()
                .map(|&byte| u32::from((byte as i8).unsigned_abs()))
                .sum();
            u64::from(sum)
        })
        .sum()
}

/// Writes the filtered bytes of `current` into `out`.
fn apply<const BPP: usize>(filter: RowFilter, previous: &[u8], current: &[u8], out: &mut [u8]) {
    let len = current.len();
    // `left` is the row shifted by one pixel: the byte of the pixel to the
    // left of each byte after the first pixel.
    let (first, rest) = out.split_at_mut(BPP.min(len));
    let left = &current[..len - first.len()];
    let up_left = &previous[..len - first.len()];
    let tail = &current[first.len()..];
    let up = &previous[first.len()..];
    match filter {
        RowFilter::None => {
            first.copy_from_slice(&current[..first.len()]);
            rest.copy_from_slice(tail);
        }
        RowFilter::Sub => {
            first.copy_from_slice(&current[..first.len()]);
            for ((out, &x), &a) in rest.iter_mut().zip(tail).zip(left) {
                *out = x.wrapping_sub(a);
            }
        }
        RowFilter::Up => {
            for ((out, &x), &b) in first.iter_mut().zip(current).zip(previous) {
                *out = x.wrapping_sub(b);
            }
            for ((out, &x), &b) in rest.iter_mut().zip(tail).zip(up) {
                *out = x.wrapping_sub(b);
            }
        }
        RowFilter::Average => {
            for ((out, &x), &b) in first.iter_mut().zip(current).zip(previous) {
                *out = x.wrapping_sub(b / 2);
            }
            for (((out, &x), &a), &b) in rest.iter_mut().zip(tail).zip(left).zip(up) {
                // The average of two bytes without overflow.
                *out = x.wrapping_sub((a & b) + ((a ^ b) >> 1));
            }
        }
        RowFilter::Paeth => {
            for ((out, &x), &b) in first.iter_mut().zip(current).zip(previous) {
                *out = x.wrapping_sub(b);
            }
            for ((((out, &x), &a), &b), &c) in
                rest.iter_mut().zip(tail).zip(left).zip(up).zip(up_left)
            {
                *out = x.wrapping_sub(paeth(a, b, c));
            }
        }
    }
}

/// The Paeth predictor, in the form of FPNGE by Luca Versari, which uses
/// only 8-bit operations and vectorizes well. The result is the same as the
/// predictor of the PNG specification.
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
                    unfilter(&filtered, stride, bpp),
                    data,
                    "{width}x{height} {mode:?}"
                );
            }
        }
    }
}
