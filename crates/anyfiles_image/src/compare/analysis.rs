// Port of pixelmatch by Volodymyr Agafonkin and Mapbox (ISC License,
// Copyright (c) 2025, Mapbox, https://github.com/mapbox/pixelmatch).

//! Windowed diff counting and anti-aliasing slope detection.

use fearless_simd::{Level, Simd};

use crate::simd::dispatch;

use super::engine::ActiveMetric;

/// Returns the largest number of different pixels (mask value 1) in any
/// `n` x `n` window. A port of the windowed pass of pixelmatch 8, including
/// its 16-bit column sums.
pub(super) fn max_window_count(
    mask: &[u8],
    width: usize,
    height: usize,
    window_size: usize,
    first_diff_y: usize,
    last_diff_y: usize,
) -> u64 {
    let n = window_size.max(1).min(width).min(height);
    let mut col_sum = vec![0u16; width];
    let mut max_count: u64 = 0;
    let mut band_total: i64 = 0;
    let y_end = (height - 1).min(last_diff_y + n - 1);
    let level = Level::new();

    for y in first_diff_y..=y_end {
        let entering = &mask[y * width..(y + 1) * width];
        if y >= n {
            let leaving = &mask[(y - n) * width..(y - n + 1) * width];
            band_total +=
                dispatch!(level, simd => update_window_cols(simd, &mut col_sum, entering, leaving));
        } else {
            band_total += add_window_cols(&mut col_sum, entering);
            if y + 1 < n {
                continue;
            }
        }

        if band_total <= max_count as i64 {
            continue;
        }

        let mut window_sum: u64 = col_sum[..n - 1].iter().map(|&v| u64::from(v)).sum();
        for x in n - 1..width {
            window_sum += u64::from(col_sum[x]);
            max_count = max_count.max(window_sum);
            window_sum -= u64::from(col_sum[x + 1 - n]);
        }
    }
    max_count
}

/// Adds an entering row of mask bits to `col_sum` and returns the row sum.
/// Runs only for the first `window_size` rows, so kept outside `dispatch!`.
fn add_window_cols(col_sum: &mut [u16], entering: &[u8]) -> i64 {
    let mut delta = 0i64;
    for (sum, &e) in col_sum.iter_mut().zip(entering) {
        let bit = e & 1;
        *sum = sum.wrapping_add(u16::from(bit));
        delta += i64::from(bit);
    }
    delta
}

/// Updates `col_sum` for an entering row and a leaving row, and returns the
/// net change in total count. `dispatch!` compiles it for each SIMD level of
/// the CPU. All operations are on integers, so each level gives the same
/// result.
#[inline(always)]
fn update_window_cols<S: Simd>(
    _simd: S,
    col_sum: &mut [u16],
    entering: &[u8],
    leaving: &[u8],
) -> i64 {
    let mut delta = 0i64;
    for ((sum, &e), &l) in col_sum.iter_mut().zip(entering).zip(leaving) {
        let d = i16::from(e & 1) - i16::from(l & 1);
        *sum = sum.wrapping_add_signed(d);
        delta += i64::from(d);
    }
    delta
}

/// Checks if a pixel is likely a part of anti-aliasing, based on
/// "Anti-aliased Pixel and Intensity Slope Detector" by V. Vysniauskas, 2009.
#[allow(clippy::too_many_arguments)]
pub(super) fn antialiased(
    metric: &ActiveMetric,
    img: &[u8],
    x1: usize,
    y1: usize,
    width: usize,
    height: usize,
    a32: &[[u8; 4]],
    b32: &[[u8; 4]],
) -> bool {
    let x0 = x1.saturating_sub(1);
    let y0 = y1.saturating_sub(1);
    let x2 = (x1 + 1).min(width - 1);
    let y2 = (y1 + 1).min(height - 1);
    let center = (y1 * width + x1) * 4;
    let mut zeroes = usize::from(x1 == x0 || x1 == x2 || y1 == y0 || y1 == y2);
    let (mut min, mut max) = (0.0, 0.0);
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (0, 0, 0, 0);

    // Go through the 8 adjacent pixels, column by column, as pixelmatch does.
    for x in x0..=x2 {
        for y in y0..=y2 {
            if x == x1 && y == y1 {
                continue;
            }
            let delta = metric.brightness(img, center, (y * width + x) * 4);
            if delta == 0.0 {
                zeroes += 1;
                if zeroes > 2 {
                    return false;
                }
            } else if delta < min {
                min = delta;
                min_x = x;
                min_y = y;
            } else if delta > max {
                max = delta;
                max_x = x;
                max_y = y;
            }
        }
    }

    if min == 0.0 || max == 0.0 {
        return false;
    }

    (has_many_siblings(a32, min_x, min_y, width, height)
        && has_many_siblings(b32, min_x, min_y, width, height))
        || (has_many_siblings(a32, max_x, max_y, width, height)
            && has_many_siblings(b32, max_x, max_y, width, height))
}

/// Checks if a pixel has 3 or more adjacent pixels of the same color.
fn has_many_siblings(img: &[[u8; 4]], x1: usize, y1: usize, width: usize, height: usize) -> bool {
    let x0 = x1.saturating_sub(1);
    let y0 = y1.saturating_sub(1);
    let x2 = (x1 + 1).min(width - 1);
    let y2 = (y1 + 1).min(height - 1);
    let value = img[y1 * width + x1];
    let mut zeroes = usize::from(x1 == x0 || x1 == x2 || y1 == y0 || y1 == y2);
    for x in x0..=x2 {
        for y in y0..=y2 {
            if x == x1 && y == y1 {
                continue;
            }
            zeroes += usize::from(value == img[y * width + x]);
            if zeroes > 2 {
                return true;
            }
        }
    }
    false
}
