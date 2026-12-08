// Port of Pillow 13.0.0 src/libImaging/QuantOctree.c (MIT, Copyright (c) 2010 Oliver
// Tonnhofer <olt@bogosoft.com>, Omniscale).

//! Pillow's fast octree.
//!
//! A fine cube of 16x16x16 buckets (8x16x8x8 with alpha) and a coarse cube
//! of 4x4x4 buckets (4x4x4x4 with alpha) count the pixels. The palette is
//! the most used coarse buckets, after the pixels of the most used fine
//! buckets are removed from them, then those fine buckets. A lookup cube
//! maps each fine bucket to its palette index.

use crate::palette::algorithm::exact::stable_sort_u32;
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

    fn bucket(&self, color: Color) -> Bucket {
        self.buckets
            .get(self.offset(color))
            .copied()
            .unwrap_or_default()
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
    /// `b->count - a->count` compares the counts as `int`.
    fn sorted(&self) -> Vec<Bucket> {
        let mut order: Vec<u32> = (0..self.buckets.len()).map(|i| i as u32).collect();
        stable_sort_u32(&mut order, &mut |a, b| {
            (self.buckets[b as usize].count as i32).cmp(&(self.buckets[a as usize].count as i32))
        });
        order
            .into_iter()
            .map(|i| self.buckets[i as usize])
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

/// Runs Pillow's octree on `pixels`, which already have Pillow's alpha
/// (255 without alpha, and the r, g, b of the first alpha-0 pixel for each
/// alpha-0 pixel with alpha). `pixels` is called twice and must give the
/// same pixels. Returns `colors` colors and calls `map` with the palette
/// index of each pixel.
pub(super) fn octree<I: Iterator<Item = Color>>(
    pixels: impl Fn() -> I,
    colors: u32,
    alpha: bool,
    mut map: impl FnMut(u32),
) -> Vec<Color> {
    let [fine_bits, coarse_bits] = if alpha { LEVELS_ALPHA } else { LEVELS };
    let n = colors as usize;

    let mut fine = Cube::new(fine_bits);
    for pixel in pixels() {
        if let Some(bucket) = fine.bucket_mut(pixel) {
            bucket.count = bucket.count.wrapping_add(1);
            for (sum, value) in bucket.sum.iter_mut().zip(pixel.to_rgba()) {
                *sum += u64::from(value);
            }
        }
    }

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

    for pixel in pixels() {
        map(lookup.bucket(pixel).count);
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
}
