//! Palette and swatch extraction (`extract_palette` and `extract_swatches`).

use crate::error::ImageError;
use crate::palette::algorithm::exact::sort_by_population as sort_palette_by_population;
use crate::palette::algorithm::{self, BuildInput, PaletteAlgorithm, pillow};
use crate::palette::color::{Color, PaletteColor};
use crate::palette::sample::{Filters, Sample, select};
use crate::palette::swatch::{SwatchGenerator, SwatchSource, Swatches, select_swatches};

use super::options::{Fallback, PaletteImage, PaletteOptions, PaletteSort, Preset, SwatchOptions};
use super::resolve::{
    Function, ImageSamples, Resolved, decode_options, load_all, opaque_samples, resolve,
    sample_images,
};

/// Builds the palette of `samples` with the fixed colors and k-means.
pub(super) fn build_palette(
    options: &Resolved,
    samples: Vec<Sample>,
) -> Result<Vec<PaletteColor>, ImageError> {
    let mut samples = samples;
    opaque_samples(&mut samples, options.alpha);
    // The fixed colors count the samples that are equal to them, and these
    // samples are removed.
    let fixed = &options.fixed_colors;
    let mut fixed_population = vec![0u64; fixed.len()];
    if !fixed.is_empty() {
        for sample in &mut samples {
            let before = sample.pixels.len();
            sample
                .pixels
                .retain(|pixel| match fixed.iter().position(|f| f == pixel) {
                    Some(index) => {
                        fixed_population[index] += 1;
                        false
                    }
                    None => true,
                });
            if sample.pixels.len() != before {
                *sample = Sample::row(std::mem::take(&mut sample.pixels));
            }
        }
    }
    let total: usize = samples.iter().map(|sample| sample.pixels.len()).sum();
    let wanted = options.colors - u32::try_from(fixed.len()).unwrap_or(u32::MAX);
    let mut built = if total == 0 || wanted == 0 {
        Vec::new()
    } else {
        let input = BuildInput {
            images: &samples,
            colors: wanted,
            alpha: options.alpha,
            distance: options.distance,
        };
        match options.algorithm {
            PaletteAlgorithm::MedianCut if options.kmeans > 0 && fixed.is_empty() => {
                pillow::build_with_kmeans(&input, pillow::Method::MedianCut, options.kmeans)?
            }
            PaletteAlgorithm::MaxCoverage if options.kmeans > 0 && fixed.is_empty() => {
                pillow::build_with_kmeans(&input, pillow::Method::MaxCoverage, options.kmeans)?
            }
            _ => algorithm::build(&options.algorithm, &input)?,
        }
    };
    let mut palette: Vec<PaletteColor> = fixed
        .iter()
        .zip(&fixed_population)
        .map(|(color, population)| PaletteColor::new(*color, *population))
        .collect();
    palette.append(&mut built);
    let generic_kmeans = options.kmeans > 0
        && !matches!(options.algorithm, PaletteAlgorithm::Octree)
        && !(fixed.is_empty()
            && matches!(
                options.algorithm,
                PaletteAlgorithm::MedianCut | PaletteAlgorithm::MaxCoverage
            ));
    if generic_kmeans && !palette.is_empty() {
        let mut colors: Vec<Color> = palette.iter().map(|color| color.color).collect();
        let pixels: Vec<Color> = options
            .fixed_colors
            .iter()
            .zip(&fixed_population)
            .flat_map(|(color, population)| {
                std::iter::repeat_n(*color, usize::try_from(*population).unwrap_or(0))
            })
            .chain(
                samples
                    .iter()
                    .flat_map(|sample| sample.pixels.iter().copied()),
            )
            .collect();
        let populations = pillow::kmeans(&pixels, &mut colors, fixed.len(), options.kmeans);
        palette = colors
            .into_iter()
            .zip(populations)
            .map(|(color, population)| PaletteColor::new(color, population))
            .collect();
    }
    Ok(palette)
}

/// Sorts the colors after the first `fixed` colors by population, largest
/// first, with a stable sort.
pub(super) fn sort_by_population(palette: &mut [PaletteColor], fixed: usize) {
    if let Some(rest) = palette.get_mut(fixed..) {
        sort_palette_by_population(rest);
    }
}

/// The colorthief fallback: the samples without the white filter, then also
/// without the alpha filter, or the average color.
pub(super) fn colorthief_fallback(
    options: &Resolved,
    samples: &[ImageSamples],
) -> Result<Option<Vec<PaletteColor>>, ImageError> {
    let base = Filters::of(&options.sample);
    for filters in [
        Filters {
            white_threshold: 255,
            ..base
        },
        Filters {
            white_threshold: 255,
            min_alpha: 0,
            ..base
        },
    ] {
        let selected: Vec<Sample> = samples
            .iter()
            .map(|sample| select(&sample.prepared, options.sample.step, &filters))
            .collect();
        if selected.iter().any(|sample| !sample.pixels.is_empty()) {
            return build_palette(options, selected).map(Some);
        }
    }
    // The rounded average of r, g, and b of every `step`-th pixel.
    let (mut r, mut g, mut b, mut count) = (0f64, 0f64, 0f64, 0u64);
    for sample in samples {
        for pixel in sample
            .prepared
            .pixels
            .iter()
            .step_by(options.sample.step as usize)
        {
            r += f64::from(pixel.r);
            g += f64::from(pixel.g);
            b += f64::from(pixel.b);
            count += 1;
        }
    }
    if count == 0 {
        return Ok(None);
    }
    let count = count as f64;
    let average = |sum: f64| js_round(sum / count).clamp(0.0, 255.0) as u8;
    let mean = Color::rgb(average(r), average(g), average(b));
    let mut palette = build_palette(options, Vec::new())?;
    if let Some(entry) = palette.iter_mut().find(|entry| entry.color == mean) {
        entry.population = 1;
    } else if palette.len() < options.colors as usize {
        palette.push(PaletteColor::new(mean, 1));
    }
    Ok(Some(palette))
}

/// JavaScript `Math.round`: halves round up.
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// Builds a palette from one image or from several images. Returns an empty
/// palette when no pixel passes the filters (with the fallback 'none').
pub fn extract_palette(
    images: &[PaletteImage<'_>],
    options: &PaletteOptions,
) -> Result<Vec<PaletteColor>, ImageError> {
    let loaded = load_all(images, &decode_options(&options.decode, options.preset))?;
    let resolved = resolve(options, Function::ExtractPalette, &loaded, false)?;
    let samples = sample_images(&loaded, &resolved.sample)?;
    let selected: Vec<Sample> = samples
        .iter()
        .map(|sample| sample.selected.clone())
        .collect();
    let empty = selected.iter().all(|sample| sample.pixels.is_empty());
    let mut palette = if empty && resolved.fallback == Fallback::Colorthief {
        colorthief_fallback(&resolved, &samples)?.unwrap_or_default()
    } else if empty {
        Vec::new()
    } else {
        build_palette(&resolved, selected)?
    };
    let preset_sort = options.preset.and_then(|preset| preset.values().sort);
    if options.sort.or(preset_sort).unwrap_or_default() == PaletteSort::Population {
        sort_by_population(&mut palette, resolved.fixed_colors.len());
    }
    Ok(palette)
}

/// Builds a palette and selects the swatches.
pub fn extract_swatches(
    images: &[PaletteImage<'_>],
    options: &SwatchOptions,
) -> Result<Swatches, ImageError> {
    let mut palette_options = options.palette.clone();
    if palette_options.preset.is_none() {
        match options.generator {
            SwatchGenerator::NodeVibrant(_) => palette_options.preset = Some(Preset::NodeVibrant),
            SwatchGenerator::Colorthief3 => {
                palette_options.preset = Some(Preset::Colorthief3);
                palette_options.colors = palette_options.colors.or(Some(16));
            }
        }
    }
    let palette = extract_palette(images, &palette_options)?;
    let sources: Vec<SwatchSource> = palette
        .iter()
        .map(|color| SwatchSource {
            r: f64::from(color.color.r),
            g: f64::from(color.color.g),
            b: f64::from(color.color.b),
            population: color.population as f64,
        })
        .collect();
    select_swatches(&sources, &options.generator)
}
