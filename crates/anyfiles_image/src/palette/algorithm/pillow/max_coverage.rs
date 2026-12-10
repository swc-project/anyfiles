// Port of Pillow 13.0.0 src/libImaging/Quant.c `quantize2` (MIT-CMU, Copyright (c) 1998 Toby J
// Sargeant, Copyright (c) 1998-2004 Secret Labs AB).

//! Pillow's maximum coverage.
//!
//! The first color is the pixel farthest from the rounded mean, the second
//! the pixel farthest from the first, and each next color the pixel
//! farthest from the colors so far. A tie goes to the first pixel in the
//! order of Pillow's hash table. When every pixel has a color, the next
//! colors are the first pixel. Each pixel then goes to the nearest color,
//! searched from color 0.

use fearless_simd::{Level, Simd};

use super::hash::{length_after, pixel_hash};
use super::kmeans::map_from_first;
use crate::palette::algorithm::exact::{Distinct, rgb_key};
use crate::palette::color::Color;
use crate::simd::dispatch;

/// Runs Pillow's maximum coverage on `distinct`, the distinct colors of
/// `n_pixels` pixels whose first pixel is `first`. Returns `colors` colors
/// (with alpha 255) and the palette index of each distinct color.
pub(super) fn max_coverage(
    distinct: &Distinct,
    first: Color,
    n_pixels: u64,
    colors: u32,
) -> (Vec<Color>, Vec<u32>) {
    // The order of `hashtable_foreach_update`: by bucket, then by the chain,
    // which `unshifted_pixel_cmp` sorts by r, g, and b.
    let length = length_after(distinct.colors.len());
    // Each key is the bucket, then the 24-bit color, so the keys are unique.
    let mut keys: Vec<u64> = distinct
        .colors
        .iter()
        .map(|&c| u64::from(pixel_hash(c.r, c.g, c.b) % length) << 24 | u64::from(rgb_key(c)))
        .collect();
    keys.sort_unstable();
    let order: Vec<Color> = keys
        .iter()
        .map(|&key| {
            let [_, _, _, _, _, r, g, b] = key.to_be_bytes();
            Color::rgb(r, g, b)
        })
        .collect();

    let mut sum = [0_u64; 3];
    for (&color, &count) in distinct.colors.iter().zip(&distinct.counts) {
        sum[0] += u64::from(color.r) * count;
        sum[1] += u64::from(color.g) * count;
        sum[2] += u64::from(color.b) * count;
    }
    let mean = |sum: u64| (0.5 + sum as f64 / n_pixels as f64) as u8;
    let mut new = Color::rgb(mean(sum[0]), mean(sum[1]), mean(sum[2]));

    // The channels in separate arrays, so that the loops vectorize.
    let channel =
        |f: fn(&Color) -> u8| -> Vec<i32> { order.iter().map(|c| i32::from(f(c))).collect() };
    let (red, green, blue) = (channel(|c| c.r), channel(|c| c.g), channel(|c| c.b));
    let mut dist = vec![u32::MAX; order.len()];
    let mut palette = Vec::with_capacity(colors as usize);
    let level = Level::new();
    for i in 0..colors {
        // `compute_distances`: the second color replaces the distances to
        // the mean; the others keep the least distance.
        dispatch!(level, simd => update_distances(simd, [&red, &green, &blue], new, i == 1, &mut dist));
        // The first color with the largest distance, when it is above 0;
        // otherwise the first pixel.
        let furthest_distance = dist.iter().copied().max().unwrap_or(0);
        let furthest = if furthest_distance > 0 {
            dist.iter()
                .position(|&d| d == furthest_distance)
                .and_then(|k| order.get(k))
                .copied()
                .unwrap_or(first)
        } else {
            first
        };
        palette.push(furthest);
        new = furthest;
    }

    let mapping = map_from_first(&palette, &distinct.colors);
    (palette, mapping)
}

/// Updates the distance of each color. The compiler vectorizes the loop
/// for each SIMD level.
#[inline(always)]
fn update_distances<S: Simd>(
    _simd: S,
    [red, green, blue]: [&[i32]; 3],
    color: Color,
    replace: bool,
    distances: &mut [u32],
) {
    let (r, g, b) = (i32::from(color.r), i32::from(color.g), i32::from(color.b));
    for (((old, &cr), &cg), &cb) in distances.iter_mut().zip(red).zip(green).zip(blue) {
        let d = ((cr - r) * (cr - r) + (cg - g) * (cg - g) + (cb - b) * (cb - b)) as u32;
        *old = if replace { d } else { (*old).min(d) };
    }
}
