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
use pyo3::types::PyTuple;

use crate::{
    Input, TupleArgs, TupleBuilder, arg, arg_opt_enum, as_bytes, as_tuple, decode_options_from,
    encode_options_from, extract_u64, py_bytes, raw_image_to_py, raw_ref, take, to_py_err,
    value_error,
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
    fn from_py(val: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        let input = Input::from_py(val)?;
        let png_color_type = match &input {
            Input::Raw(..) => arg_opt_enum(PNG_COLOR_TYPES, &*as_tuple(val)?, 3)?,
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
fn palette_inputs<'py>(val: Borrowed<'_, 'py, PyAny>) -> PyResult<Vec<PaletteInput<'py>>> {
    let tuple = as_tuple(val)?;
    let mut inputs = Vec::with_capacity(tuple.len());
    for i in 0..tuple.len() {
        inputs.push(PaletteInput::from_py(arg(&tuple, i)?)?);
    }
    Ok(inputs)
}

/// Extracts colors from `r, g, b, a` bytes.
#[inline(never)]
fn colors_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<Vec<Color>> {
    if val.is_none() {
        return Ok(Vec::new());
    }
    let bytes = as_bytes(val)?;
    let mut colors = Vec::with_capacity(bytes.as_bytes().len() / 4);
    for rgba in bytes.as_bytes().as_chunks::<4>().0 {
        colors.push(Color::from_rgba(*rgba));
    }
    Ok(colors)
}

/// Extracts the algorithm: None, or `(code, ...)` with the code of the name.
#[inline(never)]
fn algorithm_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<Option<PaletteAlgorithm>> {
    if val.is_none() {
        return Ok(None);
    }
    let t = as_tuple(val)?;
    let mut r = TupleArgs::new(&t);
    let alg = match r.u32(0) {
        0 => PaletteAlgorithm::Wu {
            bits: r.u32(1) as u8,
        },
        1 => PaletteAlgorithm::Mmcq {
            variant: r.enum_val(MmcqVariant::ALL, 1),
            color_space: r.enum_val(COLOR_SPACES, 2),
        },
        2 => PaletteAlgorithm::NeuQuant,
        3 => PaletteAlgorithm::NeuQuantFloat,
        4 => PaletteAlgorithm::RgbQuant {
            histogram: r.enum_val(HISTOGRAMS, 1),
        },
        5 => PaletteAlgorithm::Pnn(PnnOptions {
            bins: r.enum_val(PNN_BINS, 1),
            sqrt: r.bool(2),
            one_bit_alpha: r.opt_u8(3),
            clear_alpha_threshold: r.u32(4) as u8,
            clear_alpha_color: r.u32(5) as u8,
        }),
        6 => PaletteAlgorithm::MedianCut,
        7 => PaletteAlgorithm::MaxCoverage,
        8 => PaletteAlgorithm::Octree,
        9 => PaletteAlgorithm::Exact,
        10 => PaletteAlgorithm::Colorgram,
        11 => PaletteAlgorithm::Extcolors {
            tolerance: r.f64(1),
        },
        _ => {
            r.check()?;
            return Err(value_error("invalid option code"));
        }
    };
    r.finish(Some(alg))
}

/// Extracts the posterize options: None or `(rgb, alpha, one_bit_alpha)`.
#[inline(never)]
fn posterize_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<Option<Posterize>> {
    if val.is_none() {
        return Ok(None);
    }
    let t = as_tuple(val)?;
    let mut r = TupleArgs::new(&t);
    let posterize = Posterize {
        rgb: r.u32(0) as u8,
        alpha: r.u32(1) as u8,
        one_bit_alpha: r.opt_u8(2),
    };
    r.finish(Some(posterize))
}

/// Extracts the dither options: None, or the kernel code and the options.
#[inline(never)]
fn dither_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<Option<DitherOptions>> {
    if val.is_none() {
        return Ok(None);
    }
    let t = as_tuple(val)?;
    let mut r = TupleArgs::new(&t);
    let mut options = DitherOptions::kernel(r.enum_val(DitherKernel::ALL, 0));
    options.strength = r.f64(1);
    options.serpentine = r.bool(2);
    options.min_distance = r.f64(3);
    options.gimp_error = r.bool(4);
    options.queue_size = r.u32(5);
    options.propagation = r.f64(6);
    r.finish(Some(options))
}

/// Extracts the decode options with the orientation that the caller set.
#[inline(never)]
fn palette_decode_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<PaletteDecode> {
    let mut decode = PaletteDecode::default();
    if val.is_none() {
        return Ok(decode);
    }
    decode.options = decode_options_from(val)?;
    decode.orientation = arg_opt_enum(Orientation::ALL, &*as_tuple(val)?, 2)?;
    Ok(decode)
}

/// Extracts the sample options.
#[inline(never)]
fn sample_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<SampleSettings> {
    let t = as_tuple(val)?;
    let mut r = TupleArgs::new(&t);
    let region_arg = r.opt_tuple(0);
    let downscale = r.opt_f64(1);
    let max_dimension = r.opt_u32(2);
    let posterize_arg = r.item(3);
    let clear_transparent = r.opt_bool(4);
    let step = r.opt_u32(5);
    let min_alpha = r.opt_u32(6).map(|value| value as u16);
    let white_threshold = r.opt_u8(7);
    let black_threshold = r.opt_u8(8);
    let min_saturation = r.opt_f64(9);
    r.check()?;
    let region = match region_arg {
        None => None,
        Some(region_tuple) => {
            let mut rr = TupleArgs::new(&region_tuple);
            let region = if rr.bool(0) {
                Region::Fraction(FractionRect {
                    x: rr.f64(1),
                    y: rr.f64(2),
                    width: rr.f64(3),
                    height: rr.f64(4),
                })
            } else {
                Region::Pixels(anyfiles_image::Rect {
                    x: rr.u32(1),
                    y: rr.u32(2),
                    width: rr.u32(3),
                    height: rr.u32(4),
                })
            };
            rr.finish(Some(region))?
        }
    };
    Ok(SampleSettings {
        region,
        downscale,
        max_dimension,
        posterize: posterize_from(take(posterize_arg))?,
        clear_transparent,
        step,
        min_alpha,
        white_threshold,
        black_threshold,
        min_saturation,
    })
}

/// Extracts the palette options: `(preset, colors, algorithm, alpha,
/// distance, fixed_colors, kmeans, sample, decode)`.
#[inline(never)]
fn palette_options_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<PaletteOptions> {
    let t = as_tuple(val)?;
    let mut r = TupleArgs::new(&t);
    let preset = r.opt_enum(Preset::ALL, 0);
    let colors = r.opt_u32(1);
    let alg_arg = r.item(2);
    let alpha = r.opt_bool(3);
    let distance = r.opt_enum(ColorDistance::ALL, 4);
    let fixed_arg = r.item(5);
    let kmeans = r.opt_u32(6);
    let sample_arg = r.item(7);
    let decode_arg = r.item(8);
    r.check()?;
    Ok(PaletteOptions {
        preset,
        colors,
        algorithm: algorithm_from(take(alg_arg))?,
        alpha,
        distance,
        fixed_colors: colors_from(take(fixed_arg))?,
        kmeans,
        sample: sample_from(take(sample_arg))?,
        decode: palette_decode_from(take(decode_arg))?,
        ..PaletteOptions::default()
    })
}

/// Extracts the output: 0 for "indexed", 1 for "raw", or encode options.
#[inline(never)]
fn output_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<PaletteOutput> {
    if val.is_instance_of::<PyTuple>() {
        return Ok(PaletteOutput::Encoded(encode_options_from(val)?));
    }
    Ok(if extract_u64(val)? == 1 {
        PaletteOutput::Raw
    } else {
        PaletteOutput::Indexed
    })
}

/// Extracts the swatch generator: `(code, targets)`.
#[inline(never)]
fn generator_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<SwatchGenerator> {
    let t = as_tuple(val)?;
    let mut r = TupleArgs::new(&t);
    let code = r.u32(0);
    let targets = if code == 1 { None } else { r.opt_tuple(1) };
    r.check()?;
    if code == 1 {
        return Ok(SwatchGenerator::Colorthief3);
    }
    let Some(v) = targets else {
        return Ok(SwatchGenerator::default());
    };
    let mut vr = TupleArgs::new(&v);
    let mut core = SwatchTargets::default();
    let fields = [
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
    for (index, field) in fields.into_iter().enumerate() {
        *field = vr.f64(index);
    }
    vr.finish(SwatchGenerator::NodeVibrant(core))
}

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

/// Builds `(palette_data, populations)` as Python objects.
#[inline(never)]
fn palette_parts(py: Python<'_>, colors: &[PaletteColor]) -> PyResult<(Py<PyAny>, Py<PyAny>)> {
    let mut data = vec![0u8; colors.len() * 4];
    let mut populations = TupleBuilder::with_capacity(py, colors.len());
    for (dst, color) in data.as_chunks_mut::<4>().0.iter_mut().zip(colors) {
        *dst = color.color.to_rgba();
        populations.push_u64(color.population);
    }
    Ok((py_bytes(py, &data), populations.finish()?))
}

/// Returns `(palette_data, populations)`: `r, g, b, a` bytes and a tuple.
#[inline(never)]
fn palette_to_py(py: Python<'_>, colors: &[PaletteColor]) -> PyResult<Py<PyAny>> {
    let (data, populations) = palette_parts(py, colors)?;
    let mut out = TupleBuilder::with_capacity(py, 2);
    out.push(data);
    out.push(populations);
    out.finish()
}

/// Returns `(width, height, data, palette_data, populations, quality)`.
#[inline(never)]
fn indexed_to_py(py: Python<'_>, image: IndexedImage) -> PyResult<Py<PyAny>> {
    let (width, height, palette, data, quality) = image.into_parts();
    let (palette_data, populations) = palette_parts(py, &palette)?;
    let mut t = TupleBuilder::with_capacity(py, 6);
    t.push_u32(width);
    t.push_u32(height);
    t.push_bytes(&data);
    t.push(palette_data);
    t.push(populations);
    t.push_opt_f64(quality);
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
    let mut outer = TupleBuilder::with_capacity(py, swatches.len());
    for swatch in swatches {
        match swatch {
            Some(swatch) => {
                let mut t = TupleBuilder::with_capacity(py, 11);
                t.push_u32(u32::from(swatch.r));
                t.push_u32(u32::from(swatch.g));
                t.push_u32(u32::from(swatch.b));
                // The sources of the Python API have integer populations.
                t.push_u64(swatch.population as u64);
                t.push_f64(swatch.proportion);
                t.push_f64(swatch.hsl[0]);
                t.push_f64(swatch.hsl[1]);
                t.push_f64(swatch.hsl[2]);
                t.push_str(swatch.title_text_color);
                t.push_str(swatch.body_text_color);
                t.push_bool(swatch.derived);
                outer.push(t.finish()?);
            }
            None => outer.push_none(),
        }
    }
    outer.finish()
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
    let mut r = TupleArgs::new(args);
    let inputs_arg = r.item(0);
    let options_arg = r.item(1);
    let sort = r.opt_enum(PALETTE_SORTS, 2);
    let fallback = r.opt_enum(FALLBACKS, 3);
    let list = r.bool(4);
    let gen_arg = if swatches { r.item(5) } else { None };
    r.check()?;
    let generator = match gen_arg {
        Some(val) => Some(generator_from(val)?),
        None => None,
    };
    let mut options = palette_options_from(take(options_arg))?;
    options.sort = sort;
    options.fallback = fallback;
    let inputs = palette_inputs(take(inputs_arg))?;
    let mut images = Vec::with_capacity(inputs.len());
    for input in &inputs {
        images.push(input.core());
    }
    if let Some(generator) = generator {
        let swatch_options = SwatchOptions {
            palette: options,
            generator,
        };
        let swatches = py
            .detach(|| core::extract_swatches(&images, &swatch_options))
            .map_err(|error| palette_err(py, error, list))?;
        return swatches_to_py(py, &swatches);
    }
    let palette = py
        .detach(|| core::extract_palette(&images, &options))
        .map_err(|error| palette_err(py, error, list))?;
    palette_to_py(py, &palette)
}

#[inline(never)]
fn select_swatches_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let populations = as_tuple(arg(args, 1)?)?;
    let generator = generator_from(arg(args, 2)?)?;
    let colors = colors_from(arg(args, 0)?)?;
    let mut pr = TupleArgs::new(&populations);
    let mut sources = Vec::with_capacity(colors.len());
    for (index, color) in colors.iter().enumerate() {
        sources.push(SwatchSource {
            r: f64::from(color.r),
            g: f64::from(color.g),
            b: f64::from(color.b),
            population: pr.u64(index) as f64,
        });
    }
    pr.check()?;
    let swatches = py
        .detach(|| core::select_swatches(&sources, &generator))
        .map_err(|error| to_py_err(py, error))?;
    swatches_to_py(py, &swatches)
}

#[inline(never)]
fn apply_palette_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let mut r = TupleArgs::new(args);
    let input_arg = r.item(0);
    let palette_arg = r.item(1);
    let preset = r.opt_enum(Preset::ALL, 2);
    let dither_arg = r.item(3);
    let distance = r.opt_enum(ColorDistance::ALL, 4);
    let clear_transparent = r.opt_bool(5);
    let posterize_arg = r.item(6);
    let decode_arg = r.item(7);
    let output_arg = r.item(8);
    r.check()?;
    let options = ApplyPaletteOptions {
        preset,
        dither: dither_from(take(dither_arg))?,
        distance,
        clear_transparent,
        posterize: posterize_from(take(posterize_arg))?,
        decode: palette_decode_from(take(decode_arg))?,
        output: output_from(take(output_arg))?,
    };
    let palette = colors_from(take(palette_arg))?;
    let input = PaletteInput::from_py(take(input_arg))?;
    let image = input.core();
    let result = py
        .detach(|| core::apply_palette(image, &palette, &options))
        .map_err(|error| palette_err(py, error, false))?;
    result_to_py(py, result)
}

#[inline(never)]
fn quantize_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let mut r = TupleArgs::new(args);
    let input_arg = r.item(0);
    let palette_arg = r.item(1);
    let sort = r.opt_enum(QUANTIZE_SORTS, 2);
    let mapping = r.opt_enum(MAPPINGS, 3);
    let quality_arg = r.opt_tuple(4);
    let dither_arg = r.item(5);
    let output_arg = r.item(6);
    r.check()?;
    let quality = match quality_arg {
        None => None,
        Some(quality_tuple) => {
            let mut qr = TupleArgs::new(&quality_tuple);
            let q = QualityOptions {
                min: qr.f64(0),
                target: qr.f64(1),
            };
            qr.finish(Some(q))?
        }
    };
    let options = QuantizeOptions {
        palette: palette_options_from(take(palette_arg))?,
        sort,
        mapping,
        quality,
        dither: dither_from(take(dither_arg))?,
        output: output_from(take(output_arg))?,
    };
    let input = PaletteInput::from_py(take(input_arg))?;
    let image = input.core();
    let result = py
        .detach(|| core::quantize(image, &options))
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
    let image = as_tuple(arg(args, 0)?)?;
    let mut ir = TupleArgs::new(&image);
    let width = ir.u32(0);
    let height = ir.u32(1);
    let data = ir.bytes(2);
    let palette_arg = ir.item(3);
    ir.check()?;
    let data = take(data);
    let data = data.as_bytes();
    let palette = colors_from(take(palette_arg))?;
    let mut order = Vec::new();
    let mut encode = None;
    if op == OP_REMAP_PALETTE {
        let order_tuple = as_tuple(arg(args, 1)?)?;
        let mut or = TupleArgs::new(&order_tuple);
        order.reserve(order_tuple.len());
        for index in 0..order_tuple.len() {
            order.push(or.u32(index));
        }
        or.check()?;
    } else if op == OP_ENCODE_INDEXED {
        encode = Some(encode_options_from(arg(args, 1)?)?);
    }
    let output = py
        .detach(|| {
            let image = IndexedImage::new(width, height, palette, data.to_vec())?;
            Ok(match &encode {
                Some(options) => {
                    IndexedOutput::Encoded(anyfiles_image::encode_indexed(&image, options)?)
                }
                None if op == OP_REMAP_PALETTE => {
                    IndexedOutput::Image(core::remap_palette(&image, &order)?)
                }
                None => IndexedOutput::Image(image),
            })
        })
        .map_err(|error| to_py_err(py, error))?;
    match output {
        IndexedOutput::Encoded(data) => Ok(py_bytes(py, &data)),
        IndexedOutput::Image(image) if op == OP_REMAP_PALETTE => indexed_to_py(py, image),
        IndexedOutput::Image(image) => {
            let mut populations = TupleBuilder::with_capacity(py, image.palette().len());
            for color in image.palette() {
                populations.push_u64(color.population);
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
            let palette = colors_from(arg(args, 0)?)?;
            let color = colors_from(arg(args, 1)?)?;
            let distance = arg_opt_enum(ColorDistance::ALL, args, 2)?.unwrap_or_default();
            let Some(&color) = color.first() else {
                return Err(value_error("invalid color"));
            };
            let (index, distance) = py.detach(|| core::nearest_color(&palette, color, distance));
            let mut out = TupleBuilder::with_capacity(py, 2);
            out.push_u64(index as u64);
            out.push_f64(distance);
            out.finish()
        }
        OP_INDEXED_IMAGE | OP_REMAP_PALETTE | OP_ENCODE_INDEXED => indexed_op(py, op, args),
        _ => Err(value_error("unknown operation")),
    }
}
