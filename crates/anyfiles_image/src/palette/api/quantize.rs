//! Palette application and quantization (`apply_palette` and `quantize`).

use crate::error::{Float, ImageError};
use crate::palette::algorithm::exact::{KeyMap, rgba_key, stable_sort_u32};
use crate::palette::algorithm::{PaletteAlgorithm, pillow};
use crate::palette::color::{Color, PaletteColor};
use crate::palette::distance::ColorDistance;
use crate::palette::indexed::IndexedImage;
use crate::palette::quality::{mse, mse_from_quality, quality_from_mse};
use crate::palette::remap::{DitherKernel, DitherOptions, RemapOptions, remap};
use crate::palette::sample::{Region, Sample, posterize_and_clear, validate_posterize};
use crate::raw::{PixelFormat, RawImage};

use super::extract::build_palette;
use super::options::{
    ApplyPaletteOptions, Mapping, PaletteImage, PaletteOutput, PaletteResult, Preset,
    QualityOptions, QuantizeOptions, QuantizeSort,
};
use super::resolve::{
    Function, Resolved, decode_options, load, opaque_samples, resolve, sample_images,
};

fn check_palette(palette: &[Color], output: &PaletteOutput) -> Result<(), ImageError> {
    if palette.is_empty() {
        return Err(ImageError::invalid_argument(
            "palette must have at least one color",
        ));
    }
    if output.needs_indexed() && palette.len() > 256 {
        return Err(ImageError::invalid_argument(format!(
            "palette has {} colors; an indexed output takes at most 256",
            palette.len()
        )));
    }
    Ok(())
}

/// Makes the output of a remapped image. `indices` has one palette index for
/// each pixel.
fn write_output(
    width: u32,
    height: u32,
    palette: &[Color],
    indices: &[u32],
    quality: Option<f64>,
    output: &PaletteOutput,
) -> Result<PaletteResult, ImageError> {
    let mut populations = vec![0u64; palette.len()];
    for index in indices {
        if let Some(population) = populations.get_mut(*index as usize) {
            *population += 1;
        }
    }
    if output.needs_indexed() {
        let colors = palette
            .iter()
            .zip(populations)
            .map(|(color, population)| PaletteColor::new(*color, population))
            .collect();
        let data = indices.iter().map(|index| *index as u8).collect();
        let image = IndexedImage::from_parts(width, height, colors, data, quality);
        return match output {
            PaletteOutput::Encoded(options) => {
                crate::codec::encode_indexed(&image, options).map(PaletteResult::Encoded)
            }
            _ => Ok(PaletteResult::Indexed(image)),
        };
    }
    let mut data = Vec::new();
    data.try_reserve_exact(indices.len() * 4).map_err(|_| {
        ImageError::invalid_image(format!("cannot allocate a {width}x{height} image"))
    })?;
    for index in indices {
        let color = palette.get(*index as usize).copied().unwrap_or_default();
        data.extend_from_slice(&color.to_rgba());
    }
    let image = RawImage::new(width, height, PixelFormat::Rgba8, data)?;
    match output {
        PaletteOutput::Encoded(options) => {
            crate::codec::encode(image.as_ref(), options).map(PaletteResult::Encoded)
        }
        _ => Ok(PaletteResult::Raw(image)),
    }
}

/// Maps each pixel of an image to a color of `palette`, and keeps the order
/// of `palette`.
pub fn apply_palette(
    image: PaletteImage<'_>,
    palette: &[Color],
    options: &ApplyPaletteOptions,
) -> Result<PaletteResult, ImageError> {
    check_palette(palette, &options.output)?;
    let posterize = options.posterize.unwrap_or_default();
    validate_posterize(&posterize)?;
    let (kernel, distance, clear) = options.preset.map_or(
        (DitherKernel::None, ColorDistance::Euclidean, None),
        Preset::remap_defaults,
    );
    let dither = options.dither.unwrap_or(DitherOptions::kernel(kernel));
    let distance = options.distance.unwrap_or(distance);
    let clear_transparent = options
        .clear_transparent
        .or(clear)
        .unwrap_or_else(|| palette.iter().any(|color| color.a < 255));
    let loaded = load(image, &decode_options(&options.decode, options.preset))?;
    let mut pixels = Sample::from_image(loaded.image());
    posterize_and_clear(&mut pixels.pixels, &posterize, clear_transparent);
    let remap_options = RemapOptions {
        dither,
        distance,
        clear_transparent,
    };
    let indices = remap(&pixels, palette, &remap_options)?;
    write_output(
        pixels.width,
        pixels.height,
        palette,
        &indices,
        None,
        &options.output,
    )
}

/// Returns the options that conflict with the mapping 'algorithm'.
fn mapping_conflict(options: &QuantizeOptions, dither: &DitherOptions) -> Option<&'static str> {
    let sample = &options.palette.sample;
    if dither.kernel != DitherKernel::None {
        Some("dither")
    } else if matches!(sample.region, Some(Region::Pixels(_))) {
        Some("region")
    } else if matches!(sample.region, Some(Region::Fraction(_))) {
        Some("regionFraction")
    } else if sample.downscale.is_some_and(|value| value > 1.0) {
        Some("downscale")
    } else if sample.max_dimension.is_some_and(|value| value > 0) {
        Some("maxDimension")
    } else if sample.step.is_some_and(|value| value > 1) {
        Some("step")
    } else if sample.min_alpha.is_some_and(|value| value > 0) {
        Some("minAlpha")
    } else if sample.white_threshold.is_some_and(|value| value < 255) {
        Some("whiteThreshold")
    } else if sample.black_threshold.is_some_and(|value| value > 0) {
        Some("blackThreshold")
    } else if sample.min_saturation.is_some_and(|value| value > 0.0) {
        Some("minSaturation")
    } else if !options.palette.fixed_colors.is_empty() {
        Some("fixedColors")
    } else {
        None
    }
}

fn check_quality(quality: &QualityOptions) -> Result<(), ImageError> {
    for (name, value) in [("min", quality.min), ("target", quality.target)] {
        if !(0.0..=100.0).contains(&value) {
            return Err(ImageError::invalid_argument(format!(
                "quality.{name} must be from 0 to 100, not {}",
                Float(value)
            )));
        }
    }
    if quality.min > quality.target {
        return Err(ImageError::invalid_argument(format!(
            "quality.min ({}) must not be greater than quality.target ({})",
            Float(quality.min),
            Float(quality.target)
        )));
    }
    Ok(())
}

/// The distinct colors of `pixels` that are not equal to a fixed color, in
/// the order of first appearance. Returns `None` when there are more than
/// `limit`.
fn distinct_colors(pixels: &[Color], fixed: &[Color], limit: usize) -> Option<Vec<Color>> {
    let mut seen: KeyMap<u32, u32> = KeyMap::default();
    let mut colors = Vec::new();
    for pixel in pixels {
        if fixed.contains(pixel) || seen.insert(rgba_key(*pixel), 0).is_some() {
            continue;
        }
        colors.push(*pixel);
        if colors.len() > limit {
            return None;
        }
    }
    Some(colors)
}

/// The nearest-color indices of `pixels` without dithering.
fn nearest_indices(
    pixels: &Sample,
    palette: &[Color],
    distance: ColorDistance,
    clear_transparent: bool,
) -> Result<Vec<u32>, ImageError> {
    remap(
        pixels,
        palette,
        &RemapOptions {
            dither: DitherOptions::default(),
            distance,
            clear_transparent,
        },
    )
}

/// Selects a Pillow palette by the error of the indices Pillow returns.
fn search_pillow_palette(
    pixels: &Sample,
    options: &Resolved,
    method: pillow::Method,
    target_mse: f64,
) -> Result<(Vec<PaletteColor>, Vec<u32>), ImageError> {
    let mut image = pixels.clone();
    opaque_samples(std::slice::from_mut(&mut image), options.alpha);
    let quantize = |colors| {
        let (palette, indices) =
            pillow::quantize(&image, method, colors, options.alpha, options.kmeans)?;
        Ok::<_, ImageError>((
            palette,
            indices.into_iter().map(u32::from).collect::<Vec<_>>(),
        ))
    };
    let mut best = quantize(options.colors)?;
    if target_mse <= 0.0 || best.0.len() <= 1 {
        return Ok(best);
    }
    let goal = target_mse * 2.0 / 3.0;
    // Median cut can return fewer colors than requested. Maximum coverage
    // and octree return the requested count for a nonempty image.
    for count in 1..options.colors {
        let candidate = quantize(count)?;
        if candidate.0.len() < best.0.len()
            && mse(&pixels.pixels, &colors_of(&candidate.0), &candidate.1) <= goal
        {
            best = candidate;
            if method != pillow::Method::MedianCut || best.0.len() == 1 {
                break;
            }
        }
    }
    Ok(best)
}

/// Reduces the colors of an image: builds a palette and maps the pixels to
/// it, with one decode.
pub fn quantize(
    image: PaletteImage<'_>,
    options: &QuantizeOptions,
) -> Result<PaletteResult, ImageError> {
    let palette_options = &options.palette;
    let preset = palette_options.preset;
    if let Some(quality) = &options.quality {
        check_quality(quality)?;
    }
    let loaded = vec![load(
        image,
        &decode_options(&palette_options.decode, preset),
    )?];
    let (kernel, _, _) = preset.map_or(
        (DitherKernel::None, ColorDistance::Euclidean, None),
        Preset::remap_defaults,
    );
    let dither = options
        .dither
        .unwrap_or(DitherOptions::kernel(match preset {
            // The preset 'pillow' dithers only in `apply_palette`.
            Some(Preset::Pillow) => DitherKernel::None,
            _ => kernel,
        }));
    // The mapping.
    let preset_mapping = (preset == Some(Preset::Pillow)).then_some(Mapping::Algorithm);
    let mut mapping = options.mapping.or(preset_mapping).unwrap_or_default();
    if mapping == Mapping::Algorithm
        && let Some(conflict) = mapping_conflict(options, &dither)
    {
        if options.mapping == Some(Mapping::Algorithm) {
            return Err(ImageError::invalid_argument(format!(
                "mapping 'algorithm' cannot be used with {conflict}"
            )));
        }
        mapping = Mapping::Nearest;
    }
    let resolved = resolve(
        palette_options,
        Function::Quantize,
        &loaded,
        mapping == Mapping::Algorithm,
    )?;
    let colors_limit_indexed = options.output.needs_indexed();
    if colors_limit_indexed && resolved.colors > 256 {
        return Err(ImageError::invalid_argument(format!(
            "colors must be at most 256 for an indexed output, not {}",
            resolved.colors
        )));
    }
    let samples = sample_images(&loaded, &resolved.sample)?;
    // Every pixel of the image is mapped, after posterize and clear.
    let mut pixels = Sample::from_image(loaded[0].image());
    posterize_and_clear(
        &mut pixels.pixels,
        &resolved.sample.posterize,
        resolved.sample.clear_transparent,
    );
    let pillow_method = match resolved.algorithm {
        PaletteAlgorithm::MedianCut => Some(pillow::Method::MedianCut),
        PaletteAlgorithm::MaxCoverage => Some(pillow::Method::MaxCoverage),
        PaletteAlgorithm::Octree => Some(pillow::Method::Octree),
        _ => None,
    };
    let clear = resolved.sample.clear_transparent;
    let distance = resolved.distance;
    let quality_options = options.quality.unwrap_or_default();
    let target_mse = mse_from_quality(quality_options.target);
    // The palette, and the indices when the algorithm maps the pixels.
    let (mut palette, mut indices): (Vec<PaletteColor>, Option<Vec<u32>>) =
        if let (Mapping::Algorithm, Some(method)) = (mapping, pillow_method) {
            let (palette, indices) = search_pillow_palette(&pixels, &resolved, method, target_mse)?;
            (palette, Some(indices))
        } else {
            let pass_through = if preset.is_none() && quality_options.target >= 100.0 {
                let mut keyed = pixels.pixels.clone();
                if !resolved.alpha {
                    for pixel in &mut keyed {
                        pixel.a = 255;
                    }
                }
                let limit = resolved.colors as usize - resolved.fixed_colors.len();
                distinct_colors(&keyed, &resolved.fixed_colors, limit)
            } else {
                None
            };
            let palette = match pass_through {
                Some(colors) => resolved
                    .fixed_colors
                    .iter()
                    .chain(&colors)
                    .map(|color| PaletteColor::new(*color, 0))
                    .collect(),
                None => {
                    let selected: Vec<Sample> = samples
                        .iter()
                        .map(|sample| sample.selected.clone())
                        .collect();
                    let empty = selected.iter().all(|sample| sample.pixels.is_empty());
                    if empty {
                        build_palette(&resolved, Vec::new())?
                    } else {
                        search_palette(&resolved, &selected, &pixels, target_mse)?
                    }
                }
            };
            (palette, None)
        };
    if palette.is_empty() {
        palette.push(PaletteColor::new(
            if resolved.alpha {
                Color::TRANSPARENT
            } else {
                Color::rgb(0, 0, 0)
            },
            0,
        ));
    }
    // The order of the palette.
    let sort = options.sort.unwrap_or(if preset.is_some() {
        QuantizeSort::None
    } else {
        QuantizeSort::TransparentFirst
    });
    let fixed = if indices.is_some() {
        0
    } else {
        resolved.fixed_colors.len()
    };
    if sort != QuantizeSort::None {
        // Count the populations of the result first when the algorithm did
        // not map the pixels.
        let counts = match &indices {
            Some(indices) => count_indices(indices, palette.len()),
            None => count_indices(
                &nearest_indices(&pixels, &colors_of(&palette), distance, clear)?,
                palette.len(),
            ),
        };
        let mut order: Vec<u32> = (0..palette.len()).map(|i| i as u32).collect();
        if let Some(rest) = order.get_mut(fixed..) {
            stable_sort_u32(rest, &mut |a, b| {
                let key = |i: u32| {
                    let i = i as usize;
                    let transparent = sort == QuantizeSort::TransparentFirst
                        && palette.get(i).is_some_and(|color| color.color.a < 255);
                    (
                        !transparent,
                        std::cmp::Reverse(counts.get(i).copied().unwrap_or(0)),
                    )
                };
                key(a).cmp(&key(b))
            });
        }
        let mut new_index = vec![0u32; palette.len()];
        for (new, &old) in order.iter().enumerate() {
            new_index[old as usize] = new as u32;
        }
        palette = order.iter().map(|&old| palette[old as usize]).collect();
        if let Some(indices) = &mut indices {
            for index in indices.iter_mut() {
                *index = new_index.get(*index as usize).copied().unwrap_or(0);
            }
        }
    }
    let colors = colors_of(&palette);
    // The quality of the nearest colors without dithering.
    let quality = match options.quality {
        Some(quality_options) => {
            let nearest = nearest_indices(&pixels, &colors, distance, clear)?;
            let quality = quality_from_mse(mse(&pixels.pixels, &colors, &nearest));
            if quality < quality_options.min {
                return Err(ImageError::Quality {
                    quality,
                    min: quality_options.min,
                });
            }
            Some(quality)
        }
        None => None,
    };
    let indices = match indices {
        Some(indices) => indices,
        None => remap(
            &pixels,
            &colors,
            &RemapOptions {
                dither,
                distance,
                clear_transparent: clear,
            },
        )?,
    };
    write_output(
        pixels.width,
        pixels.height,
        &colors,
        &indices,
        quality,
        &options.output,
    )
}

fn colors_of(palette: &[PaletteColor]) -> Vec<Color> {
    palette.iter().map(|color| color.color).collect()
}

fn count_indices(indices: &[u32], len: usize) -> Vec<u64> {
    let mut counts = vec![0u64; len];
    for index in indices {
        if let Some(count) = counts.get_mut(*index as usize) {
            *count += 1;
        }
    }
    counts
}

/// Builds the palette of `quantize`: with `colors` colors, or the fewest
/// colors whose MSE is at most 2/3 of the MSE of the target.
fn search_palette(
    options: &Resolved,
    selected: &[Sample],
    pixels: &Sample,
    target_mse: f64,
) -> Result<Vec<PaletteColor>, ImageError> {
    let full = build_palette(options, selected.to_vec())?;
    if target_mse <= 0.0 {
        return Ok(full);
    }
    let goal = target_mse * 2.0 / 3.0;
    let error_of = |palette: &[PaletteColor]| -> Result<f64, ImageError> {
        let colors = colors_of(palette);
        if colors.is_empty() {
            return Ok(f64::INFINITY);
        }
        let indices = nearest_indices(
            pixels,
            &colors,
            options.distance,
            options.sample.clear_transparent,
        )?;
        Ok(mse(&pixels.pixels, &colors, &indices))
    };
    if error_of(&full)? > goal {
        return Ok(full);
    }
    let fixed = u32::try_from(options.fixed_colors.len()).unwrap_or(u32::MAX);
    // The fewest colors that the algorithm builds: 'mmcq' needs two, and
    // the others accept one.
    let fewest = if matches!(options.algorithm, PaletteAlgorithm::Mmcq { .. }) {
        2
    } else {
        1
    };
    let mut low = fewest.max(fixed + 1).min(options.colors);
    let mut high = options.colors;
    let mut best = full;
    while low < high {
        let middle = low + (high - low) / 2;
        let candidate = build_palette(
            &Resolved {
                colors: middle,
                ..options.clone()
            },
            selected.to_vec(),
        )?;
        if error_of(&candidate)? <= goal {
            best = candidate;
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    Ok(best)
}
