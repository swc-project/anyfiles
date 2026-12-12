// Port of Pillow 13.0.0 src/libImaging/Quant.c, QuantHash.c, QuantHeap.c, and the `quantize`
// method of src/PIL/Image.py (MIT-CMU, Copyright (c) 1998 Toby J Sargeant, Copyright (c)
// 1997-2011 Secret Labs AB, Copyright (c) 1995-2011 Fredrik Lundh and contributors, Copyright
// (c) 2010 Jeffrey A. Clark and contributors), and of QuantOctree.c (MIT, Copyright (c) 2010
// Oliver Tonnhofer, Omniscale).

//! The quantizers of Pillow 13 `Image.quantize`: median cut, maximum
//! coverage, and fast octree, and its k-means refinement.
//!
//! The results are those of Pillow on Linux, where glibc's `qsort` is a
//! stable merge sort. Pillow sums the channels in 32-bit integers (the
//! boxes of median cut, the mean of maximum coverage, and k-means); this
//! port uses 64-bit integers, so the results differ only when a sum passes
//! 2^32 - 1, which needs more than 16843009 pixels, where Pillow overflows.

mod hash;
mod kmeans;
mod max_coverage;
mod median_cut;
mod octree;

use super::BuildInput;
use super::exact::Distinct;
use crate::error::ImageError;
use crate::palette::color::{Color, PaletteColor};
use crate::palette::sample::Sample;

/// A method of Pillow `Image.quantize`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    /// `Quantize.MEDIANCUT`.
    MedianCut,
    /// `Quantize.MAXCOVERAGE`.
    MaxCoverage,
    /// `Quantize.FASTOCTREE`.
    Octree,
}

/// Builds the palette of the samples of every image, as one list of
/// pixels. The populations are the number of samples that Pillow maps to
/// each color. `input.alpha` applies only to octree.
pub(crate) fn build(
    input: &BuildInput<'_>,
    method: Method,
) -> Result<Vec<PaletteColor>, ImageError> {
    build_with_kmeans(input, method, 0)
}

/// As [`build`], with Pillow's k-means in the same step, as
/// `Image.quantize(colors, method, kmeans)` gives it. For median cut, this
/// differs from [`build`] and then [`kmeans`], because Pillow's k-means
/// starts from the box of each pixel.
pub(crate) fn build_with_kmeans(
    input: &BuildInput<'_>,
    method: Method,
    kmeans: u32,
) -> Result<Vec<PaletteColor>, ImageError> {
    let images: Vec<&[Color]> = input.images.iter().map(|i| i.pixels.as_slice()).collect();
    let (palette, _) = run(&images, method, input.colors, input.alpha, kmeans, false)?;
    Ok(palette)
}

/// Quantizes one image as Pillow `Image.quantize(colors, method, kmeans)`
/// and returns the palette and the index of each pixel, with Pillow's own
/// mapping. `alpha` selects RGBA input (only for octree). The populations
/// count the pixels of the result.
///
/// Median cut returns up to `colors` colors; maximum coverage and octree
/// return `colors` colors, which can repeat. Octree ignores `kmeans`, as
/// Pillow does. An image without pixels gives no colors.
pub(crate) fn quantize(
    image: &Sample,
    method: Method,
    colors: u32,
    alpha: bool,
    kmeans: u32,
) -> Result<(Vec<PaletteColor>, Vec<u8>), ImageError> {
    run(
        &[image.pixels.as_slice()],
        method,
        colors,
        alpha,
        kmeans,
        true,
    )
}

/// Refines `palette` with the k-means of Pillow (`Quant.c` `k_means`): 0
/// does not refine; N repeats until N - 1 or fewer samples change their
/// color. The first `fixed` colors do not move. Returns the population of
/// each color.
///
/// Each sample first goes to the nearest color as Pillow's maximum coverage
/// maps it (`map_image_pixels`). The refinement reads and changes only r, g,
/// and b; the alpha of each palette color stays. A color that loses all its
/// samples becomes black, as in Pillow on x86-64 and ARM64. The result
/// equals Pillow's for the palette of maximum coverage. Pillow's median cut
/// starts from the box of each pixel instead, so use [`quantize`] for its
/// k-means.
pub(crate) fn kmeans(
    samples: &[Color],
    palette: &mut [Color],
    fixed: usize,
    kmeans: u32,
) -> Vec<u64> {
    if palette.is_empty() {
        return Vec::new();
    }
    let distinct = Distinct::rgb(&[samples], false);
    let mut mapping = kmeans::map_from_first(palette, &distinct.colors);
    if kmeans == 0 {
        return kmeans::populations(palette.len(), &mapping, &distinct.counts);
    }
    kmeans::refine(
        &distinct.colors,
        &distinct.counts,
        palette,
        &mut mapping,
        fixed,
        u64::from(kmeans - 1),
    )
}

/// `ImagingQuantize` on the pixels of `images`, one after the other.
/// Returns the palette with populations, and the index of each pixel when
/// `keep_index` is true.
fn run(
    images: &[&[Color]],
    method: Method,
    colors: u32,
    alpha: bool,
    kmeans: u32,
    keep_index: bool,
) -> Result<(Vec<PaletteColor>, Vec<u8>), ImageError> {
    if !(1..=256).contains(&colors) {
        return Err(ImageError::invalid_argument(
            "the Pillow quantizers need from 1 to 256 colors",
        ));
    }
    let pixels = || images.iter().flat_map(|image| image.iter());
    let n_pixels: u64 = images.iter().map(|image| image.len() as u64).sum();
    let Some(&first) = pixels().next() else {
        return Ok((Vec::new(), Vec::new()));
    };

    if method == Method::Octree {
        let mut populations = vec![0_u64; colors as usize];
        let mut indices = Vec::with_capacity(if keep_index { n_pixels as usize } else { 0 });
        // Pillow sets alpha 255 for RGB. For RGBA, it gives each alpha-0
        // pixel the r, g, and b of the first alpha-0 pixel.
        let transparent = pixels().find(|p| p.a == 0).copied();
        let prepared = || {
            pixels().map(move |&p| match (alpha, transparent) {
                (false, _) => p.opaque(),
                (true, Some(t)) if p.a == 0 => Color::new(t.r, t.g, t.b, 0),
                (true, _) => p,
            })
        };
        let palette = octree::octree(prepared, colors, alpha, |index| {
            if let Some(slot) = populations.get_mut(index as usize) {
                *slot += 1;
            }
            if keep_index {
                // The index is below 256: Pillow stores it as `UINT8`.
                indices.push(index as u8);
            }
        });
        let palette = palette
            .into_iter()
            .zip(populations)
            .map(|(color, population)| PaletteColor::new(color, population))
            .collect();
        return Ok((palette, indices));
    }

    // Median cut and maximum coverage read r, g, and b (Pillow mode RGB).
    let distinct = Distinct::rgb(images, keep_index);
    let (mut palette, mut mapping) = match method {
        Method::MedianCut => median_cut::median_cut(&distinct, n_pixels, colors),
        _ => max_coverage::max_coverage(&distinct, first.opaque(), n_pixels, colors),
    };
    let populations = if kmeans > 0 {
        kmeans::refine(
            &distinct.colors,
            &distinct.counts,
            &mut palette,
            &mut mapping,
            0,
            u64::from(kmeans - 1),
        )
    } else {
        kmeans::populations(palette.len(), &mapping, &distinct.counts)
    };
    let indices = distinct
        .of_pixel
        .iter()
        .map(|&d| mapping.get(d as usize).copied().unwrap_or(0) as u8)
        .collect();
    let palette = palette
        .into_iter()
        .zip(populations)
        .map(|(color, population)| PaletteColor::new(color.opaque(), population))
        .collect();
    Ok((palette, indices))
}

#[cfg(test)]
mod tests;
