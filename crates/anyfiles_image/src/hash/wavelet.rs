//! The PyWavelets operations that `imagehash.whash` uses: `wavedec2` and
//! `waverec2` with the default `symmetric` mode.
//!
//! The code follows `convolution.template.c` and the axis order of
//! `dwtn` and `idwtn` in PyWavelets 1.10, so that the results are the same,
//! bit for bit.

use fearless_simd::{Level, Simd};

use crate::error::ImageError;
use crate::simd::dispatch;

/// A wavelet of `whash`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wavelet {
    /// The Haar wavelet.
    Haar,
    /// The Daubechies wavelet with 4 vanishing moments.
    Db4,
}

impl Wavelet {
    /// All the wavelets.
    pub const ALL: &'static [Self] = &[Self::Haar, Self::Db4];

    /// The name of the wavelet in PyWavelets, for example `"haar"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Haar => "haar",
            Self::Db4 => "db4",
        }
    }

    /// Returns the wavelet with the name, or `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }

    fn dec_lo(self) -> &'static [f64] {
        match self {
            Self::Haar => &HAAR_LO,
            Self::Db4 => &DB4_DEC_LO,
        }
    }
}

const H: f64 = std::f64::consts::FRAC_1_SQRT_2;
const HAAR_LO: [f64; 2] = [H, H];
const HAAR_DEC_HI: [f64; 2] = [-H, H];
const HAAR_REC_HI: [f64; 2] = [H, -H];

#[allow(clippy::excessive_precision, clippy::unreadable_literal)]
const DB4_DEC_LO: [f64; 8] = [
    -0.010597401785069032,
    0.0328830116668852,
    0.030841381835560764,
    -0.18703481171909309,
    -0.027983769416859854,
    0.6308807679298589,
    0.7148465705529157,
    0.2303778133088965,
];

/// A 2-D array of `f64`, row by row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Array2 {
    pub(crate) rows: usize,
    pub(crate) columns: usize,
    pub(crate) data: Vec<f64>,
}

/// The products that make each output value of a convolution. Output value
/// `o` is `0.0 + w0 * x[k0] + w1 * x[k1] + ...`, added in order, for the
/// pairs `(w, k)` of `taps[starts[o]..starts[o + 1]]`.
///
/// The same plan applies to each line of an array. Along the columns, it
/// processes a whole row of the array with each product, so the compiler
/// vectorizes the loop across the columns. The values are calculated with
/// the same operations in the same order as along a line, so the results
/// are the same, bit for bit.
struct Plan {
    starts: Vec<usize>,
    taps: Vec<(f64, usize)>,
}

impl Plan {
    /// The `symmetric` mode of `downsampling_convolution` with step 2, for
    /// an input of `n` values.
    fn downsample(n: usize, filter: &[f64]) -> Self {
        let f = filter.len();
        let mut plan = Self {
            starts: vec![0],
            taps: Vec::new(),
        };
        let mut i = 1;

        // Adds the symmetric extension after the input data, for the filter
        // taps from `j` to `f`.
        let right_tail = |plan: &mut Self, mut j: usize| {
            while j < f {
                let mut k = 0;
                while k < n && j < f {
                    plan.taps.push((filter[j], k));
                    j += 1;
                    k += 1;
                }
                let mut k = 0;
                while k < n && j < f {
                    plan.taps.push((filter[j], n - 1 - k));
                    k += 1;
                    j += 1;
                }
            }
        };
        // Adds the symmetric extension before the input data, from the last
        // filter tap down. Returns the next tap.
        let left_head = |plan: &mut Self, i: usize| {
            let mut j = 0;
            while i - j >= n {
                let mut k = 0;
                while k < n && i - j >= n {
                    plan.taps.push((filter[i - n - j], n - 1 - k));
                    j += 1;
                    k += 1;
                }
                let mut k = 0;
                while k < n && i - j >= n {
                    plan.taps.push((filter[i - n - j], k));
                    j += 1;
                    k += 1;
                }
            }
            j
        };
        let end = |plan: &mut Self| plan.starts.push(plan.taps.len());

        // The left boundary.
        while i < f && i < n {
            for (j, &weight) in filter.iter().enumerate().take(i + 1) {
                plan.taps.push((weight, i - j));
            }
            right_tail(&mut plan, i + 1);
            end(&mut plan);
            i += 2;
        }
        // The center, when the input is at least as long as the filter.
        while i < n {
            for (j, &weight) in filter.iter().enumerate() {
                plan.taps.push((weight, i - j));
            }
            end(&mut plan);
            i += 2;
        }
        // The center, when the filter is longer than the input.
        while i < f {
            let mut j = left_head(&mut plan, i);
            while j <= i {
                plan.taps.push((filter[j], i - j));
                j += 1;
            }
            right_tail(&mut plan, j);
            end(&mut plan);
            i += 2;
        }
        // The right boundary.
        while i < n + f - 1 {
            let mut j = left_head(&mut plan, i);
            while j < f {
                plan.taps.push((filter[j], i - j));
                j += 1;
            }
            end(&mut plan);
            i += 2;
        }
        plan
    }

    /// The number of output values.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.starts.len() - 1
    }

    /// The taps of output value `o`.
    fn taps(&self, o: usize) -> &[(f64, usize)] {
        &self.taps[self.starts[o]..self.starts[o + 1]]
    }

    /// Applies the plan to the line `input`.
    #[cfg(test)]
    fn apply_line(&self, input: &[f64], output: &mut [f64]) {
        self.apply_range(input, output, 0..output.len());
    }

    /// Applies the plan to `output[range]` of the line `input`.
    #[inline(never)]
    fn apply_range(&self, input: &[f64], output: &mut [f64], range: std::ops::Range<usize>) {
        for o in range {
            let mut sum = 0.0;
            for &(weight, k) in self.taps(o) {
                sum += weight * input[k];
            }
            output[o] = sum;
        }
    }

    /// Applies the plan to each column of `input`, an array of `columns`
    /// columns. `output` holds zeros.
    #[inline(always)]
    fn apply_columns<S: Simd>(&self, _simd: S, input: &[f64], columns: usize, output: &mut [f64]) {
        for (o, output) in output.chunks_exact_mut(columns).enumerate() {
            for &(weight, k) in self.taps(o) {
                let input = &input[k * columns..(k + 1) * columns];
                for (sum, &value) in output.iter_mut().zip(input) {
                    *sum += weight * value;
                }
            }
        }
    }
}

/// Converts grayscale pixel bytes to `f64` values in `[0.0, 1.0]`.
pub(crate) fn from_u8(pixels: &[u8]) -> Result<Vec<f64>, ImageError> {
    let mut values = zeros(pixels.len())?;
    dispatch!(Level::new(), simd => u8_to_f64(simd, pixels, &mut values));
    Ok(values)
}

/// The loop of [`from_u8`]. `dispatch!` compiles it for each SIMD level of the
/// CPU.
#[inline(always)]
fn u8_to_f64<S: Simd>(_simd: S, pixels: &[u8], out: &mut [f64]) {
    for (value, &pixel) in out.iter_mut().zip(pixels) {
        *value = f64::from(pixel) / 255.0;
    }
}

/// Applies a 2-tap downsampling filter along the rows (`axis == 1`) when
/// `in_cols` is even (all power-of-two `whash` inputs). Preserves the exact
/// addition order `(0.0 + w0 * input[2*o + 1]) + w1 * input[2*o]`.
#[inline(always)]
fn dwt_rows_2_even<S: Simd>(_simd: S, input: &[f64], w: [f64; 2], output: &mut [f64]) {
    let [w0, w1] = w;
    for (&[a, b], out) in input.as_chunks::<2>().0.iter().zip(output) {
        *out = (0.0 + w0 * b) + w1 * a;
    }
}

/// Scalar fallback for odd row widths.
#[cold]
#[inline(never)]
fn dwt_rows_2_odd(input: &[f64], in_cols: usize, out_cols: usize, w: [f64; 2], output: &mut [f64]) {
    let pairs = in_cols / 2;
    let [w0, w1] = w;
    for (in_row, out_row) in input
        .chunks_exact(in_cols)
        .zip(output.chunks_exact_mut(out_cols))
    {
        for (&[a, b], out) in in_row.as_chunks::<2>().0.iter().zip(&mut out_row[..pairs]) {
            *out = (0.0 + w0 * b) + w1 * a;
        }
        let last = in_row[in_cols - 1];
        out_row[pairs] = (0.0 + w0 * last) + w1 * last;
    }
}

/// Applies a 2-tap downsampling filter along paired rows (`axis == 0`) in one
/// pass per output row.
#[inline(always)]
fn dwt_cols_2_pairs<S: Simd>(
    _simd: S,
    input: &[f64],
    columns: usize,
    w: [f64; 2],
    pair_out: &mut [f64],
) {
    let [w0, w1] = w;
    for (pair_in, out_row) in input
        .chunks_exact(2 * columns)
        .zip(pair_out.chunks_exact_mut(columns))
    {
        let (r0, r1) = pair_in.split_at(columns);
        for ((out, &a), &b) in out_row.iter_mut().zip(r0).zip(r1) {
            *out = (0.0 + w0 * b) + w1 * a;
        }
    }
}

/// Applies an 8-tap downsampling filter along the interior of each row
/// (`axis == 1`), for outputs `3..in_cols / 2`. Boundary outputs use `plan`.
fn dwt_rows_8_inner(
    input: &[f64],
    in_cols: usize,
    out_cols: usize,
    w: [f64; 8],
    output: &mut [f64],
) {
    let pairs = in_cols / 2;
    let [w0, w1, w2, w3, w4, w5, w6, w7] = w;
    for (in_row, out_row) in input
        .chunks_exact(in_cols)
        .zip(output.chunks_exact_mut(out_cols))
    {
        for (out, s) in out_row[3..pairs]
            .iter_mut()
            .zip(in_row.array_windows::<8>().step_by(2))
        {
            *out = (((((((0.0 + w0 * s[7]) + w1 * s[6]) + w2 * s[5]) + w3 * s[4]) + w4 * s[3])
                + w5 * s[2])
                + w6 * s[1])
                + w7 * s[0];
        }
    }
}

#[cold]
#[inline(never)]
fn zeros_alloc_error(len: usize) -> ImageError {
    ImageError::invalid_image(format!(
        "cannot allocate {} bytes for the wavelet transform of whash",
        len.saturating_mul(size_of::<f64>())
    ))
}

/// Makes a vector of `len` zeros. Returns an error, and does not abort, when
/// the memory is not available. An array of `whash` at the image scale 4096
/// has 128 MiB.
pub(crate) fn zeros(len: usize) -> Result<Vec<f64>, ImageError> {
    let mut data = Vec::new();
    data.try_reserve_exact(len)
        .map_err(|_| zeros_alloc_error(len))?;
    data.resize(len, 0.0);
    Ok(data)
}

/// Applies a 2-tap downsampling filter along rows (`axis == 1`).
fn dwt_rows_2(array: &Array2, w: [f64; 2]) -> Result<Array2, ImageError> {
    let out_cols = array.columns.div_ceil(2);
    let mut data = zeros(array.rows * out_cols)?;
    if array.columns.is_multiple_of(2) {
        dispatch!(Level::new(), simd => dwt_rows_2_even(simd, &array.data, w, &mut data));
    } else {
        dwt_rows_2_odd(&array.data, array.columns, out_cols, w, &mut data);
    }
    Ok(Array2 {
        rows: array.rows,
        columns: out_cols,
        data,
    })
}

/// Applies a 2-tap downsampling filter along columns (`axis == 0`).
fn dwt_cols_2(array: &Array2, w: [f64; 2]) -> Result<Array2, ImageError> {
    let out_rows = array.rows.div_ceil(2);
    let mut data = zeros(out_rows * array.columns)?;
    let pairs = array.rows / 2;
    let (pair_out, tail_out) = data.split_at_mut(pairs * array.columns);
    dispatch!(Level::new(), simd => dwt_cols_2_pairs(
        simd,
        &array.data,
        array.columns,
        w,
        pair_out,
    ));
    if !tail_out.is_empty() {
        let last = &array.data[(array.rows - 1) * array.columns..array.rows * array.columns];
        for (out, &a) in tail_out.iter_mut().zip(last) {
            *out = (0.0 + w[0] * a) + w[1] * a;
        }
    }
    Ok(Array2 {
        rows: out_rows,
        columns: array.columns,
        data,
    })
}

/// One filter of the decomposition along the rows (`axis == 1`).
fn dwt_rows(array: &Array2, filter: &[f64]) -> Result<Array2, ImageError> {
    if let Ok(w) = <[f64; 2]>::try_from(filter) {
        return dwt_rows_2(array, w);
    }
    let out_cols = (array.columns + filter.len() - 1) / 2;
    let mut data = zeros(array.rows * out_cols)?;
    let plan = Plan::downsample(array.columns, filter);
    let inner_end = array.columns / 2;
    if let Ok(w) = <[f64; 8]>::try_from(filter)
        && inner_end > 3
    {
        dwt_rows_8_inner(&array.data, array.columns, out_cols, w, &mut data);
        for (input, output) in array
            .data
            .chunks_exact(array.columns)
            .zip(data.chunks_exact_mut(out_cols))
        {
            plan.apply_range(input, output, 0..3);
            plan.apply_range(input, output, inner_end..out_cols);
        }
    } else {
        for (input, output) in array
            .data
            .chunks_exact(array.columns)
            .zip(data.chunks_exact_mut(out_cols))
        {
            plan.apply_range(input, output, 0..out_cols);
        }
    }
    Ok(Array2 {
        rows: array.rows,
        columns: out_cols,
        data,
    })
}

/// One filter of the decomposition along the columns (`axis == 0`).
fn dwt_cols(array: &Array2, filter: &[f64]) -> Result<Array2, ImageError> {
    if let Ok(w) = <[f64; 2]>::try_from(filter) {
        return dwt_cols_2(array, w);
    }
    let out_rows = (array.rows + filter.len() - 1) / 2;
    let mut data = zeros(out_rows * array.columns)?;
    let plan = Plan::downsample(array.rows, filter);
    dispatch!(Level::new(), simd => plan.apply_columns(
        simd,
        &array.data,
        array.columns,
        &mut data,
    ));
    Ok(Array2 {
        rows: out_rows,
        columns: array.columns,
        data,
    })
}

/// `idwt_axis` of the Haar wavelet: the sum of the reconstructions of `lo`
/// and `hi` along an axis (0: the columns, 1: the rows).
///
/// `upsampling_convolution_valid_sf` with a filter of 2 taps sets output
/// values `2 * i` and `2 * i + 1` to `0.0 + filter[0] * input[i]` and
/// `0.0 + filter[1] * input[i]`. `idwt_axis` adds the reconstruction of
/// `hi` to the reconstruction of `lo`, value by value.
fn idwt_axis_haar(lo: &Array2, hi: &Array2, axis: usize) -> Result<Array2, ImageError> {
    let (rows, columns) = if axis == 0 {
        (2 * lo.rows, lo.columns)
    } else {
        (lo.rows, 2 * lo.columns)
    };
    let mut data = zeros(rows * columns)?;
    dispatch!(Level::new(), simd => idwt_haar_into(
        simd,
        &lo.data,
        &hi.data,
        lo.columns,
        axis,
        &mut data,
    ));
    Ok(Array2 {
        rows,
        columns,
        data,
    })
}

/// The code of [`idwt_axis_haar`].
#[inline(always)]
fn idwt_haar_into<S: Simd>(
    _simd: S,
    lo: &[f64],
    hi: &[f64],
    columns: usize,
    axis: usize,
    out: &mut [f64],
) {
    let reconstruct =
        |lo: f64, hi: f64, tap: usize| (0.0 + HAAR_LO[tap] * lo) + (0.0 + HAAR_REC_HI[tap] * hi);
    if axis == 1 {
        for ((&lo, &hi), out) in lo.iter().zip(hi).zip(out.as_chunks_mut::<2>().0) {
            *out = [reconstruct(lo, hi, 0), reconstruct(lo, hi, 1)];
        }
    } else {
        for ((lo, hi), out) in lo
            .chunks_exact(columns)
            .zip(hi.chunks_exact(columns))
            .zip(out.chunks_exact_mut(2 * columns))
        {
            let (even, odd) = out.split_at_mut(columns);
            for (((&lo, &hi), even), odd) in lo.iter().zip(hi).zip(even).zip(odd) {
                *even = reconstruct(lo, hi, 0);
                *odd = reconstruct(lo, hi, 1);
            }
        }
    }
}

/// The approximation of `wavedec2(data, wavelet, level=level)`: `coeffs[0]`.
pub(crate) fn approximation(
    data: Array2,
    wavelet: Wavelet,
    level: u32,
) -> Result<Array2, ImageError> {
    let lo = wavelet.dec_lo();
    let mut a = data;
    for _ in 0..level {
        a = dwt_rows(&dwt_cols(&a, lo)?, lo)?;
    }
    Ok(a)
}

/// The details of one level of the Haar decomposition: the keys `ad`, `da`,
/// and `dd` of `dwtn`.
struct Details {
    ad: Array2,
    da: Array2,
    dd: Array2,
}

/// `waverec2(wavedec2(data, "haar", level), "haar")` with `coeffs[0]` set to
/// zero, as `whash` does with `remove_max_haar_ll`.
pub(crate) fn remove_haar_ll(data: Array2, level: u32) -> Result<Array2, ImageError> {
    let mut a = data;
    let mut details = Vec::with_capacity(level as usize);
    for _ in 0..level {
        let lo0 = dwt_cols_2(&a, HAAR_LO)?;
        let hi0 = dwt_cols_2(&a, HAAR_DEC_HI)?;
        let aa = dwt_rows_2(&lo0, HAAR_LO)?;
        details.push(Details {
            ad: dwt_rows_2(&lo0, HAAR_DEC_HI)?,
            da: dwt_rows_2(&hi0, HAAR_LO)?,
            dd: dwt_rows_2(&hi0, HAAR_DEC_HI)?,
        });
        a = aa;
    }
    // `coeffs[0] *= 0`. The approximation is not negative, so the product
    // is +0.
    for value in &mut a.data {
        *value *= 0.0;
    }
    for detail in details.iter().rev() {
        // `idwtn` reconstructs along the last axis first.
        let lo = idwt_axis_haar(&a, &detail.ad, 1)?;
        let hi = idwt_axis_haar(&detail.da, &detail.dd, 1)?;
        a = idwt_axis_haar(&lo, &hi, 0)?;
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn array(rows: usize, columns: usize, f: impl Fn(usize, usize) -> f64) -> Array2 {
        let mut data = Vec::new();
        for row in 0..rows {
            for column in 0..columns {
                data.push(f(row, column));
            }
        }
        Array2 {
            rows,
            columns,
            data,
        }
    }

    /// `downsampling_convolution` of PyWavelets in the `symmetric` mode with
    /// step 2, as a direct port of the C code.
    fn downsample(input: &[f64], filter: &[f64], output: &mut [f64]) {
        let n = input.len();
        let f = filter.len();
        let mut i = 1;
        let mut o = 0;

        // Adds the symmetric extension after the input data, for the filter
        // taps from `j` to `f`.
        let right_tail = |sum: &mut f64, mut j: usize| {
            while j < f {
                let mut k = 0;
                while k < n && j < f {
                    *sum += filter[j] * input[k];
                    j += 1;
                    k += 1;
                }
                let mut k = 0;
                while k < n && j < f {
                    *sum += filter[j] * input[n - 1 - k];
                    k += 1;
                    j += 1;
                }
            }
        };
        // Adds the symmetric extension before the input data, from the last
        // filter tap down. Returns the next tap.
        let left_head = |sum: &mut f64, i: usize| {
            let mut j = 0;
            while i - j >= n {
                let mut k = 0;
                while k < n && i - j >= n {
                    *sum += filter[i - n - j] * input[n - 1 - k];
                    j += 1;
                    k += 1;
                }
                let mut k = 0;
                while k < n && i - j >= n {
                    *sum += filter[i - n - j] * input[k];
                    j += 1;
                    k += 1;
                }
            }
            j
        };

        // The left boundary.
        while i < f && i < n {
            let mut sum = 0.0;
            for j in 0..=i {
                sum += filter[j] * input[i - j];
            }
            right_tail(&mut sum, i + 1);
            output[o] = sum;
            i += 2;
            o += 1;
        }
        // The center, when the input is at least as long as the filter.
        while i < n {
            let mut sum = 0.0;
            for j in 0..f {
                sum += filter[j] * input[i - j];
            }
            output[o] = sum;
            i += 2;
            o += 1;
        }
        // The center, when the filter is longer than the input.
        while i < f {
            let mut sum = 0.0;
            let mut j = left_head(&mut sum, i);
            while j <= i {
                sum += filter[j] * input[i - j];
                j += 1;
            }
            right_tail(&mut sum, j);
            output[o] = sum;
            i += 2;
            o += 1;
        }
        // The right boundary.
        while i < n + f - 1 {
            let mut sum = 0.0;
            let mut j = left_head(&mut sum, i);
            while j < f {
                sum += filter[j] * input[i - j];
                j += 1;
            }
            output[o] = sum;
            i += 2;
            o += 1;
        }
    }

    #[test]
    fn plans_match_the_convolution() {
        let mut state = 1u64;
        for filter in [&HAAR_LO[..], &HAAR_DEC_HI, &DB4_DEC_LO] {
            for n in 1..40 {
                let input: Vec<f64> = (0..n)
                    .map(|_| {
                        state = state
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        (state >> 11) as f64 / (1u64 << 53) as f64 - 0.25
                    })
                    .collect();
                let plan = Plan::downsample(n, filter);
                let out_len = (n + filter.len() - 1) / 2;
                assert_eq!(plan.len(), out_len);
                let mut expected = vec![0.0; out_len];
                downsample(&input, filter, &mut expected);
                let mut line = vec![0.0; out_len];
                plan.apply_line(&input, &mut line);
                // A column of an array with one column, and a row of an array
                // with one row, through `dwt_axis`.
                let mut column = vec![0.0; out_len];
                dispatch!(Level::new(), simd => plan.apply_columns(simd, &input, 1, &mut column));
                let row_arr = Array2 {
                    rows: 1,
                    columns: n,
                    data: input.clone(),
                };
                let col_arr = Array2 {
                    rows: n,
                    columns: 1,
                    data: input.clone(),
                };
                let row_dwt = dwt_rows(&row_arr, filter).unwrap();
                let col_dwt = dwt_cols(&col_arr, filter).unwrap();
                for (a, b) in expected
                    .iter()
                    .zip(&line)
                    .chain(expected.iter().zip(&column))
                    .chain(expected.iter().zip(&row_dwt.data))
                    .chain(expected.iter().zip(&col_dwt.data))
                {
                    assert_eq!(a.to_bits(), b.to_bits(), "{n} {filter:?}");
                }
            }
        }
    }

    #[test]
    fn haar_averages_blocks() {
        let data = array(4, 4, |r, c| (r * 4 + c) as f64);
        let a = approximation(data.clone(), Wavelet::Haar, 2).unwrap();
        assert_eq!((a.rows, a.columns), (1, 1));
        assert!((a.data[0] - 7.5 * 4.0).abs() < 1e-12);
    }

    #[test]
    fn db4_extends_the_signal() {
        let data = array(16, 16, |r, c| ((r * 7 + c * 3) % 11) as f64);
        let a = approximation(data.clone(), Wavelet::Db4, 1).unwrap();
        assert_eq!((a.rows, a.columns), (11, 11));
        let a = approximation(data.clone(), Wavelet::Db4, 3).unwrap();
        assert_eq!((a.rows, a.columns), (8, 8));
    }

    #[test]
    fn removing_the_ll_band_subtracts_the_mean() {
        let data = array(8, 8, |r, c| ((r * 5 + c * 3) % 7) as f64);
        let mean = data.data.iter().sum::<f64>() / 64.0;
        let out = remove_haar_ll(data.clone(), 3).unwrap();
        for (a, b) in out.data.iter().zip(&data.data) {
            assert!((a - (b - mean)).abs() < 1e-12);
        }
    }
}
