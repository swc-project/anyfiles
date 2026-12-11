// Port of image-q 4.0.0 src/palette/neuquant/neuquant.ts and
// neuquantFloat.ts (MIT, Copyright 2015-2018 Igor Bezkrovnyi; NeuQuant
// Copyright (c) 1994 Anthony Dekker).

//! NeuQuant, as image-q 4.0.0 `NeuQuant` and `NeuQuantFloat`.
//!
//! The values that image-q keeps as JavaScript numbers are `f64` values
//! here, and the `| 0`, `>>`, and `>>> 0` conversions are the same. Two
//! exceptions are exact too: image-q reads `bias`, and the `freq` of
//! `NeuQuant`, only through `ToInt32` (`>>`), and changes them only by
//! adding integers. So they are `i32` values with wrapping arithmetic, which
//! is `ToInt32` of the JavaScript value.
//!
//! image-q sets the white point of the distance calculator to
//! `255 << 3` for NeuQuant. With that white point, every formula gives
//! `calculateNormalized(a, b)` equal to the normalized distance of `a / 8`
//! and `b / 8` with the default white point: the formulas either scale their
//! inputs by `255 / 2040 = 1 / 8` or do not use the white point, and a
//! scale by a power of two is exact.

use std::borrow::Cow;

use super::BuildInput;
use super::imageq_sort::{finish, to_int32};
use crate::error::ImageError;
use crate::palette::color::{Color, PaletteColor};
use crate::palette::distance::ColorDistance;

/// The bias of the color values.
const NETWORK_BIAS_SHIFT: u32 = 3;
const PRIME1: usize = 499;
const PRIME2: usize = 491;
const PRIME3: usize = 487;
const PRIME4: usize = 503;
const MIN_PICTURE_BYTES: usize = PRIME4;
const N_CYCLES: f64 = 100.0;
const INITIAL_BIAS_SHIFT: u32 = 16;
const INITIAL_BIAS: f64 = (1 << INITIAL_BIAS_SHIFT) as f64;
const GAMMA_SHIFT: u32 = 10;
const BETA_SHIFT: u32 = 10;
const BETA: i32 = (1 << INITIAL_BIAS_SHIFT) >> BETA_SHIFT;
const BETA_GAMMA: i32 = (1 << INITIAL_BIAS_SHIFT) << (GAMMA_SHIFT - BETA_SHIFT);
const RADIUS_BIAS_SHIFT: u32 = 6;
const RADIUS_BIAS: i32 = 1 << RADIUS_BIAS_SHIFT;
const RADIUS_DECREASE: f64 = 30.0;
const ALPHA_BIAS_SHIFT: u32 = 10;
const INIT_ALPHA: f64 = (1 << ALPHA_BIAS_SHIFT) as f64;
const RAD_BIAS: f64 = (1 << 8) as f64;
const ALPHA_RAD_BIAS: f64 = (1 << (ALPHA_BIAS_SHIFT + 8)) as f64;
/// `(255 * 4) << 3`.
const MULTIPLIER: f64 = 8160.0;

/// Builds the palette. `float` selects `NeuQuantFloat`.
pub(crate) fn build(input: &BuildInput<'_>, float: bool) -> Result<Vec<PaletteColor>, ImageError> {
    let total: usize = input.images.iter().map(|i| i.pixels.len()).sum();
    if total == 0 {
        return Ok(Vec::new());
    }
    // Keep packed pixels and expand only the point used by the current step.
    let points = match input.images {
        [image] => Cow::Borrowed(image.pixels.as_slice()),
        images => {
            let mut pixels = reserve(total)?;
            for image in images {
                pixels.extend_from_slice(&image.pixels);
            }
            Cow::Owned(pixels)
        }
    };
    let size = input.colors as usize;
    let palette = learn(&points, size, input.distance, float)?;
    drop(points);
    finish(palette, input)
}

fn reserve<T>(size: usize) -> Result<Vec<T>, ImageError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(size)
        .map_err(|_| ImageError::invalid_image("cannot allocate NeuQuant working memory"))?;
    Ok(values)
}

fn filled<T: Clone>(size: usize, value: T) -> Result<Vec<T>, ImageError> {
    let mut values = reserve(size)?;
    values.resize(size, value);
    Ok(values)
}

/// The network: the neurons (one array for each channel), `freq`, `bias`,
/// and `radPower`.
struct Network {
    /// `NeuQuantFloat` instead of `NeuQuant`.
    float: bool,
    channels: [Vec<f64>; 4],
    /// `freq` of `NeuQuantFloat`.
    freq_float: Vec<f64>,
    /// `freq` of `NeuQuant`.
    freq_int: Vec<i32>,
    bias: Vec<i32>,
    rad_power: Vec<f64>,
    distance: ColorDistance,
    max_distance: f64,
    /// The `dist` of `_contest` of each neuron for the current point.
    dist: Vec<f64>,
    /// The `biasdist` of `_contest` of each neuron for the current point.
    bias_dist: Vec<f64>,
}

impl Network {
    /// `_init`.
    fn new(size: usize, distance: ColorDistance, float: bool) -> Result<Self, ImageError> {
        let n = size as f64;
        let mut start = reserve(size)?;
        for i in 0..size {
            // `i << 11` is less than 2^27 for 65536 colors.
            let value = f64::from((i as i32) << (NETWORK_BIAS_SHIFT + 8)) / n;
            start.push(if float {
                value
            } else {
                f64::from(to_int32(value))
            });
        }
        let freq = INITIAL_BIAS / n;
        let copy_start = || {
            let mut channel = reserve(size)?;
            channel.extend_from_slice(&start);
            Ok::<_, ImageError>(channel)
        };
        Ok(Self {
            float,
            channels: [copy_start()?, copy_start()?, copy_start()?, start],
            freq_float: if float {
                filled(size, freq)?
            } else {
                Vec::new()
            },
            freq_int: if float {
                Vec::new()
            } else {
                filled(size, to_int32(freq))?
            },
            bias: filled(size, 0)?,
            rad_power: reserve(size >> 3)?,
            distance,
            max_distance: distance.max(),
            dist: filled(size, 0.0)?,
            bias_dist: filled(size, 0.0)?,
        })
    }

    /// `subtract` of neuron `i`. `NeuQuant` truncates the changes.
    #[inline]
    fn subtract(&mut self, i: usize, factor: f64, point: &[f64; 4]) {
        let float = self.float;
        for (channel, &p) in self.channels.iter_mut().zip(point) {
            let value = &mut channel[i];
            let change = factor * (*value - p);
            *value -= if float {
                change
            } else {
                f64::from(to_int32(change))
            };
        }
    }

    /// The `radPower` table of `rad`.
    fn set_rad_power(&mut self, alpha: f64, rad: i32) {
        let rad_len = usize::try_from(rad).unwrap_or(0);
        if self.rad_power.len() < rad_len {
            self.rad_power.resize(rad_len, 0.0);
        }
        let rr = f64::from(rad) * f64::from(rad);
        for (i, power) in self.rad_power.iter_mut().enumerate().take(rad_len) {
            let i = i as f64;
            let value = alpha * (((rr - i * i) * RAD_BIAS) / rr);
            *power = if self.float { value } else { to_uint32(value) };
        }
    }

    /// Computes the `dist` of `_contest` for each neuron:
    /// `calculateNormalized(neuron, point) * multiplier`, truncated by
    /// `NeuQuant`.
    fn fill_distances(&mut self, point: &[f64; 4]) {
        let p = point.map(|v| v / 8.0);
        let max = self.max_distance;
        let [r, g, b, a] = &self.channels;
        let dist = &mut self.dist[..];
        let terms = self.distance.linear_weights();
        match terms {
            // The same formulas as `ColorDistance::raw`, in loops that the
            // compiler can vectorize.
            Some((k, true)) => {
                let len = dist
                    .len()
                    .min(r.len())
                    .min(g.len())
                    .min(b.len())
                    .min(a.len());
                for i in 0..len {
                    let dr = p[0] - r[i] / 8.0;
                    let dg = p[1] - g[i] / 8.0;
                    let db = p[2] - b[i] / 8.0;
                    let da = p[3] - a[i] / 8.0;
                    let raw =
                        (k[0] * dr * dr + k[1] * dg * dg + k[2] * db * db + k[3] * da * da).sqrt();
                    dist[i] = raw / max * MULTIPLIER;
                }
            }
            Some((k, false)) => {
                let len = dist
                    .len()
                    .min(r.len())
                    .min(g.len())
                    .min(b.len())
                    .min(a.len());
                for i in 0..len {
                    let dr = (p[0] - r[i] / 8.0).abs();
                    let dg = (p[1] - g[i] / 8.0).abs();
                    let db = (p[2] - b[i] / 8.0).abs();
                    let da = (p[3] - a[i] / 8.0).abs();
                    let raw = k[0] * dr + k[1] * dg + k[2] * db + k[3] * da;
                    dist[i] = raw / max * MULTIPLIER;
                }
            }
            None => {
                for (i, out) in dist.iter_mut().enumerate() {
                    let n = [r[i], g[i], b[i], a[i]].map(|v| v / 8.0);
                    *out = self.distance.raw(n, p) / max * MULTIPLIER;
                }
            }
        }
        if !self.float {
            if terms.is_some() {
                // The value is from 0 to about 8200, so `floor_small` truncates
                // as `| 0` does.
                for d in dist {
                    *d = floor_small(*d);
                }
            } else {
                for d in dist {
                    *d = f64::from(to_int32(*d));
                }
            }
        }
    }

    /// `_contest`: updates `freq` and `bias` and returns the best neuron
    /// with the bias.
    fn contest(&mut self, point: &[f64; 4]) -> Option<usize> {
        self.fill_distances(point);
        // `biasdist` uses `bias` before the update of the same neuron.
        let shift = INITIAL_BIAS_SHIFT - NETWORK_BIAS_SHIFT;
        if self.float {
            for (((bias_dist, &dist), bias), freq) in self
                .bias_dist
                .iter_mut()
                .zip(&self.dist)
                .zip(&mut self.bias)
                .zip(&mut self.freq_float)
            {
                *bias_dist = dist - f64::from(*bias >> shift);
                // `freq` is from 0 to about 2^17 (see `floor_small`), so
                // `(freq | 0) >> 10` is `floor(freq / 1024)`.
                let beta_freq = floor_small(*freq / 1024.0);
                *freq -= beta_freq;
                *bias = bias.wrapping_add(small_to_i32(beta_freq) << GAMMA_SHIFT);
            }
        } else {
            for (((bias_dist, &dist), bias), freq) in self
                .bias_dist
                .iter_mut()
                .zip(&self.dist)
                .zip(&mut self.bias)
                .zip(&mut self.freq_int)
            {
                *bias_dist = dist - f64::from(*bias >> shift);
                let beta_freq = *freq >> BETA_SHIFT;
                *freq = freq.wrapping_sub(beta_freq);
                *bias = bias.wrapping_add(beta_freq << GAMMA_SHIFT);
            }
        }
        // The first index with the smallest value below `~(1 << 31)`, as
        // the strict `<` of image-q.
        let (best_pos, best_bias_pos) = first_min(&self.dist, &self.bias_dist, f64::from(i32::MAX));
        if let Some(pos) = best_pos {
            if self.float {
                self.freq_float[pos] += f64::from(BETA);
            } else {
                self.freq_int[pos] = self.freq_int[pos].wrapping_add(BETA);
            }
            self.bias[pos] = self.bias[pos].wrapping_sub(BETA_GAMMA);
        }
        best_bias_pos
    }

    /// `_alterNeighbour`.
    fn alter_neighbour(&mut self, rad: i32, i: usize, point: &[f64; 4]) {
        let size = self.dist.len() as i64;
        let i = i as i64;
        let rad = i64::from(rad);
        let lo = (i - rad).max(-1);
        let hi = (i + rad).min(size);
        let mut j = i + 1;
        let mut k = i - 1;
        let mut m = 1usize;
        while j < hi || k > lo {
            let a = self.rad_power.get(m).copied().unwrap_or(0.0) / ALPHA_RAD_BIAS;
            m += 1;
            if j < hi {
                self.subtract(j as usize, a, point);
                j += 1;
            }
            if k > lo {
                self.subtract(k as usize, a, point);
                k -= 1;
            }
        }
    }
}

/// Returns `floor(value)` for `0 <= value < 2^51`, in a form that the
/// compiler can vectorize: adding `1.5 * 2^52` rounds to the nearest
/// integer.
///
/// `NeuQuantFloat` uses it for `freq`, which stays in that range: it starts
/// at `65536 / colors`, loses `floor(freq / 1024)` (at most `freq / 1024`)
/// in each step, and gains 64 for the winner, so it stays below about
/// 66560.
#[inline]
fn floor_small(value: f64) -> f64 {
    const MAGIC: f64 = 6_755_399_441_055_744.0;
    let rounded = (value + MAGIC) - MAGIC;
    if rounded > value {
        rounded - 1.0
    } else {
        rounded
    }
}

/// Returns an integer `f64` from 0 to `2^31 - 1` as `i32`, in a form that
/// the compiler can vectorize.
#[inline]
fn small_to_i32(value: f64) -> i32 {
    const MAGIC: f64 = 6_755_399_441_055_744.0;
    (value + MAGIC).to_bits() as u32 as i32
}

/// Returns the first index of the smallest value of `a` and of `b` that is
/// less than `limit`. NaN is never less.
fn first_min(a: &[f64], b: &[f64], limit: f64) -> (Option<usize>, Option<usize>) {
    // Four running minimums of each slice let the compiler vectorize the
    // loop.
    let mut lanes_a = [limit; 4];
    let mut lanes_b = [limit; 4];
    let (chunks_a, rest_a) = a.as_chunks::<4>();
    let (chunks_b, rest_b) = b.as_chunks::<4>();
    for (chunk_a, chunk_b) in chunks_a.iter().zip(chunks_b) {
        for j in 0..4 {
            lanes_a[j] = if chunk_a[j] < lanes_a[j] {
                chunk_a[j]
            } else {
                lanes_a[j]
            };
            lanes_b[j] = if chunk_b[j] < lanes_b[j] {
                chunk_b[j]
            } else {
                lanes_b[j]
            };
        }
    }
    let find = |values: &[f64], lanes: [f64; 4], rest: &[f64]| {
        let mut min = limit;
        for &value in lanes.iter().chain(rest) {
            if value < min {
                min = value;
            }
        }
        if min < limit {
            values.iter().position(|&value| value == min)
        } else {
            None
        }
    };
    (find(a, lanes_a, rest_a), find(b, lanes_b, rest_b))
}

/// The JavaScript `ToUint32` conversion, as `x >>> 0`.
fn to_uint32(value: f64) -> f64 {
    f64::from(to_int32(value) as u32)
}

/// `_learn`. Returns the final colors of the neurons.
fn learn(
    points: &[Color],
    size: usize,
    distance: ColorDistance,
    float: bool,
) -> Result<Vec<Color>, ImageError> {
    let mut net = Network::new(size, distance, float)?;
    let points_number = points.len();
    // The sample factor is 1.
    let alpha_dec = 30.0;
    let points_to_sample = points_number;
    let mut delta = to_int32(points_to_sample as f64 / N_CYCLES);
    let mut alpha = INIT_ALPHA;
    // `(size >> 3) * 64`, a multiplication of numbers.
    let mut radius = f64::from((size >> 3) as i32) * f64::from(RADIUS_BIAS);
    let mut rad = to_int32(radius) >> RADIUS_BIAS_SHIFT;
    if rad <= 1 {
        rad = 0;
    }
    net.set_rad_power(alpha, rad);

    let step = if points_number < MIN_PICTURE_BYTES {
        1
    } else if !points_number.is_multiple_of(PRIME1) {
        PRIME1
    } else if !points_number.is_multiple_of(PRIME2) {
        PRIME2
    } else if !points_number.is_multiple_of(PRIME3) {
        PRIME3
    } else {
        PRIME4
    };

    let mut point_index = 0usize;
    let mut i = 0usize;
    while i < points_to_sample {
        let point = &points[point_index]
            .to_rgba()
            .map(|channel| f64::from(i32::from(channel) << NETWORK_BIAS_SHIFT));
        if let Some(neuron) = net.contest(point) {
            // `_alterSingle`.
            net.subtract(neuron, alpha / INIT_ALPHA, point);
            if rad != 0 {
                net.alter_neighbour(rad, neuron, point);
            }
        }
        point_index += step;
        if point_index >= points_number {
            point_index -= points_number;
        }
        i += 1;
        if delta == 0 {
            delta = 1;
        }
        if i.is_multiple_of(delta as usize) {
            if float {
                alpha -= alpha / alpha_dec;
                radius -= radius / RADIUS_DECREASE;
            } else {
                alpha -= f64::from(to_int32(alpha / alpha_dec));
                radius -= f64::from(to_int32(radius / RADIUS_DECREASE));
            }
            rad = to_int32(radius) >> RADIUS_BIAS_SHIFT;
            if rad <= 1 {
                rad = 0;
            }
            net.set_rad_power(alpha, rad);
        }
    }
    let [r, g, b, a] = &net.channels;
    // `toPoint`: `value >> 3`. The values stay from 0 to 2047.
    let channel = |v: f64| (to_int32(v) >> NETWORK_BIAS_SHIFT).clamp(0, 255) as u8;
    let mut palette = reserve(size)?;
    palette.extend(
        (0..size).map(|i| Color::new(channel(r[i]), channel(g[i]), channel(b[i]), channel(a[i]))),
    );
    Ok(palette)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::algorithm::imageq_sort::reference::{Case, check};
    use crate::palette::sample::Sample;

    #[test]
    fn helpers_match_javascript() {
        for value in [
            0.0,
            -0.0,
            0.5,
            0.999_999_999_999_9,
            1.0,
            2.5,
            3.5,
            8159.999,
            65_536.7,
        ] {
            assert_eq!(floor_small(value), f64::from(to_int32(value)), "{value}");
        }
        assert_eq!(small_to_i32(0.0), 0);
        assert_eq!(small_to_i32(2_147_483_647.0), i32::MAX);
        let a = [3.0, 1.0, f64::NAN, 1.0, 2.0, 9.0, 1.0, 8.0, 7.0];
        let b = [3.0, 1.0, 0.5, 1.0, 2.0, 0.5, 4.0, 4.0, 0.25];
        assert_eq!(first_min(&a, &b, 10.0), (Some(1), Some(8)));
        assert_eq!(first_min(&a, &b, 0.5), (None, Some(8)));
        assert_eq!(first_min(&[3.0, 10.0], &[3.0, 4.0], 3.0), (None, None));
        assert_eq!(first_min(&[], &[], 3.0), (None, None));
    }

    #[test]
    fn empty_input_gives_no_color() {
        let images = [Sample::row(Vec::new())];
        let input = BuildInput {
            images: &images,
            colors: 4,
            alpha: false,
            distance: ColorDistance::Euclidean,
        };
        assert!(build(&input, false).unwrap().is_empty());
        assert!(build(&input, true).unwrap().is_empty());
    }

    #[test]
    fn keeps_sample_order_across_images() {
        let pixels: Vec<_> = (0..600)
            .map(|i| Color::new(i as u8, (i * 31) as u8, (i * 47) as u8, (i * 7) as u8))
            .collect();
        let split = [
            Sample::row(pixels[..137].to_vec()),
            Sample::row(pixels[137..].to_vec()),
        ];
        let single = [Sample::row(pixels)];
        let input = |images| BuildInput {
            images,
            colors: 16,
            alpha: true,
            distance: ColorDistance::Euclidean,
        };
        for float in [false, true] {
            assert_eq!(
                build(&input(&split), float).unwrap(),
                build(&input(&single), float).unwrap()
            );
        }
        assert!(reserve::<Color>(usize::MAX).is_err());
    }

    #[test]
    fn matches_image_q() {
        check(NEUQUANT, &|input, _| build(input, false).unwrap());
    }

    #[test]
    fn float_matches_image_q() {
        check(NEUQUANT_FLOAT, &|input, _| build(input, true).unwrap());
    }

    #[test]
    #[ignore = "timing: run in release mode with --nocapture"]
    fn timing() {
        crate::palette::algorithm::imageq_sort::reference::time("neuquant", &|input| {
            build(input, false).unwrap()
        });
        crate::palette::algorithm::imageq_sort::reference::time("neuquant-float", &|input| {
            build(input, true).unwrap()
        });
    }

    /// `node tests/palette-reference/imageq.mjs neuquant`
    const NEUQUANT: &[Case] = &[
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xf43a721e6e20e43d,
            population: 0x692558b056101a44,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x7fbc39b241003b81,
            population: 0x6526e709618da304,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0xbcda52a65f11b8d2,
            population: 0x09c855efd43f7904,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0xf437c560e32ba7e1,
            population: 0x6a2e484f4e4d4484,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xbf98932c0d0024ae,
            population: 0x4a2a91a74b20d023,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x5f5ac342609f9ee2,
            population: 0x462c2000569e58e3,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x6e9d1c98a0f69293,
            population: 0xeacd8ee6c9502ee3,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x448fc7f37b818efb,
            population: 0x4b338146435dfa63,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x41c19654b7db87a1,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x191864558c457ad5,
            population: 0x43998d2ead4373bf,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x55ba838c3b258723,
            population: 0xcf840cf2e282b63d,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x53922c090d6d68df,
            population: 0xf728f6dbcd76a709,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x28b63a5268c45693,
            population: 0x1fbd736851024fdb,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x1e5898a334e67337,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x2361a18c79e15810,
            population: 0x5d1b8e4972a44415,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xa9bbe97fccb04fee,
            population: 0xd93ff6259454bb9f,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x0264df8821bd6f5a,
            population: 0x7153c2967b9fb86b,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x5896b99e27095105,
            population: 0x8a0d6d26408f4de3,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x575bcc0839369e70,
            population: 0x53a03f8d0add0c15,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xe8135566791deff7,
            population: 0xd8c6a4896bd40450,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xb24dacf4672b18aa,
            population: 0xc117be671fab5aef,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x6bdf1b96213954fb,
            population: 0x1508dc58c18e9625,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0xcddd60c00d52110b,
            population: 0x678876ab3135a6e5,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x53d693e359c1c27d,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x31daf2c7005fe21c,
            population: 0xe33e60ebe4923dfd,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x8937a5e41744fac7,
            population: 0x291fbc54f56222a2,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x17eae4130269c8eb,
            population: 0x1e80e03f87f17f93,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x80d067a46565df99,
            population: 0xec8ee12e566fb86b,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x8d0d0826bd610d55,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xff34fc7650cd0584,
            population: 0xc7fe55e4987bf911,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xed8f9fb67379e920,
            population: 0x476a1990e9c7e781,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x201927eb24ec29c9,
            population: 0x6f92a1f75a9222fb,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x08e18943a122af62,
            population: 0x8f02d72e97d7adcd,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc8c239a29d8f4827,
            population: 0x384201e334ccd435,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xcd6e9616b4e6d659,
            population: 0x3e7902924ee11e93,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x33673502f8d375d1,
            population: 0xbba8a95afbe12435,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0xb618c84eb39e84be,
            population: 0xf046477ce14725c5,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x52d93715374a7ffa,
            population: 0x94929fecb46889b7,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xf43a721e6e20e43d,
            population: 0x692558b056101a44,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x7fbc39b241003b81,
            population: 0x6526e709618da304,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xbcda52a65f11b8d2,
            population: 0x09c855efd43f7904,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0xf437c560e32ba7e1,
            population: 0x6a2e484f4e4d4484,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xbf98932c0d0024ae,
            population: 0x4a2a91a74b20d023,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x5f5ac342609f9ee2,
            population: 0x462c2000569e58e3,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x6e9d1c98a0f69293,
            population: 0xeacd8ee6c9502ee3,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x448fc7f37b818efb,
            population: 0x4b338146435dfa63,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x41c19654b7db87a1,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x191864558c457ad5,
            population: 0x43998d2ead4373bf,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x55ba838c3b258723,
            population: 0xcf840cf2e282b63d,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x53922c090d6d68df,
            population: 0xf728f6dbcd76a709,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x28b63a5268c45693,
            population: 0x1fbd736851024fdb,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x1e5842a334e5e115,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x6269983b9cd68f80,
            population: 0x7b628a7ae4268c47,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xf33747cf4bad4d90,
            population: 0x40c284049a67e359,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x55a7a48d6035e583,
            population: 0x24252f4e7890f63d,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x19b5147882800a05,
            population: 0xe7eae2fd7f7eb72f,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x575bcc0839369e70,
            population: 0x53a03f8d0add0c15,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xe8135566791deff7,
            population: 0xd8c6a4896bd40450,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xb24dacf4672b18aa,
            population: 0xc117be671fab5aef,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x6bdf1b96213954fb,
            population: 0x1508dc58c18e9625,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0xcddd60c00d52110b,
            population: 0x678876ab3135a6e5,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x53d693e359c1c27d,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x31daf2c7005fe21c,
            population: 0xe33e60ebe4923dfd,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x8937a5e41744fac7,
            population: 0x291fbc54f56222a2,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x17eae4130269c8eb,
            population: 0x1e80e03f87f17f93,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x80d067a46565df99,
            population: 0xec8ee12e566fb86b,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x8d0c8526bd602ebc,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xe1102b36fd327815,
            population: 0x6e993f4ec6396d29,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x491469aa67cbf40c,
            population: 0x797ee4c787f2b9c7,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x5f2e2a5ae0ab3d34,
            population: 0x16a850bd380e587f,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0xca3cf1a65d44cede,
            population: 0xd05e0c4328192205,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc8c273a29d8faab5,
            population: 0x384201e334ccd435,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x2be906a284642277,
            population: 0x74445d9326fd7948,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x4680c647fb7a2879,
            population: 0xa7db033ed1870323,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xcd57465e70b80cde,
            population: 0x238941f59d3928cb,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0xf7fe78114115ab8e,
            population: 0xecd71123f0e16433,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xf33747cf4bad4d90,
            population: 0x40c284049a67e359,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x7f8038220c60e539,
            population: 0x30c2a671f8b408d7,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean-bt709",
            len: 16,
            hash: 0x6a923816c8f46e16,
            population: 0x658003cf2e7cdb2f,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean-bt709",
            len: 16,
            hash: 0xa1e5e37e3184f9cf,
            population: 0xb059d7895f042a79,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean-bt709-noalpha",
            len: 16,
            hash: 0x1acbd3c61cd0bc73,
            population: 0x0ff9b8a3e5a92527,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean-bt709-noalpha",
            len: 16,
            hash: 0x8c22131ee47d76f7,
            population: 0xf262ea84806cd21d,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan",
            len: 16,
            hash: 0x0e4c0ced0e850d03,
            population: 0xc1e06f063276f0c9,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan",
            len: 16,
            hash: 0x25c8ebb1a1df7d49,
            population: 0x6d329fd5f687626f,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan-bt709",
            len: 16,
            hash: 0xb6c6acba2712bdf4,
            population: 0x1ae8a3a7e392fd45,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan-bt709",
            len: 16,
            hash: 0x27aac477e664e901,
            population: 0x7a36f05b15572f7d,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan-nommyde",
            len: 16,
            hash: 0xeacb520dad307137,
            population: 0x5600485f923bd0a1,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan-nommyde",
            len: 16,
            hash: 0xc0e1b400fcf251f7,
            population: 0xd727943ee0e2ef73,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "cie94-textiles",
            len: 16,
            hash: 0x337b5e1983c2e7f8,
            population: 0xf5e0ddb1a6dfefbb,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "cie94-textiles",
            len: 16,
            hash: 0x5ecc6ae516885b76,
            population: 0x2377118928ed4827,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "cie94-graphic-arts",
            len: 16,
            hash: 0x7decfb6cce711a41,
            population: 0xeef3ba6c20a9b921,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "cie94-graphic-arts",
            len: 16,
            hash: 0x3cc5883f11f54d1d,
            population: 0x391b5025a005c233,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "ciede2000",
            len: 16,
            hash: 0xf31a6c7d25dddb99,
            population: 0x9a22e4af480d2c21,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "ciede2000",
            len: 16,
            hash: 0xaec5c1756808a7cf,
            population: 0xe044be9dfd413aed,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "color-metric",
            len: 16,
            hash: 0x01bfa19b852046bc,
            population: 0xb7080602ee705abf,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "color-metric",
            len: 16,
            hash: 0xf4ee72bef34ff9dd,
            population: 0x2b6a9cca703dc4a1,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "pngquant",
            len: 16,
            hash: 0x9cd88eb9d898fd8b,
            population: 0xad82f9812e6d00bf,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "pngquant",
            len: 16,
            hash: 0x998d6bb785749cb3,
            population: 0x929df3331c792135,
        },
        Case {
            option: "",
            images: "photo:11:600x1",
            colors: 64,
            alpha: false,
            distance: "euclidean",
            len: 64,
            hash: 0xc433f9a57cbf91a8,
            population: 0x2cad6729a0a1d609,
        },
    ];

    /// `node tests/palette-reference/imageq.mjs neuquant-float`
    const NEUQUANT_FLOAT: &[Case] = &[
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xf43a721e6e20e43d,
            population: 0x692558b056101a44,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x7fbc39b241003b81,
            population: 0x6526e709618da304,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x5ee7f470fb8fb42d,
            population: 0x09c855efd43f7904,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x6574b48a1269340d,
            population: 0x6a2e484f4e4d4484,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xbf98932c0d0024ae,
            population: 0x4a2a91a74b20d023,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x5f5ac342609f9ee2,
            population: 0x462c2000569e58e3,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x95af773bdc1aeb60,
            population: 0xeacd8ee6c9502ee3,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0xbb868331ed45f8fe,
            population: 0x4b338146435dfa63,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x00506cf5f71d6808,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x1901fcadf910645f,
            population: 0x24b3cd2bb4aa858d,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x571c0b696d67c6d1,
            population: 0xc0404aaccf793c5d,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0xc64554c970c1d445,
            population: 0x01a16532c5625b93,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x099439a485c62356,
            population: 0xf043d2eb9bf0df13,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x3b0646bb37b34d57,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xeb1e9af6837a02d1,
            population: 0x673f928c0705494d,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x93b42a6bc4abbbfe,
            population: 0x6d5ff64a2fff2059,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x19f3d22bb91a2f04,
            population: 0x66687b8fa6b7fd4b,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0xc4ff320debbbbe3b,
            population: 0x0825dfce80201e7d,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x027f4773c6ddb83d,
            population: 0x53a03f8d0add0c15,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x0f031420687f81c9,
            population: 0xd8c6a4896bd40450,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x273cc9fdd54807d5,
            population: 0xc117be671fab5aef,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x086d546a48d5d259,
            population: 0x60805b9300730045,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x16ae82b820d07417,
            population: 0x6a8c0ae6e1e42585,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xf3389cf9553d24d9,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x7b0f3c89c7ea3745,
            population: 0x1fb0baa15904e35d,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xd179530399681475,
            population: 0x007fb7a8f6ddbdb2,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x9538e9969ca529f5,
            population: 0x5418dd8062e9017b,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x471bf1980be05774,
            population: 0x7c32c0b0b3489ec1,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x1dca993f92cbf78a,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x6e16da75ee53655a,
            population: 0x1d54829b922398a1,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x5e9bc7a121796f2f,
            population: 0x6015edabd29287d7,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0xf17e0b8200919f05,
            population: 0xe397aefaa78e5f7b,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x4cfe832d07abc4ae,
            population: 0x8593f0f870bb717f,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x2cf93a07ba4f9f51,
            population: 0x384201e334ccd435,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xdb5fc9f00b022ed8,
            population: 0x3ee2da73539ae293,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xd9807fc67050c648,
            population: 0xcb5a429459b7fba4,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x16742412a3dfd969,
            population: 0x57847e34582e9b8d,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 300,
            alpha: false,
            distance: "euclidean",
            len: 300,
            hash: 0x066e5cf215aa56d3,
            population: 0x9ecaf2ddba2dd487,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xf43a721e6e20e43d,
            population: 0x692558b056101a44,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x7fbc39b241003b81,
            population: 0x6526e709618da304,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x5ee7f470fb8fb42d,
            population: 0x09c855efd43f7904,
        },
        Case {
            option: "",
            images: "photo:1:1x1",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x6574b48a1269340d,
            population: 0x6a2e484f4e4d4484,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xbf98932c0d0024ae,
            population: 0x4a2a91a74b20d023,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x5f5ac342609f9ee2,
            population: 0x462c2000569e58e3,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x95af773bdc1aeb60,
            population: 0xeacd8ee6c9502ee3,
        },
        Case {
            option: "",
            images: "few-colors:2:3x2",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0xbb868331ed45f8fe,
            population: 0x4b338146435dfa63,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x00506cf5f71d6808,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x1901fcadf910645f,
            population: 0x24b3cd2bb4aa858d,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x571c0b696d67c6d1,
            population: 0xc0404aaccf793c5d,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xc64554c970c1d445,
            population: 0x01a16532c5625b93,
        },
        Case {
            option: "",
            images: "photo:3:40x30",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x099439a485c62356,
            population: 0xf043d2eb9bf0df13,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x3b062ebb37b3248f,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xa2243d2debfbf029,
            population: 0x5d507a39f5012615,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x8b4be8d4848181cd,
            population: 0x2b6a9ce3e4952137,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xddbfac76f9b1babc,
            population: 0x179c879a46b72789,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x97dff11dd9b2ce13,
            population: 0x703bf5fbd2974c21,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x027f4773c6ddb83d,
            population: 0x53a03f8d0add0c15,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x0f031420687f81c9,
            population: 0xd8c6a4896bd40450,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x273cc9fdd54807d5,
            population: 0xc117be671fab5aef,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x086d546a48d5d259,
            population: 0x60805b9300730045,
        },
        Case {
            option: "",
            images: "few-colors:5:64x64",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x16ae82b820d07417,
            population: 0x6a8c0ae6e1e42585,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xf3389cf9553d24d9,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x7b0f3c89c7ea3745,
            population: 0x1fb0baa15904e35d,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xd179530399681475,
            population: 0x007fb7a8f6ddbdb2,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x9538e9969ca529f5,
            population: 0x5418dd8062e9017b,
        },
        Case {
            option: "",
            images: "photo:6:150x100",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x471bf1980be05774,
            population: 0x7c32c0b0b3489ec1,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x1dcb193f92ccd10a,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x445c03e97536ffc6,
            population: 0x76e3b9d92fa63d60,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x5c35c0d109cf4240,
            population: 0x4606c2077c2df074,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xaaf6175464c6ca5f,
            population: 0x4570d2aec18d18f3,
        },
        Case {
            option: "",
            images: "alpha:7:150x100",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x910c3196198e9f30,
            population: 0xc79e006b481b9cef,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x2cf8f707ba4f2d78,
            population: 0x384201e334ccd435,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xc5d900bf2b2fcf54,
            population: 0x6e79c3d7bd053b1b,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x6d47197607385932,
            population: 0x432c6e915637148d,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x74ad9706df7d8136,
            population: 0xb04565b331bde089,
        },
        Case {
            option: "",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 300,
            alpha: true,
            distance: "euclidean",
            len: 300,
            hash: 0x9b2accc46d4a3220,
            population: 0x51763a235fdaf0a3,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x8b4be8d4848181cd,
            population: 0x2b6a9ce3e4952137,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xc9cf64c467fd74d1,
            population: 0x5baef6b06209dc19,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean-bt709",
            len: 16,
            hash: 0xce4db14592763879,
            population: 0x121a63ffbd0dc0cf,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean-bt709",
            len: 16,
            hash: 0x3a831329ea693415,
            population: 0x9555b720d7311cc1,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean-bt709-noalpha",
            len: 16,
            hash: 0xc87bc7aee89ba9eb,
            population: 0x122220dc0e1b06c7,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean-bt709-noalpha",
            len: 16,
            hash: 0x37efb0325d55c323,
            population: 0x86de1c900728ee3d,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan",
            len: 16,
            hash: 0x462cd58e83fd8d44,
            population: 0xe5607b10e13b2e63,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan",
            len: 16,
            hash: 0x153b32f71e1a57fb,
            population: 0xc2c237550963e46d,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan-bt709",
            len: 16,
            hash: 0x8ccc05293a68c00e,
            population: 0x82395bdc02f82265,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan-bt709",
            len: 16,
            hash: 0x82858446ba6bd432,
            population: 0x10cb59b30d6cd767,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan-nommyde",
            len: 16,
            hash: 0x65013a776dc2f26e,
            population: 0xffac3464f06b3f77,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan-nommyde",
            len: 16,
            hash: 0x3ede193cc912aa38,
            population: 0xefef9854a37ec2e3,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "cie94-textiles",
            len: 16,
            hash: 0x101458e1e0b722d4,
            population: 0x71666f1f39663c4f,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "cie94-textiles",
            len: 16,
            hash: 0xc3678974495f724a,
            population: 0x7c36fcf1edcf7521,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "cie94-graphic-arts",
            len: 16,
            hash: 0x4ee524a871adf0f0,
            population: 0x58a73e33a4a5b9cf,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "cie94-graphic-arts",
            len: 16,
            hash: 0xd9c603bcfb263534,
            population: 0x9ea9b3942ca88fd9,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "ciede2000",
            len: 16,
            hash: 0xa3909e3bd703c0fe,
            population: 0x8424fe4134382bd9,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "ciede2000",
            len: 16,
            hash: 0x9fc7099515ffaffe,
            population: 0x1ccc2e0b6d4466e9,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "color-metric",
            len: 16,
            hash: 0x185c15c5eb4b7c67,
            population: 0x3f949bba9cc03c67,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "color-metric",
            len: 16,
            hash: 0x349f1477a7c89d0a,
            population: 0x83f5345ec510d3c3,
        },
        Case {
            option: "",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "pngquant",
            len: 16,
            hash: 0xa74fc950f9c227d8,
            population: 0x2dc62a52add1093d,
        },
        Case {
            option: "",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "pngquant",
            len: 16,
            hash: 0x7156b6c9bf8cb34f,
            population: 0xeb37b7026134c157,
        },
        Case {
            option: "",
            images: "photo:11:600x1",
            colors: 64,
            alpha: false,
            distance: "euclidean",
            len: 64,
            hash: 0xfe13b91f23f5649f,
            population: 0x4dee60ea51fd0055,
        },
    ];
}
