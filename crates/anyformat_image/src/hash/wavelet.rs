//! The PyWavelets operations that `imagehash.whash` uses: `wavedec2` and
//! `waverec2` with the default `symmetric` mode.
//!
//! The code follows `convolution.template.c` and the axis order of
//! `dwtn` and `idwtn` in PyWavelets 1.10, so that the results are the same,
//! bit for bit.

use crate::error::ImageError;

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

/// The `symmetric` mode of `downsampling_convolution` with step 2.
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

/// `upsampling_convolution_valid_sf`: adds the reconstruction of `input`
/// with `filter` to `output`.
fn upsample_add(input: &[f64], filter: &[f64], output: &mut [f64]) {
    let half = filter.len() / 2;
    let mut o = 0;
    for i in half - 1..input.len() {
        let mut even = 0.0;
        let mut odd = 0.0;
        for j in 0..half {
            even += filter[j * 2] * input[i - j];
            odd += filter[j * 2 + 1] * input[i - j];
        }
        output[o] += even;
        output[o + 1] += odd;
        o += 2;
    }
}

/// Makes a vector of `len` zeros. Returns an error, and does not abort, when
/// the memory is not available. An array of `whash` at the image scale 4096
/// has 128 MiB.
pub(crate) fn zeros(len: usize) -> Result<Vec<f64>, ImageError> {
    let mut data = Vec::new();
    data.try_reserve_exact(len).map_err(|_| {
        ImageError::invalid_image(format!(
            "cannot allocate {} bytes for the wavelet transform of whash",
            len.saturating_mul(size_of::<f64>())
        ))
    })?;
    data.resize(len, 0.0);
    Ok(data)
}

/// Applies `line` to each line of `array` along `axis` (0: the columns, 1:
/// the rows), and makes an array with `out_len` values along the axis.
fn along_axis(
    array: &Array2,
    axis: usize,
    out_len: usize,
    mut line: impl FnMut(&[f64], &mut [f64]),
) -> Result<Array2, ImageError> {
    let (rows, columns) = if axis == 0 {
        (out_len, array.columns)
    } else {
        (array.rows, out_len)
    };
    let mut out = Array2 {
        rows,
        columns,
        data: zeros(rows * columns)?,
    };
    if axis == 1 {
        for (input, output) in array
            .data
            .chunks_exact(array.columns)
            .zip(out.data.chunks_exact_mut(columns))
        {
            line(input, output);
        }
    } else {
        let mut input = vec![0.0; array.rows];
        let mut output = vec![0.0; out_len];
        for column in 0..array.columns {
            for (row, value) in input.iter_mut().enumerate() {
                *value = array.data[row * array.columns + column];
            }
            output.fill(0.0);
            line(&input, &mut output);
            for (row, value) in output.iter().enumerate() {
                out.data[row * columns + column] = *value;
            }
        }
    }
    Ok(out)
}

fn axis_len(array: &Array2, axis: usize) -> usize {
    if axis == 0 { array.rows } else { array.columns }
}

/// `dwt_axis`: one filter of the decomposition along an axis.
fn dwt_axis(array: &Array2, filter: &[f64], axis: usize) -> Result<Array2, ImageError> {
    let out_len = (axis_len(array, axis) + filter.len() - 1) / 2;
    along_axis(array, axis, out_len, |input, output| {
        downsample(input, filter, output);
    })
}

/// `idwt_axis` of the Haar wavelet: the sum of the reconstructions of `lo`
/// and `hi` along an axis.
fn idwt_axis_haar(lo: &Array2, hi: &Array2, axis: usize) -> Result<Array2, ImageError> {
    let out_len = 2 * axis_len(lo, axis);
    let a = along_axis(lo, axis, out_len, |input, output| {
        upsample_add(input, &HAAR_LO, output);
    })?;
    // `idwt_axis` adds the detail to the output of the approximation, value
    // by value.
    let mut index = 0;
    along_axis(hi, axis, out_len, |input, output| {
        let base = &a;
        let len = output.len();
        // Start from the approximation of the same line.
        for (k, value) in output.iter_mut().enumerate() {
            *value = if axis == 1 {
                base.data[index * len + k]
            } else {
                base.data[k * base.columns + index]
            };
        }
        upsample_add(input, &HAAR_REC_HI, output);
        index += 1;
    })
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
        a = dwt_axis(&dwt_axis(&a, lo, 0)?, lo, 1)?;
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
        let lo0 = dwt_axis(&a, &HAAR_LO, 0)?;
        let hi0 = dwt_axis(&a, &HAAR_DEC_HI, 0)?;
        let aa = dwt_axis(&lo0, &HAAR_LO, 1)?;
        details.push(Details {
            ad: dwt_axis(&lo0, &HAAR_DEC_HI, 1)?,
            da: dwt_axis(&hi0, &HAAR_LO, 1)?,
            dd: dwt_axis(&hi0, &HAAR_DEC_HI, 1)?,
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
