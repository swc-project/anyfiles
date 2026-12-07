//! Python binding for `anyfiles_image`.

mod palette;

use std::io;
use std::path::PathBuf;

use anyfiles::image::ImageFormat;
use anyfiles_image::compare::{
    Algorithm, CompareImagesOptions, CompareImagesResult, DiffOutput, ImageInput,
};
use anyfiles_image::hash::{HashAlgorithm, HashOptions, ImageHash as CoreImageHash, Wavelet};
use anyfiles_image::jpeg::{
    JpegChromaSubsampling, JpegEncodeColorType, JpegEncodeOptions as CoreJpegEncodeOptions,
};
use anyfiles_image::png::{
    PngCompression, PngDecodeOptions as CorePngDecodeOptions, PngEncodeColorType,
    PngEncodeOptions as CorePngEncodeOptions, PngFilter,
};
use anyfiles_image::{
    CompareInput, FormatDetails, ImageError, ImageOutput, LoadedImage, Orientation, OutputImage,
    PixelFormat, ResizeFilter, ResizeFit,
};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyList, PyString, PyTuple};

const OP_DETECT: u32 = 0;
const OP_DETECT_PREFIX_LEN: u32 = 1;
const OP_DETECT_FILE: u32 = 2;
const OP_FORMAT_SUPPORT: u32 = 3;
const OP_READ_IMAGE_INFO: u32 = 4;
const OP_READ_IMAGE_INFO_FILE: u32 = 5;
const OP_DECODE: u32 = 6;
const OP_DECODE_FILE: u32 = 7;
const OP_ENCODE: u32 = 8;
const OP_COMPARE_IMAGES: u32 = 9;
const OP_SSIM: u32 = 10;
const OP_RESIZE: u32 = 11;
const OP_CROP: u32 = 12;
const OP_ALPHA_BOUNDS: u32 = 13;
const OP_HASH_IMAGE: u32 = 14;
const OP_HASH_FROM_HEX: u32 = 15;
const OP_HASH_DISTANCE: u32 = 16;
// The palette operations, from 17, are in `palette.rs`.

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[cold]
#[inline(never)]
fn value_error(message: &str) -> PyErr {
    PyValueError::new_err(message.to_owned())
}

#[cold]
#[inline(never)]
fn invalid_option_code() -> PyErr {
    value_error("invalid option code")
}

/// Converts an error of the family crate to a Python exception.
#[cold]
#[inline(never)]
fn to_py_err(py: Python<'_>, error: ImageError) -> PyErr {
    let message = error.to_string();
    let inner = error.without_input();
    let kind: u32 = match inner {
        ImageError::UnsupportedFormat { .. } => 1,
        ImageError::Decode { .. } => 2,
        ImageError::Encode { .. } => 3,
        ImageError::Limit { .. } | ImageError::MemoryLimit { .. } => 4,
        ImageError::InvalidImage { .. } => 5,
        ImageError::SizeMismatch { .. } => 6,
        ImageError::Quality { .. } => 7,
        _ => 0,
    };
    let build = || -> PyResult<Bound<'_, PyAny>> {
        let extra = match inner {
            ImageError::SizeMismatch { expected, actual } => {
                let mut t = PyTupleBuilder::with_capacity(py, 4);
                t.u32(expected.width)?;
                t.u32(expected.height)?;
                t.u32(actual.width)?;
                t.u32(actual.height)?;
                t.finish()?
            }
            ImageError::Quality { quality, min } => {
                let mut t = PyTupleBuilder::with_capacity(py, 2);
                t.f64(*quality)?;
                t.f64(*min)?;
                t.finish()?
            }
            _ => py.None(),
        };
        let mut args = PyTupleBuilder::with_capacity(py, 6);
        args.u32(kind)?;
        args.str(&message)?;
        args.opt_str(error.format().map(ImageFormat::as_str))?;
        args.opt_str(error.input().map(CompareInput::as_str))?;
        match error.index() {
            Some(index) => args.u64(index as u64)?,
            None => args.none(),
        }
        args.push(extra);
        let args = args.finish_tuple()?;
        py.import("anyfiles_image")?
            .getattr("_make_error")?
            .call1(&args)
    };
    match build() {
        Ok(value) => PyErr::from_value(value),
        Err(other) => other,
    }
}

/// Makes the `OSError` subclass for an I/O error on the file at `path`, as
/// `open` does. Python's `OSError.__new__` selects the PEP 3151 subclass
/// from the OS error code.
#[cold]
#[inline(never)]
fn io_error(error: io::Error, path: &Bound<'_, PyAny>) -> PyErr {
    let py = path.py();
    let class = py.get_type::<pyo3::exceptions::PyOSError>();
    let message = error.to_string();
    let build = || -> PyResult<Bound<'_, PyAny>> {
        let mut args = PyTupleBuilder::with_capacity(py, 4);
        match error.raw_os_error() {
            Some(code) => {
                let strerror = message
                    .rsplit_once(" (os error ")
                    .filter(|(_, tail)| tail.ends_with(')'))
                    .map_or(message.as_str(), |(head, _)| head);
                if cfg!(windows) {
                    // Python finds `errno` from the Windows error code.
                    args.none();
                    args.str(strerror)?;
                    args.push(path.clone().unbind());
                    args.i32(code)?;
                } else {
                    args.i32(code)?;
                    args.str(strerror)?;
                    args.push(path.clone().unbind());
                }
            }
            None => {
                args.str(&message)?;
                args.push(path.clone().unbind());
            }
        }
        let args = args.finish_tuple()?;
        class.call1(&args)
    };
    match build() {
        Ok(value) => PyErr::from_value(value),
        Err(other) => other,
    }
}

/// Releases the GIL for `f` through a single non-generic entry point.
#[inline(never)]
pub(crate) fn detach(py: Python<'_>, f: &mut (dyn FnMut() + Send)) {
    py.detach(f);
}

// ---------------------------------------------------------------------------
// Conversion helpers
// ---------------------------------------------------------------------------

pub(crate) struct PyTupleBuilder<'py> {
    py: Python<'py>,
    items: Vec<Py<PyAny>>,
}

impl<'py> PyTupleBuilder<'py> {
    #[inline(never)]
    pub(crate) fn with_capacity(py: Python<'py>, cap: usize) -> Self {
        Self {
            py,
            items: Vec::with_capacity(cap),
        }
    }

    #[inline(never)]
    pub(crate) fn push(&mut self, value: Py<PyAny>) {
        self.items.push(value);
    }

    #[inline(never)]
    pub(crate) fn none(&mut self) {
        self.items.push(self.py.None());
    }

    #[inline(never)]
    pub(crate) fn bool(&mut self, value: bool) {
        self.items.push(py_bool(self.py, value));
    }

    #[inline(never)]
    pub(crate) fn u32(&mut self, value: u32) -> PyResult<()> {
        self.items.push(py_u32(self.py, value)?);
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn i32(&mut self, value: i32) -> PyResult<()> {
        self.items.push(py_i32(self.py, value)?);
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn u64(&mut self, value: u64) -> PyResult<()> {
        self.items.push(py_u64(self.py, value)?);
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn f64(&mut self, value: f64) -> PyResult<()> {
        self.items.push(py_f64(self.py, value)?);
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn str(&mut self, value: &str) -> PyResult<()> {
        self.items.push(py_str(self.py, value)?);
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn opt_str(&mut self, value: Option<&str>) -> PyResult<()> {
        self.items.push(py_opt_str(self.py, value)?);
        Ok(())
    }

    #[inline(never)]
    pub(crate) fn bytes(&mut self, data: &[u8]) {
        self.items.push(py_bytes(self.py, data));
    }

    #[inline(never)]
    pub(crate) fn finish_tuple(self) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(self.py, self.items)
    }

    #[inline(never)]
    pub(crate) fn finish(self) -> PyResult<Py<PyAny>> {
        Ok(self.finish_tuple()?.into_any().unbind())
    }
}

#[inline(never)]
fn py_list(py: Python<'_>, items: &[Py<PyAny>]) -> PyResult<Py<PyAny>> {
    Ok(PyList::new(py, items)?.into_any().unbind())
}

#[inline(never)]
fn py_str(py: Python<'_>, value: &str) -> PyResult<Py<PyAny>> {
    Ok(PyString::new(py, value).into_any().unbind())
}

#[inline(never)]
fn py_opt_str(py: Python<'_>, value: Option<&str>) -> PyResult<Py<PyAny>> {
    match value {
        Some(value) => py_str(py, value),
        None => Ok(py.None()),
    }
}

#[inline(never)]
fn py_bool(py: Python<'_>, value: bool) -> Py<PyAny> {
    PyBool::new(py, value).to_owned().into_any().unbind()
}

#[inline(never)]
fn py_u32(py: Python<'_>, value: u32) -> PyResult<Py<PyAny>> {
    Ok(value.into_pyobject(py)?.into_any().unbind())
}

#[inline(never)]
fn py_i32(py: Python<'_>, value: i32) -> PyResult<Py<PyAny>> {
    Ok(value.into_pyobject(py)?.into_any().unbind())
}

#[inline(never)]
fn py_u64(py: Python<'_>, value: u64) -> PyResult<Py<PyAny>> {
    Ok(value.into_pyobject(py)?.into_any().unbind())
}

#[inline(never)]
fn py_f64(py: Python<'_>, value: f64) -> PyResult<Py<PyAny>> {
    Ok(value.into_pyobject(py)?.into_any().unbind())
}

#[inline(never)]
fn py_bytes(py: Python<'_>, data: &[u8]) -> Py<PyAny> {
    PyBytes::new(py, data).into_any().unbind()
}

#[inline(never)]
fn raw_image_to_py(py: Python<'_>, image: anyfiles_image::RawImage) -> PyResult<Py<PyAny>> {
    let mut t = PyTupleBuilder::with_capacity(py, 3);
    t.u32(image.width())?;
    t.u32(image.height())?;
    t.bytes(image.data());
    t.finish()
}

#[inline(never)]
fn rect_to_py(py: Python<'_>, rect: anyfiles_image::Rect) -> PyResult<Py<PyAny>> {
    let mut t = PyTupleBuilder::with_capacity(py, 4);
    t.u32(rect.x)?;
    t.u32(rect.y)?;
    t.u32(rect.width)?;
    t.u32(rect.height)?;
    t.finish()
}

#[inline(never)]
fn detected_to_py(py: Python<'_>, format: Option<ImageFormat>) -> PyResult<Py<PyAny>> {
    match format {
        Some(format) => {
            let mut t = PyTupleBuilder::with_capacity(py, 2);
            t.str(format.as_str())?;
            t.str(format.mime_type())?;
            t.finish()
        }
        None => Ok(py.None()),
    }
}

#[inline(never)]
fn info_to_py(py: Python<'_>, info: anyfiles_image::ImageInfo) -> PyResult<Py<PyAny>> {
    let details = match info.details {
        FormatDetails::Png(png) => {
            let mut d = PyTupleBuilder::with_capacity(py, 5);
            d.u32(0)?;
            d.u32(u32::from(png.bit_depth))?;
            d.str(png.color_type.as_str())?;
            d.bool(png.interlaced);
            match png.gamma {
                Some(g) => d.f64(g)?,
                None => d.none(),
            }
            d.finish()?
        }
        FormatDetails::Jpeg(jpeg) => {
            let mut d = PyTupleBuilder::with_capacity(py, 3);
            d.u32(1)?;
            d.bool(jpeg.progressive);
            d.str(jpeg.color_space.as_str())?;
            d.finish()?
        }
        _ => py.None(),
    };
    let mut t = PyTupleBuilder::with_capacity(py, 9);
    t.str(info.format.as_str())?;
    t.str(info.format.mime_type())?;
    t.u32(info.width)?;
    t.u32(info.height)?;
    t.bool(info.has_alpha);
    t.u32(info.frame_count)?;
    t.u32(u32::from(info.orientation))?;
    t.bool(info.has_icc_profile);
    t.push(details);
    t.finish()
}

#[inline(never)]
fn decoded_to_py(py: Python<'_>, decoded: anyfiles_image::DecodedImage) -> PyResult<Py<PyAny>> {
    let mut t = PyTupleBuilder::with_capacity(py, 4);
    t.u32(decoded.image.width())?;
    t.u32(decoded.image.height())?;
    t.bytes(decoded.image.data());
    t.push(info_to_py(py, decoded.info)?);
    t.finish()
}

#[inline(never)]
fn hash_to_py(py: Python<'_>, hash: &CoreImageHash) -> PyResult<Py<PyAny>> {
    let mut t = PyTupleBuilder::with_capacity(py, 4);
    t.opt_str(hash.algorithm().map(HashAlgorithm::as_str))?;
    t.u32(hash.rows())?;
    t.u32(hash.columns())?;
    t.str(hash.hex())?;
    t.finish()
}

#[inline(never)]
fn arg<'py>(args: &Bound<'py, PyTuple>, index: usize) -> PyResult<Bound<'py, PyAny>> {
    args.get_item(index)
}

#[inline(never)]
fn extract_u32(val: &Bound<'_, PyAny>) -> PyResult<u32> {
    val.extract()
}

#[inline(never)]
fn extract_f64(val: &Bound<'_, PyAny>) -> PyResult<f64> {
    val.extract()
}

#[inline(never)]
fn arg_path(val: &Bound<'_, PyAny>) -> PyResult<PathBuf> {
    val.extract()
}

#[inline(never)]
fn arg_u32(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<u32> {
    extract_u32(&arg(args, index)?)
}

#[inline(never)]
fn arg_u64(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<u64> {
    arg(args, index)?.extract()
}

#[inline(never)]
fn arg_opt_u32(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<u32>> {
    let val = arg(args, index)?;
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(extract_u32(&val)?))
}

#[inline(never)]
fn arg_bool(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<bool> {
    Ok(arg(args, index)?.cast::<PyBool>()?.is_true())
}

#[inline(never)]
fn arg_opt_bool(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<bool>> {
    let val = arg(args, index)?;
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(val.cast::<PyBool>()?.is_true()))
}

#[inline(never)]
fn arg_f64(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<f64> {
    extract_f64(&arg(args, index)?)
}

#[inline(never)]
fn arg_opt_f64(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<f64>> {
    let val = arg(args, index)?;
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(extract_f64(&val)?))
}

#[inline(never)]
fn arg_bytes<'py>(args: &Bound<'py, PyTuple>, index: usize) -> PyResult<Bound<'py, PyBytes>> {
    Ok(arg(args, index)?.cast_into::<PyBytes>()?)
}

fn enum_at<T: Copy>(all: &[T], index: u32) -> PyResult<T> {
    all.get(index as usize)
        .copied()
        .ok_or_else(invalid_option_code)
}

#[inline(never)]
fn parse_color_tuple(val: &Bound<'_, PyAny>) -> PyResult<[u8; 3]> {
    let tuple = val.cast::<PyTuple>()?;
    Ok([
        arg_u32(tuple, 0)? as u8,
        arg_u32(tuple, 1)? as u8,
        arg_u32(tuple, 2)? as u8,
    ])
}

#[inline(never)]
fn parse_opt_color(val: &Bound<'_, PyAny>) -> PyResult<Option<[u8; 3]>> {
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(parse_color_tuple(val)?))
}

#[inline(never)]
fn parse_formats(val: &Bound<'_, PyAny>) -> PyResult<Option<Vec<ImageFormat>>> {
    if val.is_none() {
        return Ok(None);
    }
    let list = val.cast::<PyTuple>()?;
    let mut out = Vec::with_capacity(list.len());
    for item in list.iter() {
        out.push(enum_at(ImageFormat::ALL, extract_u32(&item)?)?);
    }
    Ok(Some(out))
}

#[inline(never)]
fn decode_options_from(val: &Bound<'_, PyAny>) -> PyResult<anyfiles_image::DecodeOptions> {
    let mut options = anyfiles_image::DecodeOptions::default();
    if val.is_none() {
        return Ok(options);
    }
    let tuple = val.cast::<PyTuple>()?;
    options.formats = parse_formats(&arg(tuple, 0)?)?;
    options.max_pixels = arg_u64(tuple, 1)?;
    // None, which a palette preset can read as "ignore", is "apply" here.
    if let Some(code) = arg_opt_u32(tuple, 2)? {
        options.orientation = enum_at(Orientation::ALL, code)?;
    }
    let mut png = CorePngDecodeOptions::default();
    png.check_crc = arg_bool(tuple, 3)?;
    options.png = png;
    Ok(options)
}

#[inline(never)]
fn encode_options_from(val: &Bound<'_, PyAny>) -> PyResult<anyfiles_image::EncodeOptions> {
    let tuple = val.cast::<PyTuple>()?;
    match arg_u32(tuple, 0)? {
        0 => {
            let mut options = CorePngEncodeOptions::default();
            options.color_type = arg_opt_u32(tuple, 1)?
                .map(|code| enum_at(PngEncodeColorType::ALL, code))
                .transpose()?;
            options.compression = enum_at(PngCompression::ALL, arg_u32(tuple, 2)?)?;
            options.filter = arg_opt_u32(tuple, 3)?
                .map(|code| enum_at(PngFilter::ALL, code))
                .transpose()?;
            options.background = parse_opt_color(&arg(tuple, 4)?)?;
            Ok(anyfiles_image::EncodeOptions::Png(options))
        }
        1 => {
            let mut options = CoreJpegEncodeOptions::default();
            options.quality = arg_u32(tuple, 1)? as u8;
            options.progressive = arg_bool(tuple, 2)?;
            options.chroma_subsampling = enum_at(JpegChromaSubsampling::ALL, arg_u32(tuple, 3)?)?;
            options.color_type = enum_at(JpegEncodeColorType::ALL, arg_u32(tuple, 4)?)?;
            options.background = parse_opt_color(&arg(tuple, 5)?)?;
            Ok(anyfiles_image::EncodeOptions::Jpeg(options))
        }
        _ => Err(value_error("invalid encode options")),
    }
}

#[inline(never)]
fn diff_output_from(val: &Bound<'_, PyAny>) -> PyResult<DiffOutput> {
    if val.is_none() {
        return Ok(DiffOutput::None);
    }
    if let Ok(flag) = val.cast::<PyBool>() {
        return Ok(if flag.is_true() {
            DiffOutput::Raw
        } else {
            DiffOutput::None
        });
    }
    Ok(DiffOutput::Encoded(encode_options_from(val)?))
}

#[inline(never)]
fn image_output_from(val: &Bound<'_, PyAny>) -> PyResult<ImageOutput> {
    if val.is_none() {
        return Ok(ImageOutput::Raw);
    }
    Ok(ImageOutput::Encoded(encode_options_from(val)?))
}

enum Input<'py> {
    Raw(u32, u32, Bound<'py, PyBytes>),
    Encoded(Bound<'py, PyBytes>),
}

impl<'py> Input<'py> {
    #[inline(never)]
    fn from_py(val: &Bound<'py, PyAny>) -> PyResult<Self> {
        if let Ok(bytes) = val.cast::<PyBytes>() {
            return Ok(Self::Encoded(bytes.clone()));
        }
        let tuple = val.cast::<PyTuple>()?;
        Ok(Self::Raw(
            arg_u32(tuple, 0)?,
            arg_u32(tuple, 1)?,
            arg_bytes(tuple, 2)?,
        ))
    }

    fn core(&self) -> ImageInput<'_> {
        match self {
            Self::Raw(width, height, data) => {
                ImageInput::Raw(raw_ref(*width, *height, data.as_bytes()))
            }
            Self::Encoded(data) => ImageInput::Encoded(data.as_bytes()),
        }
    }
}

/// Returns the RGBA image of a `RawImage`, which checked the size of the data.
#[inline(never)]
fn raw_ref(width: u32, height: u32, data: &[u8]) -> anyfiles_image::RawImageRef<'_> {
    match anyfiles_image::RawImageRef::new(width, height, PixelFormat::Rgba8, data) {
        Ok(image) => image,
        Err(_) => unreachable!("checked in RawImage constructor"),
    }
}

#[inline(never)]
fn with_loaded(
    py: Python<'_>,
    image: &Bound<'_, PyAny>,
    decode: &Bound<'_, PyAny>,
    f: &mut (dyn FnMut(anyfiles_image::RawImageRef<'_>) -> Result<(), ImageError> + Send),
) -> PyResult<()> {
    let input = Input::from_py(image)?;
    let decode = decode_options_from(decode)?;
    let input = input.core();
    let mut res = Ok(());
    detach(py, &mut || {
        res = input.load(&decode).and_then(|loaded| f(loaded.image()));
    });
    res.map_err(|error| to_py_err(py, error))
}

#[inline(never)]
fn transform_image(
    py: Python<'_>,
    image: &Bound<'_, PyAny>,
    decode: &Bound<'_, PyAny>,
    output: ImageOutput,
    transform: &(
         dyn Fn(anyfiles_image::RawImageRef<'_>) -> Result<anyfiles_image::RawImage, ImageError>
             + Sync
     ),
) -> PyResult<Py<PyAny>> {
    let mut result = None;
    with_loaded(py, image, decode, &mut |image| {
        result = Some(output.write(transform(image)?)?);
        Ok(())
    })?;
    match result {
        Some(OutputImage::Raw(image)) => raw_image_to_py(py, image),
        Some(OutputImage::Encoded(data)) => Ok(py_bytes(py, &data)),
        None => unreachable!("set when with_loaded succeeds"),
    }
}

#[inline(never)]
fn compare_result_to_py(
    py: Python<'_>,
    result: anyfiles_image::compare::CompareResult,
    diff_image: Option<Py<PyAny>>,
    diff_encoded: Option<Py<PyAny>>,
    decoded_a: Option<anyfiles_image::RawImage>,
    decoded_b: Option<anyfiles_image::RawImage>,
) -> PyResult<Py<PyAny>> {
    let mut t = PyTupleBuilder::with_capacity(py, 10);
    t.u32(result.width)?;
    t.u32(result.height)?;
    t.u64(result.diff_pixels)?;
    t.u64(result.antialiased_pixels)?;
    match result.window_diff_pixels {
        Some(value) => t.u64(value)?,
        None => t.none(),
    }
    match result.diff_bounds {
        Some(rect) => t.push(rect_to_py(py, rect)?),
        None => t.none(),
    }
    t.push(diff_image.unwrap_or_else(|| py.None()));
    t.push(diff_encoded.unwrap_or_else(|| py.None()));
    match decoded_a {
        Some(image) => t.push(raw_image_to_py(py, image)?),
        None => t.none(),
    }
    match decoded_b {
        Some(image) => t.push(raw_image_to_py(py, image)?),
        None => t.none(),
    }
    t.finish()
}

#[inline(never)]
fn compare_images_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let a = Input::from_py(&arg(args, 0)?)?;
    let b = Input::from_py(&arg(args, 1)?)?;
    let mut compare = anyfiles_image::compare::CompareOptions::default();
    compare.algorithm = enum_at(Algorithm::ALL, arg_u32(args, 2)?)?;
    compare.threshold = arg_f64(args, 3)?;
    compare.include_aa = arg_bool(args, 4)?;
    compare.alpha = arg_f64(args, 5)?;
    compare.aa_color = parse_color_tuple(&arg(args, 6)?)?;
    compare.diff_color = parse_color_tuple(&arg(args, 7)?)?;
    compare.diff_color_alt = parse_opt_color(&arg(args, 8)?)?;
    compare.diff_mask = arg_bool(args, 9)?;
    compare.checkerboard = arg_bool(args, 10)?;
    compare.window_size = arg_opt_u32(args, 11)?;
    let mask_arg = arg(args, 12)?;
    let ignore_mask = if mask_arg.is_none() {
        None
    } else {
        Some(mask_arg.cast_into::<PyBytes>()?)
    };
    compare.ignore_mask = ignore_mask.as_ref().map(|mask| mask.as_bytes());

    let mut options = CompareImagesOptions::default();
    options.compare = compare;
    options.decode = decode_options_from(&arg(args, 13)?)?;
    options.diff = diff_output_from(&arg(args, 14)?)?;
    options.decoded = arg_bool(args, 15)?;

    let (a, b) = (a.core(), b.core());
    if let DiffOutput::Raw = options.diff {
        let mut pair = None;
        detach(py, &mut || {
            pair = Some(ImageInput::load_pair(a, b, &options.decode));
        });
        let (a, b) = pair.unwrap().map_err(|error| to_py_err(py, error))?;
        let (image_a, image_b) = (a.image(), b.image());
        let mut result = None;
        let data = PyBytes::new_with(py, image_a.data().len(), |output| {
            let mut compared = None;
            detach(py, &mut || {
                compared = Some(anyfiles_image::compare::compare(
                    image_a,
                    image_b,
                    Some(output),
                    &options.compare,
                ));
            });
            result = Some(compared.unwrap().map_err(|error| to_py_err(py, error))?);
            Ok(())
        })?;
        let result = result.unwrap();
        let mut diff_image = PyTupleBuilder::with_capacity(py, 3);
        diff_image.u32(image_a.width())?;
        diff_image.u32(image_a.height())?;
        diff_image.push(data.into_any().unbind());
        let diff_image = diff_image.finish()?;
        let take_decoded = |image: LoadedImage<'_>| match image {
            LoadedImage::Owned(image) if options.decoded => Some(image),
            _ => None,
        };
        return compare_result_to_py(
            py,
            result,
            Some(diff_image),
            None,
            take_decoded(a),
            take_decoded(b),
        );
    }

    let mut compared = None;
    detach(py, &mut || {
        compared = Some(anyfiles_image::compare::compare_images(a, b, &options));
    });
    let CompareImagesResult {
        result,
        diff_image,
        diff_encoded,
        decoded_a,
        decoded_b,
        ..
    } = compared.unwrap().map_err(|error| to_py_err(py, error))?;
    let diff_image = diff_image
        .map(|image| raw_image_to_py(py, image))
        .transpose()?;
    let diff_encoded = diff_encoded.map(|data| py_bytes(py, &data));
    compare_result_to_py(py, result, diff_image, diff_encoded, decoded_a, decoded_b)
}

enum HashOperand {
    Hash(CoreImageHash),
    Hex(String),
}

impl HashOperand {
    #[inline(never)]
    fn from_py(py: Python<'_>, val: &Bound<'_, PyAny>) -> PyResult<Self> {
        if let Ok(hex) = val.cast::<PyString>() {
            return Ok(Self::Hex(hex.to_str()?.to_owned()));
        }
        let tuple = val.cast::<PyTuple>()?;
        let rows = arg_u32(tuple, 0)?;
        let columns = arg_u32(tuple, 1)?;
        let hex_obj = arg(tuple, 2)?;
        let hex = hex_obj.cast::<PyString>()?.to_str()?;
        let algorithm = arg_opt_u32(tuple, 3)?
            .map(|code| enum_at(HashAlgorithm::ALL, code))
            .transpose()?;
        let hash = CoreImageHash::from_hex(hex, Some(rows), Some(columns), algorithm)
            .map_err(|error| to_py_err(py, error))?;
        Ok(Self::Hash(hash))
    }
}

#[inline(never)]
fn hash_image_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let specs_arg = arg(args, 1)?;
    let specs_tuple = specs_arg.cast::<PyTuple>()?;
    let mut options = Vec::with_capacity(specs_tuple.len());
    for item in specs_tuple.iter() {
        let tuple = item.cast::<PyTuple>()?;
        let algorithm = enum_at(HashAlgorithm::ALL, arg_u32(tuple, 0)?)?;
        let mut spec = HashOptions::new(algorithm);
        spec.hash_size = arg_opt_u32(tuple, 1)?;
        spec.high_freq_factor = arg_opt_u32(tuple, 2)?;
        spec.image_scale = arg_opt_u32(tuple, 3)?;
        spec.wavelet = arg_opt_u32(tuple, 4)?
            .map(|code| enum_at(Wavelet::ALL, code))
            .transpose()?;
        spec.remove_max_haar_ll = arg_opt_bool(tuple, 5)?;
        spec.bin_bits = arg_opt_u32(tuple, 6)?;
        spec.check().map_err(|error| to_py_err(py, error))?;
        options.push(spec);
    }
    let mut results = Vec::new();
    with_loaded(py, &arg(args, 0)?, &arg(args, 2)?, &mut |image| {
        results = anyfiles_image::hash::hash_image_many(image, &options)?;
        Ok(())
    })?;
    let mut out = Vec::with_capacity(results.len());
    for hash in &results {
        out.push(hash_to_py(py, hash)?);
    }
    py_list(py, &out)
}

#[inline(never)]
fn read_info_op(py: Python<'_>, args: &Bound<'_, PyTuple>, is_file: bool) -> PyResult<Py<PyAny>> {
    let mut options = anyfiles_image::ReadInfoOptions::default();
    options.formats = parse_formats(&arg(args, 1)?)?;
    let info = if is_file {
        let path = arg(args, 0)?;
        let file = arg_path(&path)?;
        let mut info = None;
        detach(py, &mut || {
            info = Some(anyfiles_image::read_info_file(&file, &options));
        });
        info.unwrap()
            .map_err(|error| io_error(error, &path))?
            .map_err(|error| to_py_err(py, error))?
    } else {
        let data = arg_bytes(args, 0)?;
        let bytes = data.as_bytes();
        let mut info = None;
        detach(py, &mut || {
            info = Some(anyfiles_image::read_info(bytes, &options));
        });
        info.unwrap().map_err(|error| to_py_err(py, error))?
    };
    info_to_py(py, info)
}

#[inline(never)]
fn decode_op(py: Python<'_>, args: &Bound<'_, PyTuple>, is_file: bool) -> PyResult<Py<PyAny>> {
    let options = decode_options_from(&arg(args, 1)?)?;
    let decoded = if is_file {
        let path = arg(args, 0)?;
        let file = arg_path(&path)?;
        let mut decoded = None;
        detach(py, &mut || {
            decoded = Some(anyfiles_image::decode_file(&file, &options));
        });
        decoded
            .unwrap()
            .map_err(|error| io_error(error, &path))?
            .map_err(|error| to_py_err(py, error))?
    } else {
        let data = arg_bytes(args, 0)?;
        let bytes = data.as_bytes();
        let mut decoded = None;
        detach(py, &mut || {
            decoded = Some(anyfiles_image::decode(bytes, &options));
        });
        decoded.unwrap().map_err(|error| to_py_err(py, error))?
    };
    decoded_to_py(py, decoded)
}

#[inline(never)]
fn encode_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let raw_arg = arg(args, 0)?;
    let raw_tuple = raw_arg.cast::<PyTuple>()?;
    let width = arg_u32(raw_tuple, 0)?;
    let height = arg_u32(raw_tuple, 1)?;
    let data = arg_bytes(raw_tuple, 2)?;
    let options = encode_options_from(&arg(args, 1)?)?;
    let raw = raw_ref(width, height, data.as_bytes());
    let mut encoded = None;
    detach(py, &mut || {
        encoded = Some(anyfiles_image::encode(raw, &options));
    });
    let encoded = encoded.unwrap().map_err(|error| to_py_err(py, error))?;
    Ok(py_bytes(py, &encoded))
}

#[inline(never)]
fn ssim_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let a = Input::from_py(&arg(args, 0)?)?;
    let b = Input::from_py(&arg(args, 1)?)?;
    let mut options = anyfiles_image::ssim::SsimOptions::default();
    options.map = arg_bool(args, 2)?;
    options.decode = decode_options_from(&arg(args, 3)?)?;
    let (a, b) = (a.core(), b.core());
    let mut result = None;
    detach(py, &mut || {
        result = Some(anyfiles_image::ssim::ssim_images(a, b, &options));
    });
    let result = result.unwrap().map_err(|error| to_py_err(py, error))?;
    let mut t = PyTupleBuilder::with_capacity(py, 2);
    t.f64(result.ssim)?;
    match result.map {
        Some(image) => t.push(raw_image_to_py(py, image)?),
        None => t.none(),
    }
    t.finish()
}

#[inline(never)]
fn hash_distance_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let a = HashOperand::from_py(py, &arg(args, 0)?)?;
    let b = HashOperand::from_py(py, &arg(args, 1)?)?;
    let mut result = None;
    detach(py, &mut || {
        result = Some(match (&a, &b) {
            (HashOperand::Hash(a), HashOperand::Hash(b)) => a.distance(b),
            (HashOperand::Hash(a), HashOperand::Hex(b)) => a.distance_to_hex(b),
            (HashOperand::Hex(a), HashOperand::Hash(b)) => b.distance_to_hex(a),
            (HashOperand::Hex(a), HashOperand::Hex(b)) => anyfiles_image::hash::hex_distance(a, b),
        });
    });
    let dist = result.unwrap().map_err(|error| to_py_err(py, error))?;
    py_u32(py, dist)
}

#[pyfunction]
fn invoke(py: Python<'_>, op: u32, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    match op {
        OP_DETECT => {
            let data = arg_bytes(args, 0)?;
            detected_to_py(py, anyfiles::image::detect(data.as_bytes()))
        }
        OP_DETECT_PREFIX_LEN => {
            let data = arg_bytes(args, 0)?;
            py_u64(
                py,
                anyfiles::image::detect_prefix_len(data.as_bytes()) as u64,
            )
        }
        OP_DETECT_FILE => {
            let path = arg(args, 0)?;
            let file = arg_path(&path)?;
            let mut format = None;
            detach(py, &mut || {
                format = Some(anyfiles::image::detect_file(&file));
            });
            let format = format.unwrap().map_err(|error| io_error(error, &path))?;
            detected_to_py(py, format)
        }
        OP_FORMAT_SUPPORT => {
            let mut out = String::new();
            for &format in ImageFormat::ALL {
                let item = anyfiles_image::format_support(format);
                let flags = u8::from(item.read_info)
                    | (u8::from(item.decode) << 1)
                    | (u8::from(item.encode) << 2);
                out.push_str(format.as_str());
                out.push('\t');
                out.push_str(format.mime_type());
                out.push('\t');
                out.push((b'0' + flags) as char);
                out.push('\n');
            }
            py_str(py, &out)
        }
        OP_READ_IMAGE_INFO | OP_READ_IMAGE_INFO_FILE => {
            read_info_op(py, args, op == OP_READ_IMAGE_INFO_FILE)
        }
        OP_DECODE | OP_DECODE_FILE => decode_op(py, args, op == OP_DECODE_FILE),
        OP_ENCODE => encode_op(py, args),
        OP_COMPARE_IMAGES => compare_images_op(py, args),
        OP_SSIM => ssim_op(py, args),
        OP_RESIZE => {
            let mut options =
                anyfiles_image::ResizeOptions::new(arg_opt_u32(args, 1)?, arg_opt_u32(args, 2)?);
            options.fit = enum_at(ResizeFit::ALL, arg_u32(args, 3)?)?;
            options.filter = enum_at(ResizeFilter::ALL, arg_u32(args, 4)?)?;
            let output = image_output_from(&arg(args, 6)?)?;
            transform_image(py, &arg(args, 0)?, &arg(args, 5)?, output, &|image| {
                anyfiles_image::resize(image, &options)
            })
        }
        OP_CROP => {
            let rect = anyfiles_image::Rect {
                x: arg_u32(args, 1)?,
                y: arg_u32(args, 2)?,
                width: arg_u32(args, 3)?,
                height: arg_u32(args, 4)?,
            };
            let output = image_output_from(&arg(args, 6)?)?;
            transform_image(py, &arg(args, 0)?, &arg(args, 5)?, output, &|image| {
                anyfiles_image::crop(image, rect)
            })
        }
        OP_ALPHA_BOUNDS => {
            let min_alpha = arg_u32(args, 1)? as u8;
            let mut rect = None;
            with_loaded(py, &arg(args, 0)?, &arg(args, 2)?, &mut |image| {
                rect = anyfiles_image::alpha_bounds(image, min_alpha);
                Ok(())
            })?;
            match rect {
                Some(rect) => rect_to_py(py, rect),
                None => Ok(py.None()),
            }
        }
        OP_HASH_IMAGE => hash_image_op(py, args),
        OP_HASH_FROM_HEX => {
            let hex_obj = arg(args, 0)?;
            let hex = hex_obj.cast::<PyString>()?.to_str()?;
            let rows = arg_opt_u32(args, 1)?;
            let columns = arg_opt_u32(args, 2)?;
            let algorithm = arg_opt_u32(args, 3)?
                .map(|code| enum_at(HashAlgorithm::ALL, code))
                .transpose()?;
            let hash = CoreImageHash::from_hex(hex, rows, columns, algorithm)
                .map_err(|error| to_py_err(py, error))?;
            hash_to_py(py, &hash)
        }
        OP_HASH_DISTANCE => hash_distance_op(py, args),
        _ => palette::invoke(py, op, args),
    }
}

#[pymodule(name = "_native")]
fn anyfiles_image_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(invoke, m)?)?;
    Ok(())
}
