//! The palette operations of `invoke`: color quantization, palette
//! extraction, and swatches. `__init__.py` validates the arguments and
//! builds the result classes.

use anyfiles_image::palette::{
    self as core, ApplyPaletteOptions, Color, ColorDistance, DitherKernel, DitherOptions, Fallback,
    FractionRect, IndexedImage, Mapping, MmcqColorSpace, MmcqVariant, PaletteAlgorithm,
    PaletteColor, PaletteDecode, PaletteImage, PaletteOptions, PaletteOutput, PaletteResult,
    PaletteSort, PnnBins, PnnOptions, Posterize, Preset, QualityOptions, QuantizeOptions,
    QuantizeSort, Region, RgbQuantHistogram, SampleSettings, SwatchGenerator, SwatchOptions,
    SwatchSource, SwatchTargets, Swatches,
};
use anyfiles_image::png::PngColorType;
use anyfiles_image::{ImageError, Orientation};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyTuple};

use crate::{
    Input, PyTupleBuilder, arg, arg_bool, arg_f64, arg_opt_bool, arg_opt_f64, arg_opt_u32, arg_u32,
    arg_u64, decode_options_from, detach, encode_options_from, enum_at, extract_u32,
    invalid_option_code, py_bytes, raw_image_to_py, raw_ref, to_py_err, value_error,
};

const OP_EXTRACT_PALETTE: u32 = 17;
const OP_EXTRACT_SWATCHES: u32 = 18;
const OP_SELECT_SWATCHES: u32 = 19;
const OP_APPLY_PALETTE: u32 = 20;
const OP_QUANTIZE: u32 = 21;
const OP_NEAREST_COLOR: u32 = 22;
const OP_INDEXED_IMAGE: u32 = 23;
const OP_REMAP_PALETTE: u32 = 24;
const OP_ENCODE_INDEXED: u32 = 25;

// Enum tables. `__init__.py` has the names in the same order.
const PALETTE_SORTS: &[PaletteSort] = &[PaletteSort::None, PaletteSort::Population];
const QUANTIZE_SORTS: &[QuantizeSort] = &[
    QuantizeSort::None,
    QuantizeSort::Population,
    QuantizeSort::TransparentFirst,
];
const FALLBACKS: &[Fallback] = &[Fallback::None, Fallback::Colorthief];
const MAPPINGS: &[Mapping] = &[Mapping::Nearest, Mapping::Algorithm];
const COLOR_SPACES: &[MmcqColorSpace] = &[MmcqColorSpace::Rgb, MmcqColorSpace::Oklch];
const HISTOGRAMS: &[RgbQuantHistogram] = &[RgbQuantHistogram::MinPop, RgbQuantHistogram::TopPop];
const PNN_BINS: &[PnnBins] = &[PnnBins::Rgb565, PnnBins::Rgb444];
const PNG_COLOR_TYPES: &[PngColorType] = &[
    PngColorType::Gray,
    PngColorType::GrayAlpha,
    PngColorType::Rgb,
    PngColorType::Rgba,
    PngColorType::Indexed,
];

// ---------------------------------------------------------------------------
// Arguments
// ---------------------------------------------------------------------------

/// An input image of a palette function: the bytes of an encoded file, or
/// `(width, height, data, png_color_type)` of a `RawImage`.
struct PaletteInput<'py> {
    input: Input<'py>,
    png_color_type: Option<PngColorType>,
}

impl<'py> PaletteInput<'py> {
    #[inline(never)]
    fn from_py(val: &Bound<'py, PyAny>) -> PyResult<Self> {
        let input = Input::from_py(val)?;
        let png_color_type = match &input {
            Input::Raw(..) => arg_opt_u32(val.cast::<PyTuple>()?, 3)?
                .map(|code| enum_at(PNG_COLOR_TYPES, code))
                .transpose()?,
            Input::Encoded(_) => None,
        };
        Ok(Self {
            input,
            png_color_type,
        })
    }

    fn core(&self) -> PaletteImage<'_> {
        match &self.input {
            Input::Raw(width, height, data) => PaletteImage::Raw {
                image: raw_ref(*width, *height, data.as_bytes()),
                png_color_type: self.png_color_type,
            },
            Input::Encoded(data) => PaletteImage::Encoded(data.as_bytes()),
        }
    }
}

#[inline(never)]
fn palette_inputs<'py>(val: &Bound<'py, PyAny>) -> PyResult<Vec<PaletteInput<'py>>> {
    let tuple = val.cast::<PyTuple>()?;
    let mut inputs = Vec::with_capacity(tuple.len());
    for item in tuple.iter() {
        inputs.push(PaletteInput::from_py(&item)?);
    }
    Ok(inputs)
}

/// Extracts colors from `r, g, b, a` bytes.
#[inline(never)]
fn colors_from(val: &Bound<'_, PyAny>) -> PyResult<Vec<Color>> {
    if val.is_none() {
        return Ok(Vec::new());
    }
    let bytes = val.cast::<PyBytes>()?;
    let mut colors = Vec::with_capacity(bytes.as_bytes().len() / 4);
    for rgba in bytes.as_bytes().as_chunks::<4>().0 {
        colors.push(Color::from_rgba(*rgba));
    }
    Ok(colors)
}

#[inline(never)]
fn opt_u8(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<u8>> {
    // `__init__.py` checks the range.
    Ok(arg_opt_u32(args, index)?.map(|value| value as u8))
}

/// Extracts the algorithm: None, or `(code, ...)` with the code of the name.
#[inline(never)]
fn algorithm_from(val: &Bound<'_, PyAny>) -> PyResult<Option<PaletteAlgorithm>> {
    if val.is_none() {
        return Ok(None);
    }
    let t = val.cast::<PyTuple>()?;
    Ok(Some(match arg_u32(t, 0)? {
        0 => PaletteAlgorithm::Wu {
            bits: arg_u32(t, 1)? as u8,
        },
        1 => PaletteAlgorithm::Mmcq {
            variant: enum_at(MmcqVariant::ALL, arg_u32(t, 1)?)?,
            color_space: enum_at(COLOR_SPACES, arg_u32(t, 2)?)?,
        },
        2 => PaletteAlgorithm::NeuQuant,
        3 => PaletteAlgorithm::NeuQuantFloat,
        4 => PaletteAlgorithm::RgbQuant {
            histogram: enum_at(HISTOGRAMS, arg_u32(t, 1)?)?,
        },
        5 => PaletteAlgorithm::Pnn(PnnOptions {
            bins: enum_at(PNN_BINS, arg_u32(t, 1)?)?,
            sqrt: arg_bool(t, 2)?,
            one_bit_alpha: opt_u8(t, 3)?,
            clear_alpha_threshold: arg_u32(t, 4)? as u8,
            clear_alpha_color: arg_u32(t, 5)? as u8,
        }),
        6 => PaletteAlgorithm::MedianCut,
        7 => PaletteAlgorithm::MaxCoverage,
        8 => PaletteAlgorithm::Octree,
        9 => PaletteAlgorithm::Exact,
        10 => PaletteAlgorithm::Colorgram,
        11 => PaletteAlgorithm::Extcolors {
            tolerance: arg_f64(t, 1)?,
        },
        _ => return Err(invalid_option_code()),
    }))
}

/// Extracts the posterize options: None or `(rgb, alpha, one_bit_alpha)`.
#[inline(never)]
fn posterize_from(val: &Bound<'_, PyAny>) -> PyResult<Option<Posterize>> {
    if val.is_none() {
        return Ok(None);
    }
    let t = val.cast::<PyTuple>()?;
    Ok(Some(Posterize {
        rgb: arg_u32(t, 0)? as u8,
        alpha: arg_u32(t, 1)? as u8,
        one_bit_alpha: opt_u8(t, 2)?,
    }))
}

/// Extracts the dither options: None, or the kernel code and the options.
#[inline(never)]
fn dither_from(val: &Bound<'_, PyAny>) -> PyResult<Option<DitherOptions>> {
    if val.is_none() {
        return Ok(None);
    }
    let t = val.cast::<PyTuple>()?;
    let mut options = DitherOptions::kernel(enum_at(DitherKernel::ALL, arg_u32(t, 0)?)?);
    options.strength = arg_f64(t, 1)?;
    options.serpentine = arg_bool(t, 2)?;
    options.min_distance = arg_f64(t, 3)?;
    options.gimp_error = arg_bool(t, 4)?;
    options.queue_size = arg_u32(t, 5)?;
    options.propagation = arg_f64(t, 6)?;
    Ok(Some(options))
}

/// Extracts the decode options with the orientation that the caller set.
#[inline(never)]
fn palette_decode_from(val: &Bound<'_, PyAny>) -> PyResult<PaletteDecode> {
    let mut decode = PaletteDecode::default();
    if val.is_none() {
        return Ok(decode);
    }
    decode.options = decode_options_from(val)?;
    decode.orientation = arg_opt_u32(val.cast::<PyTuple>()?, 2)?
        .map(|code| enum_at(Orientation::ALL, code))
        .transpose()?;
    Ok(decode)
}

/// Extracts the sample options.
#[inline(never)]
fn sample_from(t: &Bound<'_, PyTuple>) -> PyResult<SampleSettings> {
    let region = arg(t, 0)?;
    let region = if region.is_none() {
        None
    } else {
        let r = region.cast::<PyTuple>()?;
        Some(if arg_bool(r, 0)? {
            Region::Fraction(FractionRect {
                x: arg_f64(r, 1)?,
                y: arg_f64(r, 2)?,
                width: arg_f64(r, 3)?,
                height: arg_f64(r, 4)?,
            })
        } else {
            Region::Pixels(anyfiles_image::Rect {
                x: arg_u32(r, 1)?,
                y: arg_u32(r, 2)?,
                width: arg_u32(r, 3)?,
                height: arg_u32(r, 4)?,
            })
        })
    };
    Ok(SampleSettings {
        region,
        downscale: arg_opt_f64(t, 1)?,
        max_dimension: arg_opt_u32(t, 2)?,
        posterize: posterize_from(&arg(t, 3)?)?,
        clear_transparent: arg_opt_bool(t, 4)?,
        step: arg_opt_u32(t, 5)?,
        min_alpha: arg_opt_u32(t, 6)?.map(|value| value as u16),
        white_threshold: opt_u8(t, 7)?,
        black_threshold: opt_u8(t, 8)?,
        min_saturation: arg_opt_f64(t, 9)?,
    })
}

/// Extracts the palette options: `(preset, colors, algorithm, alpha,
/// distance, fixed_colors, kmeans, sample, decode)`.
#[inline(never)]
fn palette_options_from(val: &Bound<'_, PyAny>) -> PyResult<PaletteOptions> {
    let t = val.cast::<PyTuple>()?;
    Ok(PaletteOptions {
        preset: preset_from(t, 0)?,
        colors: arg_opt_u32(t, 1)?,
        algorithm: algorithm_from(&arg(t, 2)?)?,
        alpha: arg_opt_bool(t, 3)?,
        distance: distance_from(t, 4)?,
        fixed_colors: colors_from(&arg(t, 5)?)?,
        kmeans: arg_opt_u32(t, 6)?,
        sample: sample_from(arg(t, 7)?.cast::<PyTuple>()?)?,
        decode: palette_decode_from(&arg(t, 8)?)?,
        ..PaletteOptions::default()
    })
}

#[inline(never)]
fn preset_from(t: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<Preset>> {
    arg_opt_u32(t, index)?
        .map(|code| enum_at(Preset::ALL, code))
        .transpose()
}

#[inline(never)]
fn distance_from(t: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<ColorDistance>> {
    arg_opt_u32(t, index)?
        .map(|code| enum_at(ColorDistance::ALL, code))
        .transpose()
}

/// Extracts the output: 0 for "indexed", 1 for "raw", or encode options.
#[inline(never)]
fn output_from(val: &Bound<'_, PyAny>) -> PyResult<PaletteOutput> {
    if val.is_instance_of::<PyTuple>() {
        return Ok(PaletteOutput::Encoded(encode_options_from(val)?));
    }
    Ok(if extract_u32(val)? == 1 {
        PaletteOutput::Raw
    } else {
        PaletteOutput::Indexed
    })
}

/// Extracts the swatch generator: `(code, targets)`.
#[inline(never)]
fn generator_from(val: &Bound<'_, PyAny>) -> PyResult<SwatchGenerator> {
    let t = val.cast::<PyTuple>()?;
    if arg_u32(t, 0)? == 1 {
        return Ok(SwatchGenerator::Colorthief3);
    }
    let targets = arg(t, 1)?;
    if targets.is_none() {
        return Ok(SwatchGenerator::default());
    }
    let v = targets.cast::<PyTuple>()?;
    let mut f = [0.0f64; 14];
    for (i, slot) in f.iter_mut().enumerate() {
        *slot = arg_f64(v, i)?;
    }
    Ok(SwatchGenerator::NodeVibrant(SwatchTargets {
        target_dark_luma: f[0],
        max_dark_luma: f[1],
        min_light_luma: f[2],
        target_light_luma: f[3],
        min_normal_luma: f[4],
        target_normal_luma: f[5],
        max_normal_luma: f[6],
        target_mutes_saturation: f[7],
        max_mutes_saturation: f[8],
        target_vibrant_saturation: f[9],
        min_vibrant_saturation: f[10],
        weight_saturation: f[11],
        weight_luma: f[12],
        weight_population: f[13],
    }))
}

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

/// Returns `(palette_data, populations)`: `r, g, b, a` bytes and a tuple.
#[inline(never)]
fn palette_to_py(py: Python<'_>, colors: &[PaletteColor]) -> PyResult<Py<PyAny>> {
    let mut data = Vec::with_capacity(colors.len() * 4);
    let mut populations = PyTupleBuilder::with_capacity(py, colors.len());
    for color in colors {
        data.extend_from_slice(&color.color.to_rgba());
        populations.u64(color.population)?;
    }
    let mut t = PyTupleBuilder::with_capacity(py, 2);
    t.bytes(&data);
    t.push(populations.finish()?);
    t.finish()
}

/// Returns `(width, height, data, palette_data, populations, quality)`.
#[inline(never)]
fn indexed_to_py(py: Python<'_>, image: IndexedImage) -> PyResult<Py<PyAny>> {
    let (width, height, palette, data, quality) = image.into_parts();
    let palette = palette_to_py(py, &palette)?;
    let palette = palette.bind(py);
    let mut t = PyTupleBuilder::with_capacity(py, 6);
    t.u32(width)?;
    t.u32(height)?;
    t.bytes(&data);
    t.push(palette.get_item(0)?.unbind());
    t.push(palette.get_item(1)?.unbind());
    match quality {
        Some(quality) => t.f64(quality)?,
        None => t.none(),
    }
    t.finish()
}

#[inline(never)]
fn result_to_py(py: Python<'_>, result: PaletteResult) -> PyResult<Py<PyAny>> {
    match result {
        PaletteResult::Indexed(image) => indexed_to_py(py, image),
        PaletteResult::Raw(image) => raw_image_to_py(py, image),
        PaletteResult::Encoded(data) => Ok(py_bytes(py, &data)),
        _ => Err(value_error("unknown output")),
    }
}

/// Returns a tuple with None or `(r, g, b, population, proportion, h, s, l,
/// title_text_color, body_text_color, derived)` for each role.
#[inline(never)]
fn swatches_to_py(py: Python<'_>, swatches: &Swatches) -> PyResult<Py<PyAny>> {
    let mut items = PyTupleBuilder::with_capacity(py, swatches.len());
    for swatch in swatches {
        match swatch {
            Some(swatch) => {
                let mut t = PyTupleBuilder::with_capacity(py, 11);
                t.u32(u32::from(swatch.r))?;
                t.u32(u32::from(swatch.g))?;
                t.u32(u32::from(swatch.b))?;
                // The sources of the Python API have integer populations.
                t.u64(swatch.population as u64)?;
                t.f64(swatch.proportion)?;
                t.f64(swatch.hsl[0])?;
                t.f64(swatch.hsl[1])?;
                t.f64(swatch.hsl[2])?;
                t.str(swatch.title_text_color)?;
                t.str(swatch.body_text_color)?;
                t.bool(swatch.derived);
                items.push(t.finish()?);
            }
            None => items.none(),
        }
    }
    items.finish()
}

/// Converts an error of a palette function. A function that got one image,
/// not a list, reports no position.
#[cold]
#[inline(never)]
fn palette_err(py: Python<'_>, error: ImageError, list: bool) -> PyErr {
    let error = match error {
        ImageError::InImage { error, .. } if !list => *error,
        error => error,
    };
    to_py_err(py, error)
}

// ---------------------------------------------------------------------------
// Operations
// ---------------------------------------------------------------------------

#[inline(never)]
fn extract_op(py: Python<'_>, args: &Bound<'_, PyTuple>, swatches: bool) -> PyResult<Py<PyAny>> {
    let inputs = palette_inputs(&arg(args, 0)?)?;
    let mut options = palette_options_from(&arg(args, 1)?)?;
    options.sort = arg_opt_u32(args, 2)?
        .map(|code| enum_at(PALETTE_SORTS, code))
        .transpose()?;
    options.fallback = arg_opt_u32(args, 3)?
        .map(|code| enum_at(FALLBACKS, code))
        .transpose()?;
    let list = arg_bool(args, 4)?;
    let images: Vec<PaletteImage<'_>> = inputs.iter().map(PaletteInput::core).collect();
    if swatches {
        let swatch_options = SwatchOptions {
            palette: options,
            generator: generator_from(&arg(args, 5)?)?,
        };
        let mut swatches = None;
        detach(py, &mut || {
            swatches = Some(core::extract_swatches(&images, &swatch_options));
        });
        let swatches = swatches
            .unwrap()
            .map_err(|error| palette_err(py, error, list))?;
        return swatches_to_py(py, &swatches);
    }
    let mut palette = None;
    detach(py, &mut || {
        palette = Some(core::extract_palette(&images, &options));
    });
    let palette = palette
        .unwrap()
        .map_err(|error| palette_err(py, error, list))?;
    palette_to_py(py, &palette)
}

#[inline(never)]
fn select_swatches_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let colors = colors_from(&arg(args, 0)?)?;
    let populations = arg(args, 1)?;
    let populations = populations.cast::<PyTuple>()?;
    let generator = generator_from(&arg(args, 2)?)?;
    let mut sources = Vec::with_capacity(colors.len());
    for (index, color) in colors.iter().enumerate() {
        sources.push(SwatchSource {
            r: f64::from(color.r),
            g: f64::from(color.g),
            b: f64::from(color.b),
            population: arg_u64(populations, index)? as f64,
        });
    }
    let mut swatches = None;
    detach(py, &mut || {
        swatches = Some(core::select_swatches(&sources, &generator));
    });
    let swatches = swatches.unwrap().map_err(|error| to_py_err(py, error))?;
    swatches_to_py(py, &swatches)
}

#[inline(never)]
fn apply_palette_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let input = PaletteInput::from_py(&arg(args, 0)?)?;
    let palette = colors_from(&arg(args, 1)?)?;
    let options = ApplyPaletteOptions {
        preset: preset_from(args, 2)?,
        dither: dither_from(&arg(args, 3)?)?,
        distance: distance_from(args, 4)?,
        clear_transparent: arg_opt_bool(args, 5)?,
        posterize: posterize_from(&arg(args, 6)?)?,
        decode: palette_decode_from(&arg(args, 7)?)?,
        output: output_from(&arg(args, 8)?)?,
    };
    let image = input.core();
    let mut result = None;
    detach(py, &mut || {
        result = Some(core::apply_palette(image, &palette, &options));
    });
    let result = result
        .unwrap()
        .map_err(|error| palette_err(py, error, false))?;
    result_to_py(py, result)
}

#[inline(never)]
fn quantize_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let input = PaletteInput::from_py(&arg(args, 0)?)?;
    let quality = arg(args, 4)?;
    let quality = if quality.is_none() {
        None
    } else {
        let quality = quality.cast::<PyTuple>()?;
        Some(QualityOptions {
            min: arg_f64(quality, 0)?,
            target: arg_f64(quality, 1)?,
        })
    };
    let options = QuantizeOptions {
        palette: palette_options_from(&arg(args, 1)?)?,
        sort: arg_opt_u32(args, 2)?
            .map(|code| enum_at(QUANTIZE_SORTS, code))
            .transpose()?,
        mapping: arg_opt_u32(args, 3)?
            .map(|code| enum_at(MAPPINGS, code))
            .transpose()?,
        quality,
        dither: dither_from(&arg(args, 5)?)?,
        output: output_from(&arg(args, 6)?)?,
    };
    let image = input.core();
    let mut result = None;
    detach(py, &mut || {
        result = Some(core::quantize(image, &options));
    });
    let result = result
        .unwrap()
        .map_err(|error| palette_err(py, error, false))?;
    result_to_py(py, result)
}

/// The result of [`indexed_op`].
enum IndexedOutput {
    Image(IndexedImage),
    Encoded(Vec<u8>),
}

/// The operations on an `IndexedImage`, which `__init__.py` passes as
/// `(width, height, data, palette_data)`. The image is built again without
/// the GIL, which checks it and counts the populations of its palette.
/// `OP_INDEXED_IMAGE` returns the populations.
#[inline(never)]
fn indexed_op(py: Python<'_>, op: u32, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let image = arg(args, 0)?;
    let image = image.cast::<PyTuple>()?;
    let (width, height) = (arg_u32(image, 0)?, arg_u32(image, 1)?);
    let data = arg(image, 2)?;
    let data = data.cast::<PyBytes>()?.as_bytes();
    let palette = colors_from(&arg(image, 3)?)?;
    let mut order = Vec::new();
    let mut encode = None;
    if op == OP_REMAP_PALETTE {
        let order_arg = arg(args, 1)?;
        let order_tuple = order_arg.cast::<PyTuple>()?;
        order.reserve(order_tuple.len());
        for index in 0..order_tuple.len() {
            order.push(arg_u32(order_tuple, index)?);
        }
    } else if op == OP_ENCODE_INDEXED {
        encode = Some(encode_options_from(&arg(args, 1)?)?);
    }
    let mut output = None;
    let mut palette = Some(palette);
    detach(py, &mut || {
        let palette = palette.take().unwrap();
        output = Some(
            IndexedImage::new(width, height, palette, data.to_vec()).and_then(|image| {
                Ok(match &encode {
                    Some(options) => {
                        IndexedOutput::Encoded(anyfiles_image::encode_indexed(&image, options)?)
                    }
                    None if op == OP_REMAP_PALETTE => {
                        IndexedOutput::Image(core::remap_palette(&image, &order)?)
                    }
                    None => IndexedOutput::Image(image),
                })
            }),
        );
    });
    let output = output.unwrap().map_err(|error| to_py_err(py, error))?;
    match output {
        IndexedOutput::Encoded(data) => Ok(py_bytes(py, &data)),
        IndexedOutput::Image(image) if op == OP_REMAP_PALETTE => indexed_to_py(py, image),
        IndexedOutput::Image(image) => {
            let mut populations = PyTupleBuilder::with_capacity(py, image.palette().len());
            for color in image.palette() {
                populations.u64(color.population)?;
            }
            populations.finish()
        }
    }
}

pub(crate) fn invoke(py: Python<'_>, op: u32, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    match op {
        OP_EXTRACT_PALETTE => extract_op(py, args, false),
        OP_EXTRACT_SWATCHES => extract_op(py, args, true),
        OP_SELECT_SWATCHES => select_swatches_op(py, args),
        OP_APPLY_PALETTE => apply_palette_op(py, args),
        OP_QUANTIZE => quantize_op(py, args),
        OP_NEAREST_COLOR => {
            let palette = colors_from(&arg(args, 0)?)?;
            let color = colors_from(&arg(args, 1)?)?;
            let distance = distance_from(args, 2)?.unwrap_or_default();
            let Some(&color) = color.first() else {
                return Err(value_error("invalid color"));
            };
            let mut found = (0usize, 0.0f64);
            detach(py, &mut || {
                found = core::nearest_color(&palette, color, distance);
            });
            let mut t = PyTupleBuilder::with_capacity(py, 2);
            t.u64(found.0 as u64)?;
            t.f64(found.1)?;
            t.finish()
        }
        OP_INDEXED_IMAGE | OP_REMAP_PALETTE | OP_ENCODE_INDEXED => indexed_op(py, op, args),
        _ => Err(value_error("unknown operation")),
    }
}
