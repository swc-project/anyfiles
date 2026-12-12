// Port of pixelmatch by Volodymyr Agafonkin and Mapbox (ISC License,
// Copyright (c) 2025, Mapbox, https://github.com/mapbox/pixelmatch).

//! Pixel-comparison band execution, SIMD fast-skip, and diff rendering.

use fearless_simd::{Level, Simd};

use crate::color::byte_of_integer;
use crate::error::ImageError;
use crate::par;
use crate::raw::{RawImageRef, Rect};
use crate::simd::dispatch;

use super::analysis::{antialiased, max_window_count};
use super::{
    Algorithm, CompareOptions, CompareResult, Metric, SKIP_BLOCK, pixelmatch6, pixelmatch7,
    pixelmatch8, yiq_block_within,
};

/// Concrete dispatch enum over the three pixelmatch metrics so `run`,
/// `run_band`, `antialiased`, and the rayon band pipeline are compiled once
/// instead of three times.
pub(super) enum ActiveMetric {
    Pixelmatch8(Box<pixelmatch8::Pixelmatch8>),
    Pixelmatch7(pixelmatch7::Pixelmatch7),
    Pixelmatch6(pixelmatch6::Pixelmatch6),
}

impl ActiveMetric {
    fn new(options: &CompareOptions<'_>) -> Self {
        match options.algorithm {
            Algorithm::Pixelmatch8 => {
                Self::Pixelmatch8(Box::new(pixelmatch8::Pixelmatch8::new(options)))
            }
            Algorithm::Pixelmatch7 => Self::Pixelmatch7(pixelmatch7::Pixelmatch7::new(options)),
            Algorithm::Pixelmatch6 => Self::Pixelmatch6(pixelmatch6::Pixelmatch6::new(options)),
        }
    }

    #[inline]
    fn within_threshold(&self, p1: [u8; 4], p2: [u8; 4]) -> bool {
        match self {
            Self::Pixelmatch8(m) => m.within_threshold(p1, p2),
            Self::Pixelmatch7(m) => m.within_threshold(p1, p2),
            Self::Pixelmatch6(m) => m.within_threshold(p1, p2),
        }
    }

    fn delta(&mut self, img1: &[u8], img2: &[u8], pos: usize) -> i8 {
        match self {
            Self::Pixelmatch8(m) => m.delta(img1, img2, pos),
            Self::Pixelmatch7(m) => m.delta(img1, img2, pos),
            Self::Pixelmatch6(m) => m.delta(img1, img2, pos),
        }
    }

    pub(super) fn brightness(&self, img: &[u8], center: usize, neighbor: usize) -> f64 {
        match self {
            Self::Pixelmatch8(m) => m.brightness(img, center, neighbor),
            Self::Pixelmatch7(m) => m.brightness(img, center, neighbor),
            Self::Pixelmatch6(m) => m.brightness(img, center, neighbor),
        }
    }
}

fn draw(output: &mut [u8], pos: usize, [r, g, b]: [u8; 3]) {
    output[pos..pos + 4].copy_from_slice(&[r, g, b, 255]);
}

/// Draws the gray background of one row. Pixelmatch 7 and 8 use the exact
/// same gray formula, so only two SIMD loops are compiled.
fn draw_gray_row(level: Level, algorithm: Algorithm, output: &mut [u8], row: &[u8], alpha: f64) {
    match algorithm {
        Algorithm::Pixelmatch6 => {
            dispatch!(level, simd => draw_gray_row_with::<_, pixelmatch6::Pixelmatch6>(simd, output, row, alpha));
        }
        Algorithm::Pixelmatch7 | Algorithm::Pixelmatch8 => {
            dispatch!(level, simd => draw_gray_row_with::<_, pixelmatch7::Pixelmatch7>(simd, output, row, alpha));
        }
    }
}

/// Finds the first [`SKIP_BLOCK`]-pixel block in `row1[start_block..]` and
/// `row2[start_block..]` that cannot be skipped as identical or within
/// threshold. Pixelmatch 6 and 7 share the YIQ block filter.
fn next_active_block(
    level: Level,
    metric: &ActiveMetric,
    row1: &[[u8; 4]],
    row2: &[[u8; 4]],
    start_block: usize,
) -> usize {
    match metric {
        ActiveMetric::Pixelmatch8(m) => {
            dispatch!(level, simd => next_active_block_with(simd, m.as_ref(), row1, row2, start_block))
        }
        ActiveMetric::Pixelmatch7(_) | ActiveMetric::Pixelmatch6(_) => {
            let bound = match metric {
                ActiveMetric::Pixelmatch7(m) => m.reject_bound(),
                ActiveMetric::Pixelmatch6(m) => m.reject_bound(),
                ActiveMetric::Pixelmatch8(_) => unreachable!(),
            };
            dispatch!(level, simd => next_active_block_yiq(simd, bound, row1, row2, start_block))
        }
    }
}

#[inline(always)]
fn next_active_block_with<S: Simd, M: Metric>(
    _simd: S,
    metric: &M,
    row1: &[[u8; 4]],
    row2: &[[u8; 4]],
    start_block: usize,
) -> usize {
    let blocks1 = row1.as_chunks::<SKIP_BLOCK>().0;
    let blocks2 = row2.as_chunks::<SKIP_BLOCK>().0;
    for index in start_block..blocks1.len() {
        if !metric.block_within_threshold(&blocks1[index], &blocks2[index]) {
            return index;
        }
    }
    blocks1.len()
}

#[inline(always)]
fn next_active_block_yiq<S: Simd>(
    _simd: S,
    bound: u32,
    row1: &[[u8; 4]],
    row2: &[[u8; 4]],
    start_block: usize,
) -> usize {
    let blocks1 = row1.as_chunks::<SKIP_BLOCK>().0;
    let blocks2 = row2.as_chunks::<SKIP_BLOCK>().0;
    for index in start_block..blocks1.len() {
        if !yiq_block_within(&blocks1[index], &blocks2[index], bound) {
            return index;
        }
    }
    blocks1.len()
}

/// The code of [`draw_gray_row`]. `dispatch!` compiles it for each SIMD
/// level of the CPU, and the compiler vectorizes the loop.
#[inline(always)]
fn draw_gray_row_with<S: Simd, M: Metric>(_simd: S, output: &mut [u8], row: &[u8], alpha: f64) {
    for (out, pixel) in output
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(row.as_chunks::<4>().0)
    {
        let gray = gray_byte(M::gray(pixel, 0, alpha));
        *out = [gray, gray, gray, 255];
    }
}

/// Converts a gray value of [`Metric::gray`] to a byte: `gray as u8`, with
/// an operation that the compiler vectorizes. `alpha` is from 0 to 1, so the
/// gray value is from 0 to a little more than 255, and the result is the
/// same as `js::to_uint8`.
#[inline(always)]
pub(super) fn gray_byte(gray: f64) -> u8 {
    byte_of_integer(gray.trunc().clamp(0.0, 255.0))
}

/// The number of pixels in one band of rows. The comparison processes the
/// bands in parallel. An image with only one band is compared on the calling
/// thread, because the start of parallel work costs more than it saves.
pub(super) const BAND_PIXELS: usize = 1 << 16;

/// The result of one band.
#[derive(Default)]
struct BandResult {
    diff_pixels: u64,
    antialiased_pixels: u64,
    diff_rows: Option<(usize, usize)>,
    min_x: usize,
    max_x: usize,
}

/// The read-only state that every band uses.
struct Shared<'a> {
    img1: &'a [u8],
    img2: &'a [u8],
    p1: &'a [[u8; 4]],
    p2: &'a [[u8; 4]],
    width: usize,
    height: usize,
    options: &'a CompareOptions<'a>,
}

fn merge_band_results(left: BandResult, right: BandResult) -> BandResult {
    let (diff_rows, min_x, max_x) = match (left.diff_rows, right.diff_rows) {
        (Some((l_first, _)), Some((_, r_last))) => (
            Some((l_first, r_last)),
            left.min_x.min(right.min_x),
            left.max_x.max(right.max_x),
        ),
        (Some(rows), None) => (Some(rows), left.min_x, left.max_x),
        (None, Some(rows)) => (Some(rows), right.min_x, right.max_x),
        (None, None) => (None, usize::MAX, 0),
    };
    BandResult {
        diff_pixels: left.diff_pixels + right.diff_pixels,
        antialiased_pixels: left.antialiased_pixels + right.antialiased_pixels,
        diff_rows,
        min_x,
        max_x,
    }
}

fn run_bands(
    shared: &Shared<'_>,
    y0: usize,
    y1: usize,
    output: Option<&mut [u8]>,
    mask: Option<&mut [u8]>,
    band_rows: usize,
) -> BandResult {
    let rows = y1 - y0;
    if rows <= band_rows {
        let mut metric = ActiveMetric::new(shared.options);
        return run_band(shared, &mut metric, y0, y1, output, mask);
    }
    let mid_rows = rows / 2;
    let mid_y = y0 + mid_rows;
    let (out_l, out_r) = match output {
        Some(out) => {
            let (l, r) = out.split_at_mut(mid_rows * shared.width * 4);
            (Some(l), Some(r))
        }
        None => (None, None),
    };
    let (mask_l, mask_r) = match mask {
        Some(m) => {
            let (l, r) = m.split_at_mut(mid_rows * shared.width);
            (Some(l), Some(r))
        }
        None => (None, None),
    };
    let (left, right) = par::join(
        || run_bands(shared, y0, mid_y, out_l, mask_l, band_rows),
        || run_bands(shared, mid_y, y1, out_r, mask_r, band_rows),
    );
    merge_band_results(left, right)
}

pub(super) fn run(
    a: RawImageRef<'_>,
    b: RawImageRef<'_>,
    output: Option<&mut [u8]>,
    options: &CompareOptions<'_>,
    band_rows: usize,
) -> Result<CompareResult, ImageError> {
    let width = a.width() as usize;
    let height = a.height() as usize;
    let len = width * height;
    let (img1, img2) = (a.data(), b.data());
    let shared = Shared {
        img1,
        img2,
        p1: img1.as_chunks::<4>().0,
        p2: img2.as_chunks::<4>().0,
        width,
        height,
        options,
    };

    // 0: same or ignored, 1: different, 2: anti-aliased.
    let mut mask = options.window_size.map(|_| vec![0u8; len]);

    // Each leaf band makes its own metric, because a metric has a cache.
    let band = run_bands(&shared, 0, height, output, mask.as_deref_mut(), band_rows);

    let mut result = CompareResult {
        width: a.width(),
        height: a.height(),
        diff_pixels: band.diff_pixels,
        antialiased_pixels: band.antialiased_pixels,
        window_diff_pixels: options.window_size.map(|_| 0),
        diff_bounds: None,
    };

    if let Some((first_diff_y, last_diff_y)) = band.diff_rows {
        result.diff_bounds = Some(Rect {
            x: band.min_x as u32,
            y: first_diff_y as u32,
            width: (band.max_x - band.min_x + 1) as u32,
            height: (last_diff_y - first_diff_y + 1) as u32,
        });
        if let (Some(mask), Some(window_size)) = (mask, options.window_size) {
            result.window_diff_pixels = Some(max_window_count(
                &mask,
                width,
                height,
                window_size as usize,
                first_diff_y,
                last_diff_y,
            ));
        }
    }
    Ok(result)
}

#[inline(never)]
fn run_band(
    shared: &Shared<'_>,
    metric: &mut ActiveMetric,
    y0: usize,
    y1: usize,
    mut output: Option<&mut [u8]>,
    mut mask: Option<&mut [u8]>,
) -> BandResult {
    let Shared {
        img1,
        img2,
        p1,
        p2,
        width,
        height,
        options,
    } = *shared;
    let row_bytes = width * 4;
    let alt_color = options.diff_color_alt.unwrap_or(options.diff_color);
    let level = Level::new();
    let mut result = BandResult {
        min_x: usize::MAX,
        ..BandResult::default()
    };

    // The result is the same as the pixel loop of pixelmatch: the loop first
    // draws the gray background of every pixel of a row, then draws over
    // the pixels that differ.
    for y in y0..y1 {
        let start = y * width;
        let local = (y - y0) * width;
        if let Some(output) = output.as_deref_mut()
            && !options.diff_mask
        {
            draw_gray_row(
                level,
                options.algorithm,
                &mut output[local * 4..local * 4 + row_bytes],
                &img1[start * 4..start * 4 + row_bytes],
                options.alpha,
            );
        }
        let row1 = &p1[start..start + width];
        let row2 = &p2[start..start + width];
        if row1 == row2 {
            continue;
        }

        let block_count = width / SKIP_BLOCK;
        let mut block = 0;
        loop {
            let active = next_active_block(level, metric, row1, row2, block);
            let (x_start, x_end) = if active < block_count {
                block = active + 1;
                (active * SKIP_BLOCK, (active + 1) * SKIP_BLOCK)
            } else {
                (block_count * SKIP_BLOCK, width)
            };
            for x in x_start..x_end {
                let i = start + x;
                if p1[i] == p2[i]
                    || metric.within_threshold(p1[i], p2[i])
                    || options.ignore_mask.is_some_and(|mask| mask[i] != 0)
                {
                    continue;
                }
                let pos = i * 4;
                let delta = metric.delta(img1, img2, pos);
                if delta == 0 {
                    continue;
                }
                let out_pos = (local + x) * 4;
                let excluded_aa = !options.include_aa
                    && (antialiased(&*metric, img1, x, y, width, height, p1, p2)
                        || antialiased(&*metric, img2, x, y, width, height, p2, p1));
                if excluded_aa {
                    if let Some(output) = output.as_deref_mut()
                        && !options.diff_mask
                    {
                        draw(output, out_pos, options.aa_color);
                    }
                    if let Some(mask) = mask.as_deref_mut() {
                        mask[local + x] = 2;
                    }
                    result.antialiased_pixels += 1;
                } else {
                    if let Some(output) = output.as_deref_mut() {
                        let color = if delta < 0 {
                            alt_color
                        } else {
                            options.diff_color
                        };
                        draw(output, out_pos, color);
                    }
                    if let Some(mask) = mask.as_deref_mut() {
                        mask[local + x] = 1;
                    }
                    result.diff_rows =
                        Some(result.diff_rows.map_or((y, y), |(first, _)| (first, y)));
                    result.min_x = result.min_x.min(x);
                    result.max_x = result.max_x.max(x);
                    result.diff_pixels += 1;
                }
            }
            if active >= block_count {
                break;
            }
        }
    }
    result
}
