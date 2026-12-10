// Port of image-q 4.0.0 src/utils/palette.ts (`Palette.sort()`, `hueGroup`)
// and src/conversion/rgb2hsl.ts (MIT, Copyright 2015-2018 Igor Bezkrovnyi).

//! The final `Palette.sort()` of image-q 4.0.0, and the helpers that the
//! image-q algorithms share: the distinct colors of the samples, the
//! populations, and the JavaScript `ToInt32` conversion.

use std::cmp::Ordering;

use super::BuildInput;
use crate::error::ImageError;
use crate::palette::color::{Color, PaletteColor};
use crate::palette::distance::ColorDistance;

#[cfg(test)]
pub(crate) mod reference;

/// The number of hue groups of `Palette.sort()` and of RgbQuant.
pub(crate) const HUE_GROUPS: u32 = 10;

/// Sorts `colors` as image-q `Palette.sort()`: by hue group, then by
/// luminosity, then by saturation.
fn sort(colors: &mut Vec<Color>) -> Result<(), ImageError> {
    // The comparator of image-q is a consistent order of three keys, and V8
    // sorts stably, so a stable sort by the keys gives the same order.
    let mut keys = reserve(colors.len())?;
    keys.extend(colors.iter().map(|&c| SortKey::of(c)));
    let mut order = reserve(colors.len())?;
    order.extend(0..colors.len());
    order.sort_unstable_by(|&a, &b| keys[a].cmp(&keys[b]).then(a.cmp(&b)));
    let mut reordered = reserve(colors.len())?;
    reordered.extend(order.into_iter().map(|i| colors[i]));
    *colors = reordered;
    Ok(())
}

/// The keys of the comparator of `Palette.sort()`.
#[derive(Clone, Copy, Debug)]
struct SortKey {
    hue: u32,
    luminosity: f64,
    saturation: i32,
}

impl SortKey {
    fn of(c: Color) -> Self {
        let (r, g, b) = (f64::from(c.r), f64::from(c.g), f64::from(c.b));
        let [h, s, _] = rgb2hsl(r, g, b);
        let hue = if c.r == c.g && c.g == c.b {
            0
        } else {
            1 + hue_group(h, HUE_GROUPS)
        };
        Self {
            hue,
            luminosity: luminosity(c),
            // `(s * 100) | 0`; `s` is from 0 to 1.
            saturation: to_int32(s * 100.0),
        }
    }

    fn cmp(&self, other: &Self) -> Ordering {
        // `hueA - hueB`, then `lB - lA`, then `satA - satB`.
        self.hue
            .cmp(&other.hue)
            .then_with(|| {
                other
                    .luminosity
                    .partial_cmp(&self.luminosity)
                    .unwrap_or(Ordering::Equal)
            })
            .then_with(|| self.saturation.cmp(&other.saturation))
    }
}

/// image-q `Point.getLuminosity(true)`: the color on white, with the BT.709
/// weights.
fn luminosity(c: Color) -> f64 {
    let a = f64::from(c.a);
    let on_white = |v: u8| (255.0 - a + (a * f64::from(v)) / 255.0).min(255.0);
    on_white(c.r) * 0.2126 + on_white(c.g) * 0.7152 + on_white(c.b) * 0.0722
}

/// image-q `rgb2hsl`. Returns `[h, s, l]`: the hue in degrees from 0 up to
/// 360, and the saturation and the lightness from 0 to 1.
pub(crate) fn rgb2hsl(r: f64, g: f64, b: f64) -> [f64; 3] {
    let min = r.min(g).min(b);
    let max = r.max(g).max(b);
    let delta = max - min;
    let l = (min + max) / 510.0;
    let mut s = 0.0;
    if l > 0.0 && l < 1.0 {
        s = delta
            / if l < 0.5 {
                max + min
            } else {
                510.0 - max - min
            };
    }
    let mut h = 0.0;
    if delta > 0.0 {
        h = if max == r {
            (g - b) / delta
        } else if max == g {
            2.0 + (b - r) / delta
        } else {
            4.0 + (r - g) / delta
        };
        h *= 60.0;
        if h < 0.0 {
            h += 360.0;
        }
    }
    [h, s, l]
}

/// image-q `hueGroup`.
pub(crate) fn hue_group(hue: f64, segments: u32) -> u32 {
    let seg = 360.0 / f64::from(segments);
    let half = seg / 2.0;
    let mut mid = seg - half;
    for i in 1..segments {
        if hue >= mid && hue < mid + seg {
            return i;
        }
        mid += seg;
    }
    0
}

/// The JavaScript `ToInt32` conversion, as `x | 0`.
#[inline]
pub(crate) fn to_int32(value: f64) -> i32 {
    // In this range, `as` truncates toward zero as `ToInt32` does. NaN is
    // not in the range.
    if value > -2_147_483_649.0 && value < 2_147_483_648.0 {
        return value as i32;
    }
    to_int32_slow(value)
}

#[cold]
#[inline(never)]
fn to_int32_slow(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    value.trunc().rem_euclid(4_294_967_296.0) as u32 as i32
}

/// Returns the packed `[r, g, b, a]` of a color, as image-q `Point.uint32`.
pub(crate) fn pack(c: Color) -> u32 {
    u32::from_le_bytes(c.to_rgba())
}

/// Returns the color of a packed `[r, g, b, a]`.
pub(crate) fn unpack(v: u32) -> Color {
    Color::from_rgba(v.to_le_bytes())
}

fn reserve<T>(size: usize) -> Result<Vec<T>, ImageError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(size)
        .map_err(|_| ImageError::invalid_image("cannot allocate image-q palette working memory"))?;
    Ok(values)
}

fn sorted_pixels(input: &BuildInput<'_>) -> Result<Vec<u32>, ImageError> {
    let total: usize = input.images.iter().map(|i| i.pixels.len()).sum();
    let mut keys = reserve(total)?;
    for image in input.images {
        keys.extend(image.pixels.iter().map(|&c| pack(c)));
    }
    keys.sort_unstable();
    Ok(keys)
}

/// Returns the distinct colors of the samples of every image, in ascending
/// order of their packed value, with the number of samples of each.
pub(crate) fn distinct_colors(input: &BuildInput<'_>) -> Result<Vec<(Color, u64)>, ImageError> {
    let keys = sorted_pixels(input)?;
    let mut out: Vec<(Color, u64)> = Vec::new();
    for run in keys.chunk_by(|a, b| a == b) {
        out.try_reserve(1)
            .map_err(|_| ImageError::invalid_image("cannot allocate distinct palette colors"))?;
        out.push((unpack(run[0]), run.len() as u64));
    }
    Ok(out)
}

/// The weights of a distance formula that is a sum of one term for each
/// channel.
#[derive(Clone, Copy)]
enum Terms {
    /// `sqrt(sum(k * d * d))`.
    Euclidean([f64; 4]),
    /// `sum(k * |d|)`.
    Manhattan([f64; 4]),
    /// Another formula: every color is tried.
    Other,
}

/// Finds the nearest color of a palette, as image-q: the first index with the
/// smallest raw distance, and index 0 when no distance is less than
/// `Number.MAX_VALUE`.
///
/// For the Euclidean and the Manhattan formulas, the colors are sorted by
/// one channel, and the search goes outward from the channel value of the
/// color. The term of that channel alone is a lower bound of the distance:
/// the other terms are not negative, and a floating-point sum of values that
/// are not negative is not less than any of them. The search stops when the
/// bound is greater than the best distance, so the result is the same as
/// the result of trying every color. A tie goes to the lowest index.
pub(crate) struct Nearest {
    distance: ColorDistance,
    palette: Vec<[f64; 4]>,
    terms: Terms,
    axis: usize,
    /// The value of the axis channel and the index of each color, sorted.
    sorted: Vec<(f64, usize)>,
}

impl Nearest {
    /// Prepares the search in `palette`.
    pub(crate) fn new(palette: Vec<[f64; 4]>, distance: ColorDistance) -> Result<Self, ImageError> {
        let terms = match distance {
            ColorDistance::Euclidean => Terms::Euclidean([1.0; 4]),
            ColorDistance::EuclideanBt709 => Terms::Euclidean([0.2126, 0.7152, 0.0722, 1.0]),
            ColorDistance::EuclideanBt709NoAlpha => Terms::Euclidean([0.2126, 0.7152, 0.0722, 0.0]),
            ColorDistance::Manhattan => Terms::Manhattan([1.0; 4]),
            ColorDistance::ManhattanBt709 => Terms::Manhattan([0.2126, 0.7152, 0.0722, 1.0]),
            ColorDistance::ManhattanNommyde => Terms::Manhattan([0.4984, 0.8625, 0.2979, 1.0]),
            _ => Terms::Other,
        };
        // The axis is the channel with the largest weighted spread.
        let mut axis = 0;
        let mut best = -1.0;
        if let Terms::Euclidean(k) | Terms::Manhattan(k) = terms {
            for (channel, &weight) in k.iter().enumerate() {
                let (min, max) = palette.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                    (lo.min(p[channel]), hi.max(p[channel]))
                });
                let spread = weight * (max - min).max(0.0);
                if spread > best {
                    best = spread;
                    axis = channel;
                }
            }
        }
        let mut order = reserve(palette.len())?;
        order.extend(0..palette.len());
        order.sort_unstable_by(|&a, &b| {
            palette[a][axis]
                .total_cmp(&palette[b][axis])
                .then(a.cmp(&b))
        });
        let mut sorted = reserve(palette.len())?;
        sorted.extend(order.into_iter().map(|i| (palette[i][axis], i)));
        Ok(Self {
            distance,
            palette,
            terms,
            axis,
            sorted,
        })
    }

    /// Returns the index of the color nearest to `color`. `palette_first`
    /// selects `calculateRaw(palette[i], color)` instead of
    /// `calculateRaw(color, palette[i])`; the Euclidean and the Manhattan
    /// formulas give the same value for both.
    pub(crate) fn find(&self, color: [f64; 4], palette_first: bool) -> usize {
        let raw = |p: [f64; 4]| {
            if palette_first {
                self.distance.raw(p, color)
            } else {
                self.distance.raw(color, p)
            }
        };
        let mut best = 0;
        let mut min = f64::MAX;
        let (k, euclidean) = match self.terms {
            Terms::Euclidean(k) => (k[self.axis], true),
            Terms::Manhattan(k) => (k[self.axis], false),
            Terms::Other => {
                for (i, &p) in self.palette.iter().enumerate() {
                    let d = raw(p);
                    if d < min {
                        min = d;
                        best = i;
                    }
                }
                return best;
            }
        };
        let value = color[self.axis];
        let len = self.sorted.len();
        let mut hi = self.sorted.partition_point(|e| e.0 < value);
        let mut lo = hi;
        loop {
            let below = if lo > 0 {
                value - self.sorted[lo - 1].0
            } else {
                f64::INFINITY
            };
            let above = if hi < len {
                self.sorted[hi].0 - value
            } else {
                f64::INFINITY
            };
            let (diff, index) = if below <= above {
                if lo == 0 {
                    break;
                }
                lo -= 1;
                (below, self.sorted[lo].1)
            } else {
                hi += 1;
                (above, self.sorted[hi - 1].1)
            };
            // The term of the axis, computed as the formula computes it.
            let bound = if euclidean {
                (k * diff * diff).sqrt()
            } else {
                k * diff
            };
            if bound > min {
                break;
            }
            let d = raw(self.palette[index]);
            if d < min || (d == min && index < best) {
                min = d;
                best = index;
            }
        }
        best
    }
}

/// Sorts the colors of an image-q algorithm with `Palette.sort()` and counts
/// the population of each: the number of samples whose nearest palette color
/// is that color. A sample counts for the lowest index among equal colors.
pub(crate) fn finish(
    mut colors: Vec<Color>,
    input: &BuildInput<'_>,
) -> Result<Vec<PaletteColor>, ImageError> {
    sort(&mut colors)?;
    let mut palette = reserve(colors.len())?;
    palette.extend(colors.iter().map(|&color| PaletteColor::new(color, 0)));
    if !colors.is_empty() {
        let mut lookups = reserve(colors.len())?;
        lookups.extend(colors.into_iter().map(|color| color.to_f64()));
        let nearest = Nearest::new(lookups, input.distance)?;
        let keys = sorted_pixels(input)?;
        for run in keys.chunk_by(|a, b| a == b) {
            let index = nearest.find(unpack(run[0]).to_f64(), false);
            if let Some(color) = palette.get_mut(index) {
                color.population += run.len() as u64;
            }
        }
    }
    Ok(palette)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::sample::Sample;

    #[test]
    fn sorts_by_hue_group_luminosity_and_saturation() {
        // The expected order is the order of image-q `Palette.sort()`
        // (tests/palette-reference/imageq.mjs, case `sort`).
        let mut colors = vec![
            Color::rgb(255, 0, 0),
            Color::rgb(10, 10, 10),
            Color::rgb(0, 0, 255),
            Color::rgb(250, 250, 250),
            Color::rgb(0, 255, 0),
            Color::new(255, 0, 0, 0),
            Color::rgb(128, 64, 64),
            Color::rgb(200, 100, 100),
            Color::rgb(255, 0, 10),
            Color::rgb(255, 10, 0),
        ];
        sort(&mut colors).unwrap();
        let hex: Vec<String> = colors
            .iter()
            .map(|c| format!("{}{:02x}", c.hex(), c.a))
            .collect();
        assert_eq!(hex, SORTED);
    }

    const SORTED: [&str; 10] = [
        "#fafafaff",
        "#0a0a0aff",
        "#ff000000",
        "#c86464ff",
        "#804040ff",
        "#ff0a00ff",
        "#ff000aff",
        "#ff0000ff",
        "#00ff00ff",
        "#0000ffff",
    ];

    #[test]
    fn hue_groups_match_image_q() {
        assert_eq!(hue_group(0.0, 10), 0);
        assert_eq!(hue_group(17.9, 10), 0);
        assert_eq!(hue_group(18.0, 10), 1);
        assert_eq!(hue_group(341.9, 10), 9);
        assert_eq!(hue_group(342.0, 10), 0);
    }

    #[test]
    fn to_int32_wraps_like_javascript() {
        assert_eq!(to_int32(-1.5), -1);
        assert_eq!(to_int32(2_147_483_648.0), i32::MIN);
        assert_eq!(to_int32(4_294_967_297.0), 1);
        assert_eq!(to_int32(f64::INFINITY), 0);
        assert_eq!(to_int32(f64::NAN), 0);
        assert_eq!(to_int32(-2_147_483_648.9), i32::MIN);
        assert_eq!(to_int32(-2_147_483_649.0), i32::MAX);
        assert_eq!(to_int32(2_147_483_647.9), i32::MAX);
    }

    #[test]
    fn nearest_tries_every_color_that_can_win() {
        // The pruned search gives the same index as trying every color.
        let mut rng = crate::palette::test_support::XorShift::new(7);
        let mut channel = || f64::from(rng.next() % 256);
        for distance in ColorDistance::ALL.iter().copied() {
            let palette: Vec<[f64; 4]> = (0..40)
                .map(|i| {
                    if i % 7 == 3 {
                        // Duplicates and colors with equal channels.
                        [10.0, 20.0, 30.0, 255.0]
                    } else {
                        [channel(), channel(), channel(), channel()]
                    }
                })
                .collect();
            let nearest = Nearest::new(palette.clone(), distance).unwrap();
            for _ in 0..300 {
                let color = [channel(), channel(), channel(), channel()];
                for palette_first in [false, true] {
                    let mut best = 0;
                    let mut min = f64::MAX;
                    for (i, &p) in palette.iter().enumerate() {
                        let d = if palette_first {
                            distance.raw(p, color)
                        } else {
                            distance.raw(color, p)
                        };
                        if d < min {
                            min = d;
                            best = i;
                        }
                    }
                    assert_eq!(nearest.find(color, palette_first), best, "{distance:?}");
                }
            }
            assert_eq!(nearest.find([10.0, 20.0, 30.0, 255.0], false), 3);
        }
    }

    #[test]
    fn duplicates_count_for_the_lowest_index() {
        let image = Sample::row(vec![
            Color::rgb(1, 2, 3),
            Color::rgb(1, 2, 3),
            Color::rgb(9, 9, 9),
        ]);
        let images = [image];
        let input = BuildInput {
            images: &images,
            colors: 3,
            alpha: false,
            distance: ColorDistance::Euclidean,
        };
        let colors = finish(
            vec![
                Color::rgb(1, 2, 3),
                Color::rgb(1, 2, 3),
                Color::rgb(9, 9, 9),
            ],
            &input,
        )
        .unwrap();
        let populations: Vec<u64> = colors.iter().map(|c| c.population).collect();
        assert_eq!(colors[0].color, Color::rgb(9, 9, 9));
        assert_eq!(populations, [1, 2, 0]);
    }
}
