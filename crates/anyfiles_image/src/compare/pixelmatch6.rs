//! pixelmatch 5.x and 6.x: the YIQ color metric. Semi-transparent pixels
//! blend with white.

use super::{CompareOptions, Metric, SKIP_BLOCK};

pub(super) struct Pixelmatch6 {
    max_delta: f64,
    reject_bound: u32,
}

impl Pixelmatch6 {
    pub(super) fn new(options: &CompareOptions<'_>) -> Self {
        // 35215 is the maximum possible value for the YIQ difference metric.
        Self {
            max_delta: 35215.0 * options.threshold * options.threshold,
            reject_bound: super::yiq_reject_bound(35215.0 * options.threshold * options.threshold),
        }
    }

    pub(super) const fn reject_bound(&self) -> u32 {
        self.reject_bound
    }
}

fn rgb2y(r: f64, g: f64, b: f64) -> f64 {
    r * 0.29889531 + g * 0.58662247 + b * 0.11448223
}

fn rgb2i(r: f64, g: f64, b: f64) -> f64 {
    r * 0.59597799 - g * 0.27417610 - b * 0.32180189
}

fn rgb2q(r: f64, g: f64, b: f64) -> f64 {
    r * 0.21147017 - g * 0.52261711 + b * 0.31114694
}

/// Blends a semi-transparent color with white.
fn blend(c: f64, a: f64) -> f64 {
    255.0 + (c - 255.0) * a
}

fn read(img: &[u8], pos: usize) -> [f64; 4] {
    [
        f64::from(img[pos]),
        f64::from(img[pos + 1]),
        f64::from(img[pos + 2]),
        f64::from(img[pos + 3]),
    ]
}

fn blended(pixel: [f64; 4]) -> [f64; 3] {
    let [r, g, b, a] = pixel;
    if a < 255.0 {
        let a = a / 255.0;
        [blend(r, a), blend(g, a), blend(b, a)]
    } else {
        [r, g, b]
    }
}

/// The `colorDelta` function of pixelmatch 6. Returns the squared YIQ
/// distance, negative when the second pixel is darker, or only the
/// brightness difference when `y_only` is set.
fn color_delta(img1: &[u8], img2: &[u8], k: usize, m: usize, y_only: bool) -> f64 {
    let p1 = read(img1, k);
    let p2 = read(img2, m);
    if p1 == p2 {
        return 0.0;
    }
    let [r1, g1, b1] = blended(p1);
    let [r2, g2, b2] = blended(p2);

    let y1 = rgb2y(r1, g1, b1);
    let y2 = rgb2y(r2, g2, b2);
    let y = y1 - y2;
    if y_only {
        return y;
    }
    let i = rgb2i(r1, g1, b1) - rgb2i(r2, g2, b2);
    let q = rgb2q(r1, g1, b1) - rgb2q(r2, g2, b2);
    let delta = 0.5053 * y * y + 0.299 * i * i + 0.1957 * q * q;
    if y1 > y2 { -delta } else { delta }
}

impl Metric for Pixelmatch6 {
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
        let delta = color_delta(img1, img2, pos, pos, false);
        if delta.abs() > self.max_delta {
            if delta < 0.0 { -1 } else { 1 }
        } else {
            0
        }
    }

    fn brightness(&self, img: &[u8], center: usize, neighbor: usize) -> f64 {
        color_delta(img, img, center, neighbor, true)
    }

    #[inline(always)]
    fn gray(img: &[u8], pos: usize, alpha: f64) -> f64 {
        let [r, g, b, a] = read(img, pos);
        blend(rgb2y(r, g, b), alpha * a / 255.0)
    }
}
