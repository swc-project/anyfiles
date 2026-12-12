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

use super::BuildInput;
use super::imageq_sort::{Nearest, distinct_colors, finish, to_int32};
use crate::error::ImageError;
use crate::palette::color::{Color, PaletteColor};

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

/// The eight corners of an inclusion-exclusion sum, `c0 - c1 - c2 + c3 - (c4
/// - c5 - c6 + c7)`, read once for all the moments.
type Corners = [[f64; 6]; 8];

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
    fn face_sums(&self, face: &Face, p: usize) -> [f64; 5] {
        let offset = if face.alpha {
            if p == 0 {
                return [0.0; 5];
            }
            (p - 1) * face.stride
        } else {
            p * face.stride
        };
        let corners: Corners = face
            .corners
            .map(|index| index.map_or([0.0; 6], |index| self.data[index + offset]));
        CUT_MOMENTS.map(|k| {
            let v = |i: usize| corners[i][k];
            v(0) - v(1) - v(2) + v(3) - (v(4) - v(5) - v(6) + v(7))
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
        // image-q `_bottom` is `-c0 + c1 + c2 - c3 - (-c4 + c5 + c6 - c7)` at
        // the minimum of the cut axis. Negation is exact, so it is the
        // negated sum of `face_sums`.
        let low = match direction {
            Direction::Alpha => c.a0,
            Direction::Red => c.r0,
            Direction::Green => c.g0,
            Direction::Blue => c.b0,
        };
        let bottom = self
            .face_sums(&face, low)
            .map(|sum| f64::from(to_int32(-sum)));
        let mut result = 0.0;
        let mut cut = None;
        for position in first..last {
            let top = self.face_sums(&face, position);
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
    let distinct = distinct_colors(input)?;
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
    let nearest = Nearest::new(lookups, input.distance)?;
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
    finish(palette, input)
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
mod tests;
