//! The structural similarity (SSIM) of two images.
//!
//! The metric is the SSIM of Wang et al., 2004, on the luma of the images.
//! The settings are the settings of
//! `skimage.metrics.structural_similarity(a, b, gaussian_weights=True,
//! sigma=1.5, use_sample_covariance=False, data_range=255)`, and the mean
//! is within 1e-6 of the value that scikit-image calculates.
//!
//! - The function composites each pixel over white with straight alpha:
//!   `c * a / 255 + 255 * (1 - a / 255)` for each color channel `c`. Then it
//!   calculates the luma with the ITU-R BT.601 weights, `0.299 R + 0.587 G
//!   + 0.114 B`, as a floating-point value from 0 to 255.
//! - The window is a Gaussian window with sigma 1.5 and truncation 3.5, which
//!   is 11 x 11 pixels. The filter reflects the image at the edges, as the
//!   `reflect` mode of SciPy does.
//! - `K1` is 0.01, `K2` is 0.03, the data range is 255, and the variances
//!   are population variances.
//! - The mean is over the pixels that are 5 or more pixels from each edge.

use fearless_simd::{Level, Simd};

use crate::codec::DecodeOptions;
use crate::color::byte_of_integer;
use crate::error::ImageError;
use crate::io::ImageInput;
use crate::par;
use crate::raw::{PixelFormat, RawImage, RawImageRef, alloc_data};
use crate::simd::dispatch;

/// The radius of the Gaussian window: `int(3.5 * 1.5 + 0.5)`, as SciPy
/// calculates it.
const RADIUS: usize = 5;

/// The width and the height of the Gaussian window.
const WINDOW: usize = 2 * RADIUS + 1;

/// The standard deviation of the Gaussian window.
const SIGMA: f64 = 1.5;

/// `(K1 * 255)^2`.
const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);

/// `(K2 * 255)^2`.
const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);

/// The number of pixels that one parallel job filters at least. A smaller
/// image is filtered on the calling thread, because the start of parallel
/// work costs more than it saves.
const JOB_PIXELS: usize = 1 << 16;

/// Options of [`ssim_images`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SsimOptions {
    /// Return the SSIM map in [`SsimResult::map`]. Default: `false`.
    pub map: bool,
    /// The decode options for inputs that are encoded files.
    pub decode: DecodeOptions,
}

/// The result of [`ssim`] and [`ssim_images`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SsimResult {
    /// The mean SSIM, from -1 to 1. Images with identical luma give 1, and
    /// images with a very small difference in luma can also round to 1.
    pub ssim: f64,
    /// The SSIM map: an `Rgba8` image of the same size as the inputs. The R,
    /// G, and B values of each pixel are `round(clamp(ssim, 0, 1) * 255)`
    /// for the window at the pixel, and A is 255. `None` unless the map was
    /// requested.
    pub map: Option<RawImage>,
}

/// Calculates the SSIM of two raw images. When `map` is `true`, the result
/// also has the SSIM map.
///
/// The images must have the same size, and each side must be 11 pixels or
/// more.
pub fn ssim(a: RawImageRef<'_>, b: RawImageRef<'_>, map: bool) -> Result<SsimResult, ImageError> {
    let PixelFormat::Rgba8 = a.pixel_format();
    let PixelFormat::Rgba8 = b.pixel_format();
    if a.dimensions() != b.dimensions() {
        return Err(ImageError::SizeMismatch {
            expected: a.dimensions(),
            actual: b.dimensions(),
        });
    }
    let width = a.width() as usize;
    let height = a.height() as usize;
    if width < WINDOW || height < WINDOW {
        return Err(ImageError::invalid_argument(format!(
            "SSIM needs images of at least {WINDOW}x{WINDOW} pixels, not {}",
            a.dimensions()
        )));
    }

    let base_rows = (JOB_PIXELS / width).max(1);
    let rows_per_job = if height > base_rows {
        base_rows.max(height.div_ceil(par::max_tasks()))
    } else {
        base_rows
    };
    let parallel = height > rows_per_job;
    let (luma_a, luma_b) = if parallel {
        par::join(|| luma(a, rows_per_job), || luma(b, rows_per_job))
    } else {
        (luma(a, rows_per_job), luma(b, rows_per_job))
    };
    let (luma_a, luma_b) = (luma_a?, luma_b?);

    let filter = Filter {
        a: &luma_a,
        b: &luma_b,
        width,
        height,
        weights: gaussian_weights(),
    };
    let mut map = if map {
        let mut data = alloc_data(a.width(), a.height(), PixelFormat::Rgba8)?;
        data.resize(width * height * 4, 0);
        Some(RawImage::new(
            a.width(),
            a.height(),
            PixelFormat::Rgba8,
            data,
        )?)
    } else {
        None
    };
    // The sum of the SSIM values of each row that is in the mean.
    let mut row_sums = zeros(height)?;
    filter_rows(
        &filter,
        0,
        &mut row_sums,
        map.as_mut().map(RawImage::data_mut),
        rows_per_job,
    )?;

    // Add the rows in order, so that the result does not depend on the
    // number of threads.
    let sum: f64 = row_sums[RADIUS..height - RADIUS].iter().sum();
    let count = (width - 2 * RADIUS) * (height - 2 * RADIUS);
    Ok(SsimResult {
        // Rounding in the variances can move the mean of nearly uniform
        // images a little outside the range.
        ssim: (sum / count as f64).clamp(-1.0, 1.0),
        map,
    })
}

/// Calculates the SSIM of two images that are raw images or encoded files.
/// Decodes the encoded files in parallel, then calls [`ssim`].
pub fn ssim_images(
    a: ImageInput<'_>,
    b: ImageInput<'_>,
    options: &SsimOptions,
) -> Result<SsimResult, ImageError> {
    let (a, b) = ImageInput::load_pair(a, b, &options.decode)?;
    ssim(a.image(), b.image(), options.map)
}

/// Returns the weights of the Gaussian window for the offsets 0 to
/// [`RADIUS`], as `scipy.ndimage.gaussian_filter` calculates them.
fn gaussian_weights() -> [f64; RADIUS + 1] {
    let mut weights = [0.0; RADIUS + 1];
    for (offset, weight) in weights.iter_mut().enumerate() {
        let x = offset as f64;
        *weight = (-0.5 / (SIGMA * SIGMA) * (x * x)).exp();
    }
    // The sum of the weights of the offsets -5 to 5, in the order of the
    // pairwise summation of NumPy.
    let w = weights;
    let sum =
        ((w[5] + w[4]) + (w[3] + w[2])) + ((w[1] + w[0]) + (w[1] + w[2])) + w[3] + w[4] + w[5];
    for weight in &mut weights {
        *weight /= sum;
    }
    weights
}

/// Makes a vector of `len` zeros. Returns an error, and does not abort, when
/// the memory is not available.
fn zeros(len: usize) -> Result<Vec<f64>, ImageError> {
    let mut data = Vec::new();
    data.try_reserve_exact(len).map_err(|_| {
        ImageError::invalid_image(format!(
            "cannot allocate {} bytes for the SSIM of the images",
            len.saturating_mul(size_of::<f64>())
        ))
    })?;
    data.resize(len, 0.0);
    Ok(data)
}

/// Filters rows `y0..y0 + row_sums.len()`, splitting recursively until each
/// leaf handles at most `rows_per_job` rows.
fn filter_rows(
    filter: &Filter<'_>,
    y0: usize,
    row_sums: &mut [f64],
    map: Option<&mut [u8]>,
    rows_per_job: usize,
) -> Result<(), ImageError> {
    let rows = row_sums.len();
    if rows <= rows_per_job {
        let mut scratch = Scratch::new(filter.width)?;
        dispatch!(Level::new(), simd => filter.rows_with(simd, y0, row_sums, map, &mut scratch));
        return Ok(());
    }
    let mid = rows / 2;
    let (sums_l, sums_r) = row_sums.split_at_mut(mid);
    let (map_l, map_r) = match map {
        Some(m) => {
            let (l, r) = m.split_at_mut(mid * filter.width * 4);
            (Some(l), Some(r))
        }
        None => (None, None),
    };
    let (left, right) = par::join(
        || filter_rows(filter, y0, sums_l, map_l, rows_per_job),
        || filter_rows(filter, y0 + mid, sums_r, map_r, rows_per_job),
    );
    left.and(right)
}

/// Returns the luma of each pixel after the pixel is composited over white.
fn luma(image: RawImageRef<'_>, rows_per_job: usize) -> Result<Vec<f64>, ImageError> {
    let width = image.width() as usize;
    let mut luma = zeros(width * image.height() as usize)?;
    luma_rows(image.data(), &mut luma, width, rows_per_job);
    Ok(luma)
}

fn luma_rows(rgba: &[u8], out: &mut [f64], width: usize, rows_per_job: usize) {
    let rows = out.len() / width;
    if rows <= rows_per_job {
        dispatch!(Level::new(), simd => luma_row(simd, rgba, out));
        return;
    }
    let mid = rows / 2;
    let (rgba_l, rgba_r) = rgba.split_at(mid * width * 4);
    let (out_l, out_r) = out.split_at_mut(mid * width);
    par::join_unit(
        || luma_rows(rgba_l, out_l, width, rows_per_job),
        || luma_rows(rgba_r, out_r, width, rows_per_job),
    );
}

/// The luma of each RGBA pixel of `row` in `out`. `dispatch!` compiles it
/// for each SIMD level of the CPU.
#[inline(always)]
fn luma_row<S: Simd>(_simd: S, row: &[u8], out: &mut [f64]) {
    for (out, &[r, g, b, a]) in out.iter_mut().zip(row.as_chunks::<4>().0) {
        // `255 * c'` for each channel `c'` over white, and the luma times
        // 255000, in integers. Pixels that look the same over white get
        // exactly the same luma, and an opaque gray pixel gets its exact
        // value.
        let a = u32::from(a);
        let over_white = |c: u8| u32::from(c) * a + 255 * (255 - a);
        let sum = 299 * over_white(r) + 587 * over_white(g) + 114 * over_white(b);
        *out = f64::from(sum) / 255_000.0;
    }
}

/// Returns the row or column of `index` in the reflect mode of SciPy:
/// `d c b a | a b c d | d c b a`. `index` is at most [`RADIUS`] outside the
/// image, and the image has more than [`RADIUS`] rows and columns.
fn reflect(index: isize, len: usize) -> usize {
    if index < 0 {
        (-index - 1) as usize
    } else if index as usize >= len {
        2 * len - 1 - index as usize
    } else {
        index as usize
    }
}

/// The scratch buffers of one row.
struct Scratch {
    /// The 5 vertically filtered rows (the means of `a`, `b`, `a²`, `b²`,
    /// and `a * b` along the columns), stored back to back (`5 * width`).
    columns: Vec<f64>,
    /// The 5 horizontally filtered rows, stored back to back (`5 * width`).
    filtered: Vec<f64>,
    /// The SSIM of each pixel of the row.
    ssim: Vec<f64>,
}

impl Scratch {
    fn new(width: usize) -> Result<Self, ImageError> {
        let moments = width
            .checked_mul(5)
            .ok_or_else(|| ImageError::invalid_image("SSIM scratch width is too large"))?;
        Ok(Self {
            columns: zeros(moments)?,
            filtered: zeros(moments)?,
            ssim: zeros(width)?,
        })
    }
}

/// The read-only state of the filter.
struct Filter<'a> {
    a: &'a [f64],
    b: &'a [f64],
    width: usize,
    height: usize,
    weights: [f64; RADIUS + 1],
}

impl Filter<'_> {
    /// Calculates the SSIM of rows `y0..y0 + row_sums.len()` inside a single
    /// `dispatch!` call, writing map rows into `map` when it is `Some`.
    #[inline(always)]
    fn rows_with<S: Simd>(
        &self,
        simd: S,
        y0: usize,
        row_sums: &mut [f64],
        map: Option<&mut [u8]>,
        scratch: &mut Scratch,
    ) {
        let mut map_rows = map.map(|m| m.chunks_mut(self.width * 4));
        for (i, sum) in row_sums.iter_mut().enumerate() {
            let out = map_rows.as_mut().and_then(Iterator::next);
            *sum = self.row_with(simd, y0 + i, scratch, out);
        }
    }

    /// The code of [`Filter::row`]. `dispatch!` compiles it for each SIMD
    /// level of the CPU. The loops are plain scalar code that the compiler
    /// vectorizes. Each value is calculated with the same operations in the
    /// same order on each level, so the results are the same.
    ///
    /// The filter is separable. As SciPy does, it filters the columns first
    /// and the rows second, and it adds the two values at the same distance
    /// from the center before it multiplies them by their weight.
    #[inline(always)]
    fn row_with<S: Simd>(
        &self,
        _simd: S,
        y: usize,
        scratch: &mut Scratch,
        out: Option<&mut [u8]>,
    ) -> f64 {
        let Self {
            a,
            b,
            width,
            height,
            weights: w,
        } = *self;
        let row = |offset: isize| {
            let start = reflect(y as isize + offset, height) * width;
            (&a[start..start + width], &b[start..start + width])
        };

        // Filter the columns.
        let (ca, rest) = scratch.columns.split_at_mut(width);
        let (cb, rest) = rest.split_at_mut(width);
        let (caa, rest) = rest.split_at_mut(width);
        let (cbb, cab) = rest.split_at_mut(width);
        let cab = &mut cab[..width];
        let (a0, b0) = row(0);
        let (a1, b1) = row(-(RADIUS as isize));
        let (a2, b2) = row(RADIUS as isize);
        filter_center_and_outer_rows(
            [a0, b0, a1, b1, a2, b2],
            [w[0], w[RADIUS]],
            ca,
            cb,
            caa,
            cbb,
            cab,
        );
        for j in (1..RADIUS).rev() {
            let (a1, b1) = row(-(j as isize));
            let (a2, b2) = row(j as isize);
            add_row_pair([a1, b1, a2, b2], w[j], ca, cb, caa, cbb, cab);
        }

        // Filter the rows. Iterating via `chunks_exact` keeps the compiler
        // from unrolling `filter_inner` five times for each SIMD level.
        for (values, filtered) in scratch
            .columns
            .chunks_exact(width)
            .zip(scratch.filtered.chunks_exact_mut(width))
        {
            filter_inner(values, filtered, &w);
            filter_edges(values, filtered, &w);
        }

        // Calculate the SSIM of each pixel.
        let (ux, rest) = scratch.filtered.split_at(width);
        let (uy, rest) = rest.split_at(width);
        let (xx, rest) = rest.split_at(width);
        let (yy, xy) = rest.split_at(width);
        let ssim = &mut scratch.ssim[..width];
        ssim_of_means(ux, uy, xx, yy, &xy[..width], ssim);
        if let Some(out) = out {
            write_map(ssim, out);
        }

        // Add the values in order, so that the sum is the same on each
        // level.
        if (RADIUS..height - RADIUS).contains(&y) {
            let mut sum = 0.0;
            for &s in &ssim[RADIUS..width - RADIUS] {
                sum += s;
            }
            sum
        } else {
            0.0
        }
    }
}

// The helpers below take each array as a separate argument. The compiler
// then knows that the arrays do not overlap, and it vectorizes the loops
// without the checks for overlapping memory. The helpers that are
// `#[inline(always)]` are compiled inside `dispatch!` with the target
// features of the level.

/// Starts the column filter with the center row and the outermost row pair.
/// Combining these terms in one pass saves a read and a write of each sum.
#[inline(always)]
fn filter_center_and_outer_rows(
    [a0, b0, a1, b1, a2, b2]: [&[f64]; 6],
    [center, outer]: [f64; 2],
    ca: &mut [f64],
    cb: &mut [f64],
    caa: &mut [f64],
    cbb: &mut [f64],
    cab: &mut [f64],
) {
    let width = ca.len();
    let (a0, b0) = (&a0[..width], &b0[..width]);
    let (a1, b1, a2, b2) = (&a1[..width], &b1[..width], &a2[..width], &b2[..width]);
    let (cb, caa, cbb, cab) = (
        &mut cb[..width],
        &mut caa[..width],
        &mut cbb[..width],
        &mut cab[..width],
    );
    for x in 0..width {
        let (pa0, pb0) = (a0[x], b0[x]);
        let (pa1, pb1, pa2, pb2) = (a1[x], b1[x], a2[x], b2[x]);
        ca[x] = pa0 * center + (pa1 + pa2) * outer;
        cb[x] = pb0 * center + (pb1 + pb2) * outer;
        caa[x] = pa0 * pa0 * center + (pa1 * pa1 + pa2 * pa2) * outer;
        cbb[x] = pb0 * pb0 * center + (pb1 * pb1 + pb2 * pb2) * outer;
        cab[x] = pa0 * pb0 * center + (pa1 * pb1 + pa2 * pb2) * outer;
    }
}

/// One step of the column filter: adds the products of the two rows at the
/// same distance from the center, multiplied by the weight `w`. The first
/// array holds the rows of `a` and `b` above the center, then the rows
/// below.
#[inline(always)]
fn add_row_pair(
    [a1, b1, a2, b2]: [&[f64]; 4],
    w: f64,
    ca: &mut [f64],
    cb: &mut [f64],
    caa: &mut [f64],
    cbb: &mut [f64],
    cab: &mut [f64],
) {
    let width = ca.len();
    let (a1, b1, a2, b2) = (&a1[..width], &b1[..width], &a2[..width], &b2[..width]);
    let (cb, caa, cbb, cab) = (
        &mut cb[..width],
        &mut caa[..width],
        &mut cbb[..width],
        &mut cab[..width],
    );
    for x in 0..width {
        let (pa1, pb1, pa2, pb2) = (a1[x], b1[x], a2[x], b2[x]);
        ca[x] += (pa1 + pa2) * w;
        cb[x] += (pb1 + pb2) * w;
        caa[x] += (pa1 * pa1 + pa2 * pa2) * w;
        cbb[x] += (pb1 * pb1 + pb2 * pb2) * w;
        cab[x] += (pa1 * pb1 + pa2 * pb2) * w;
    }
}

/// The row filter of the pixels that are more than [`RADIUS`] pixels from
/// each edge. These pixels do not reflect, so the loop has no branches.
#[inline(always)]
fn filter_inner(values: &[f64], filtered: &mut [f64], w: &[f64; RADIUS + 1]) {
    let inner_len = values.len() - 2 * RADIUS;
    let dst = &mut filtered[RADIUS..RADIUS + inner_len];
    for (out, win) in dst.iter_mut().zip(values.array_windows::<WINDOW>()) {
        let mut sum = win[RADIUS] * w[0];
        sum += (win[0] + win[10]) * w[5];
        sum += (win[1] + win[9]) * w[4];
        sum += (win[2] + win[8]) * w[3];
        sum += (win[3] + win[7]) * w[2];
        sum += (win[4] + win[6]) * w[1];
        *out = sum;
    }
}

/// The row filter of the [`RADIUS`] pixels at each edge, which reflect. The
/// loop is short, so it is not compiled for each SIMD level.
#[inline(never)]
fn filter_edges(values: &[f64], filtered: &mut [f64], w: &[f64; RADIUS + 1]) {
    let width = values.len();
    for x in (0..RADIUS).chain(width - RADIUS..width) {
        let mut sum = values[x] * w[0];
        for j in (1..=RADIUS).rev() {
            let left = values[reflect(x as isize - j as isize, width)];
            let right = values[reflect((x + j) as isize, width)];
            sum += (left + right) * w[j];
        }
        filtered[x] = sum;
    }
}

/// The SSIM of each pixel from the filtered means.
#[inline(always)]
fn ssim_of_means(ux: &[f64], uy: &[f64], xx: &[f64], yy: &[f64], xy: &[f64], ssim: &mut [f64]) {
    let width = ssim.len();
    let (ux, uy, xx, yy, xy) = (
        &ux[..width],
        &uy[..width],
        &xx[..width],
        &yy[..width],
        &xy[..width],
    );
    for x in 0..width {
        let (ux, uy) = (ux[x], uy[x]);
        let vx = xx[x] - ux * ux;
        let vy = yy[x] - uy * uy;
        let vxy = xy[x] - ux * uy;
        let a1 = 2.0 * ux * uy + C1;
        let a2 = 2.0 * vxy + C2;
        let b1 = ux * ux + uy * uy + C1;
        let b2 = vx + vy + C2;
        ssim[x] = (a1 * a2) / (b1 * b2);
    }
}

/// Writes the SSIM of each pixel to a row of the map. Each SSIM value is
/// finite, so the conversion gives the same byte as `as u8`.
#[inline(always)]
fn write_map(ssim: &[f64], out: &mut [u8]) {
    for (out, &s) in out.as_chunks_mut::<4>().0.iter_mut().zip(ssim) {
        let value = byte_of_integer((s.clamp(0.0, 1.0) * 255.0).round());
        *out = [value, value, value, 255];
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_unrepresentable_scratch_allocations() {
        let width = isize::MAX as usize / (5 * size_of::<f64>()) + 1;
        assert!(Scratch::new(width).is_err());
    }

    use super::*;
    use crate::codec::{EncodeOptions, encode};
    use crate::error::{CompareInput, Dimensions};

    /// A random number generator with a fixed seed.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u8 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 56) as u8
        }
    }

    fn image(width: u32, height: u32, mut pixel: impl FnMut(usize) -> [u8; 4]) -> RawImage {
        let data = (0..(width * height) as usize)
            .flat_map(&mut pixel)
            .collect();
        RawImage::new(width, height, PixelFormat::Rgba8, data).unwrap()
    }

    fn random(width: u32, height: u32, seed: u64) -> RawImage {
        let mut rng = Lcg(seed);
        image(width, height, |_| {
            [rng.next(), rng.next(), rng.next(), rng.next()]
        })
    }

    /// The SSIM with a direct 2D window, as the definition states it.
    fn reference(a: RawImageRef<'_>, b: RawImageRef<'_>) -> f64 {
        let (width, height) = (a.width() as usize, a.height() as usize);
        let (la, lb) = (luma(a, usize::MAX).unwrap(), luma(b, usize::MAX).unwrap());
        let w = gaussian_weights();
        let mut sum = 0.0;
        for y in RADIUS..height - RADIUS {
            for x in RADIUS..width - RADIUS {
                let (mut ux, mut uy, mut uxx, mut uyy, mut uxy) = (0.0, 0.0, 0.0, 0.0, 0.0);
                for dy in 0..WINDOW {
                    for dx in 0..WINDOW {
                        let weight = w[dy.abs_diff(RADIUS)] * w[dx.abs_diff(RADIUS)];
                        let i = (y + dy - RADIUS) * width + x + dx - RADIUS;
                        ux += weight * la[i];
                        uy += weight * lb[i];
                        uxx += weight * la[i] * la[i];
                        uyy += weight * lb[i] * lb[i];
                        uxy += weight * la[i] * lb[i];
                    }
                }
                let (vx, vy, vxy) = (uxx - ux * ux, uyy - uy * uy, uxy - ux * uy);
                sum += ((2.0 * ux * uy + C1) * (2.0 * vxy + C2))
                    / ((ux * ux + uy * uy + C1) * (vx + vy + C2));
            }
        }
        sum / ((width - 2 * RADIUS) * (height - 2 * RADIUS)) as f64
    }

    #[test]
    fn matches_the_definition() {
        for (width, height, seed) in [(11, 11, 1), (16, 12, 2), (40, 23, 3), (300, 260, 4)] {
            let a = random(width, height, seed);
            let b = random(width, height, seed + 100);
            let actual = ssim(a.as_ref(), b.as_ref(), false).unwrap().ssim;
            let expected = reference(a.as_ref(), b.as_ref());
            assert!((actual - expected).abs() < 1e-9, "{actual} {expected}");
        }
    }

    #[test]
    fn matches_scikit_image() {
        // skimage.metrics.structural_similarity of the luma of these images,
        // with scikit-image 0.26.0 and the settings of the module.
        let gray = |seed: u64| {
            let mut rng = Lcg(seed);
            image(32, 24, |_| {
                let v = rng.next();
                [v, v, v, 255]
            })
        };
        let actual = ssim(gray(1).as_ref(), gray(2).as_ref(), false)
            .unwrap()
            .ssim;
        let expected = SKIMAGE_GRAY_1_2;
        assert!((actual - expected).abs() < 1e-12, "{actual} {expected}");
    }

    /// The value of `matches_scikit_image`.
    const SKIMAGE_GRAY_1_2: f64 = -0.013429701834067763;

    #[test]
    fn gives_1_for_identical_images() {
        for image in [random(11, 11, 5), random(64, 50, 6), random(400, 300, 7)] {
            let result = ssim(image.as_ref(), image.as_ref(), true).unwrap();
            assert_eq!(result.ssim, 1.0);
            let map = result.map.unwrap();
            assert_eq!(map.dimensions(), image.dimensions());
            assert!(map.data().iter().all(|&byte| byte == 255));
        }
    }

    #[test]
    fn makes_the_map() {
        let a = random(30, 20, 8);
        let b = random(30, 20, 9);
        let result = ssim(a.as_ref(), b.as_ref(), true).unwrap();
        assert_eq!(
            ssim(a.as_ref(), b.as_ref(), false).unwrap().ssim,
            result.ssim
        );
        let map = result.map.unwrap();
        for pixel in map.data().as_chunks::<4>().0 {
            assert_eq!(pixel[0], pixel[1]);
            assert_eq!(pixel[0], pixel[2]);
            assert_eq!(pixel[3], 255);
        }
        assert!(map.data().iter().any(|&byte| byte != 255));
    }

    #[test]
    fn gives_the_same_result_on_one_thread() {
        let a = random(512, 300, 10);
        let b = random(512, 300, 11);
        let parallel = ssim(a.as_ref(), b.as_ref(), true).unwrap();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        let serial = pool.install(|| ssim(a.as_ref(), b.as_ref(), true).unwrap());
        assert_eq!(parallel, serial);
    }

    #[test]
    fn composites_over_white() {
        // Transparent pixels of any color, white pixels of any alpha, and
        // opaque pixels.
        let mut rng = Lcg(12);
        let transparent = image(20, 20, |i| match i % 3 {
            0 => [rng.next(), rng.next(), rng.next(), 0],
            1 => [255, 255, 255, rng.next()],
            _ => [rng.next(), rng.next(), rng.next(), 255],
        });
        let opaque = image(20, 20, |i| {
            let [r, g, b, a] = transparent.data()[i * 4..i * 4 + 4].try_into().unwrap();
            if a == 255 {
                [r, g, b, 255]
            } else {
                [255, 255, 255, 255]
            }
        });
        let result = ssim(transparent.as_ref(), opaque.as_ref(), false).unwrap();
        assert_eq!(result.ssim, 1.0);
    }

    #[test]
    fn gives_1_for_pixels_that_look_the_same_over_white() {
        // Translucent pixels and the opaque pixels that they give over white.
        for (translucent, opaque) in [
            ([255, 255, 255, 43], [255, 255, 255, 255]),
            ([0, 0, 0, 52], [203, 203, 203, 255]),
        ] {
            let a = image(11, 11, |_| translucent);
            let b = image(11, 11, |_| opaque);
            assert_eq!(ssim(a.as_ref(), b.as_ref(), false).unwrap().ssim, 1.0);
        }
    }

    #[test]
    fn keeps_the_mean_in_the_range() {
        let a = image(11, 11, |_| [255, 255, 250, 10]);
        let b = image(11, 11, |_| [250, 249, 249, 1]);
        let result = ssim(a.as_ref(), b.as_ref(), false).unwrap().ssim;
        assert!((0.99..=1.0).contains(&result), "{result}");
    }

    #[test]
    fn checks_the_sizes() {
        let a = random(100, 100, 13);
        let b = random(100, 101, 14);
        assert_eq!(
            ssim(a.as_ref(), b.as_ref(), false),
            Err(ImageError::SizeMismatch {
                expected: Dimensions {
                    width: 100,
                    height: 100
                },
                actual: Dimensions {
                    width: 100,
                    height: 101
                },
            })
        );

        for (width, height) in [(10, 10), (10, 50), (50, 10)] {
            let a = random(width, height, 15);
            let result = ssim(a.as_ref(), a.as_ref(), false);
            assert!(
                matches!(result, Err(ImageError::InvalidArgument { .. })),
                "{result:?}"
            );
        }
    }

    #[test]
    fn decodes_encoded_inputs() {
        let a = random(16, 16, 16);
        let b = random(16, 16, 17);
        let options = EncodeOptions::Png(crate::png::PngEncodeOptions::default());
        let png = encode(a.as_ref(), &options).unwrap();
        let options = SsimOptions {
            map: true,
            ..SsimOptions::default()
        };
        let encoded = ssim_images(
            ImageInput::Encoded(&png),
            ImageInput::Raw(b.as_ref()),
            &options,
        )
        .unwrap();
        assert_eq!(encoded, ssim(a.as_ref(), b.as_ref(), true).unwrap());

        let result = ssim_images(
            ImageInput::Raw(a.as_ref()),
            ImageInput::Encoded(b"not an image"),
            &options,
        );
        assert!(
            matches!(
                result,
                Err(ImageError::Input {
                    input: CompareInput::B,
                    ..
                })
            ),
            "{result:?}"
        );
    }
}
