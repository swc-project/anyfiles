//! The NumPy reductions that imagehash uses, with the summation order of
//! NumPy 2.5, so that the results are the same, bit for bit.

/// `pairwise_sum` of NumPy for `f64`.
pub(crate) fn pairwise_sum(values: &[f64]) -> f64 {
    let n = values.len();
    if n < 8 {
        // NumPy starts with -0.0 so that a sum of -0.0 values is -0.0.
        let mut sum = -0.0;
        for value in values {
            sum += value;
        }
        sum
    } else if n <= 128 {
        let mut r = [0.0; 8];
        r.copy_from_slice(&values[..8]);
        let mut i = 8;
        while i < n - n % 8 {
            for (j, accumulator) in r.iter_mut().enumerate() {
                *accumulator += values[i + j];
            }
            i += 8;
        }
        let mut sum = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        for value in &values[i..] {
            sum += value;
        }
        sum
    } else {
        let mut half = n / 2;
        half -= half % 8;
        pairwise_sum(&values[..half]) + pairwise_sum(&values[half..])
    }
}

/// `numpy.mean` of a 2-D slice of a larger array, which is not contiguous.
/// `values` holds the slice row by row, and each row has `columns` values.
///
/// NumPy copies such an array into a buffer of 8192 values (whole rows), and
/// adds the pairwise sum of each buffer to the total.
pub(crate) fn mean_of_rows(values: &[f64], columns: usize) -> f64 {
    let chunk = (8192 / columns).max(1) * columns;
    let mut sum = 0.0;
    for part in values.chunks(chunk) {
        sum += pairwise_sum(part);
    }
    sum / values.len() as f64
}

/// `numpy.median` of values that are not NaN.
pub(crate) fn median(values: &[f64]) -> f64 {
    let to_key = |value: f64| -> u64 {
        let bits = value.to_bits();
        bits ^ if (bits as i64) < 0 {
            u64::MAX
        } else {
            1u64 << 63
        }
    };
    let from_key = |key: u64| -> f64 {
        f64::from_bits(
            key ^ if (key as i64) < 0 {
                1u64 << 63
            } else {
                u64::MAX
            },
        )
    };
    let mut sorted: Vec<u64> = values.iter().map(|&v| to_key(v)).collect();
    sorted.sort_unstable();
    let n = sorted.len();
    if n % 2 == 1 {
        from_key(sorted[n / 2])
    } else {
        // `numpy.mean` of the two middle values.
        (-0.0 + from_key(sorted[n / 2 - 1]) + from_key(sorted[n / 2])) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_in_the_numpy_order() {
        let values: Vec<f64> = (0..300).map(|i| f64::from(i) * 0.1).collect();
        let expected: f64 = values.iter().sum();
        assert!((pairwise_sum(&values) - expected).abs() < 1e-9);
        assert_eq!(pairwise_sum(&[]), -0.0);
        assert_eq!(pairwise_sum(&[1.0, 2.0]), 3.0);
    }

    #[test]
    fn finds_the_median() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 2.5);
    }
}
