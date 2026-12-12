// Port of image-q 4.0.0 src/image/nearestColor.ts, src/image/array.ts,
// src/image/riemersma.ts, src/image/spaceFillingCurves/hilbertCurve.ts, and
// `Palette.getNearestColor` of src/utils/palette.ts (MIT, Copyright
// 2015-2018 Igor Bezkrovnyi).

//! Error-diffusion and Riemersma dithering loops.

use std::ops::Range;

use crate::error::ImageError;
use crate::palette::color::Color;
use crate::palette::distance::to_int32;
use crate::palette::fdlibm;

use super::hilbert::hilbert_curve;
use super::search::Searcher;
use super::{Context, DitherKernel, DitherOptions, round_channel};

/// An entry of an error diffusion kernel: the weight, the x offset in the
/// scan direction, and the row offset.
pub(super) type KernelEntry = (f64, isize, usize);

// Stucki and Jarvis have the most neighbors.
const MAX_KERNEL_ENTRIES: usize = 12;

/// Returns the kernel of image-q `ErrorDiffusionArray._setKernel`.
pub(super) fn kernel_entries(kernel: DitherKernel) -> &'static [KernelEntry] {
    const FLOYD_STEINBERG: &[KernelEntry] = &[
        (7.0 / 16.0, 1, 0),
        (3.0 / 16.0, -1, 1),
        (5.0 / 16.0, 0, 1),
        (1.0 / 16.0, 1, 1),
    ];
    const FALSE_FLOYD_STEINBERG: &[KernelEntry] =
        &[(3.0 / 8.0, 1, 0), (3.0 / 8.0, 0, 1), (2.0 / 8.0, 1, 1)];
    const STUCKI: &[KernelEntry] = &[
        (8.0 / 42.0, 1, 0),
        (4.0 / 42.0, 2, 0),
        (2.0 / 42.0, -2, 1),
        (4.0 / 42.0, -1, 1),
        (8.0 / 42.0, 0, 1),
        (4.0 / 42.0, 1, 1),
        (2.0 / 42.0, 2, 1),
        (1.0 / 42.0, -2, 2),
        (2.0 / 42.0, -1, 2),
        (4.0 / 42.0, 0, 2),
        (2.0 / 42.0, 1, 2),
        (1.0 / 42.0, 2, 2),
    ];
    const ATKINSON: &[KernelEntry] = &[
        (1.0 / 8.0, 1, 0),
        (1.0 / 8.0, 2, 0),
        (1.0 / 8.0, -1, 1),
        (1.0 / 8.0, 0, 1),
        (1.0 / 8.0, 1, 1),
        (1.0 / 8.0, 0, 2),
    ];
    const JARVIS: &[KernelEntry] = &[
        (7.0 / 48.0, 1, 0),
        (5.0 / 48.0, 2, 0),
        (3.0 / 48.0, -2, 1),
        (5.0 / 48.0, -1, 1),
        (7.0 / 48.0, 0, 1),
        (5.0 / 48.0, 1, 1),
        (3.0 / 48.0, 2, 1),
        (1.0 / 48.0, -2, 2),
        (3.0 / 48.0, -1, 2),
        (5.0 / 48.0, 0, 2),
        (3.0 / 48.0, 1, 2),
        (1.0 / 48.0, 2, 2),
    ];
    const BURKES: &[KernelEntry] = &[
        (8.0 / 32.0, 1, 0),
        (4.0 / 32.0, 2, 0),
        (2.0 / 32.0, -2, 1),
        (4.0 / 32.0, -1, 1),
        (8.0 / 32.0, 0, 1),
        (4.0 / 32.0, 1, 1),
        (2.0 / 32.0, 2, 1),
    ];
    const SIERRA: &[KernelEntry] = &[
        (5.0 / 32.0, 1, 0),
        (3.0 / 32.0, 2, 0),
        (2.0 / 32.0, -2, 1),
        (4.0 / 32.0, -1, 1),
        (5.0 / 32.0, 0, 1),
        (4.0 / 32.0, 1, 1),
        (2.0 / 32.0, 2, 1),
        (2.0 / 32.0, -1, 2),
        (3.0 / 32.0, 0, 2),
        (2.0 / 32.0, 1, 2),
    ];
    const TWO_SIERRA: &[KernelEntry] = &[
        (4.0 / 16.0, 1, 0),
        (3.0 / 16.0, 2, 0),
        (1.0 / 16.0, -2, 1),
        (2.0 / 16.0, -1, 1),
        (3.0 / 16.0, 0, 1),
        (2.0 / 16.0, 1, 1),
        (1.0 / 16.0, 2, 1),
    ];
    const SIERRA_LITE: &[KernelEntry] = &[(2.0 / 4.0, 1, 0), (1.0 / 4.0, -1, 1), (1.0 / 4.0, 0, 1)];
    match kernel {
        DitherKernel::FloydSteinberg => FLOYD_STEINBERG,
        DitherKernel::FalseFloydSteinberg => FALSE_FLOYD_STEINBERG,
        DitherKernel::Stucki => STUCKI,
        DitherKernel::Atkinson => ATKINSON,
        DitherKernel::Jarvis => JARVIS,
        DitherKernel::Burkes => BURKES,
        DitherKernel::Sierra => SIERRA,
        DitherKernel::TwoSierra => TWO_SIERRA,
        DitherKernel::SierraLite => SIERRA_LITE,
        DitherKernel::None | DitherKernel::Riemersma => &[],
    }
}

#[cold]
#[inline(never)]
fn too_large(what: &str) -> ImageError {
    ImageError::invalid_argument(format!("{what} is too large"))
}

/// Returns a zeroed vector, or an error when the memory is not available.
fn zeroed<T: Clone + Default>(len: usize, what: &str) -> Result<Vec<T>, ImageError> {
    let mut values = Vec::new();
    values.try_reserve_exact(len).map_err(|_| too_large(what))?;
    values.resize(len, T::default());
    Ok(values)
}

/// A kernel entry prepared for one row and scan direction.
#[derive(Default)]
struct DiffusionNeighbor {
    weight: f64,
    /// The source columns for which this neighbor is inside the image.
    columns: Range<usize>,
    /// The ring index for a valid column `x` is `x.wrapping_add(offset)`.
    offset: usize,
}

/// image-q `ErrorDiffusionArray.quantize`.
pub(super) fn error_diffusion(
    context: &Context<'_>,
    searcher: &mut Searcher,
    kernel: &[KernelEntry],
    dither: &DitherOptions,
    indices: &mut [u32],
) -> Result<(), ImageError> {
    let Context {
        pixels,
        width,
        height,
        strength,
        ..
    } = *context;
    if width == 0 {
        return Ok(());
    }
    // The error lines form a ring: `base` is the line of the current row,
    // and the line `dy` rows below is `(base + dy) % lines`.
    let lines = kernel.iter().map(|entry| entry.2 + 1).max().unwrap_or(1);
    let mut errors: Vec<[f64; 4]> = zeroed(lines.saturating_mul(width), "the image")?;
    let mut neighbors: [DiffusionNeighbor; MAX_KERNEL_ENTRIES] = Default::default();
    let mut base = 0;
    let max_distance = searcher.distance.max();
    let mut dir: isize = 1;
    for y in 0..height {
        if dither.serpentine {
            dir = -dir;
        }
        // image-q clears the line of the previous row and moves it to the
        // end.
        let start = base * width;
        if let Some(line) = errors.get_mut(start..start + width) {
            line.fill([0.0; 4]);
        }
        base = (base + 1) % lines;

        // Prepare the in-image neighbors once per row. image-q walks the
        // kernel backwards when the row goes left.
        let mut count = 0;
        let mut interior = 0..width;
        for k in 0..kernel.len() {
            let (weight, dx, dy) = kernel[if dir == 1 { k } else { kernel.len() - 1 - k }];
            if dy >= height - y {
                continue;
            }
            let dx = dx * dir;
            let columns = (-dx).max(0) as usize..width.saturating_sub(dx.max(0) as usize);
            if columns.is_empty() {
                continue;
            }
            interior.start = interior.start.max(columns.start);
            interior.end = interior.end.min(columns.end);
            let line = (base + dy) % lines;
            neighbors[count] = DiffusionNeighbor {
                weight,
                columns,
                offset: (line * width).wrapping_add_signed(dx),
            };
            count += 1;
        }
        let row_neighbors = &neighbors[..count];

        for step in 0..width {
            let x = if dir == 1 { step } else { width - 1 - step };
            let index = y * width + x;
            let (Some(pixel), Some(&error)) = (pixels.get(index), errors.get(base * width + x))
            else {
                continue;
            };
            if let Some(transparent) = context.transparent_index(*pixel) {
                if let Some(slot) = indices.get_mut(index) {
                    *slot = transparent;
                }
                continue;
            }
            let original = pixel.to_f64();
            let corrected = Color::new(
                round_channel(original[0] + error[0]),
                round_channel(original[1] + error[1]),
                round_channel(original[2] + error[2]),
                round_channel(original[3] + error[3]),
            );
            let palette_index = searcher.nearest(corrected);
            if let Some(slot) = indices.get_mut(index) {
                *slot = palette_index;
            }
            let palette_color = searcher.color(palette_index);
            // image-q tests `if (this._minColorDistance)`.
            if dither.min_distance != 0.0 {
                let distance = searcher.distance.raw(original, palette_color) / max_distance;
                if distance < dither.min_distance {
                    continue;
                }
            }
            let source = if dither.gimp_error {
                corrected.to_f64()
            } else {
                original
            };
            let e: [f64; 4] = std::array::from_fn(|c| (source[c] - palette_color[c]) * strength);
            let mut diffuse = |neighbor: &DiffusionNeighbor| {
                let cell = &mut errors[x.wrapping_add(neighbor.offset)];
                for c in 0..4 {
                    cell[c] += e[c] * neighbor.weight;
                }
            };
            if interior.contains(&x) {
                for neighbor in row_neighbors {
                    diffuse(neighbor);
                }
            } else {
                for neighbor in row_neighbors
                    .iter()
                    .filter(|neighbor| neighbor.columns.contains(&x))
                {
                    diffuse(neighbor);
                }
            }
        }
    }
    Ok(())
}

/// image-q `ErrorDiffusionRiemersma._createWeights`.
pub(super) fn riemersma_weights(queue_size: u32, propagation: f64) -> Result<Vec<f64>, ImageError> {
    let size = f64::from(queue_size);
    let multiplier = fdlibm::exp(fdlibm::log(size) / (size - 1.0));
    let mut weights: Vec<f64> = zeroed(queue_size as usize, "queueSize")?;
    let mut next = 1.0;
    for weight in &mut weights {
        *weight = (f64::from(to_int32(next + 0.5)) / size) * propagation;
        next *= multiplier;
    }
    Ok(weights)
}

/// image-q `ErrorDiffusionRiemersma.quantize`.
pub(super) fn riemersma(
    context: &Context<'_>,
    searcher: &mut Searcher,
    weights: &[f64],
    indices: &mut [u32],
) -> Result<(), ImageError> {
    let size = weights.len();
    let mut queue: Vec<[f64; 4]> = zeroed(size, "queueSize")?;
    let mut head = 0;
    hilbert_curve(context.width, context.height, |x, y| {
        let index = x + y * context.width;
        let Some(pixel) = context.pixels.get(index) else {
            return;
        };
        if let Some(transparent) = context.transparent_index(*pixel) {
            if let Some(slot) = indices.get_mut(index) {
                *slot = transparent;
            }
            return;
        }
        let original = pixel.to_f64();
        let mut sum = original;
        // `errorQueue[(i + head) % size]` for `i` from 0: the entries from
        // `head` to the end, then the entries before `head`.
        let (before_head, from_head) = queue.split_at(head.min(size));
        for (weight, e) in weights.iter().zip(from_head.iter().chain(before_head)) {
            for c in 0..4 {
                sum[c] += e[c] * weight;
            }
        }
        let corrected = Color::new(
            round_channel(sum[0]),
            round_channel(sum[1]),
            round_channel(sum[2]),
            round_channel(sum[3]),
        );
        let palette_index = searcher.nearest(corrected);
        if let Some(slot) = indices.get_mut(index) {
            *slot = palette_index;
        }
        let palette_color = searcher.color(palette_index);
        head = (head + 1) % size;
        let tail = (head + size - 1) % size;
        if let Some(e) = queue.get_mut(tail) {
            *e = std::array::from_fn(|c| (original[c] - palette_color[c]) * context.strength);
        }
    });
    Ok(())
}
