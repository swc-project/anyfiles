//! Modified median cut, as quantize (colorthief) and node-vibrant.
//!
//! Port of these packages, which all derive from quantize.js (Copyright 2008
//! Nick Rabinowitz, MIT), a port of the MMCQ of Leptonica:
//!
//! - quantize 1.4.0 (`@lokesh.dhakar/quantize`) src/quantize.js and
//!   colorthief 3.5.0 src/pipeline.ts and src/quantizers/mmcq.ts (MIT,
//!   Copyright (c) 2015 Lokesh Dhakar): the 'colorthief' variant.
//! - quantize 1.2.0 (git `f572abd`) and 1.3.0 (MIT, Copyright 2008 Nick
//!   Rabinowitz, ported to node.js by Olivier Lesnicki): the
//!   'colorthief-legacy' variant.
//! - colorthief 0.2.1 on PyPI, colorthief.py (BSD, Copyright (c) 2015 by
//!   Shipeng Feng): the 'colorthief-py' variant.
//! - `@vibrant/quantizer-mmcq` 4.0.4 and 3.2 (MIT, Copyright (c) 2015 Jari
//!   Zwarts, Copyright (c) 2015 AKFish): the 'node-vibrant' variant.
//!
//! The variants share the histogram of 5 bits per channel, the boxes, and
//! the cut. They differ in these rules:
//!
//! | Rule | colorthief | colorthief-legacy | colorthief-py | node-vibrant |
//! | --- | --- | --- | --- | --- |
//! | Distinct-color short cut | yes | no | no | no |
//! | Initial box | `else if` min/max | `else if` min/max | min/max | min/max |
//! | One-cell box color | `r1 << 3` | weighted mean | weighted mean | weighted mean |
//! | Iteration | quantize | quantize | colorthief.py | node-vibrant |
//! | Empty second box | kept | kept | kept | dropped |
//!
//! The `else if` min/max of quantize does not update the maximum with a
//! value that updates the minimum, so the first box can leave out pixels or
//! be empty. This port keeps that behavior.

use super::oklch::{js_round, oklch_to_srgb, srgb_to_oklch};
use super::{BuildInput, MmcqColorSpace, MmcqVariant};
use crate::error::ImageError;
use crate::map::U64Map;
use crate::palette::color::{Color, PaletteColor};
use crate::palette::sample::Sample;

/// The significant bits of each channel.
const SIGBITS: i32 = 5;
/// `8 - SIGBITS`.
const RSHIFT: i32 = 8 - SIGBITS;
/// `1 << (3 * SIGBITS)`.
const HISTO_SIZE: usize = 1 << (3 * SIGBITS);
/// The maximum number of iterations of quantize and colorthief.py.
const MAX_ITERATIONS: u32 = 1000;
/// The part of the boxes that the first phase makes.
const FRACT_BY_POPULATIONS: f64 = 0.75;

/// Builds the palette.
pub(crate) fn build(
    input: &BuildInput<'_>,
    variant: MmcqVariant,
    color_space: MmcqColorSpace,
) -> Result<Vec<PaletteColor>, ImageError> {
    let colors = input.colors;
    if !(2..=256).contains(&colors) {
        return Err(ImageError::InvalidArgument {
            message: format!("mmcq needs 2 to 256 colors, not {colors}"),
        });
    }
    if color_space == MmcqColorSpace::Oklch && variant != MmcqVariant::Colorthief {
        return Err(ImageError::InvalidArgument {
            message: format!(
                "the color space 'oklch' needs the variant 'colorthief', not '{}'",
                variant.as_str()
            ),
        });
    }
    let pixels = || input.images.iter().flat_map(|image| image.pixels.iter());
    if pixels().next().is_none() {
        return Ok(Vec::new());
    }
    // `colors` is at most 256, so the cast is exact.
    let max_colors = colors as usize;

    if variant == MmcqVariant::Colorthief
        && let Some(palette) = distinct_colors(pixels(), max_colors)
    {
        return Ok(palette);
    }

    let rules = Rules::of(variant);
    let boxes = quantize(
        input.images,
        color_space == MmcqColorSpace::Oklch,
        max_colors,
        &rules,
    );

    Ok(boxes
        .into_iter()
        .map(|(avg, count)| {
            let color = if color_space == MmcqColorSpace::Oklch {
                // `paletteOklchScaledToRgb` of colorthief 3.5.
                let [ls, cs, hs] = avg.map(f64::from);
                let [r, g, b] =
                    oklch_to_srgb([ls / 255.0, (cs / 255.0) * 0.4, (hs / 255.0) * 360.0]);
                Color::rgb(r, g, b)
            } else {
                // An empty box at the top of an axis gives 256.
                let [r, g, b] = avg.map(|v| v.clamp(0, 255) as u8);
                Color::rgb(r, g, b)
            };
            PaletteColor::new(color, count)
        })
        .collect())
}

/// The short cut of the colorthief 3.5 pipeline and quantize 1.4.0: with
/// `max_colors` or fewer distinct r, g, b values, returns them in the order
/// of first appearance with their counts. Returns `None` when there are more.
fn distinct_colors<'a>(
    pixels: impl Iterator<Item = &'a Color>,
    max_colors: usize,
) -> Option<Vec<PaletteColor>> {
    let mut index = U64Map::with_capacity(max_colors + 1);
    let mut palette: Vec<PaletteColor> = Vec::with_capacity(max_colors);
    let mut last: Option<(u32, usize)> = None;
    for pixel in pixels {
        let key = u32::from_be_bytes([0, pixel.r, pixel.g, pixel.b]);
        let slot = match last {
            Some((last_key, slot)) if last_key == key => slot,
            _ => match index.get(u64::from(key)) {
                Some(slot) => slot as usize,
                None => {
                    if palette.len() == max_colors {
                        return None;
                    }
                    index.insert(u64::from(key), palette.len() as u64);
                    palette.push(PaletteColor::new(pixel.opaque(), 0));
                    palette.len() - 1
                }
            },
        };
        last = Some((key, slot));
        if let Some(color) = palette.get_mut(slot) {
            color.population += 1;
        }
    }
    Some(palette)
}

/// Returns the OKLCH values of a pixel scaled to 0 to 255, as colorthief 3.5
/// `pixelsRgbToOklchScaled`.
fn oklch_scaled(pixel: Color) -> [i32; 3] {
    let [l, c, h] = srgb_to_oklch(pixel.r, pixel.g, pixel.b);
    // The values are from 0 to 255, so the casts are exact.
    [
        js_round(l * 255.0) as i32,
        js_round((c / 0.4) * 255.0) as i32,
        js_round((h / 360.0) * 255.0) as i32,
    ]
}

/// The rules of a variant.
#[derive(Clone, Copy, Debug)]
struct Rules {
    /// The iteration and the order of the boxes.
    iteration: Iteration,
    /// The first box uses the `else if` min/max of quantize.
    else_if_bounds: bool,
    /// A box of one cell gives `r1 << 3`, as quantize 1.4.0.
    one_cell_corner: bool,
}

/// The iteration of a variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Iteration {
    /// quantize. `double_count` counts an empty box twice, as quantize 1.2.0
    /// to 1.4.0 (colorthief 3.5 counts it once; the result is the same).
    Quantize { double_count: bool },
    /// colorthief.py 0.2.1.
    Python,
    /// node-vibrant.
    Vibrant,
}

impl Rules {
    fn of(variant: MmcqVariant) -> Self {
        match variant {
            MmcqVariant::ColorthiefLegacy => Self {
                iteration: Iteration::Quantize { double_count: true },
                else_if_bounds: true,
                one_cell_corner: false,
            },
            MmcqVariant::ColorthiefPy => Self {
                iteration: Iteration::Python,
                else_if_bounds: false,
                one_cell_corner: false,
            },
            MmcqVariant::NodeVibrant => Self {
                iteration: Iteration::Vibrant,
                else_if_bounds: false,
                one_cell_corner: false,
            },
            MmcqVariant::Colorthief => Self {
                iteration: Iteration::Quantize {
                    double_count: false,
                },
                else_if_bounds: true,
                one_cell_corner: true,
            },
        }
    }
}

/// The histogram of the cells.
struct Histogram {
    counts: Vec<u64>,
}

impl Histogram {
    /// Returns the count of a cell, or 0 for a cell outside the histogram.
    fn get(&self, r: i32, g: i32, b: i32) -> u64 {
        if !(0..32).contains(&r) || !(0..32).contains(&g) || !(0..32).contains(&b) {
            return 0;
        }
        // The checks above keep the index below `HISTO_SIZE`.
        let index = ((r << (2 * SIGBITS)) + (g << SIGBITS) + b) as usize;
        self.counts.get(index).copied().unwrap_or(0)
    }
}

/// A box of cells: `[r1, r2, g1, g2, b1, b2]`, all inclusive.
type Dims = [i32; 6];

/// A box with its count and volume.
#[derive(Clone, Copy, Debug)]
struct VBox {
    dims: Dims,
    count: u64,
    volume: i64,
}

impl VBox {
    fn new(dims: Dims, histo: &Histogram) -> Self {
        let [r1, r2, g1, g2, b1, b2] = dims;
        let mut count = 0;
        for r in r1..=r2 {
            for g in g1..=g2 {
                for b in b1..=b2 {
                    count += histo.get(r, g, b);
                }
            }
        }
        // The dimensions are from 0 to 32, so the product cannot overflow.
        let volume = i64::from(r2 - r1 + 1) * i64::from(g2 - g1 + 1) * i64::from(b2 - b1 + 1);
        Self {
            dims,
            count,
            volume,
        }
    }

    /// The color of the box: the mean of the cell centers weighted by count,
    /// truncated, or the center of an empty box.
    fn avg(&self, histo: &Histogram, one_cell_corner: bool) -> [i32; 3] {
        let [r1, r2, g1, g2, b1, b2] = self.dims;
        let mult = 1 << RSHIFT;
        if one_cell_corner && r1 == r2 && g1 == g2 && b1 == b2 {
            return [r1 << RSHIFT, g1 << RSHIFT, b1 << RSHIFT];
        }
        let mut ntot = 0;
        let mut rsum = 0.0;
        let mut gsum = 0.0;
        let mut bsum = 0.0;
        let multf = f64::from(mult);
        for r in r1..=r2 {
            for g in g1..=g2 {
                for b in b1..=b2 {
                    let h = histo.get(r, g, b);
                    // Adding 0 changes no sum.
                    if h == 0 {
                        continue;
                    }
                    ntot += h;
                    let hval = h as f64;
                    rsum += hval * (f64::from(r) + 0.5) * multf;
                    gsum += hval * (f64::from(g) + 0.5) * multf;
                    bsum += hval * (f64::from(b) + 0.5) * multf;
                }
            }
        }
        if ntot > 0 {
            let ntot = ntot as f64;
            // `~~` truncates; the means are from 4 to 252.
            [
                (rsum / ntot) as i32,
                (gsum / ntot) as i32,
                (bsum / ntot) as i32,
            ]
        } else {
            // `~~(mult * (r1 + r2 + 1) / 2)`: `mult` is even, so the division
            // is exact.
            [
                mult * (r1 + r2 + 1) / 2,
                mult * (g1 + g2 + 1) / 2,
                mult * (b1 + b2 + 1) / 2,
            ]
        }
    }
}

/// The result of a cut.
enum Cut {
    /// The box has no pixel (quantize and colorthief.py return nothing,
    /// node-vibrant `[]`).
    None,
    /// The box has one pixel: a copy of it.
    One(VBox),
    /// The two halves. The second can be empty.
    Two(VBox, VBox),
}

/// Cuts a box at the median of its longest axis, as `medianCutApply` of
/// quantize, `median_cut_apply` of colorthief.py, and `VBox.split` of
/// node-vibrant. The three give the same halves.
fn median_cut(histo: &Histogram, vbox: &VBox) -> Cut {
    if vbox.count == 0 {
        return Cut::None;
    }
    if vbox.count == 1 {
        return Cut::One(*vbox);
    }
    let [r1, r2, g1, g2, b1, b2] = vbox.dims;
    let rw = r2 - r1 + 1;
    let gw = g2 - g1 + 1;
    let bw = b2 - b1 + 1;
    let maxw = rw.max(gw).max(bw);
    // The axis, as the index of its first dimension in `Dims`.
    let axis = if maxw == rw {
        0
    } else if maxw == gw {
        2
    } else {
        4
    };
    let (dim1, dim2) = (vbox.dims[axis], vbox.dims[axis + 1]);

    // The partial sums along the axis. A box with pixels lies in the
    // histogram, so its cells are from 0 to 31.
    let mut partial = [0_u64; 32];
    let mut total = 0;
    for i in dim1..=dim2 {
        let mut sum = 0;
        let (a1, a2, c1, c2) = match axis {
            0 => (g1, g2, b1, b2),
            2 => (r1, r2, b1, b2),
            _ => (r1, r2, g1, g2),
        };
        for j in a1..=a2 {
            for k in c1..=c2 {
                sum += match axis {
                    0 => histo.get(i, j, k),
                    2 => histo.get(j, i, k),
                    _ => histo.get(j, k, i),
                };
            }
        }
        total += sum;
        if let Some(slot) = usize::try_from(i).ok().and_then(|i| partial.get_mut(i)) {
            *slot = total;
        }
    }
    // `partialsum[d]`, which is `undefined` (falsy) outside `dim1..=dim2`.
    let partialsum = |d: i32| -> u64 {
        if d < dim1 || d > dim2 {
            return 0;
        }
        usize::try_from(d)
            .ok()
            .and_then(|d| partial.get(d))
            .copied()
            .unwrap_or(0)
    };

    // The first cell where the partial sum is more than half of the total.
    // `2 * p > total` is `p > total / 2` for integers.
    let Some(i) = (dim1..=dim2).find(|&i| partialsum(i).saturating_mul(2) > total) else {
        return Cut::None;
    };
    let left = i - dim1;
    let right = dim2 - i;
    let mut d2 = if left <= right {
        // node-vibrant also takes `Math.max(0, d2)`; the loop below gives
        // the same value.
        (dim2 - 1).min((f64::from(i) + f64::from(right) / 2.0) as i32)
    } else {
        dim1.max((f64::from(i - 1) - f64::from(left) / 2.0) as i32)
    };
    // Avoid empty boxes. `partialsum(dim2)` is the total, which is not 0.
    while d2 < dim2 && partialsum(d2) == 0 {
        d2 += 1;
    }
    let mut count2 = total - partialsum(d2);
    while count2 == 0 && partialsum(d2 - 1) != 0 {
        d2 -= 1;
        count2 = total - partialsum(d2);
    }

    let mut dims1 = vbox.dims;
    let mut dims2 = vbox.dims;
    dims1[axis + 1] = d2;
    dims2[axis] = d2 + 1;
    Cut::Two(VBox::new(dims1, histo), VBox::new(dims2, histo))
}

/// The order of a priority queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    /// By count.
    Count,
    /// By count times volume.
    CountVolume,
}

/// The lazily sorted priority queue of quantize, colorthief.py, and
/// node-vibrant: a stable ascending sort before a pop after a push, and a pop
/// from the end.
struct PQueue {
    contents: Vec<VBox>,
    sorted: bool,
    order: Order,
}

impl PQueue {
    fn new(order: Order) -> Self {
        Self {
            contents: Vec::new(),
            sorted: false,
            order,
        }
    }

    fn push(&mut self, vbox: VBox) {
        self.contents.push(vbox);
        self.sorted = false;
    }

    fn key(&self, vbox: &VBox) -> i128 {
        match self.order {
            Order::Count => i128::from(vbox.count),
            Order::CountVolume => i128::from(vbox.count) * i128::from(vbox.volume),
        }
    }

    fn pop(&mut self) -> Option<VBox> {
        if !self.sorted {
            // `PQueue` holds at most 256 boxes and is nearly sorted between
            // pops, so a stable insertion sort is both fast and tiny.
            for i in 1..self.contents.len() {
                let item = self.contents[i];
                let item_key = self.key(&item);
                let mut j = i;
                while j > 0 && self.key(&self.contents[j - 1]) > item_key {
                    self.contents[j] = self.contents[j - 1];
                    j -= 1;
                }
                self.contents[j] = item;
            }
            self.sorted = true;
        }
        self.contents.pop()
    }

    fn size(&self) -> usize {
        self.contents.len()
    }
}

/// Runs MMCQ on the pixels. Returns the color and the count of each box, in
/// the order of the variant.
fn quantize(
    images: &[Sample],
    oklch: bool,
    max_colors: usize,
    rules: &Rules,
) -> Vec<([i32; 3], u64)> {
    // The histogram and the bounds of the first box, in one pass.
    let mut counts = vec![0_u64; HISTO_SIZE];
    let mut min = [1_000_000_i32; 3];
    let mut max = [0_i32; 3];
    for image in images {
        for &raw in &image.pixels {
            let pixel = if oklch {
                oklch_scaled(raw)
            } else {
                [raw.r, raw.g, raw.b].map(i32::from)
            };
            let cell = pixel.map(|v| v >> RSHIFT);
            let index = (cell[0] << (2 * SIGBITS)) + (cell[1] << SIGBITS) + cell[2];
            if let Some(count) = usize::try_from(index).ok().and_then(|i| counts.get_mut(i)) {
                *count += 1;
            }
            for axis in 0..3 {
                let v = cell[axis];
                if rules.else_if_bounds {
                    if v < min[axis] {
                        min[axis] = v;
                    } else if v > max[axis] {
                        max[axis] = v;
                    }
                } else {
                    min[axis] = min[axis].min(v);
                    max[axis] = max[axis].max(v);
                }
            }
        }
    }
    let histo = Histogram { counts };
    let first = VBox::new([min[0], max[0], min[1], max[1], min[2], max[2]], &histo);
    let max_colors_f = max_colors as f64;

    let mut pq = PQueue::new(Order::Count);
    pq.push(first);
    let mut pq2 = match rules.iteration {
        Iteration::Quantize { double_count } => {
            quantize_iter(
                &mut pq,
                FRACT_BY_POPULATIONS * max_colors_f,
                &histo,
                double_count,
            );
            let mut pq2 = PQueue::new(Order::CountVolume);
            while let Some(vbox) = pq.pop() {
                pq2.push(vbox);
            }
            quantize_iter(&mut pq2, max_colors_f, &histo, double_count);
            pq2
        }
        Iteration::Python => {
            python_iter(&mut pq, FRACT_BY_POPULATIONS * max_colors_f, &histo);
            let mut pq2 = PQueue::new(Order::CountVolume);
            while let Some(vbox) = pq.pop() {
                pq2.push(vbox);
            }
            let target = max_colors_f - pq2.size() as f64;
            python_iter(&mut pq2, target, &histo);
            pq2
        }
        Iteration::Vibrant => {
            vibrant_split(&mut pq, FRACT_BY_POPULATIONS * max_colors_f, &histo);
            // `pq2.contents = pq.contents`, not sorted yet.
            let mut pq2 = PQueue {
                contents: std::mem::take(&mut pq.contents),
                sorted: false,
                order: Order::CountVolume,
            };
            let target = max_colors_f - pq2.size() as f64;
            vibrant_split(&mut pq2, target, &histo);
            pq2
        }
    };

    let mut boxes = Vec::with_capacity(pq2.size());
    while let Some(vbox) = pq2.pop() {
        boxes.push((vbox.avg(&histo, rules.one_cell_corner), vbox.count));
    }
    boxes
}

/// The `iter` function of quantize and colorthief 3.5.
fn quantize_iter(pq: &mut PQueue, target: f64, histo: &Histogram, double_count: bool) {
    let mut ncolors = pq.size();
    let mut niters = 0;
    while niters < MAX_ITERATIONS {
        if ncolors as f64 >= target {
            return;
        }
        niters += 1;
        let Some(vbox) = pq.pop() else {
            return;
        };
        if vbox.count == 0 {
            // Put it back.
            pq.push(vbox);
            if double_count {
                niters += 1;
            }
            continue;
        }
        match median_cut(histo, &vbox) {
            Cut::None => return,
            Cut::One(vbox1) => pq.push(vbox1),
            Cut::Two(vbox1, vbox2) => {
                pq.push(vbox1);
                pq.push(vbox2);
                ncolors += 1;
            }
        }
    }
}

/// The `iter_` function of colorthief.py 0.2.1. It counts from 1 in both
/// phases and tests the target after the cut.
fn python_iter(pq: &mut PQueue, target: f64, histo: &Histogram) {
    let mut n_color = 1_u32;
    let mut n_iter = 0;
    while n_iter < MAX_ITERATIONS {
        let Some(vbox) = pq.pop() else {
            return;
        };
        if vbox.count == 0 {
            pq.push(vbox);
            n_iter += 1;
            continue;
        }
        match median_cut(histo, &vbox) {
            // colorthief.py raises an exception, which no input reaches.
            Cut::None => return,
            Cut::One(vbox1) => pq.push(vbox1),
            Cut::Two(vbox1, vbox2) => {
                pq.push(vbox1);
                pq.push(vbox2);
                n_color += 1;
            }
        }
        if f64::from(n_color) >= target {
            return;
        }
        n_iter += 1;
    }
}

/// The `_splitBoxes` function of node-vibrant.
fn vibrant_split(pq: &mut PQueue, target: f64, histo: &Histogram) {
    let mut last_size = pq.size();
    while (pq.size() as f64) < target {
        let Some(vbox) = pq.pop() else {
            break;
        };
        if vbox.count == 0 {
            break;
        }
        match median_cut(histo, &vbox) {
            Cut::None => break,
            Cut::One(vbox1) => pq.push(vbox1),
            Cut::Two(vbox1, vbox2) => {
                pq.push(vbox1);
                if vbox2.count > 0 {
                    pq.push(vbox2);
                }
            }
        }
        // No new box: converged.
        if pq.size() == last_size {
            break;
        }
        last_size = pq.size();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::palette::distance::ColorDistance;
    use crate::palette::sample::Sample;
    use crate::palette::test_support::{Kind, test_image};

    /// The pixels of `createPixelArray` of colorthief 3.5: every `step`-th
    /// pixel without alpha below `min_alpha` and without white above `white`.
    fn samples(image: &Sample, step: usize, min_alpha: u8, white: u8) -> Sample {
        Sample::row(
            image
                .pixels
                .iter()
                .step_by(step)
                .filter(|c| c.a >= min_alpha && !(c.r > white && c.g > white && c.b > white))
                .map(|c| c.opaque())
                .collect(),
        )
    }

    /// The cases of `tests/palette-reference/mmcq.mjs`.
    pub(crate) fn case(name: &str) -> Vec<Sample> {
        let photo = || test_image(1, 97, 61, Kind::Photo);
        let few = || test_image(2, 50, 40, Kind::FewColors);
        let large = || test_image(4, 300, 200, Kind::Photo);
        let row = |pixels: Vec<[u8; 3]>| {
            vec![Sample::row(
                pixels
                    .into_iter()
                    .map(|[r, g, b]| Color::rgb(r, g, b))
                    .collect(),
            )]
        };
        match name {
            "photo-all" => vec![samples(&photo(), 1, 0, 255)],
            "photo-ct" => vec![samples(&photo(), 10, 125, 250)],
            "few-all" => vec![samples(&few(), 1, 0, 255)],
            "few-ct" => vec![samples(&few(), 10, 125, 250)],
            "alpha-ct" => vec![samples(&test_image(3, 64, 64, Kind::Alpha), 1, 125, 250)],
            "large-ct" => vec![samples(&large(), 10, 125, 250)],
            "large-all" => vec![samples(&large(), 1, 0, 255)],
            // Two images, which build one palette together.
            "two-images" => vec![samples(&photo(), 10, 125, 250), samples(&few(), 1, 0, 255)],
            "one-pixel" => row(vec![[10, 200, 30]]),
            "one-color" => row(vec![[255, 0, 128]; 50]),
            "three-colors" => row((0..30)
                .map(|i| [[0, 0, 0], [250, 250, 250], [7, 100, 255]][i % 3])
                .collect()),
            "top-cell" => row((0..40_u32)
                .map(|i| {
                    [
                        if i % 2 == 1 { 255 } else { 248 },
                        (i * 37 % 256) as u8,
                        (i * 91 % 256) as u8,
                    ]
                })
                .collect()),
            _ => unreachable!("{name}"),
        }
    }

    fn algorithm(name: &str) -> (MmcqVariant, MmcqColorSpace) {
        match name {
            "colorthief" => (MmcqVariant::Colorthief, MmcqColorSpace::Rgb),
            "colorthief-oklch" => (MmcqVariant::Colorthief, MmcqColorSpace::Oklch),
            "colorthief-legacy" => (MmcqVariant::ColorthiefLegacy, MmcqColorSpace::Rgb),
            "colorthief-py" => (MmcqVariant::ColorthiefPy, MmcqColorSpace::Rgb),
            "node-vibrant" => (MmcqVariant::NodeVibrant, MmcqColorSpace::Rgb),
            _ => unreachable!("{name}"),
        }
    }

    /// Builds a palette with a variant name of `mmcq.mjs`.
    pub(crate) fn run(images: &[Sample], colors: u32, variant: &str) -> Vec<PaletteColor> {
        let (variant, color_space) = algorithm(variant);
        let input = BuildInput {
            images,
            colors,
            alpha: false,
            distance: ColorDistance::default(),
        };
        build(&input, variant, color_space).unwrap()
    }

    /// FNV-1a of r, g, b, and the population (4 bytes, little endian) of
    /// each color, as `hash` of `mmcq.mjs`.
    fn hash(palette: &[PaletteColor]) -> u32 {
        let mut h = 0x811c_9dc5_u32;
        for color in palette {
            let population = u32::try_from(color.population).unwrap();
            let c = color.color;
            for byte in [c.r, c.g, c.b].into_iter().chain(population.to_le_bytes()) {
                h ^= u32::from(byte);
                h = h.wrapping_mul(0x0100_0193);
            }
        }
        h
    }

    fn rgbp(palette: &[PaletteColor]) -> Vec<[u64; 4]> {
        palette
            .iter()
            .map(|c| {
                let [r, g, b, _] = c.color.to_rgba().map(u64::from);
                [r, g, b, c.population]
            })
            .collect()
    }

    const COLORS: [u32; 6] = [2, 5, 10, 16, 64, 256];

    /// The number of colors and the hash for each of `COLORS`.
    type Results = [(usize, u32); 6];

    /// `(variant, case, [(number of colors, hash)])` for each of `COLORS`,
    /// from `mmcq.mjs` (colorthief 3.5.0, quantize 1.4.0, 1.3.0, and 1.2.0
    /// git, node-vibrant 4.0.4 and 3.2) and `mmcq.py` (colorthief 0.2.1).
    /// A channel of 256 is clamped to 255.
    #[rustfmt::skip]
    const EXPECTED: &[(&str, &str, Results)] = &[
        ("colorthief", "photo-all", [(2, 0xbf98491f), (5, 0xfea4f012), (10, 0xbeaef07c), (16, 0x4512eeae), (64, 0x709b0677), (256, 0x3026b108)]),
        ("colorthief", "photo-ct", [(2, 0xaf1913ff), (5, 0xeac2c57b), (10, 0x7cf9dcb5), (16, 0x4ceeff4b), (64, 0x5cb4adae), (256, 0x4f5d0e43)]),
        ("colorthief", "few-all", [(2, 0x56bbd426), (5, 0xbd49dd7c), (10, 0x692bc751), (12, 0x55330e32), (12, 0x55330e32), (12, 0x55330e32)]),
        ("colorthief", "few-ct", [(2, 0x8e89926e), (5, 0xe8da4d2e), (10, 0xfdfde65a), (12, 0x88f8e20c), (12, 0x88f8e20c), (12, 0x88f8e20c)]),
        ("colorthief", "alpha-ct", [(2, 0x38078e1f), (5, 0x5795886f), (10, 0x81801cf3), (16, 0xcb560487), (64, 0x47046ae8), (256, 0xe627e8e7)]),
        ("colorthief", "large-ct", [(2, 0xbed5c32a), (5, 0xd9763e6c), (10, 0x59649bf7), (16, 0x805d71bd), (64, 0x18670026), (256, 0x7accac0d)]),
        ("colorthief", "large-all", [(2, 0x6b465eec), (5, 0x26899910), (10, 0x9efe38a3), (16, 0x403617aa), (64, 0xbee1b054), (256, 0x6bfbfc21)]),
        ("colorthief", "two-images", [(2, 0x1b742bd3), (5, 0xe7aa7594), (10, 0xc4eae488), (16, 0xc630ea3d), (64, 0x103b8370), (256, 0x18202f0c)]),
        ("colorthief", "one-pixel", [(1, 0x6b78b3e2), (1, 0x6b78b3e2), (1, 0x6b78b3e2), (1, 0x6b78b3e2), (1, 0x6b78b3e2), (1, 0x6b78b3e2)]),
        ("colorthief", "one-color", [(1, 0xdf88cd0c), (1, 0xdf88cd0c), (1, 0xdf88cd0c), (1, 0xdf88cd0c), (1, 0xdf88cd0c), (1, 0xdf88cd0c)]),
        ("colorthief", "three-colors", [(2, 0x3e89925f), (3, 0xde1d0dbb), (3, 0xde1d0dbb), (3, 0xde1d0dbb), (3, 0xde1d0dbb), (3, 0xde1d0dbb)]),
        ("colorthief", "top-cell", [(2, 0x0abd9c90), (5, 0xd10b0982), (10, 0x1fa69288), (16, 0x14d0a129), (40, 0xa9d23015), (40, 0xa9d23015)]),
        ("colorthief-oklch", "photo-all", [(2, 0x9324b0eb), (5, 0xdd6defd7), (10, 0x9046015a), (16, 0x44150604), (64, 0x89215077), (256, 0xa8c79ab5)]),
        ("colorthief-oklch", "photo-ct", [(2, 0xe04e887d), (5, 0x1a1138d6), (10, 0xb5c420be), (16, 0x5e6dc4e4), (64, 0x3e4d4b6b), (256, 0xb5f306bd)]),
        ("colorthief-oklch", "few-all", [(2, 0x9ffa79a6), (5, 0xee282f12), (10, 0xab9fefa9), (12, 0x55330e32), (12, 0x55330e32), (12, 0x55330e32)]),
        ("colorthief-oklch", "few-ct", [(2, 0x7898b476), (5, 0x4a219be0), (10, 0xdaad5b22), (12, 0x88f8e20c), (12, 0x88f8e20c), (12, 0x88f8e20c)]),
        ("colorthief-oklch", "alpha-ct", [(2, 0xc42b3075), (5, 0x99af9343), (10, 0xd0f33215), (16, 0x1931f89d), (64, 0xad19ad40), (256, 0xa3e5d7c0)]),
        ("colorthief-oklch", "large-ct", [(2, 0xeaa9059b), (5, 0xc37547a6), (10, 0xf7ef7dc5), (16, 0x9b0c3e3d), (64, 0x49539966), (256, 0x492ff6ec)]),
        ("colorthief-oklch", "large-all", [(2, 0xe383af60), (5, 0x4dce563c), (10, 0x9871e8e4), (16, 0xe5cc821a), (64, 0xc683cbf4), (256, 0xbe3bd528)]),
        ("colorthief-oklch", "two-images", [(2, 0x90923fe4), (5, 0xb9089b72), (10, 0x9c84db06), (16, 0x6bd600db), (64, 0xb4164ff5), (256, 0xa2bf2e75)]),
        ("colorthief-oklch", "one-pixel", [(1, 0x6b78b3e2), (1, 0x6b78b3e2), (1, 0x6b78b3e2), (1, 0x6b78b3e2), (1, 0x6b78b3e2), (1, 0x6b78b3e2)]),
        ("colorthief-oklch", "one-color", [(1, 0xdf88cd0c), (1, 0xdf88cd0c), (1, 0xdf88cd0c), (1, 0xdf88cd0c), (1, 0xdf88cd0c), (1, 0xdf88cd0c)]),
        ("colorthief-oklch", "three-colors", [(2, 0xf65c5798), (3, 0xde1d0dbb), (3, 0xde1d0dbb), (3, 0xde1d0dbb), (3, 0xde1d0dbb), (3, 0xde1d0dbb)]),
        ("colorthief-oklch", "top-cell", [(2, 0xdc708997), (5, 0xe220c235), (10, 0x4587eeb8), (16, 0xf8c5b6b1), (40, 0xa9d23015), (40, 0xa9d23015)]),
        ("colorthief-legacy", "photo-all", [(2, 0xbf98491f), (5, 0xfea4f012), (10, 0xbeaef07c), (16, 0x4512eeae), (64, 0x709b0677), (256, 0x1f37ce70)]),
        ("colorthief-legacy", "photo-ct", [(2, 0xaf1913ff), (5, 0xeac2c57b), (10, 0x7cf9dcb5), (16, 0x4ceeff4b), (64, 0x5cb4adae), (256, 0x4f5d0e43)]),
        ("colorthief-legacy", "few-all", [(2, 0x56bbd426), (5, 0xbd49dd7c), (10, 0x692bc751), (16, 0xa7c540d1), (64, 0x81316fe9), (256, 0x6e3419a9)]),
        ("colorthief-legacy", "few-ct", [(2, 0x8e89926e), (5, 0xe8da4d2e), (10, 0xfdfde65a), (16, 0xdb8d0899), (64, 0x2103a55d), (256, 0x58a7f49d)]),
        ("colorthief-legacy", "alpha-ct", [(2, 0x38078e1f), (5, 0x5795886f), (10, 0x81801cf3), (16, 0xcb560487), (64, 0x47046ae8), (256, 0xe627e8e7)]),
        ("colorthief-legacy", "large-ct", [(2, 0xbed5c32a), (5, 0xd9763e6c), (10, 0x59649bf7), (16, 0x805d71bd), (64, 0x18670026), (256, 0x906a53f5)]),
        ("colorthief-legacy", "large-all", [(2, 0x6b465eec), (5, 0x26899910), (10, 0x9efe38a3), (16, 0x403617aa), (64, 0xbee1b054), (256, 0x6bfbfc21)]),
        ("colorthief-legacy", "two-images", [(2, 0x1b742bd3), (5, 0xe7aa7594), (10, 0xc4eae488), (16, 0xc630ea3d), (64, 0x103b8370), (256, 0x18202f0c)]),
        ("colorthief-legacy", "one-pixel", [(1, 0xc0b89f17), (1, 0xc0b89f17), (1, 0xc0b89f17), (1, 0xc0b89f17), (1, 0xc0b89f17), (1, 0xc0b89f17)]),
        ("colorthief-legacy", "one-color", [(2, 0x127f04e2), (5, 0x2fc578bd), (10, 0xe3b7b47a), (16, 0x34d8f3ac), (64, 0x0814e6bc), (256, 0xc9e51efc)]),
        ("colorthief-legacy", "three-colors", [(2, 0x3e89925f), (5, 0xeff29479), (10, 0x874e1038), (16, 0x90166afe), (64, 0xda15f396), (256, 0xa4df87b6)]),
        ("colorthief-legacy", "top-cell", [(2, 0x0abd9c90), (5, 0xd10b0982), (10, 0x1fa69288), (16, 0x14d0a129), (64, 0xd2644189), (256, 0x3eec3689)]),
        ("colorthief-py", "photo-all", [(3, 0x13b66fcb), (5, 0xfea4f012), (9, 0xda4f49e6), (15, 0x0dfc3838), (63, 0x3b1c8d20), (255, 0xbefb6aa8)]),
        ("colorthief-py", "photo-ct", [(3, 0xdada4b3f), (5, 0xeac2c57b), (9, 0x340f5165), (15, 0x6c0f37e6), (63, 0xfcfc5078), (255, 0x5d205da1)]),
        ("colorthief-py", "few-all", [(3, 0x40a5057d), (5, 0xbd49dd7c), (9, 0x7e9363b7), (15, 0x0a61ac4f), (63, 0x25ade61f), (255, 0x46dd0f5f)]),
        ("colorthief-py", "few-ct", [(3, 0xdb673119), (5, 0xe8da4d2e), (9, 0x922ccad0), (15, 0x35465c87), (63, 0x41f72b1b), (255, 0x46ff5fdb)]),
        ("colorthief-py", "alpha-ct", [(3, 0x23c05b8a), (5, 0x5795886f), (9, 0x8825a69f), (15, 0x38c93ae1), (63, 0xc79306bf), (255, 0xcda2270e)]),
        ("colorthief-py", "large-ct", [(3, 0x130c3abb), (5, 0xd9763e6c), (9, 0xfb406d2b), (15, 0x4ce975ab), (63, 0x05d28dde), (255, 0x42a0a4a0)]),
        ("colorthief-py", "large-all", [(3, 0x758d6b56), (5, 0x26899910), (9, 0xcf8dfdf9), (15, 0xfe04e0e1), (63, 0x8a59105d), (255, 0x33455a6b)]),
        ("colorthief-py", "two-images", [(3, 0xf083e6b6), (5, 0xe7aa7594), (9, 0x067cef75), (15, 0x6a49fa24), (63, 0xf5a9298e), (255, 0x314bff84)]),
        ("colorthief-py", "one-pixel", [(1, 0x708b6a9a), (1, 0x708b6a9a), (1, 0x708b6a9a), (1, 0x708b6a9a), (1, 0x708b6a9a), (1, 0x708b6a9a)]),
        ("colorthief-py", "one-color", [(3, 0xdf45d217), (5, 0x2fc578bd), (9, 0xb96b4901), (15, 0x288a4133), (63, 0x196a8d03), (255, 0x793f1b43)]),
        ("colorthief-py", "three-colors", [(3, 0xb489a511), (5, 0xeff29479), (9, 0xf75881f5), (15, 0xe2d2d643), (63, 0xd94a803b), (255, 0x51e9a4bb)]),
        ("colorthief-py", "top-cell", [(3, 0xcd01d8f8), (5, 0xd10b0982), (9, 0xca19dd58), (15, 0x70abb00c), (63, 0x38198d47), (255, 0xafd2ac47)]),
        ("node-vibrant", "photo-all", [(2, 0xbf98491f), (4, 0x72482f6c), (8, 0x12eb32d8), (12, 0x620929ae), (48, 0x41c875f8), (69, 0xf2e961e5)]),
        ("node-vibrant", "photo-ct", [(2, 0xaf1913ff), (4, 0x7540a566), (8, 0xbbb03e22), (12, 0xefbd4e34), (48, 0xcaf8f989), (52, 0xa47ee9f0)]),
        ("node-vibrant", "few-all", [(2, 0x56bbd426), (4, 0x1fcb8298), (8, 0x8b9cbcde), (12, 0x5a596a45), (12, 0xc0618365), (12, 0xc0618365)]),
        ("node-vibrant", "few-ct", [(2, 0x8e89926e), (4, 0x62b32333), (8, 0x114ed3ef), (12, 0x93648acd), (12, 0xb633f89d), (12, 0xb633f89d)]),
        ("node-vibrant", "alpha-ct", [(2, 0x38078e1f), (4, 0xb19089ba), (8, 0x20d05be7), (12, 0x98d07ef2), (36, 0x9ea4222a), (69, 0xae0cc4ab)]),
        ("node-vibrant", "large-ct", [(2, 0xbed5c32a), (4, 0xdd195126), (8, 0x1ff17ec0), (12, 0xf239872a), (48, 0xb2f7b8c4), (149, 0xe844d5e2)]),
        ("node-vibrant", "large-all", [(2, 0x6b465eec), (4, 0x7ec942a3), (8, 0x84c53fb3), (12, 0xfc4abc9a), (48, 0xec45ae5e), (152, 0x5a2d0ce1)]),
        ("node-vibrant", "two-images", [(2, 0x1b742bd3), (4, 0x2e03dfe3), (8, 0x0af4e255), (12, 0xf74c9c89), (48, 0xa34d14cf), (53, 0xa1d3b752)]),
        ("node-vibrant", "one-pixel", [(1, 0x708b6a9a), (1, 0x708b6a9a), (1, 0x708b6a9a), (1, 0x708b6a9a), (1, 0x708b6a9a), (1, 0x708b6a9a)]),
        ("node-vibrant", "one-color", [(1, 0x9285d749), (1, 0x9285d749), (1, 0x9285d749), (1, 0x9285d749), (1, 0x9285d749), (1, 0x9285d749)]),
        ("node-vibrant", "three-colors", [(2, 0x3e89925f), (3, 0xb489a511), (3, 0xb489a511), (3, 0xb489a511), (3, 0xb489a511), (3, 0xb489a511)]),
        ("node-vibrant", "top-cell", [(2, 0x0abd9c90), (4, 0x017911d0), (8, 0xc931ae42), (12, 0x724cebbd), (28, 0x9aef801b), (28, 0x9aef801b)]),
    ];

    #[test]
    fn matches_the_reference_packages() {
        let mut failures = Vec::new();
        for (variant, name, expected) in EXPECTED {
            let images = case(name);
            for (colors, (len, hash_value)) in COLORS.iter().zip(expected) {
                let palette = run(&images, *colors, variant);
                if palette.len() != *len || hash(&palette) != *hash_value {
                    failures.push(format!(
                        "{variant} {name} {colors}: {} colors, {:#010x}",
                        palette.len(),
                        hash(&palette)
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn photo_with_five_colors() {
        let images = case("photo-ct");
        let expected: [(&str, &[[u64; 4]]); 5] = [
            (
                "colorthief",
                &[
                    [187, 73, 125, 213],
                    [34, 127, 72, 154],
                    [163, 221, 191, 90],
                    [197, 77, 224, 57],
                    [86, 107, 90, 78],
                ],
            ),
            (
                "colorthief-oklch",
                &[
                    [98, 175, 125, 248],
                    [179, 86, 153, 207],
                    [44, 43, 10, 40],
                    [238, 49, 34, 41],
                    [187, 95, 103, 56],
                ],
            ),
            (
                "colorthief-legacy",
                &[
                    [187, 73, 125, 213],
                    [34, 127, 72, 154],
                    [163, 221, 191, 90],
                    [197, 77, 224, 57],
                    [86, 107, 90, 78],
                ],
            ),
            (
                "colorthief-py",
                &[
                    [187, 73, 125, 213],
                    [34, 127, 72, 154],
                    [163, 221, 191, 90],
                    [197, 77, 224, 57],
                    [86, 107, 90, 78],
                ],
            ),
            (
                "node-vibrant",
                &[
                    [160, 82, 116, 291],
                    [34, 127, 72, 154],
                    [163, 221, 191, 90],
                    [197, 77, 224, 57],
                ],
            ),
        ];
        for (variant, palette) in expected {
            assert_eq!(rgbp(&run(&images, 5, variant)), palette, "{variant}");
        }
    }

    #[test]
    fn few_colors_keep_the_first_seen_order() {
        // With `colors` or fewer distinct colors, 'colorthief' returns them
        // with their counts; the other variants quantize.
        let images = case("three-colors");
        assert_eq!(
            rgbp(&run(&images, 3, "colorthief")),
            [[0, 0, 0, 10], [250, 250, 250, 10], [7, 100, 255, 10]]
        );
        assert_eq!(
            rgbp(&run(&images, 3, "colorthief-oklch")),
            [[0, 0, 0, 10], [250, 250, 250, 10], [7, 100, 255, 10]]
        );
        assert_eq!(
            rgbp(&run(&case("one-pixel"), 2, "colorthief")),
            [[10, 200, 30, 1]]
        );
    }

    #[test]
    fn one_cell_boxes() {
        // quantize 1.4.0 gives the corner of a one-cell box, and 1.2.0 and
        // 1.3.0 its center. The empty box after the cut of the top cell has
        // r = 256, which is clamped.
        let images = case("one-color");
        assert_eq!(
            rgbp(&run(&images, 2, "colorthief-legacy")),
            [[252, 4, 132, 50], [255, 4, 132, 0]]
        );
        assert_eq!(rgbp(&run(&images, 2, "colorthief")), [[255, 0, 128, 50]]);
    }

    #[test]
    fn empty_input_gives_no_color() {
        for variant in [
            "colorthief",
            "colorthief-oklch",
            "colorthief-legacy",
            "colorthief-py",
            "node-vibrant",
        ] {
            assert!(run(&[], 5, variant).is_empty());
            assert!(run(&[Sample::default()], 5, variant).is_empty());
        }
    }

    #[test]
    fn rejects_options_that_do_not_apply() {
        let images = case("one-pixel");
        let input = |colors| BuildInput {
            images: &images,
            colors,
            alpha: false,
            distance: ColorDistance::default(),
        };
        assert!(build(&input(1), MmcqVariant::Colorthief, MmcqColorSpace::Rgb).is_err());
        assert!(build(&input(257), MmcqVariant::Colorthief, MmcqColorSpace::Rgb).is_err());
        assert!(build(&input(5), MmcqVariant::NodeVibrant, MmcqColorSpace::Oklch).is_err());
    }

    /// Prints the time of each variant on a 1-megapixel image. Run it with
    /// `cargo test --release -p anyfiles_image --lib mmcq::tests::timing -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing"]
    fn timing() {
        let images = [test_image(5, 1000, 1000, Kind::Photo)];
        for variant in [
            "colorthief",
            "colorthief-oklch",
            "colorthief-legacy",
            "colorthief-py",
            "node-vibrant",
        ] {
            for colors in [10, 256] {
                let start = std::time::Instant::now();
                let palette = run(&images, colors, variant);
                println!(
                    "{variant} {colors}: {} colors in {:?}",
                    palette.len(),
                    start.elapsed()
                );
            }
        }
    }
}
