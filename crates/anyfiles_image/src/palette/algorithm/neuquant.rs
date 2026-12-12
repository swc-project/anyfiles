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
mod tests;
