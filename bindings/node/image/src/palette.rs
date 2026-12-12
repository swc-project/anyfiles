//! Palette extraction, swatch selection, quantization, and indexed encoding helpers.

use anyfiles_image::palette as pal;
use anyfiles_image::png::PngColorType;
use anyfiles_image::{ImageError, Orientation};
use napi::bindgen_prelude::*;

use crate::codec::{InputHandle, parse_decode_options, parse_encode_options, raw_image_to_js};
use crate::js::{
    Args, BindingError, BindingResult, JsArray, arg_opt_array, arg_req_array, arg_req_bytes,
    js_buffer, sync_result,
};
use crate::{JobInputs, JobOp, JobOutput};

// The values without an `ALL` constant in the crate, in the order of the
// name lists of the JS binding.
const PNG_FILE_COLOR_TYPES: &[PngColorType] = &[
    PngColorType::Gray,
    PngColorType::GrayAlpha,
    PngColorType::Rgb,
    PngColorType::Rgba,
    PngColorType::Indexed,
];
const MMCQ_COLOR_SPACES: &[pal::MmcqColorSpace] =
    &[pal::MmcqColorSpace::Rgb, pal::MmcqColorSpace::Oklch];
const RGBQUANT_HISTOGRAMS: &[pal::RgbQuantHistogram] = &[
    pal::RgbQuantHistogram::MinPop,
    pal::RgbQuantHistogram::TopPop,
];
const PNN_BINS: &[pal::PnnBins] = &[pal::PnnBins::Rgb565, pal::PnnBins::Rgb444];
const PALETTE_SORTS: &[pal::PaletteSort] = &[pal::PaletteSort::Population, pal::PaletteSort::None];
const FALLBACKS: &[pal::Fallback] = &[pal::Fallback::None, pal::Fallback::Colorthief];
const QUANTIZE_SORTS: &[pal::QuantizeSort] = &[
    pal::QuantizeSort::None,
    pal::QuantizeSort::Population,
    pal::QuantizeSort::TransparentFirst,
];
const MAPPINGS: &[pal::Mapping] = &[pal::Mapping::Nearest, pal::Mapping::Algorithm];

/// Parses the colors of a palette: r, g, b, and a of each color. The JS
/// wrapper checks the channels.
#[inline(never)]
fn parse_colors(data: &[u8]) -> Vec<pal::Color> {
    let (colors, _) = data.as_chunks::<4>();
    let mut out = Vec::with_capacity(colors.len());
    for rgba in colors {
        out.push(pal::Color::from_rgba(*rgba));
    }
    out
}

/// Parses `[code, ...options]` of the algorithm.
#[inline(never)]
fn parse_algorithm(input: &Array<'_>) -> Result<pal::PaletteAlgorithm> {
    let mut r = Args::new(input);
    let alg = match r.req_u32(0) {
        0 => pal::PaletteAlgorithm::Wu {
            bits: r.req_u32(1) as u8,
        },
        1 => pal::PaletteAlgorithm::Mmcq {
            variant: r.req_enum(pal::MmcqVariant::ALL, 1),
            color_space: r.req_enum(MMCQ_COLOR_SPACES, 2),
        },
        2 => pal::PaletteAlgorithm::NeuQuant,
        3 => pal::PaletteAlgorithm::NeuQuantFloat,
        4 => pal::PaletteAlgorithm::RgbQuant {
            histogram: r.req_enum(RGBQUANT_HISTOGRAMS, 1),
        },
        5 => {
            let mut options = pal::PnnOptions::default();
            if let Some(bins) = r.opt_enum(PNN_BINS, 1) {
                options.bins = bins;
            }
            if let Some(sqrt) = r.opt_bool(2) {
                options.sqrt = sqrt;
            }
            options.one_bit_alpha = r.opt_u8(3);
            options.clear_alpha_threshold = r.req_u32(4) as u8;
            options.clear_alpha_color = r.req_u32(5) as u8;
            pal::PaletteAlgorithm::Pnn(options)
        }
        6 => pal::PaletteAlgorithm::MedianCut,
        7 => pal::PaletteAlgorithm::MaxCoverage,
        8 => pal::PaletteAlgorithm::Octree,
        9 => pal::PaletteAlgorithm::Exact,
        10 => pal::PaletteAlgorithm::Colorgram,
        11 => pal::PaletteAlgorithm::Extcolors {
            tolerance: r.req_f64(1),
        },
        _ => return Err(Error::from_status(Status::InvalidArg)),
    };
    r.finish(alg)
}

/// Parses `[kernel, strength, serpentine, minDistance, gimpError,
/// queueSize, propagation]`. A null option has its default value.
#[inline(never)]
fn parse_dither(args: &Array<'_>, index: u32) -> Result<Option<pal::DitherOptions>> {
    let Some(input) = arg_opt_array(args, index)? else {
        return Ok(None);
    };
    let mut r = Args::new(&input);
    let kernel = r.req_enum(pal::DitherKernel::ALL, 0);
    let mut options = pal::DitherOptions::kernel(kernel);
    if let Some(strength) = r.opt_f64(1) {
        options.strength = strength;
    }
    if let Some(serpentine) = r.opt_bool(2) {
        options.serpentine = serpentine;
    }
    if let Some(min_distance) = r.opt_f64(3) {
        options.min_distance = min_distance;
    }
    if let Some(gimp_error) = r.opt_bool(4) {
        options.gimp_error = gimp_error;
    }
    if let Some(queue_size) = r.opt_u32(5) {
        options.queue_size = queue_size;
    }
    if let Some(propagation) = r.opt_f64(6) {
        options.propagation = propagation;
    }
    r.finish(Some(options))
}

/// Parses `[rgb, alpha, oneBitAlpha]`.
#[inline(never)]
fn parse_posterize(args: &Array<'_>, index: u32) -> Result<Option<pal::Posterize>> {
    let Some(input) = arg_opt_array(args, index)? else {
        return Ok(None);
    };
    let mut r = Args::new(&input);
    let posterize = pal::Posterize {
        rgb: r.req_u32(0) as u8,
        alpha: r.req_u32(1) as u8,
        one_bit_alpha: r.opt_u8(2),
    };
    r.finish(Some(posterize))
}

/// Parses `[kind, x, y, width, height]`: kind 0 is a rectangle in pixels,
/// and kind 1 is a rectangle as fractions.
#[inline(never)]
fn parse_region(args: &Array<'_>, index: u32) -> Result<Option<pal::Region>> {
    let Some(input) = arg_opt_array(args, index)? else {
        return Ok(None);
    };
    let mut r = Args::new(&input);
    let region = if r.req_u32(0) == 0 {
        pal::Region::Pixels(anyfiles_image::Rect {
            x: r.req_u32(1),
            y: r.req_u32(2),
            width: r.req_u32(3),
            height: r.req_u32(4),
        })
    } else {
        pal::Region::Fraction(pal::FractionRect {
            x: r.req_f64(1),
            y: r.req_f64(2),
            width: r.req_f64(3),
            height: r.req_f64(4),
        })
    };
    r.finish(Some(region))
}

/// Parses the decode options at `index` and the orientation at `index + 1`,
/// which is null when the caller did not set it.
#[inline(never)]
fn parse_palette_decode(args: &Array<'_>, index: u32) -> Result<pal::PaletteDecode> {
    let mut r = Args::new(args);
    let decode_arr = r.opt_array(index);
    let orientation = r.opt_enum(Orientation::ALL, index + 1);
    r.check()?;
    Ok(pal::PaletteDecode {
        options: parse_decode_options(decode_arr)?,
        orientation,
    })
}

/// Parses the output kind at `index` (0: indexed, 1: raw, 2: encoded) and
/// the encode options at `index + 1`.
#[inline(never)]
fn parse_palette_output(args: &Array<'_>, index: u32) -> Result<pal::PaletteOutput> {
    let mut r = Args::new(args);
    let kind = r.req_u32(index);
    let enc_arr = if kind > 1 {
        r.req_array(index + 1)
    } else {
        None
    };
    r.check()?;
    Ok(match kind {
        0 => pal::PaletteOutput::Indexed,
        1 => pal::PaletteOutput::Raw,
        _ => pal::PaletteOutput::Encoded(parse_encode_options(&enc_arr.unwrap())?),
    })
}

/// Parses the options of `extractPalette`, which are also the palette
/// options of `extractSwatches` and `quantize`. See `encodePaletteOptions`
/// in `palette.js` for the layout.
#[inline(never)]
fn parse_palette_options(input: &Array<'_>) -> Result<pal::PaletteOptions> {
    let mut r = Args::new(input);
    let preset = r.opt_enum(pal::Preset::ALL, 0);
    let colors = r.opt_u32(1);
    let alg_arr = r.opt_array(2);
    let alpha = r.opt_bool(3);
    let distance = r.opt_enum(pal::ColorDistance::ALL, 4);
    let fixed_bytes = r.opt_bytes(5);
    let kmeans = r.opt_u32(6);
    let sort = r.opt_enum(PALETTE_SORTS, 7);
    let fallback = r.opt_enum(FALLBACKS, 8);
    let downscale = r.opt_f64(12);
    let max_dimension = r.opt_u32(13);
    let clear_transparent = r.opt_bool(15);
    let step = r.opt_u32(16);
    let min_alpha = r.opt_u32(17).map(|value| value as u16);
    let white_threshold = r.opt_u8(18);
    let black_threshold = r.opt_u8(19);
    let min_saturation = r.opt_f64(20);
    r.check()?;
    let algorithm = match alg_arr {
        Some(algorithm) => Some(parse_algorithm(&algorithm)?),
        None => None,
    };
    let fixed_colors = fixed_bytes.map(parse_colors).unwrap_or_default();
    Ok(pal::PaletteOptions {
        preset,
        colors,
        algorithm,
        alpha,
        distance,
        fixed_colors,
        kmeans,
        sort,
        fallback,
        decode: parse_palette_decode(input, 9)?,
        sample: pal::SampleSettings {
            region: parse_region(input, 11)?,
            downscale,
            max_dimension,
            posterize: parse_posterize(input, 14)?,
            clear_transparent,
            step,
            min_alpha,
            white_threshold,
            black_threshold,
            min_saturation,
        },
    })
}

/// Parses `[generator, targets]`. `targets` has the 14 targets and weights
/// of node-vibrant in the order of the fields of `SwatchTargets`, or is
/// null.
#[inline(never)]
fn parse_generator(input: &Array<'_>) -> Result<pal::SwatchGenerator> {
    let mut r = Args::new(input);
    let kind = r.req_u32(0);
    let values = if kind == 0 { r.opt_array(1) } else { None };
    r.check()?;
    if kind != 0 {
        return Ok(pal::SwatchGenerator::Colorthief3);
    }
    let mut core = pal::SwatchTargets::default();
    if let Some(values) = values {
        let mut vr = Args::new(&values);
        let targets = [
            &mut core.target_dark_luma,
            &mut core.max_dark_luma,
            &mut core.min_light_luma,
            &mut core.target_light_luma,
            &mut core.min_normal_luma,
            &mut core.target_normal_luma,
            &mut core.max_normal_luma,
            &mut core.target_mutes_saturation,
            &mut core.max_mutes_saturation,
            &mut core.target_vibrant_saturation,
            &mut core.min_vibrant_saturation,
            &mut core.weight_saturation,
            &mut core.weight_luma,
            &mut core.weight_population,
        ];
        for (index, target) in targets.into_iter().enumerate() {
            if let Some(value) = vr.opt_f64(index as u32) {
                *target = value;
            }
        }
        vr.check()?;
    }
    Ok(pal::SwatchGenerator::NodeVibrant(core))
}

/// An input of the palette functions, with the PNG color type of its file
/// when it is a `DecodedImage`: `[data]` or `[width, height, data,
/// pngColorType]`.
pub(crate) struct PaletteInputHandle<'env> {
    pub(crate) input: InputHandle<'env>,
    pub(crate) png_color_type: Option<PngColorType>,
}

impl<'env> PaletteInputHandle<'env> {
    #[inline(never)]
    pub(crate) fn new(input: &Array<'env>) -> Result<Self> {
        let mut r = Args::new(input);
        let png_color_type = r.opt_enum(PNG_FILE_COLOR_TYPES, 3);
        r.check()?;
        Ok(Self {
            png_color_type,
            input: InputHandle::new(input)?,
        })
    }

    pub(crate) fn into_owned(self) -> PaletteInputHandle<'static> {
        PaletteInputHandle {
            input: self.input.into_owned(),
            png_color_type: self.png_color_type,
        }
    }

    pub(crate) fn core(&self) -> pal::PaletteImage<'_> {
        match &self.input {
            InputHandle::Encoded(data) => pal::PaletteImage::Encoded(data.as_slice()),
            InputHandle::Raw(image) => pal::PaletteImage::Raw {
                image: image.image(),
                png_color_type: self.png_color_type,
            },
        }
    }
}

pub(crate) enum ExtractKind {
    Palette(pal::PaletteOptions),
    Swatches(pal::SwatchOptions),
}

/// Takes `[inputs, list, paletteOptions, generator]`. Only
/// `extractSwatches` has the generator.
#[inline(never)]
pub(crate) fn parse_extract_job<'env>(
    args: &Array<'env>,
    swatches: bool,
) -> BindingResult<(JobInputs<'env>, JobOp)> {
    let mut r = Args::new(args);
    let inputs = r.req_array(0);
    let list = r.req_bool(1);
    let palette_arr = r.req_array(2);
    let gen_arr = if swatches { r.req_array(3) } else { None };
    r.check()?;
    let palette = parse_palette_options(&palette_arr.unwrap())?;
    let kind = if swatches {
        ExtractKind::Swatches(pal::SwatchOptions {
            palette,
            generator: parse_generator(&gen_arr.unwrap())?,
        })
    } else {
        ExtractKind::Palette(palette)
    };
    let inputs = inputs.unwrap();
    let len = inputs.len();
    let mut images = Vec::with_capacity(len as usize);
    for index in 0..len {
        images.push(PaletteInputHandle::new(&arg_req_array(&inputs, index)?)?);
    }
    Ok((JobInputs::Many(images), JobOp::Extract { list, kind }))
}

#[inline(never)]
pub(crate) fn run_extract(
    handles: &[PaletteInputHandle<'_>],
    list: bool,
    kind: &ExtractKind,
) -> BindingResult<JobOutput> {
    let mut images = Vec::with_capacity(handles.len());
    for image in handles {
        images.push(image.core());
    }
    let result = match kind {
        ExtractKind::Palette(options) => {
            pal::extract_palette(&images, options).map(JobOutput::Palette)
        }
        ExtractKind::Swatches(options) => pal::extract_swatches(&images, options)
            .map(|swatches| JobOutput::Swatches(Box::new(swatches))),
    };
    result.map_err(|error| match error {
        // One image that is not in a list has no index.
        ImageError::InImage { error, .. } if !list => BindingError::Image(*error),
        error => BindingError::Image(error),
    })
}

pub(crate) enum RemapKind {
    Apply {
        palette: Vec<pal::Color>,
        options: pal::ApplyPaletteOptions,
    },
    Quantize(pal::QuantizeOptions),
}

/// `applyPalette` takes `[input, palette, options]`, where `options` is
/// `[preset, dither, distance, clearTransparent, posterize, decode,
/// orientation, outputKind, outputEncode]`. `quantize` takes `[input,
/// paletteOptions, options]`, where `options` is `[sort, dither, mapping,
/// quality, outputKind, outputEncode]`.
#[inline(never)]
pub(crate) fn parse_remap_job<'env>(
    args: &Array<'env>,
    quantize: bool,
) -> BindingResult<(JobInputs<'env>, JobOp)> {
    let options = arg_req_array(args, 2)?;
    let kind = if quantize {
        let mut r = Args::new(&options);
        let sort = r.opt_enum(QUANTIZE_SORTS, 0);
        let mapping = r.opt_enum(MAPPINGS, 2);
        let quality_arr = r.opt_array(3);
        r.check()?;
        let quality = match quality_arr {
            Some(quality) => {
                let mut qr = Args::new(&quality);
                let q = pal::QualityOptions {
                    min: qr.req_f64(0),
                    target: qr.req_f64(1),
                };
                qr.finish(Some(q))?
            }
            None => None,
        };
        RemapKind::Quantize(pal::QuantizeOptions {
            palette: parse_palette_options(&arg_req_array(args, 1)?)?,
            sort,
            dither: parse_dither(&options, 1)?,
            mapping,
            quality,
            output: parse_palette_output(&options, 4)?,
        })
    } else {
        let mut r = Args::new(&options);
        let preset = r.opt_enum(pal::Preset::ALL, 0);
        let distance = r.opt_enum(pal::ColorDistance::ALL, 2);
        let clear_transparent = r.opt_bool(3);
        r.check()?;
        RemapKind::Apply {
            palette: parse_colors(arg_req_bytes(args, 1)?),
            options: pal::ApplyPaletteOptions {
                preset,
                dither: parse_dither(&options, 1)?,
                distance,
                clear_transparent,
                posterize: parse_posterize(&options, 4)?,
                decode: parse_palette_decode(&options, 5)?,
                output: parse_palette_output(&options, 7)?,
            },
        }
    };
    Ok((
        JobInputs::One(PaletteInputHandle::new(&arg_req_array(args, 0)?)?),
        JobOp::Remap(kind),
    ))
}

#[inline(never)]
pub(crate) fn run_remap(
    image: pal::PaletteImage<'_>,
    kind: &RemapKind,
) -> BindingResult<pal::PaletteResult> {
    Ok(match kind {
        RemapKind::Apply { palette, options } => pal::apply_palette(image, palette, options)?,
        RemapKind::Quantize(options) => pal::quantize(image, options)?,
    })
}

/// Makes an indexed image from `[width, height, palette, data]`. `palette`
/// has r, g, b, and a of each color.
#[inline(never)]
fn parse_indexed_image(input: &Array<'_>) -> BindingResult<pal::IndexedImage> {
    let mut r = Args::new(input);
    let width = r.req_u32(0);
    let height = r.req_u32(1);
    let palette = r.req_bytes(2);
    let data = r.req_bytes(3);
    r.check()?;
    Ok(pal::IndexedImage::new(
        width,
        height,
        parse_colors(palette),
        data.to_vec(),
    )?)
}

/// A job of `encode` with an indexed image. The image owns its data.
pub(crate) struct EncodeIndexedJob {
    image: pal::IndexedImage,
    options: anyfiles_image::EncodeOptions,
}

impl EncodeIndexedJob {
    #[inline(never)]
    pub(crate) fn new(args: &Array<'_>) -> BindingResult<Self> {
        Ok(Self {
            image: parse_indexed_image(&arg_req_array(args, 0)?)?,
            options: parse_encode_options(&arg_req_array(args, 1)?)?,
        })
    }

    #[inline(never)]
    pub(crate) fn run(&self) -> BindingResult<Vec<u8>> {
        Ok(anyfiles_image::encode_indexed(&self.image, &self.options)?)
    }
}

/// Returns `[webPalette, swatchRoles]`: r, g, and b of each color of the
/// Pillow WEB palette, and the swatch roles separated by newlines.
#[inline(never)]
pub(crate) fn palette_constants(env: &Env) -> Result<Unknown<'_>> {
    let mut roles = String::new();
    for role in pal::SwatchRole::ALL {
        if !roles.is_empty() {
            roles.push('\n');
        }
        roles.push_str(role.as_str());
    }
    let mut out = JsArray::new(env, 2);
    out.push_bytes(pal::WEB_PALETTE.as_flattened());
    out.push_str(&roles);
    out.finish()
}

/// Returns h, s, l, population, and proportion of each color, as
/// little-endian `f64` values.
#[inline(never)]
fn palette_values(colors: &[pal::PaletteColor]) -> Vec<u8> {
    let proportions = pal::proportions(colors);
    let mut out = vec![0u8; colors.len() * 5 * 8];
    for ((dst, color), proportion) in out
        .as_chunks_mut::<40>()
        .0
        .iter_mut()
        .zip(colors)
        .zip(proportions)
    {
        let [h, s, l] = color.color.hsl();
        for (slot, value) in dst.as_chunks_mut::<8>().0.iter_mut().zip([
            h,
            s,
            l,
            color.population as f64,
            proportion,
        ]) {
            *slot = value.to_le_bytes();
        }
    }
    out
}

/// Returns `[rgba, values]`: r, g, b, and a of each color, and the values of
/// `palette_values`.
#[inline(never)]
pub(crate) fn palette_colors_to_js<'env>(
    env: &'env Env,
    colors: &[pal::PaletteColor],
) -> Result<Unknown<'env>> {
    let mut rgba = Vec::with_capacity(colors.len() * 4);
    for color in colors {
        rgba.extend_from_slice(&color.color.to_rgba());
    }
    let mut out = JsArray::new(env, 2);
    out.push_bytes(&rgba);
    out.push_bytes(&palette_values(colors));
    out.finish()
}

/// Returns `[width, height, data, paletteData, values, quality]`.
#[inline(never)]
fn indexed_image_to_js<'env>(env: &'env Env, image: &pal::IndexedImage) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, 6);
    out.push_u32(image.width());
    out.push_u32(image.height());
    out.push_bytes(image.data());
    out.push_bytes(&image.palette_data());
    out.push_bytes(&palette_values(image.palette()));
    out.push_opt_f64(image.quality());
    out.finish()
}

/// Returns an indexed image (an array of 6 items), a raw image (an array of
/// 3 items), or an encoded file (a Buffer).
#[inline(never)]
pub(crate) fn palette_result_to_js(env: &Env, result: pal::PaletteResult) -> Result<Unknown<'_>> {
    match result {
        pal::PaletteResult::Indexed(image) => indexed_image_to_js(env, &image),
        pal::PaletteResult::Raw(image) => raw_image_to_js(env, &image),
        pal::PaletteResult::Encoded(data) => js_buffer(env, &data),
        _ => Err(Error::from_status(Status::GenericFailure)),
    }
}

/// Returns the swatch of each role in the order of `swatchRoles`: null, or
/// `[r, g, b, h, s, l, population, proportion, titleTextColor,
/// bodyTextColor, derived]`.
#[inline(never)]
pub(crate) fn swatches_to_js<'env>(
    env: &'env Env,
    swatches: &pal::Swatches,
) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, swatches.len() as u32);
    for swatch in swatches {
        match swatch {
            Some(swatch) => {
                let [h, s, l] = swatch.hsl;
                let mut item = JsArray::new(env, 11);
                item.push_u32(u32::from(swatch.r));
                item.push_u32(u32::from(swatch.g));
                item.push_u32(u32::from(swatch.b));
                item.push_f64(h);
                item.push_f64(s);
                item.push_f64(l);
                item.push_f64(swatch.population);
                item.push_f64(swatch.proportion);
                item.push_str(swatch.title_text_color);
                item.push_str(swatch.body_text_color);
                item.push_bool(swatch.derived);
                let entry = item.finish();
                out.push_result(entry);
            }
            None => out.push_null(),
        }
    }
    out.finish()
}

/// `selectSwatchesSync`: takes `[sources, generator]`. `sources` has r, g,
/// b, and the population of each color as native-endian `f64` values.
#[inline(never)]
pub(crate) fn select_swatches<'env>(env: &'env Env, args: &Array<'_>) -> Result<Unknown<'env>> {
    let data = arg_req_bytes(args, 0)?;
    let generator = parse_generator(&arg_req_array(args, 1)?)?;
    let (values, _) = data.as_chunks::<32>();
    let mut sources = Vec::with_capacity(values.len());
    for source in values {
        let (fields, _) = source.as_chunks::<8>();
        sources.push(pal::SwatchSource {
            r: f64::from_ne_bytes(fields[0]),
            g: f64::from_ne_bytes(fields[1]),
            b: f64::from_ne_bytes(fields[2]),
            population: f64::from_ne_bytes(fields[3]),
        });
    }
    let swatches = sync_result(
        env,
        pal::select_swatches(&sources, &generator).map_err(BindingError::from),
    )?;
    swatches_to_js(env, &swatches)
}

/// `nearestColorSync`: takes `[palette, color, distance]` and returns
/// `[index, distance]`. `palette` and `color` have r, g, b, and a of each
/// color.
#[inline(never)]
pub(crate) fn nearest_color<'env>(env: &'env Env, args: &Array<'_>) -> Result<Unknown<'env>> {
    let mut r = Args::new(args);
    let palette_bytes = r.req_bytes(0);
    let color_bytes = r.req_bytes(1);
    let distance = r.req_enum(pal::ColorDistance::ALL, 2);
    r.check()?;
    let palette = parse_colors(palette_bytes);
    let color = parse_colors(color_bytes);
    let Some(&color) = color.first() else {
        return Err(Error::from_status(Status::InvalidArg));
    };
    let (index, distance) = pal::nearest_color(&palette, color, distance);
    let mut out = JsArray::new(env, 2);
    out.push_u32(u32::try_from(index).unwrap_or(u32::MAX));
    out.push_f64(distance);
    out.finish()
}

/// `remapPaletteSync`: takes `[image, order]`. `order` has native-endian
/// `u32` values.
#[inline(never)]
pub(crate) fn remap_palette<'env>(env: &'env Env, args: &Array<'_>) -> Result<Unknown<'env>> {
    let run = || -> BindingResult<pal::IndexedImage> {
        let image = parse_indexed_image(&arg_req_array(args, 0)?)?;
        let data = arg_req_bytes(args, 1)?;
        let (values, _) = data.as_chunks::<4>();
        let mut order = Vec::with_capacity(values.len());
        for value in values {
            order.push(u32::from_ne_bytes(*value));
        }
        Ok(pal::remap_palette(&image, &order)?)
    };
    let image = sync_result(env, run())?;
    indexed_image_to_js(env, &image)
}
