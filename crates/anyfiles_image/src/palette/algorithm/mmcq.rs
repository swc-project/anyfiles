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

use super::exact::KeyMap;
use super::oklch::{js_round, oklch_to_srgb, srgb_to_oklch};
use super::{BuildInput, MmcqColorSpace, MmcqVariant};
use crate::error::ImageError;
use crate::palette::color::{Color, PaletteColor};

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
    if input.images.iter().all(|image| image.pixels.is_empty()) {
        return Ok(Vec::new());
    }
    // `colors` is at most 256, so the cast is exact.
    let max_colors = colors as usize;

    if variant == MmcqVariant::Colorthief
        && let Some(palette) = distinct_colors(input.images, max_colors)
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
fn distinct_colors(
    images: &[crate::palette::sample::Sample],
    max_colors: usize,
) -> Option<Vec<PaletteColor>> {
    let mut index: KeyMap<u32, u32> = KeyMap::default();
    index.reserve(max_colors + 1);
    let mut palette: Vec<PaletteColor> = Vec::with_capacity(max_colors);
    let mut last: Option<(u32, usize)> = None;
    for image in images {
        for pixel in &image.pixels {
            let key = u32::from_be_bytes([0, pixel.r, pixel.g, pixel.b]);
            let slot = match last {
                Some((last_key, slot)) if last_key == key => slot,
                _ => match index.get(&key) {
                    Some(&slot) => slot as usize,
                    None => {
                        if palette.len() == max_colors {
                            return None;
                        }
                        index.insert(key, u32::try_from(palette.len()).ok()?);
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

    fn pop(&mut self) -> Option<VBox> {
        if !self.sorted {
            let order = self.order;
            self.contents.sort_by(|a, b| match order {
                Order::Count => a.count.cmp(&b.count),
                Order::CountVolume => (i128::from(a.count) * i128::from(a.volume))
                    .cmp(&(i128::from(b.count) * i128::from(b.volume))),
            });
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
    images: &[crate::palette::sample::Sample],
    oklch: bool,
    max_colors: usize,
    rules: &Rules,
) -> Vec<([i32; 3], u64)> {
    // The histogram and the bounds of the first box, in one pass.
    let mut counts = vec![0_u64; HISTO_SIZE];
    let mut min = [1_000_000_i32; 3];
    let mut max = [0_i32; 3];
    for image in images {
        for &pixel in &image.pixels {
            let values = if oklch {
                oklch_scaled(pixel)
            } else {
                [pixel.r, pixel.g, pixel.b].map(i32::from)
            };
            let cell = values.map(|v| v >> RSHIFT);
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
    cut_boxes(
        &Histogram { counts },
        [min[0], max[0], min[1], max[1], min[2], max[2]],
        max_colors,
        rules,
    )
}

/// The part of [`quantize`] after the histogram. It is not generic, so the
/// RGB and OKLCH pixels share one copy.
#[inline(never)]
fn cut_boxes(
    histo: &Histogram,
    bounds: Dims,
    max_colors: usize,
    rules: &Rules,
) -> Vec<([i32; 3], u64)> {
    let first = VBox::new(bounds, histo);
    let max_colors_f = max_colors as f64;

    let mut pq = PQueue::new(Order::Count);
    pq.push(first);
    let mut pq2 = match rules.iteration {
        Iteration::Quantize { double_count } => {
            quantize_iter(
                &mut pq,
                FRACT_BY_POPULATIONS * max_colors_f,
                histo,
                double_count,
            );
            let mut pq2 = PQueue::new(Order::CountVolume);
            while let Some(vbox) = pq.pop() {
                pq2.push(vbox);
            }
            quantize_iter(&mut pq2, max_colors_f, histo, double_count);
            pq2
        }
        Iteration::Python => {
            python_iter(&mut pq, FRACT_BY_POPULATIONS * max_colors_f, histo);
            let mut pq2 = PQueue::new(Order::CountVolume);
            while let Some(vbox) = pq.pop() {
                pq2.push(vbox);
            }
            let target = max_colors_f - pq2.size() as f64;
            python_iter(&mut pq2, target, histo);
            pq2
        }
        Iteration::Vibrant => {
            vibrant_split(&mut pq, FRACT_BY_POPULATIONS * max_colors_f, histo);
            // `pq2.contents = pq.contents`, not sorted yet.
            let mut pq2 = PQueue {
                contents: std::mem::take(&mut pq.contents),
                sorted: false,
                order: Order::CountVolume,
            };
            let target = max_colors_f - pq2.size() as f64;
            vibrant_split(&mut pq2, target, histo);
            pq2
        }
    };

    let mut boxes = Vec::with_capacity(pq2.size());
    while let Some(vbox) = pq2.pop() {
        boxes.push((vbox.avg(histo, rules.one_cell_corner), vbox.count));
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
pub(crate) mod tests;
