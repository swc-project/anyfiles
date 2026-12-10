// Port of image-q 4.0.0 src/palette/wu/wuQuant.ts (MIT, Copyright 2015-2018 Igor Bezkrovnyi).

//! Xiaolin Wu's quantizer, as image-q 4.0.0 `WuQuant`.
//!
//! The moments are `f64` values, as in image-q, and the same operations run
//! in the same order, including the `| 0` truncations. Without alpha, every
//! sample has alpha 255, so the alpha axis of image-q has one non-empty
//! layer. The tables then keep only that layer: the moments, the cuts, and
//! the result are the same, and the tables need `(2^bits + 1)^3` cells
//! instead of `(2^bits + 1)^4`. With alpha, they need
//! `2^bits * (2^bits + 1)^3` cells, because the alpha layer 0 is always
//! zero. Each cell has six `f64` moments.

use fearless_simd::{Level, Simd, SimdBase, f64x4};

use super::BuildInput;
use super::imageq_sort::{Nearest, distinct_colors, finish, to_int32};
use crate::error::ImageError;
use crate::palette::color::{Color, PaletteColor};
use crate::simd::dispatch;

/// The moments of a cell: the weight, the sums of r, g, b, and a, and the
/// sum of the squares.
const WEIGHT: usize = 0;
const RED: usize = 1;
const GREEN: usize = 2;
const BLUE: usize = 3;
const ALPHA: usize = 4;
const SQUARES: usize = 5;

/// The directions of a cut, as image-q.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Alpha,
    Red,
    Green,
    Blue,
}

/// A box of cells. The minimums are exclusive and the maximums inclusive.
#[derive(Clone, Copy, Default)]
struct Cube {
    r0: usize,
    r1: usize,
    g0: usize,
    g1: usize,
    b0: usize,
    b1: usize,
    a0: usize,
    a1: usize,
    volume: u64,
}

/// The cumulative moments. image-q also has the alpha layer 0, which is
/// always zero; it is not stored.
struct Moments {
    side: usize,
    data: Vec<[f64; 6]>,
}

/// The moments of `maximize`, in the order of image-q.
const CUT_MOMENTS: [usize; 5] = [RED, GREEN, BLUE, ALPHA, WEIGHT];

/// The corners of a face of a cube, in the order of image-q `_top` and
/// `_bottom`. Each corner takes the maximum (`true`) or the minimum (`false`)
/// of the axes x, y, and z of the face.
const FACE_CORNERS: [[bool; 3]; 8] = [
    [true, true, true],
    [true, false, true],
    [false, true, true],
    [false, false, true],
    [true, true, false],
    [true, false, false],
    [false, true, false],
    [false, false, false],
];

/// The corners of the faces of a cube across one axis. See
/// [`Moments::face`].
struct Face {
    /// The index of each corner without the cut axis, or `None` for a zero
    /// cell.
    corners: [Option<usize>; 8],
    /// The cut axis is alpha. Its layer 0 is always zero.
    alpha: bool,
    /// The stride of the cut axis in `Moments::data`.
    stride: usize,
}

impl Moments {
    /// The moments of a cell. The alpha layer 0 is always zero.
    #[inline]
    fn cell(&self, a: usize, r: usize, g: usize, b: usize) -> [f64; 6] {
        if a == 0 {
            return [0.0; 6];
        }
        self.data[(((a - 1) * self.side + r) * self.side + g) * self.side + b]
    }

    /// image-q `_volumeFloat` of each moment.
    ///
    /// Each moment uses the same operations in the same order as image-q.
    /// The cells are read once for all the moments.
    #[inline(never)]
    fn volume_float(&self, c: &Cube) -> [f64; 6] {
        let coords = [
            (c.a1, c.r1, c.g1, c.b1),
            (c.a1, c.r1, c.g0, c.b1),
            (c.a1, c.r0, c.g1, c.b1),
            (c.a1, c.r0, c.g0, c.b1),
            (c.a0, c.r1, c.g1, c.b1),
            (c.a0, c.r1, c.g0, c.b1),
            (c.a0, c.r0, c.g1, c.b1),
            (c.a0, c.r0, c.g0, c.b1),
            (c.a1, c.r1, c.g1, c.b0),
            (c.a0, c.r1, c.g1, c.b0),
            (c.a1, c.r1, c.g0, c.b0),
            (c.a0, c.r1, c.g0, c.b0),
            (c.a1, c.r0, c.g1, c.b0),
            (c.a0, c.r0, c.g1, c.b0),
            (c.a1, c.r0, c.g0, c.b0),
            (c.a0, c.r0, c.g0, c.b0),
        ];
        let mut cells = [[0.0; 6]; 16];
        for (slot, (a, r, g, b)) in cells.iter_mut().zip(coords) {
            *slot = self.cell(a, r, g, b);
        }
        std::array::from_fn(|k| {
            let v = |i: usize| cells[i][k];
            v(0) - v(1) - v(2) + v(3) - v(4) + v(5) + v(6)
                - v(7)
                - (v(8) - v(9) - v(10) + v(11) - v(12) + v(13) + v(14) - v(15))
        })
    }

    /// image-q `_volume` of each moment.
    fn volume(&self, c: &Cube) -> [f64; 6] {
        self.volume_float(c).map(|value| f64::from(to_int32(value)))
    }

    /// The corners of the faces of `c` across the axis of `direction`.
    ///
    /// image-q `_top` and `_bottom` read the eight cells of a face in the
    /// same pattern for each direction; only the axes differ. Each corner
    /// keeps the index of its cell without the cut axis, or `None` when its
    /// alpha is 0: that cell is always zero.
    fn face(&self, c: &Cube, direction: Direction) -> Face {
        let side = self.side;
        // The axes alpha, red, green, and blue.
        let low = [c.a0, c.r0, c.g0, c.b0];
        let high = [c.a1, c.r1, c.g1, c.b1];
        let strides = [side * side * side, side * side, side, 1];
        // The cut axis, then the axes x, y, and z of `FACE_CORNERS`.
        let [axis, x, y, z] = match direction {
            Direction::Alpha => [0, 1, 2, 3],
            Direction::Red => [1, 0, 2, 3],
            Direction::Green => [2, 0, 1, 3],
            Direction::Blue => [3, 1, 2, 0],
        };
        let corners = FACE_CORNERS.map(|upper| {
            let mut coords = [0; 4];
            for (i, axis) in [x, y, z].into_iter().enumerate() {
                coords[axis] = if upper[i] { high[axis] } else { low[axis] };
            }
            if axis != 0 && coords[0] == 0 {
                return None;
            }
            let alpha = coords[0].saturating_sub(1);
            Some(alpha * strides[0] + coords[1] * strides[1] + coords[2] * strides[2] + coords[3])
        });
        Face {
            corners,
            alpha: axis == 0,
            stride: strides[axis],
        }
    }

    /// The sums of the moments of `maximize` over `face` at the position `p`
    /// of the cut axis: `c0 - c1 - c2 + c3 - (c4 - c5 - c6 + c7)`, as image-q
    /// `_top`, without the `| 0`.
    ///
    /// Weight, red, green, and blue are contiguous. One vector load reads
    /// them. The square moment is not read. Alpha uses the same operations.
    #[inline(always)]
    fn face_sums<S: Simd>(&self, simd: S, face: &Face, p: usize) -> [f64; 5] {
        let Some(offset) = cut_offset(face, p) else {
            return [0.0; 5];
        };
        let (high_prefix, high_alpha) = self.corner_group(simd, face, offset, [0, 1, 2, 3]);
        let (low_prefix, low_alpha) = self.corner_group(simd, face, offset, [4, 5, 6, 7]);
        let [weight, red, green, blue] = (high_prefix - low_prefix).to_array();
        let sums = [red, green, blue, high_alpha - low_alpha, weight];
        #[cfg(debug_assertions)]
        {
            let scalar = self.face_sums_scalar(face, p);
            debug_assert!(
                sums.iter()
                    .zip(scalar)
                    .all(|(lane, reference)| lane.to_bits() == reference.to_bits()),
                "Wu face sums diverged: simd {sums:?} scalar {scalar:?}"
            );
        }
        sums
    }

    /// `c0 - c1 - c2 + c3` for one group of four corners.
    #[inline(always)]
    fn corner_group<S: Simd>(
        &self,
        simd: S,
        face: &Face,
        offset: usize,
        slots: [usize; 4],
    ) -> (f64x4<S>, f64) {
        let (c0, a0) = self.cut_moments(simd, face.corners[slots[0]], offset);
        let (c1, a1) = self.cut_moments(simd, face.corners[slots[1]], offset);
        let (c2, a2) = self.cut_moments(simd, face.corners[slots[2]], offset);
        let (c3, a3) = self.cut_moments(simd, face.corners[slots[3]], offset);
        (c0 - c1 - c2 + c3, a0 - a1 - a2 + a3)
    }

    /// Weight, red, green, and blue of one corner, then alpha.
    ///
    /// A missing corner is the zero cell. The square moment is not read.
    #[inline(always)]
    fn cut_moments<S: Simd>(
        &self,
        simd: S,
        index: Option<usize>,
        offset: usize,
    ) -> (f64x4<S>, f64) {
        let Some(index) = index else {
            return (f64x4::splat(simd, 0.0), 0.0);
        };
        let cell = &self.data[index + offset];
        (
            f64x4::from_slice(simd, &cell[WEIGHT..(BLUE + 1)]),
            cell[ALPHA],
        )
    }

    /// Scalar `face_sums`, used to check that each SIMD lane matches.
    #[cfg(debug_assertions)]
    fn face_sums_scalar(&self, face: &Face, p: usize) -> [f64; 5] {
        let Some(offset) = cut_offset(face, p) else {
            return [0.0; 5];
        };
        let corners: [[f64; 6]; 8] = face
            .corners
            .map(|index| index.map_or([0.0; 6], |index| self.data[index + offset]));
        CUT_MOMENTS.map(|k| {
            let moment = |i: usize| corners[i][k];
            moment(0) - moment(1) - moment(2) + moment(3)
                - (moment(4) - moment(5) - moment(6) + moment(7))
        })
    }

    /// image-q `_calculateVariance`.
    fn variance(&self, c: &Cube) -> f64 {
        let moments = self.volume_float(c);
        let volume = |k: usize| f64::from(to_int32(moments[k]));
        let red = volume(RED);
        let green = volume(GREEN);
        let blue = volume(BLUE);
        let alpha = volume(ALPHA);
        let moment = moments[SQUARES];
        let weight = volume(WEIGHT);
        let distance = red * red + green * green + blue * blue + alpha * alpha;
        moment - distance / weight
    }

    /// image-q `_maximize`. Returns the maximum and the cut position.
    fn maximize(
        &self,
        c: &Cube,
        direction: Direction,
        first: usize,
        last: usize,
        whole: [f64; 5],
    ) -> (f64, Option<usize>) {
        let face = self.face(c, direction);
        let low = match direction {
            Direction::Alpha => c.a0,
            Direction::Red => c.r0,
            Direction::Green => c.g0,
            Direction::Blue => c.b0,
        };
        dispatch!(
            Level::new(),
            simd => self.maximize_with(simd, &face, low, first, last, whole)
        )
    }

    /// The position scan of image-q `_maximize` for one SIMD level.
    #[inline(always)]
    fn maximize_with<S: Simd>(
        &self,
        simd: S,
        face: &Face,
        low: usize,
        first: usize,
        last: usize,
        whole: [f64; 5],
    ) -> (f64, Option<usize>) {
        // image-q `_bottom` is `-c0 + c1 + c2 - c3 - (-c4 + c5 + c6 - c7)` at
        // the minimum of the cut axis. Negation is exact, so it is the
        // negated sum of `face_sums`.
        let bottom = self
            .face_sums(simd, face, low)
            .map(|sum| f64::from(to_int32(-sum)));
        let mut result = 0.0;
        let mut cut = None;
        for position in first..last {
            let top = self.face_sums(simd, face, position);
            let half: [f64; 5] = std::array::from_fn(|i| bottom[i] + f64::from(to_int32(top[i])));
            let [mut hr, mut hg, mut hb, mut ha, mut hw] = half;
            if hw != 0.0 {
                let mut distance = hr * hr + hg * hg + hb * hb + ha * ha;
                let mut temp = distance / hw;
                hr = whole[0] - hr;
                hg = whole[1] - hg;
                hb = whole[2] - hb;
                ha = whole[3] - ha;
                hw = whole[4] - hw;
                if hw != 0.0 {
                    distance = hr * hr + hg * hg + hb * hb + ha * ha;
                    temp += distance / hw;
                    if temp > result {
                        result = temp;
                        cut = Some(position);
                    }
                }
            }
        }
        (result, cut)
    }
}

/// Index offset of cut position `position` along `face`.
///
/// Alpha layer 0 is not stored. Position 0 on the alpha axis is the zero
/// cell, so this returns `None`.
fn cut_offset(face: &Face, position: usize) -> Option<usize> {
    if face.alpha {
        position
            .checked_sub(1)
            .map(|position| position * face.stride)
    } else {
        Some(position * face.stride)
    }
}

/// The quantizer state.
struct Wu {
    moments: Moments,
    /// The alpha layers of the tables minus one: `2^bits` with alpha, 1
    /// without.
    alpha_max: usize,
    /// The extent of the alpha axis of image-q for the cube volume: `None`
    /// with alpha, `2^bits` without.
    alpha_extent: Option<u64>,
}

impl Wu {
    fn cube_volume(&self, c: &Cube) -> u64 {
        let a = self.alpha_extent.unwrap_or((c.a1 - c.a0) as u64);
        (c.r1 - c.r0) as u64 * (c.g1 - c.g0) as u64 * (c.b1 - c.b0) as u64 * a
    }

    /// image-q `_cut`. Cuts `first` and writes the other part to `second`.
    fn cut(&self, first: &mut Cube, second: &mut Cube) -> bool {
        let m = &self.moments;
        let volume = m.volume(first);
        let whole = CUT_MOMENTS.map(|k| volume[k]);
        let red = m.maximize(first, Direction::Red, first.r0 + 1, first.r1, whole);
        let green = m.maximize(first, Direction::Green, first.g0 + 1, first.g1, whole);
        let blue = m.maximize(first, Direction::Blue, first.b0 + 1, first.b1, whole);
        let alpha = m.maximize(first, Direction::Alpha, first.a0 + 1, first.a1, whole);

        let (direction, position) = if alpha.0 >= red.0 && alpha.0 >= green.0 && alpha.0 >= blue.0 {
            (Direction::Alpha, alpha.1)
        } else if red.0 >= alpha.0 && red.0 >= green.0 && red.0 >= blue.0 {
            (Direction::Red, red.1)
        } else if green.0 >= alpha.0 && green.0 >= red.0 && green.0 >= blue.0 {
            (Direction::Green, green.1)
        } else {
            (Direction::Blue, blue.1)
        };
        // Without a position, the alpha direction cannot cut. The other
        // directions always have one: they win only with a maximum greater
        // than the alpha maximum, which is at least 0, and a maximum greater
        // than 0 comes with a position.
        let Some(position) = position else {
            return false;
        };

        second.r1 = first.r1;
        second.g1 = first.g1;
        second.b1 = first.b1;
        second.a1 = first.a1;
        match direction {
            Direction::Red => {
                second.r0 = position;
                first.r1 = position;
                second.g0 = first.g0;
                second.b0 = first.b0;
                second.a0 = first.a0;
            }
            Direction::Green => {
                second.g0 = position;
                first.g1 = position;
                second.r0 = first.r0;
                second.b0 = first.b0;
                second.a0 = first.a0;
            }
            Direction::Blue => {
                second.b0 = position;
                first.b1 = position;
                second.r0 = first.r0;
                second.g0 = first.g0;
                second.a0 = first.a0;
            }
            Direction::Alpha => {
                second.a0 = position;
                first.a1 = position;
                second.b0 = first.b0;
                second.r0 = first.r0;
                second.g0 = first.g0;
            }
        }
        first.volume = self.cube_volume(first);
        second.volume = self.cube_volume(second);
        true
    }
}

/// Builds the palette.
pub(crate) fn build(input: &BuildInput<'_>, bits: u8) -> Result<Vec<PaletteColor>, ImageError> {
    if !(1..=8).contains(&bits) {
        return Err(ImageError::InvalidArgument {
            message: format!("the significant bits of 'wu' must be from 1 to 8, not {bits}"),
        });
    }
    let distinct = distinct_colors(input);
    if distinct.is_empty() {
        return Ok(Vec::new());
    }
    let shift = 8 - u32::from(bits);
    let max_side = 1usize << bits;
    let side = max_side + 1;
    let alpha_max = if input.alpha { max_side } else { 1 };
    let cells = alpha_max * side * side * side;
    let mut data: Vec<[f64; 6]> = Vec::new();
    data.try_reserve_exact(cells)
        .map_err(|_| ImageError::InvalidArgument {
            message: "the tables of 'wu' do not fit in memory".to_owned(),
        })?;
    data.resize(cells, [0.0; 6]);
    let mut moments = Moments { side, data };

    // image-q `_addColor`. The sums of integers are exact in f64, so adding
    // each distinct color once with its count gives the same moments.
    let mut non_empty = 0usize;
    for &(color, count) in &distinct {
        let color = if input.alpha { color } else { color.opaque() };
        let index = |v: u8| (usize::from(v) >> shift) + 1;
        let a = if input.alpha { index(color.a) } else { 1 };
        let cell =
            (((a - 1) * side + index(color.r)) * side + index(color.g)) * side + index(color.b);
        let n = count as f64;
        let [r, g, b, al] = color.to_f64();
        let squares = r * r + g * g + b * b + al * al;
        let m = &mut moments.data[cell];
        if m[WEIGHT] == 0.0 {
            non_empty += 1;
        }
        m[WEIGHT] += n;
        m[RED] += r * n;
        m[GREEN] += g * n;
        m[BLUE] += b * n;
        m[ALPHA] += al * n;
        m[SQUARES] += squares * n;
    }
    calculate_moments(&mut moments, alpha_max, max_side);

    let wu = Wu {
        moments,
        alpha_max,
        alpha_extent: if input.alpha {
            None
        } else {
            Some(max_side as u64)
        },
    };

    // A cut leaves two non-empty cubes, so there are never more cubes than
    // non-empty cells. image-q makes `colors` cubes; with more than that
    // number, it stops at the same cubes.
    let mut colors = (input.colors as usize).min(non_empty.max(1));
    let mut cubes = vec![Cube::default(); colors];
    cubes[0] = Cube {
        r1: max_side,
        g1: max_side,
        b1: max_side,
        a1: wu.alpha_max,
        ..Cube::default()
    };
    cubes[0].volume = wu.cube_volume(&cubes[0]);

    // image-q `_preparePalette`.
    let mut next = 0usize;
    let mut variance = vec![0.0f64; colors];
    let mut cube_index = 1usize;
    while cube_index < colors {
        let (head, tail) = cubes.split_at_mut(cube_index);
        let first = &mut head[next];
        let second = &mut tail[0];
        if wu.cut(first, second) {
            variance[next] = if first.volume > 1 {
                wu.moments.variance(first)
            } else {
                0.0
            };
            variance[cube_index] = if second.volume > 1 {
                wu.moments.variance(second)
            } else {
                0.0
            };
        } else {
            variance[next] = 0.0;
            cube_index -= 1;
        }
        next = 0;
        let mut temp = variance[0];
        for (index, &v) in variance.iter().enumerate().take(cube_index + 1).skip(1) {
            if v > temp {
                temp = v;
                next = index;
            }
        }
        if temp <= 0.0 {
            colors = cube_index + 1;
            break;
        }
        cube_index += 1;
    }

    // The lookup colors: the truncated mean of each cube.
    let lookups: Vec<[f64; 4]> = cubes[..colors]
        .iter()
        .map(|cube| {
            let volume = wu.moments.volume(cube);
            let weight = volume[WEIGHT];
            if weight > 0.0 {
                [RED, GREEN, BLUE, ALPHA].map(|k| f64::from(to_int32(volume[k] / weight)))
            } else {
                [0.0; 4]
            }
        })
        .collect();

    // Each sample goes to the nearest lookup color,
    // `calculateRaw(lookup, sample)`.
    let nearest = Nearest::new(lookups, input.distance);
    let mut sums = vec![[0.0f64; 5]; colors];
    for &(color, count) in &distinct {
        let color = if input.alpha { color } else { color.opaque() };
        let c = color.to_f64();
        if let Some(sum) = sums.get_mut(nearest.find(c, true)) {
            let n = count as f64;
            sum[0] += c[0] * n;
            sum[1] += c[1] * n;
            sum[2] += c[2] * n;
            sum[3] += c[3] * n;
            sum[4] += n;
        }
    }

    let palette: Vec<Color> = sums
        .iter()
        .filter(|s| s[4] > 0.0)
        .map(|s| {
            let channel = |v: f64| to_int32(v / s[4]).clamp(0, 255) as u8;
            Color::new(channel(s[0]), channel(s[1]), channel(s[2]), channel(s[3]))
        })
        .collect();
    Ok(finish(palette, input))
}

/// image-q `_calculateMoments`: turns the histogram into cumulative moments.
/// The `xarea` tables of image-q are kept as one plane that is updated in
/// place, which gives the same sums in the same order.
fn calculate_moments(moments: &mut Moments, alpha_max: usize, max_side: usize) {
    let side = moments.side;
    let mut area = vec![[0.0f64; 6]; side];
    let mut xarea = vec![[0.0f64; 6]; side * side];
    for alpha in 1..=alpha_max {
        xarea.fill([0.0; 6]);
        for red in 1..=max_side {
            area.fill([0.0; 6]);
            for green in 1..=max_side {
                let mut line = [0.0f64; 6];
                for blue in 1..=max_side {
                    let cell = (((alpha - 1) * side + red) * side + green) * side + blue;
                    let below = cell.checked_sub(side * side * side);
                    let x = &mut xarea[green * side + blue];
                    let a = &mut area[blue];
                    for k in 0..6 {
                        line[k] += moments.data[cell][k];
                        a[k] += line[k];
                        x[k] += a[k];
                        let below = below.map_or(0.0, |below| moments.data[below][k]);
                        moments.data[cell][k] = below + x[k];
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::algorithm::imageq_sort::reference::{Case, check};
    use crate::palette::distance::ColorDistance;
    use crate::palette::sample::Sample;
    use crate::palette::test_support::{Kind, test_image};

    #[test]
    fn rejects_bits_out_of_range() {
        let images = [test_image(1, 4, 4, Kind::Photo)];
        let input = BuildInput {
            images: &images,
            colors: 4,
            alpha: false,
            distance: ColorDistance::Euclidean,
        };
        assert!(build(&input, 0).is_err());
        assert!(build(&input, 9).is_err());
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
        assert!(build(&input, 5).unwrap().is_empty());
    }

    #[test]
    fn matches_image_q() {
        check(CASES, &|input, case| {
            build(input, case.option.parse().unwrap()).unwrap()
        });
    }

    #[test]
    #[ignore = "timing: run in release mode with --nocapture"]
    fn timing() {
        crate::palette::algorithm::imageq_sort::reference::time("wu", &|input| {
            build(input, 5).unwrap()
        });
    }

    /// `node tests/palette-reference/imageq.mjs wu`
    const CASES: &[Case] = &[
        Case {
            option: "5",
            images: "photo:1:1x1",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "5",
            images: "photo:1:1x1",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "5",
            images: "photo:1:1x1",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "5",
            images: "photo:1:1x1",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "5",
            images: "photo:1:1x1",
            colors: 1000,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "5",
            images: "few-colors:2:3x2",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "5",
            images: "few-colors:2:3x2",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "5",
            images: "few-colors:2:3x2",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "5",
            images: "few-colors:2:3x2",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "5",
            images: "few-colors:2:3x2",
            colors: 1000,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "5",
            images: "photo:3:40x30",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xc91876e42d66cf51,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "5",
            images: "photo:3:40x30",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x9158e2fb511aca4c,
            population: 0x02ea1342f02ca1ff,
        },
        Case {
            option: "5",
            images: "photo:3:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x650da27735bf485b,
            population: 0x73db1de1134b9c8f,
        },
        Case {
            option: "5",
            images: "photo:3:40x30",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x9a6c83b78bff9f10,
            population: 0xe8f5d47e8ad98d37,
        },
        Case {
            option: "5",
            images: "photo:3:40x30",
            colors: 1000,
            alpha: false,
            distance: "euclidean",
            len: 880,
            hash: 0x500a9b16d1f73bbd,
            population: 0xe6189858e99022b7,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0xdea0797fbce59449,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xbf35a837e4d86c06,
            population: 0x46685a8cd00f41cf,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xd8e5f73b39c9548e,
            population: 0x2692a3fdf246ac71,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x127410d632264cca,
            population: 0x5b859f6f13c30db9,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 1000,
            alpha: false,
            distance: "euclidean",
            len: 863,
            hash: 0x92150d93369cc721,
            population: 0xfde1344f652988d3,
        },
        Case {
            option: "5",
            images: "few-colors:5:64x64",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x7f373e08e12a5964,
            population: 0x53a03f8d0add0c15,
        },
        Case {
            option: "5",
            images: "few-colors:5:64x64",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x4aced5943ceb644e,
            population: 0x7c74aa6f1a71e80b,
        },
        Case {
            option: "5",
            images: "few-colors:5:64x64",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "5",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "5",
            images: "few-colors:5:64x64",
            colors: 1000,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "5",
            images: "photo:6:150x100",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x3a686d54b4112b71,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "5",
            images: "photo:6:150x100",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xd26949ee1ace9700,
            population: 0xfca2172a0d3eb97e,
        },
        Case {
            option: "5",
            images: "photo:6:150x100",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xace92e74d50f8dc1,
            population: 0x0e70e6fa5782f96d,
        },
        Case {
            option: "5",
            images: "photo:6:150x100",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0xb5ef901ee03e44d6,
            population: 0xa7f5081a35d43f63,
        },
        Case {
            option: "5",
            images: "photo:6:150x100",
            colors: 1000,
            alpha: false,
            distance: "euclidean",
            len: 1000,
            hash: 0xfa77b48eaa7e4ad7,
            population: 0x9c2d757c78601887,
        },
        Case {
            option: "5",
            images: "alpha:7:150x100",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x41286fa990f0ff4d,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "5",
            images: "alpha:7:150x100",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0xdd65a0b1f84567e6,
            population: 0xcda62ac142e5a4a8,
        },
        Case {
            option: "5",
            images: "alpha:7:150x100",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xaa57584b1004847f,
            population: 0x1580df2c3d54e436,
        },
        Case {
            option: "5",
            images: "alpha:7:150x100",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x2ab8534e13743214,
            population: 0xdcf9b71c1f512f19,
        },
        Case {
            option: "5",
            images: "alpha:7:150x100",
            colors: 1000,
            alpha: false,
            distance: "euclidean",
            len: 1000,
            hash: 0x97441d17cb8f9edd,
            population: 0x690a4a4311823c4f,
        },
        Case {
            option: "5",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1,
            alpha: false,
            distance: "euclidean",
            len: 1,
            hash: 0x5ffe3a3174b2695e,
            population: 0x384201e334ccd435,
        },
        Case {
            option: "5",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 2,
            alpha: false,
            distance: "euclidean",
            len: 2,
            hash: 0x4b9876af174b5b60,
            population: 0x18f6da2e7dbe46f8,
        },
        Case {
            option: "5",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xd0c61303714976a2,
            population: 0xdd31d486774dad63,
        },
        Case {
            option: "5",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 256,
            hash: 0x674c371a0d27de06,
            population: 0x4f0a9b2e4311fde7,
        },
        Case {
            option: "5",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1000,
            alpha: false,
            distance: "euclidean",
            len: 1000,
            hash: 0xaad99acb94d6ac43,
            population: 0xb34da69d80f48595,
        },
        Case {
            option: "5",
            images: "photo:1:1x1",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "5",
            images: "photo:1:1x1",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "5",
            images: "photo:1:1x1",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "5",
            images: "photo:1:1x1",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "5",
            images: "photo:1:1x1",
            colors: 1000,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc2f8106d1dd6bf4d,
            population: 0x89cd31291d2aefa4,
        },
        Case {
            option: "5",
            images: "few-colors:2:3x2",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "5",
            images: "few-colors:2:3x2",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "5",
            images: "few-colors:2:3x2",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "5",
            images: "few-colors:2:3x2",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "5",
            images: "few-colors:2:3x2",
            colors: 1000,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xb60975a71191667e,
            population: 0x6ad26a20123ba583,
        },
        Case {
            option: "5",
            images: "photo:3:40x30",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xc91876e42d66cf51,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "5",
            images: "photo:3:40x30",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x9158e2fb511aca4c,
            population: 0x02ea1342f02ca1ff,
        },
        Case {
            option: "5",
            images: "photo:3:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x650da27735bf485b,
            population: 0x73db1de1134b9c8f,
        },
        Case {
            option: "5",
            images: "photo:3:40x30",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x9a6c83b78bff9f10,
            population: 0xe8f5d47e8ad98d37,
        },
        Case {
            option: "5",
            images: "photo:3:40x30",
            colors: 1000,
            alpha: true,
            distance: "euclidean",
            len: 880,
            hash: 0x500a9b16d1f73bbd,
            population: 0xe6189858e99022b7,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0xdea0e37fbce64867,
            population: 0x21351dfda97b5cc9,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xd9ad2637a9fb1df6,
            population: 0xd1fe72ddcad3c5fc,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x392581a54586e24a,
            population: 0xad5192a141b77d17,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x744e7c7ca82b000e,
            population: 0x323feacbdcc18fe7,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 1000,
            alpha: true,
            distance: "euclidean",
            len: 897,
            hash: 0xe89c61e2e09088ee,
            population: 0x3aff76468562cbed,
        },
        Case {
            option: "5",
            images: "few-colors:5:64x64",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x7f373e08e12a5964,
            population: 0x53a03f8d0add0c15,
        },
        Case {
            option: "5",
            images: "few-colors:5:64x64",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x4aced5943ceb644e,
            population: 0x7c74aa6f1a71e80b,
        },
        Case {
            option: "5",
            images: "few-colors:5:64x64",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "5",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "5",
            images: "few-colors:5:64x64",
            colors: 1000,
            alpha: true,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "5",
            images: "photo:6:150x100",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x3a686d54b4112b71,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "5",
            images: "photo:6:150x100",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0xd26949ee1ace9700,
            population: 0xfca2172a0d3eb97e,
        },
        Case {
            option: "5",
            images: "photo:6:150x100",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xace92e74d50f8dc1,
            population: 0x0e70e6fa5782f96d,
        },
        Case {
            option: "5",
            images: "photo:6:150x100",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xb5ef901ee03e44d6,
            population: 0xa7f5081a35d43f63,
        },
        Case {
            option: "5",
            images: "photo:6:150x100",
            colors: 1000,
            alpha: true,
            distance: "euclidean",
            len: 1000,
            hash: 0xfa77b48eaa7e4ad7,
            population: 0x9c2d757c78601887,
        },
        Case {
            option: "5",
            images: "alpha:7:150x100",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x412800a990f042b0,
            population: 0x5875522973e800cf,
        },
        Case {
            option: "5",
            images: "alpha:7:150x100",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x297c6a29f61ffbce,
            population: 0x09bb8b28d92bb95a,
        },
        Case {
            option: "5",
            images: "alpha:7:150x100",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x2ac39cf3e7be55d5,
            population: 0xbf6889be2ecbfb8a,
        },
        Case {
            option: "5",
            images: "alpha:7:150x100",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0xd2813ad342f38367,
            population: 0xe5aeeee2efe29ef3,
        },
        Case {
            option: "5",
            images: "alpha:7:150x100",
            colors: 1000,
            alpha: true,
            distance: "euclidean",
            len: 1000,
            hash: 0xb9783a2d8aaef6b3,
            population: 0x2d8329fd632f2795,
        },
        Case {
            option: "5",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1,
            alpha: true,
            distance: "euclidean",
            len: 1,
            hash: 0x5ffe283174b24ac8,
            population: 0x384201e334ccd435,
        },
        Case {
            option: "5",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 2,
            alpha: true,
            distance: "euclidean",
            len: 2,
            hash: 0x2b7eff2f2539fb3c,
            population: 0x95c3b8c4c8dda37d,
        },
        Case {
            option: "5",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x064fa38a0b03cac6,
            population: 0xcde8707e560ef907,
        },
        Case {
            option: "5",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 256,
            alpha: true,
            distance: "euclidean",
            len: 256,
            hash: 0x7ae63700ef1d1f44,
            population: 0xecbfd191688c77b1,
        },
        Case {
            option: "5",
            images: "photo:8:40x30+alpha:9:20x50",
            colors: 1000,
            alpha: true,
            distance: "euclidean",
            len: 1000,
            hash: 0x7d82eafae1e77ea7,
            population: 0x349a301f8ac24cf9,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x392581a54586e24a,
            population: 0xad5192a141b77d17,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x0eb653262dcd37bb,
            population: 0x25bab8a8eb06adc3,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean-bt709",
            len: 16,
            hash: 0xf21f96820d0ceb12,
            population: 0xb60098abf149d753,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean-bt709",
            len: 16,
            hash: 0xa5a482e5e87e5bc5,
            population: 0x2b55372ade12d837,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean-bt709-noalpha",
            len: 15,
            hash: 0x33c111be86b11339,
            population: 0x1d7f140740a556e3,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "euclidean-bt709-noalpha",
            len: 16,
            hash: 0xa5a482e5e87e5bc5,
            population: 0x2b55372ade12d837,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan",
            len: 16,
            hash: 0x1b8513f79dc891c4,
            population: 0x9302e64d81116ab5,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan",
            len: 16,
            hash: 0x6f9d28b109e9f118,
            population: 0x8456f3eccee89ccd,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan-bt709",
            len: 16,
            hash: 0x74ef468aaa311182,
            population: 0x74409e53905064b7,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan-bt709",
            len: 16,
            hash: 0x4c5c8cb4d562ddfb,
            population: 0x6f0c82fb200bfbf9,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "manhattan-nommyde",
            len: 16,
            hash: 0x21d591f4428bf923,
            population: 0x48ad4b6c78dd04c3,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "manhattan-nommyde",
            len: 16,
            hash: 0x07d4e41df50d102a,
            population: 0x45e914fd076f1091,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "cie94-textiles",
            len: 16,
            hash: 0x2262ab0fd6561fd5,
            population: 0x01b7c794abe57a57,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "cie94-textiles",
            len: 16,
            hash: 0x17a84e1f3dcdbbf1,
            population: 0x3f70762717c1df83,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "cie94-graphic-arts",
            len: 16,
            hash: 0x0fda140b8e5de901,
            population: 0x7d34504e01739de3,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "cie94-graphic-arts",
            len: 16,
            hash: 0x310f6b4f7b394ce7,
            population: 0xebced7112c641fa1,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "ciede2000",
            len: 16,
            hash: 0xb703f8fb56c2212c,
            population: 0x8c161e999d6bcaeb,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "ciede2000",
            len: 16,
            hash: 0xa16f499bd0f947bb,
            population: 0x6b12ba30b50a7a15,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "color-metric",
            len: 16,
            hash: 0x831c4648a39ab8a0,
            population: 0xe2263201007451bf,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "color-metric",
            len: 16,
            hash: 0x7501df1995a1e55f,
            population: 0x00a2b75c8480d5a7,
        },
        Case {
            option: "5",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "pngquant",
            len: 16,
            hash: 0xc747a84b3becbbf1,
            population: 0x91a61b68325c9d5b,
        },
        Case {
            option: "5",
            images: "photo:10:30x20",
            colors: 16,
            alpha: false,
            distance: "pngquant",
            len: 16,
            hash: 0x0eb653262dcd37bb,
            population: 0x25bab8a8eb06adc3,
        },
        Case {
            option: "1",
            images: "photo:3:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 8,
            hash: 0x3f1c8bafa54ecf53,
            population: 0x75adf457ef980c71,
        },
        Case {
            option: "1",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 5,
            hash: 0x03b10cc89c5484bb,
            population: 0xc47e0a1d1585eb8f,
        },
        Case {
            option: "2",
            images: "photo:3:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x85efacd6599c93db,
            population: 0x55d8e6164f6510f5,
        },
        Case {
            option: "2",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "3",
            images: "photo:3:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x04187574269e25bd,
            population: 0x64bd3a580c40d695,
        },
        Case {
            option: "3",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "4",
            images: "photo:3:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0xd5711ffc5344dc54,
            population: 0x931594f4b31f13dd,
        },
        Case {
            option: "4",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "6",
            images: "photo:3:40x30",
            colors: 16,
            alpha: false,
            distance: "euclidean",
            len: 16,
            hash: 0x4df531dca6639b74,
            population: 0x4de19740e3d07e43,
        },
        Case {
            option: "6",
            images: "few-colors:5:64x64",
            colors: 256,
            alpha: false,
            distance: "euclidean",
            len: 12,
            hash: 0x10dda2d17933355d,
            population: 0x5773deb92631b4e5,
        },
        Case {
            option: "1",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 12,
            hash: 0xa3f5c256b3b140ce,
            population: 0x26fa683d59d004d3,
        },
        Case {
            option: "2",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0x28955abb71ee1d4b,
            population: 0x47e35006313b1d8f,
        },
        Case {
            option: "3",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xb0da6a38ffb988b3,
            population: 0x165028cab5017bab,
        },
        Case {
            option: "4",
            images: "alpha:4:40x30",
            colors: 16,
            alpha: true,
            distance: "euclidean",
            len: 16,
            hash: 0xa6356847d26a5a6d,
            population: 0x31f62663f96ba7bd,
        },
    ];
}
