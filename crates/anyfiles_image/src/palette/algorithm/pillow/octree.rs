// Port of Pillow 13.0.0 src/libImaging/QuantOctree.c (MIT, Copyright (c) 2010 Oliver
// Tonnhofer <olt@bogosoft.com>, Omniscale).

//! Pillow's fast octree.
//!
//! A fine cube of 16x16x16 buckets (8x16x8x8 with alpha) and a coarse cube
//! of 4x4x4 buckets (4x4x4x4 with alpha) count the pixels. The palette is
//! the most used coarse buckets, after the pixels of the most used fine
//! buckets are removed from them, then those fine buckets. A lookup cube
//! maps each fine bucket to its palette index.

use std::cmp::Reverse;

use crate::palette::color::Color;

/// `CUBE_LEVELS`: the bits of r, g, b, and a of the fine and the coarse
/// cube.
const LEVELS: [[u32; 4]; 2] = [[4, 4, 4, 0], [2, 2, 2, 0]];
/// `CUBE_LEVELS_ALPHA`.
const LEVELS_ALPHA: [[u32; 4]; 2] = [[3, 4, 3, 3], [2, 2, 2, 2]];

/// `struct _ColorBucket`. In the lookup cubes, `count` is a palette index.
#[derive(Clone, Copy, Default)]
struct Bucket {
    count: u32,
    sum: [u64; 4],
}

/// `struct _ColorCube`.
struct Cube {
    bits: [u32; 4],
    buckets: Vec<Bucket>,
}

impl Cube {
    fn new(bits: [u32; 4]) -> Self {
        let size = 1_usize << bits.iter().sum::<u32>();
        Self {
            bits,
            buckets: vec![Bucket::default(); size],
        }
    }

    fn width(&self, channel: usize) -> u32 {
        1 << self.bits[channel]
    }

    /// `color_bucket_offset_pos`.
    fn position(&self, [r, g, b, a]: [u32; 4]) -> usize {
        let [_, gb, bb, ab] = self.bits;
        (r << (gb + bb + ab) | g << (bb + ab) | b << ab | a) as usize
    }

    /// `color_bucket_offset`.
    fn offset(&self, color: Color) -> usize {
        let channels = color.to_rgba();
        self.position([0, 1, 2, 3].map(|i| u32::from(channels[i]) >> (8 - self.bits[i])))
    }

    fn bucket_mut(&mut self, color: Color) -> Option<&mut Bucket> {
        let offset = self.offset(color);
        self.buckets.get_mut(offset)
    }

    /// `count_used_color_buckets`.
    fn used(&self) -> usize {
        self.buckets.iter().filter(|b| b.count > 0).count()
    }

    /// `copy_color_cube`: a cube with other bits, with the sums of the
    /// buckets of this cube.
    fn copy(&self, bits: [u32; 4]) -> Self {
        let mut result = Self::new(bits);
        let mut src_reduce = [0; 4];
        let mut dst_reduce = [0; 4];
        let mut width = [0; 4];
        for i in 0..4 {
            if self.bits[i] > bits[i] {
                dst_reduce[i] = self.bits[i] - bits[i];
                width[i] = self.width(i);
            } else {
                src_reduce[i] = bits[i] - self.bits[i];
                width[i] = result.width(i);
            }
        }
        for r in 0..width[0] {
            for g in 0..width[1] {
                for b in 0..width[2] {
                    for a in 0..width[3] {
                        let channels = [r, g, b, a];
                        let src = self.position([0, 1, 2, 3].map(|i| channels[i] >> src_reduce[i]));
                        let dst =
                            result.position([0, 1, 2, 3].map(|i| channels[i] >> dst_reduce[i]));
                        let (Some(&src), Some(dst)) =
                            (self.buckets.get(src), result.buckets.get_mut(dst))
                        else {
                            continue;
                        };
                        dst.count = dst.count.wrapping_add(src.count);
                        for (d, s) in dst.sum.iter_mut().zip(src.sum) {
                            *d = d.wrapping_add(s);
                        }
                    }
                }
            }
        }
        result
    }

    /// `create_sorted_color_palette`: the buckets by count, largest first.
    /// glibc's `qsort` is a stable merge sort, and the compare function
    /// `b->count - a->count` compares the counts as `int`. Equal counts keep
    /// the original index order. That is a total order, so an unstable sort
    /// has one result, the same as the stable sort.
    fn sorted(&self) -> Vec<Bucket> {
        let mut order: Vec<u32> = (0..self.buckets.len()).map(|i| i as u32).collect();
        order.sort_unstable_by_key(|&index| {
            (Reverse(self.buckets[index as usize].count as i32), index)
        });
        order
            .into_iter()
            .map(|index| self.buckets[index as usize])
            .collect()
    }

    /// `subtract_color_buckets`.
    fn subtract(&mut self, buckets: &[Bucket]) {
        for bucket in buckets {
            if bucket.count == 0 {
                continue;
            }
            if let Some(minuend) = self.bucket_mut(average(bucket)) {
                minuend.count = minuend.count.wrapping_sub(bucket.count);
                for (m, s) in minuend.sum.iter_mut().zip(bucket.sum) {
                    *m = m.wrapping_sub(s);
                }
            }
        }
    }

    /// `add_lookup_buckets`: from the last color to the first, so that the
    /// lowest index wins.
    fn add_lookup(&mut self, palette: &[Bucket], range: std::ops::Range<usize>) {
        for i in range.rev() {
            let Some(bucket) = palette.get(i) else {
                continue;
            };
            if let Some(target) = self.bucket_mut(average(bucket)) {
                target.count = i as u32;
            }
        }
    }
}

/// C `(int)` of a `float`. A value outside the range of `int` gives
/// `INT_MIN`, as the x86-64 conversion does.
fn c_int(value: f32) -> i32 {
    if (-2_147_483_648.0..2_147_483_648.0).contains(&value) {
        value as i32
    } else {
        i32::MIN
    }
}

/// `CLIP8`.
fn clip8(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

/// `avg_color_from_color_bucket`: the mean in `float`.
fn average(bucket: &Bucket) -> Color {
    let count = bucket.count as f32;
    if count == 0.0 {
        return Color::TRANSPARENT;
    }
    let [r, g, b, a] = bucket.sum.map(|sum| clip8(c_int(sum as f32 / count)));
    Color::new(r, g, b, a)
}

/// Largest number of pixels for which every channel sum still fits in a
/// `u32`: `255 * U32_CHANNEL_LIMIT == u32::MAX`.
const U32_CHANNEL_LIMIT: usize = u32::MAX as usize / 255;

/// One fine bucket while its channel sums fit in `u32`. Half the size of
/// [`Bucket`], so the per-pixel updates touch less memory.
#[derive(Clone, Copy, Default)]
struct Hot {
    count: u32,
    sum: [u32; 4],
}

/// Fine RGB index. The cube keeps 4 bits of r, g, and b.
#[inline(always)]
fn index_rgb(pixel: Color) -> usize {
    ((usize::from(pixel.r) & 0xf0) << 4) | usize::from(pixel.g & 0xf0) | (usize::from(pixel.b) >> 4)
}

/// Fine RGBA index. The cube keeps 3, 4, 3, and 3 bits.
#[inline(always)]
fn index_alpha(pixel: Color) -> usize {
    ((usize::from(pixel.r) & 0xe0) << 5)
        | ((usize::from(pixel.g) & 0xf0) << 2)
        | ((usize::from(pixel.b) & 0xe0) >> 2)
        | (usize::from(pixel.a) >> 5)
}

#[inline(always)]
fn fine_index<const ALPHA: bool>(pixel: Color) -> usize {
    if ALPHA {
        index_alpha(pixel)
    } else {
        index_rgb(pixel)
    }
}

/// Adds each pixel into `hot`. `seen` is the number of pixels.
#[inline(always)]
fn add_hot<const ALPHA: bool>(
    hot: &mut [Hot],
    pixels: impl Iterator<Item = Color>,
    seen: &mut usize,
) {
    let mask = hot.len() - 1;
    for pixel in pixels {
        *seen += 1;
        // `fine_index` is at most `mask` (the cube length is a power of two),
        // so the mask does not change it. It makes the index in range.
        let bucket = &mut hot[fine_index::<ALPHA>(pixel) & mask];
        bucket.count = bucket.count.wrapping_add(1);
        bucket.sum[0] = bucket.sum[0].wrapping_add(u32::from(pixel.r));
        bucket.sum[1] = bucket.sum[1].wrapping_add(u32::from(pixel.g));
        bucket.sum[2] = bucket.sum[2].wrapping_add(u32::from(pixel.b));
        bucket.sum[3] = bucket.sum[3].wrapping_add(u32::from(pixel.a));
    }
}

fn cube_from_hot(bits: [u32; 4], hot: &[Hot]) -> Cube {
    Cube {
        bits,
        buckets: hot
            .iter()
            .map(|bucket| Bucket {
                count: bucket.count,
                sum: bucket.sum.map(u64::from),
            })
            .collect(),
    }
}

/// The same count as [`add_hot`], with `u64` channel sums.
fn count_wide<const ALPHA: bool>(pixels: impl Iterator<Item = Color>, bits: [u32; 4]) -> Cube {
    let mut cube = Cube::new(bits);
    let mask = cube.buckets.len() - 1;
    for pixel in pixels {
        let bucket = &mut cube.buckets[fine_index::<ALPHA>(pixel) & mask];
        bucket.count = bucket.count.wrapping_add(1);
        bucket.sum[0] += u64::from(pixel.r);
        bucket.sum[1] += u64::from(pixel.g);
        bucket.sum[2] += u64::from(pixel.b);
        bucket.sum[3] += u64::from(pixel.a);
    }
    cube
}

/// Counts the fine cube. Channel sums use `u32` until a sum could pass
/// `u32::MAX`; then the pixels are counted again in `u64`, which is what
/// [`Bucket`] stores. `pixels` must return the same pixels every time.
fn count_fine<const ALPHA: bool, I: Iterator<Item = Color>>(pixels: &impl Fn() -> I) -> Cube {
    let bits = if ALPHA { LEVELS_ALPHA[0] } else { LEVELS[0] };
    let mut hot = vec![Hot::default(); 1_usize << bits.iter().sum::<u32>()];
    let mut seen = 0usize;
    add_hot::<ALPHA>(&mut hot, pixels(), &mut seen);
    if seen > U32_CHANNEL_LIMIT {
        count_wide::<ALPHA>(pixels(), bits)
    } else {
        cube_from_hot(bits, &hot)
    }
}

/// Calls `map` with the fine-cube palette index of each pixel.
#[inline(always)]
fn map_fine<const ALPHA: bool>(
    lookup: &[u32],
    pixels: impl Iterator<Item = Color>,
    map: &mut impl FnMut(u32),
) {
    let mask = lookup.len() - 1;
    for pixel in pixels {
        map(lookup[fine_index::<ALPHA>(pixel) & mask]);
    }
}

/// Runs Pillow's octree on `pixels`, which already have Pillow's alpha
/// (255 without alpha, and the r, g, b of the first alpha-0 pixel for each
/// alpha-0 pixel with alpha). `pixels` is called for the count and again
/// for the index of each pixel, and once more when a channel sum needs
/// `u64`. It must give the same pixels every time. Returns `colors` colors
/// and calls `map` with the palette index of each pixel.
pub(super) fn octree<I: Iterator<Item = Color>>(
    pixels: impl Fn() -> I,
    colors: u32,
    alpha: bool,
    mut map: impl FnMut(u32),
) -> Vec<Color> {
    let [fine_bits, coarse_bits] = if alpha { LEVELS_ALPHA } else { LEVELS };
    let n = colors as usize;

    let fine = if alpha {
        count_fine::<true, I>(&pixels)
    } else {
        count_fine::<false, I>(&pixels)
    };

    let mut coarse = fine.copy(coarse_bits);
    let mut n_coarse = coarse.used().min(n);
    let mut n_fine = n - n_coarse;
    let fine_sorted = fine.sorted();
    coarse.subtract(fine_sorted.get(..n_fine).unwrap_or(&[]));
    while n_coarse > coarse.used() {
        let already = n_fine;
        n_coarse = coarse.used();
        n_fine = n - n_coarse;
        coarse.subtract(fine_sorted.get(already..n_fine).unwrap_or(&[]));
    }

    let coarse_sorted = coarse.sorted();
    let palette: Vec<Bucket> = coarse_sorted
        .iter()
        .take(n_coarse)
        .chain(fine_sorted.iter().take(n_fine))
        .copied()
        .collect();

    let mut coarse_lookup = Cube::new(coarse_bits);
    coarse_lookup.add_lookup(&palette, 0..n_coarse);
    let mut lookup = coarse_lookup.copy(fine_bits);
    lookup.add_lookup(&palette, n_coarse..n_coarse + n_fine);
    // Only the palette index is read per pixel. A dense `u32` table stays
    // in cache; the fine cube does not.
    let indices: Vec<u32> = lookup.buckets.iter().map(|bucket| bucket.count).collect();
    if alpha {
        map_fine::<true>(&indices, pixels(), &mut map);
    } else {
        map_fine::<false>(&indices, pixels(), &mut map);
    }

    palette
        .iter()
        .map(|bucket| {
            let color = average(bucket);
            if alpha { color } else { color.opaque() }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn average_uses_float_and_c_conversions() {
        let bucket = Bucket {
            count: 3,
            sum: [10, 765, 0, 1],
        };
        assert_eq!(average(&bucket), Color::new(3, 255, 0, 0));
        assert_eq!(average(&Bucket::default()), Color::TRANSPARENT);
        assert_eq!(c_int(f32::NAN), i32::MIN);
        assert_eq!(clip8(c_int(3e9)), 0);
    }

    #[test]
    fn u32_channel_limit_fits_every_sum() {
        let limit = U32_CHANNEL_LIMIT as u64;
        assert_eq!(limit, 16_843_009);
        assert_eq!(limit * 255, u64::from(u32::MAX));
    }

    #[test]
    fn fine_index_matches_cube_offset() {
        let rgb = Cube::new(LEVELS[0]);
        let rgba = Cube::new(LEVELS_ALPHA[0]);
        for value in 0..=255u8 {
            for color in [
                Color::new(value, 0, 0, 0),
                Color::new(0, value, 0, 0),
                Color::new(0, 0, value, 0),
                Color::new(0, 0, 0, value),
            ] {
                assert_eq!(index_rgb(color), rgb.offset(color));
                assert_eq!(index_alpha(color), rgba.offset(color));
            }
        }
        for r in 0..16u8 {
            for g in 0..16u8 {
                for b in 0..16u8 {
                    for low in [0u8, 15] {
                        let color = Color::rgb(r << 4 | low, g << 4 | low, b << 4 | low);
                        assert_eq!(index_rgb(color), rgb.offset(color));
                        assert!(index_rgb(color) < rgb.buckets.len());
                    }
                }
            }
        }
        for r in 0..8u8 {
            for g in 0..16u8 {
                for b in 0..8u8 {
                    for a in 0..8u8 {
                        for low in [0u8, 31] {
                            let color = Color::new(
                                (r << 5) | (low & 31),
                                (g << 4) | (low & 15),
                                (b << 5) | (low & 31),
                                (a << 5) | (low & 31),
                            );
                            assert_eq!(index_alpha(color), rgba.offset(color));
                            assert!(index_alpha(color) < rgba.buckets.len());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn sorted_matches_stable_count_order() {
        let mut cube = Cube::new(LEVELS[0]);
        for (index, bucket) in cube.buckets.iter_mut().enumerate() {
            bucket.count = ((index * 17) % 64) as u32;
            bucket.sum = [index as u64, 0, 0, 0];
        }
        cube.buckets[0].count = 3_000_000_000;
        cube.buckets[1].count = 10;
        cube.buckets[2].count = 3_000_000_000;
        let got = cube.sorted();
        let mut order: Vec<u32> = (0..cube.buckets.len() as u32).collect();
        order.sort_by(|&a, &b| {
            (cube.buckets[b as usize].count as i32).cmp(&(cube.buckets[a as usize].count as i32))
        });
        let expect: Vec<_> = order
            .iter()
            .map(|&index| cube.buckets[index as usize])
            .collect();
        assert_eq!(got.len(), expect.len());
        for (got, expect) in got.iter().zip(&expect) {
            assert_eq!((got.count, got.sum), (expect.count, expect.sum));
        }
    }

    #[test]
    fn hot_counts_match_wide_counts() {
        let pixels: Vec<Color> = (0..5000u32)
            .map(|i| Color::new((i * 3) as u8, (i * 5) as u8, (i * 7) as u8, (i % 251) as u8))
            .collect();
        for alpha in [false, true] {
            let again = || pixels.iter().copied();
            let hot = if alpha {
                count_fine::<true, _>(&again)
            } else {
                count_fine::<false, _>(&again)
            };
            let wide = if alpha {
                count_wide::<true>(pixels.iter().copied(), LEVELS_ALPHA[0])
            } else {
                count_wide::<false>(pixels.iter().copied(), LEVELS[0])
            };
            assert_eq!(hot.buckets.len(), wide.buckets.len());
            for (hot, wide) in hot.buckets.iter().zip(&wide.buckets) {
                assert_eq!((hot.count, hot.sum), (wide.count, wide.sum));
            }
        }
    }
}
