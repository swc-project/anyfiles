//! pixelmatch 7.2.0: the YIQ color metric. Semi-transparent pixels blend
//! with a checkerboard or with white.

use std::f64::consts::GOLDEN_RATIO;

use super::js::to_int32;
use super::{CompareOptions, Metric, SKIP_BLOCK};

pub(super) struct Pixelmatch7 {
    max_delta: f64,
    reject_bound: u32,
    checkerboard: bool,
}

impl Pixelmatch7 {
    pub(super) fn new(options: &CompareOptions<'_>) -> Self {
        // 35215 is the maximum possible value for the YIQ difference metric.
        Self {
            max_delta: 35215.0 * options.threshold * options.threshold,
            reject_bound: super::yiq_reject_bound(35215.0 * options.threshold * options.threshold),
            checkerboard: options.checkerboard,
        }
    }

    pub(super) const fn reject_bound(&self) -> u32 {
        self.reject_bound
    }

    /// The background of a semi-transparent pixel at the byte offset `k`.
    fn background(&self, k: usize) -> [f64; 3] {
        if !self.checkerboard {
            return [255.0; 3];
        }
        let k = k as f64;
        let bit = |v: i32| f64::from(48 + 159 * (v % 2));
        // pixelmatch writes the golden ratio as the literal 1.618033988749895,
        // which is the same `f64` value as `GOLDEN_RATIO`.
        [
            bit(to_int32(k % 2.0)),
            bit(to_int32(k / GOLDEN_RATIO)),
            bit(to_int32(k / 2.618033988749895)),
        ]
    }

    /// The differences of the color channels, blended with the background
    /// when a pixel is semi-transparent.
    fn channel_deltas(&self, k: usize, p1: [u8; 4], p2: [u8; 4]) -> [f64; 3] {
        let [r1, g1, b1, a1] = p1.map(f64::from);
        let [r2, g2, b2, a2] = p2.map(f64::from);
        let da = a1 - a2;
        if a1 < 255.0 || a2 < 255.0 {
            let [rb, gb, bb] = self.background(k);
            [
                (r1 * a1 - r2 * a2 - rb * da) / 255.0,
                (g1 * a1 - g2 * a2 - gb * da) / 255.0,
                (b1 * a1 - b2 * a2 - bb * da) / 255.0,
            ]
        } else {
            [r1 - r2, g1 - g2, b1 - b2]
        }
    }
}

fn read(img: &[u8], pos: usize) -> [u8; 4] {
    [img[pos], img[pos + 1], img[pos + 2], img[pos + 3]]
}

impl Metric for Pixelmatch7 {
    fn within_threshold(&self, p1: [u8; 4], p2: [u8; 4]) -> bool {
        super::yiq_within(p1, p2, self.reject_bound)
    }

    #[inline(always)]
    fn block_within_threshold(
        &self,
        b1: &[[u8; 4]; SKIP_BLOCK],
        b2: &[[u8; 4]; SKIP_BLOCK],
    ) -> bool {
        super::yiq_block_within(b1, b2, self.reject_bound)
    }

    fn delta(&mut self, img1: &[u8], img2: &[u8], pos: usize) -> i8 {
        let [dr, dg, db] = self.channel_deltas(pos, read(img1, pos), read(img2, pos));
        let y = dr * 0.29889531 + dg * 0.58662247 + db * 0.11448223;
        let i = dr * 0.59597799 - dg * 0.27417610 - db * 0.32180189;
        let q = dr * 0.21147017 - dg * 0.52261711 + db * 0.31114694;
        let delta = 0.5053 * y * y + 0.299 * i * i + 0.1957 * q * q;
        let delta = if y > 0.0 { -delta } else { delta };
        if delta.abs() > self.max_delta {
            if delta < 0.0 { -1 } else { 1 }
        } else {
            0
        }
    }

    fn brightness(&self, img: &[u8], center: usize, neighbor: usize) -> f64 {
        let p1 = read(img, center);
        let p2 = read(img, neighbor);
        if p1 == p2 {
            return 0.0;
        }
        let [dr, dg, db] = self.channel_deltas(center, p1, p2);
        dr * 0.29889531 + dg * 0.58662247 + db * 0.11448223
    }

    #[inline(always)]
    fn gray(img: &[u8], pos: usize, alpha: f64) -> f64 {
        let [r, g, b, a] = read(img, pos).map(f64::from);
        255.0 + (r * 0.29889531 + g * 0.58662247 + b * 0.11448223 - 255.0) * alpha * a / 255.0
    }
}
