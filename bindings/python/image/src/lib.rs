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
use anyfiles_malloc as _;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyString, PyTuple, PyType};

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

/// The option names of the messages of the family crate, which uses the
/// names of the Node.js binding, and their Python names.
const PYTHON_NAMES: &[(&str, &str)] = &[
    ("regionFraction", "region_fraction"),
    ("maxDimension", "max_dimension"),
    ("clearTransparent", "clear_transparent"),
    ("minAlpha", "min_alpha"),
    ("whiteThreshold", "white_threshold"),
    ("blackThreshold", "black_threshold"),
    ("minSaturation", "min_saturation"),
    ("fixedColors", "fixed_colors"),
    ("colorSpace", "color_space"),
    ("oneBitAlpha", "one_bit_alpha"),
    ("clearAlphaThreshold", "clear_alpha_threshold"),
    ("clearAlphaColor", "clear_alpha_color"),
    ("minDistance", "min_distance"),
    ("queueSize", "queue_size"),
    ("gimpError", "gimp_error"),
    ("quality.min", "quality_min"),
    ("quality.target", "quality_target"),
    ("alpha: true", "alpha=True"),
    ("alpha: false", "alpha=False"),
];

/// Replaces the Node.js option names in a message of the family crate with
/// the Python names.
#[cold]
#[inline(never)]
fn python_message(mut message: String) -> String {
    for &(node, python) in PYTHON_NAMES {
        let hay = message.as_bytes();
        let pat = node.as_bytes();
        if hay.len() < pat.len() {
            continue;
        }
        let mut out = String::new();
        let mut last = 0;
        let mut i = 0;
        while i + pat.len() <= hay.len() {
            if &hay[i..i + pat.len()] == pat {
                out.push_str(&message[last..i]);
                out.push_str(python);
                i += pat.len();
                last = i;
            } else {
                i += 1;
            }
        }
        if last != 0 {
            out.push_str(&message[last..]);
            message = out;
        }
    }
    message
}

#[cold]
#[inline(never)]
fn set_attr(obj: &Bound<'_, PyAny>, name: &str, value: Py<PyAny>) -> PyResult<()> {
    obj.setattr(name, value)
}

/// Converts an error of the family crate to a Python exception.
#[cold]
#[inline(never)]
fn to_py_err(py: Python<'_>, error: ImageError) -> PyErr {
    let message = python_message(error.to_string());
    let inner = error.without_input();
    let class_name = match inner {
        ImageError::UnsupportedFormat { .. } => Some("UnsupportedFormatError"),
        ImageError::Decode { .. } => Some("ImageDecodeError"),
        ImageError::Encode { .. } => Some("ImageEncodeError"),
        ImageError::Limit { .. } | ImageError::MemoryLimit { .. } => Some("ImageLimitError"),
        ImageError::InvalidImage { .. } => Some("InvalidImageError"),
        ImageError::SizeMismatch { .. } => Some("ImageSizeMismatchError"),
        ImageError::Quality { .. } => Some("ImageQualityError"),
        _ => None,
    };
    let class = match class_name {
        Some(name) => match py
            .import("anyfiles_image")
            .and_then(|module| module.getattr(name))
            .and_then(|obj| obj.cast::<PyType>().cloned().map_err(PyErr::from))
        {
            Ok(class) => class,
            Err(other) => return other,
        },
        None => py.get_type::<PyValueError>(),
    };
    let err = PyErr::from_type(class, message);
    let value = err.value(py);
    let set = || -> PyResult<()> {
        if !matches!(
            inner,
            ImageError::InvalidImage { .. } | ImageError::InvalidArgument { .. }
        ) {
            set_attr(
                value,
                "format",
                py_opt_str(py, error.format().map(ImageFormat::as_str)),
            )?;
            set_attr(
                value,
                "input",
                py_opt_str(py, error.input().map(CompareInput::as_str)),
            )?;
        }
        if !matches!(inner, ImageError::InvalidArgument { .. }) {
            let index = match error.index() {
                Some(index) => py_u64(py, index as u64),
                None => py.None(),
            };
            set_attr(value, "index", index)?;
        }
        if let ImageError::Quality { quality, min } = inner {
            set_attr(value, "quality", py_f64(py, *quality))?;
            set_attr(value, "quality_min", py_f64(py, *min))?;
        }
        if let ImageError::SizeMismatch { expected, actual } = inner {
            let mut expected_obj = TupleBuilder::with_capacity(py, 2);
            expected_obj.push_u32(expected.width);
            expected_obj.push_u32(expected.height);
            let mut actual_obj = TupleBuilder::with_capacity(py, 2);
            actual_obj.push_u32(actual.width);
            actual_obj.push_u32(actual.height);
            set_attr(value, "expected", expected_obj.finish()?)?;
            set_attr(value, "actual", actual_obj.finish()?)?;
        }
        Ok(())
    };
    match set() {
        Ok(()) => err,
        Err(other) => other,
    }
}

/// Returns the `OSError` subclass for an I/O error of `kind`. The classes
/// are the classes of `impl From<io::Error> for PyErr` in PyO3.
fn os_error_class(py: Python<'_>, kind: io::ErrorKind) -> Bound<'_, PyType> {
    use pyo3::exceptions as e;
    match kind {
        io::ErrorKind::BrokenPipe => py.get_type::<e::PyBrokenPipeError>(),
        io::ErrorKind::ConnectionRefused => py.get_type::<e::PyConnectionRefusedError>(),
        io::ErrorKind::ConnectionAborted => py.get_type::<e::PyConnectionAbortedError>(),
        io::ErrorKind::ConnectionReset => py.get_type::<e::PyConnectionResetError>(),
        io::ErrorKind::Interrupted => py.get_type::<e::PyInterruptedError>(),
        io::ErrorKind::NotFound => py.get_type::<e::PyFileNotFoundError>(),
        io::ErrorKind::PermissionDenied => py.get_type::<e::PyPermissionError>(),
        io::ErrorKind::AlreadyExists => py.get_type::<e::PyFileExistsError>(),
        io::ErrorKind::WouldBlock => py.get_type::<e::PyBlockingIOError>(),
        io::ErrorKind::TimedOut => py.get_type::<e::PyTimeoutError>(),
        io::ErrorKind::OutOfMemory => py.get_type::<e::PyMemoryError>(),
        io::ErrorKind::IsADirectory => py.get_type::<e::PyIsADirectoryError>(),
        io::ErrorKind::NotADirectory => py.get_type::<e::PyNotADirectoryError>(),
        _ => py.get_type::<e::PyOSError>(),
    }
}

/// Makes the `OSError` subclass for an I/O error on the file at `path`, as
/// `open` does.
#[cold]
#[inline(never)]
fn io_error(error: io::Error, path: &Bound<'_, PyAny>) -> PyErr {
    let py = path.py();
    let class = os_error_class(py, error.kind());
    let message = error.to_string();
    let build = || -> PyResult<Bound<'_, PyAny>> {
        let items: Vec<Py<PyAny>> = match error.raw_os_error() {
            Some(code) => {
                let suffix = format!(" (os error {code})");
                let strerror = message.strip_suffix(&suffix).unwrap_or(&message);
                if cfg!(windows) {
                    // Python finds `errno` from the Windows error code.
                    vec![
                        py.None(),
                        py_str(py, strerror),
                        path.clone().unbind(),
                        py_i32(py, code),
                    ]
                } else {
                    vec![
                        py_i32(py, code),
                        py_str(py, strerror),
                        path.clone().unbind(),
                    ]
                }
            }
            None => vec![py_str(py, &message), path.clone().unbind()],
        };
        let args = PyTuple::new(py, &items)?;
        class.call1(&args)
    };
    match build() {
        Ok(value) => PyErr::from_value(value),
        Err(other) => other,
    }
}

// ---------------------------------------------------------------------------
// Conversion helpers
// ---------------------------------------------------------------------------

#[inline(never)]
fn py_tuple(py: Python<'_>, items: &[Py<PyAny>]) -> PyResult<Py<PyAny>> {
    Ok(PyTuple::new(py, items)?.into_any().unbind())
}

/// Builds a Python tuple incrementally so error paths drop one `Vec` instead
/// of generating partial-array drop glue for every `?`.
pub(crate) struct TupleBuilder<'py> {
    py: Python<'py>,
    items: Vec<Py<PyAny>>,
}

impl<'py> TupleBuilder<'py> {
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
    pub(crate) fn push_none(&mut self) {
        self.items.push(self.py.None());
    }

    #[inline(never)]
    pub(crate) fn push_u64(&mut self, value: u64) {
        self.items.push(py_u64(self.py, value));
    }

    #[inline]
    pub(crate) fn push_u32(&mut self, value: u32) {
        self.push_u64(u64::from(value));
    }

    #[inline(never)]
    pub(crate) fn push_f64(&mut self, value: f64) {
        self.items.push(py_f64(self.py, value));
    }

    #[inline(never)]
    pub(crate) fn push_opt_f64(&mut self, value: Option<f64>) {
        match value {
            Some(value) => self.push_f64(value),
            None => self.push_none(),
        }
    }

    #[inline(never)]
    pub(crate) fn push_str(&mut self, value: &str) {
        self.items.push(py_str(self.py, value));
    }

    #[inline(never)]
    pub(crate) fn push_bool(&mut self, value: bool) {
        self.items.push(py_bool(self.py, value));
    }

    #[inline(never)]
    pub(crate) fn push_bytes(&mut self, data: &[u8]) {
        self.items.push(py_bytes(self.py, data));
    }

    #[inline(never)]
    pub(crate) fn push_opt(&mut self, value: Option<Py<PyAny>>) {
        match value {
            Some(value) => self.push(value),
            None => self.push_none(),
        }
    }

    #[inline(never)]
    pub(crate) fn finish(self) -> PyResult<Py<PyAny>> {
        py_tuple(self.py, &self.items)
    }
}

#[inline(never)]
fn py_str(py: Python<'_>, value: &str) -> Py<PyAny> {
    PyString::new(py, value).into_any().unbind()
}

#[inline(never)]
fn py_opt_str(py: Python<'_>, value: Option<&str>) -> Py<PyAny> {
    match value {
        Some(value) => py_str(py, value),
        None => py.None(),
    }
}

#[inline(never)]
fn py_bool(py: Python<'_>, value: bool) -> Py<PyAny> {
    PyBool::new(py, value).to_owned().into_any().unbind()
}

#[inline]
fn py_u32(py: Python<'_>, value: u32) -> Py<PyAny> {
    py_u64(py, u64::from(value))
}

#[inline(never)]
fn py_i32(py: Python<'_>, value: i32) -> Py<PyAny> {
    let Ok(obj) = value.into_pyobject(py);
    obj.into_any().unbind()
}

#[inline(never)]
fn py_u64(py: Python<'_>, value: u64) -> Py<PyAny> {
    let Ok(obj) = value.into_pyobject(py);
    obj.into_any().unbind()
}

#[inline(never)]
fn py_f64(py: Python<'_>, value: f64) -> Py<PyAny> {
    let Ok(obj) = value.into_pyobject(py);
    obj.into_any().unbind()
}

#[inline(never)]
fn py_bytes(py: Python<'_>, data: &[u8]) -> Py<PyAny> {
    PyBytes::new(py, data).into_any().unbind()
}

#[inline(never)]
fn raw_image_to_py(py: Python<'_>, image: anyfiles_image::RawImage) -> PyResult<Py<PyAny>> {
    let mut t = TupleBuilder::with_capacity(py, 3);
    t.push_u32(image.width());
    t.push_u32(image.height());
    t.push_bytes(image.data());
    t.finish()
}

#[inline(never)]
fn rect_to_py(py: Python<'_>, rect: anyfiles_image::Rect) -> PyResult<Py<PyAny>> {
    let mut t = TupleBuilder::with_capacity(py, 4);
    t.push_u32(rect.x);
    t.push_u32(rect.y);
    t.push_u32(rect.width);
    t.push_u32(rect.height);
    t.finish()
}

#[inline(never)]
fn detected_to_py(py: Python<'_>, format: Option<ImageFormat>) -> PyResult<Py<PyAny>> {
    match format {
        Some(format) => {
            let mut t = TupleBuilder::with_capacity(py, 2);
            t.push_str(format.as_str());
            t.push_str(format.mime_type());
            t.finish()
        }
        None => Ok(py.None()),
    }
}

#[inline(never)]
fn info_to_py(py: Python<'_>, info: anyfiles_image::ImageInfo) -> PyResult<Py<PyAny>> {
    let details = match info.details {
        FormatDetails::Png(png) => {
            let mut d = TupleBuilder::with_capacity(py, 5);
            d.push_u32(0);
            d.push_u32(u32::from(png.bit_depth));
            d.push_str(png.color_type.as_str());
            d.push_bool(png.interlaced);
            d.push_opt_f64(png.gamma);
            d.finish()?
        }
        FormatDetails::Jpeg(jpeg) => {
            let mut d = TupleBuilder::with_capacity(py, 3);
            d.push_u32(1);
            d.push_bool(jpeg.progressive);
            d.push_str(jpeg.color_space.as_str());
            d.finish()?
        }
        _ => py.None(),
    };
    let mut t = TupleBuilder::with_capacity(py, 9);
    t.push_str(info.format.as_str());
    t.push_str(info.format.mime_type());
    t.push_u32(info.width);
    t.push_u32(info.height);
    t.push_bool(info.has_alpha);
    t.push_u32(info.frame_count);
    t.push_u32(u32::from(info.orientation));
    t.push_bool(info.has_icc_profile);
    t.push(details);
    t.finish()
}

#[inline(never)]
fn decoded_to_py(py: Python<'_>, decoded: anyfiles_image::DecodedImage) -> PyResult<Py<PyAny>> {
    let info = info_to_py(py, decoded.info)?;
    let mut t = TupleBuilder::with_capacity(py, 4);
    t.push_u32(decoded.image.width());
    t.push_u32(decoded.image.height());
    t.push_bytes(decoded.image.data());
    t.push(info);
    t.finish()
}

#[inline(never)]
fn hash_to_py(py: Python<'_>, hash: &CoreImageHash) -> PyResult<Py<PyAny>> {
    let mut t = TupleBuilder::with_capacity(py, 4);
    t.push(py_opt_str(py, hash.algorithm().map(HashAlgorithm::as_str)));
    t.push_u32(hash.rows());
    t.push_u32(hash.columns());
    t.push_str(hash.hex());
    t.finish()
}

#[inline(never)]
pub(crate) fn as_tuple<'a, 'py>(
    val: Borrowed<'a, 'py, PyAny>,
) -> PyResult<Borrowed<'a, 'py, PyTuple>> {
    Ok(val.cast::<PyTuple>()?)
}

#[inline(never)]
pub(crate) fn as_bytes<'a, 'py>(
    val: Borrowed<'a, 'py, PyAny>,
) -> PyResult<Borrowed<'a, 'py, PyBytes>> {
    Ok(val.cast::<PyBytes>()?)
}

#[inline(never)]
fn as_str<'a>(val: &'a Bound<'_, PyAny>) -> PyResult<&'a str> {
    val.cast::<PyString>()?.to_str()
}

#[inline(never)]
pub(crate) fn arg<'a, 'py>(
    args: &'a Bound<'py, PyTuple>,
    index: usize,
) -> PyResult<Borrowed<'a, 'py, PyAny>> {
    args.get_borrowed_item(index)
}

#[inline(never)]
pub(crate) fn extract_u64(val: Borrowed<'_, '_, PyAny>) -> PyResult<u64> {
    val.extract()
}

#[inline(never)]
fn extract_u32(val: Borrowed<'_, '_, PyAny>) -> PyResult<u32> {
    u32::try_from(extract_u64(val)?).map_err(|_| value_error("integer out of range"))
}

#[inline(never)]
fn extract_bool(val: Borrowed<'_, '_, PyAny>) -> PyResult<bool> {
    Ok(val.cast::<PyBool>()?.is_true())
}

#[inline(never)]
fn extract_f64(val: Borrowed<'_, '_, PyAny>) -> PyResult<f64> {
    val.extract()
}

#[inline(never)]
pub(crate) fn arg_u64(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<u64> {
    extract_u64(arg(args, index)?)
}

#[inline(never)]
pub(crate) fn arg_u32(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<u32> {
    extract_u32(arg(args, index)?)
}

#[inline(never)]
pub(crate) fn arg_opt_u32(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<u32>> {
    let val = arg(args, index)?;
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(extract_u32(val)?))
}

#[inline(never)]
pub(crate) fn arg_opt_u8(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<u8>> {
    // `__init__.py` checks the range.
    Ok(arg_opt_u32(args, index)?.map(|value| value as u8))
}

#[inline(never)]
pub(crate) fn arg_bool(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<bool> {
    extract_bool(arg(args, index)?)
}

#[inline(never)]
pub(crate) fn arg_opt_bool(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<bool>> {
    let val = arg(args, index)?;
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(extract_bool(val)?))
}

#[inline(never)]
pub(crate) fn arg_f64(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<f64> {
    extract_f64(arg(args, index)?)
}

#[inline(never)]
pub(crate) fn arg_opt_f64(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<f64>> {
    let val = arg(args, index)?;
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(extract_f64(val)?))
}

#[inline(never)]
pub(crate) fn arg_bytes<'a, 'py>(
    args: &'a Bound<'py, PyTuple>,
    index: usize,
) -> PyResult<Borrowed<'a, 'py, PyBytes>> {
    as_bytes(arg(args, index)?)
}

#[inline(never)]
fn enum_index(len: usize, index: u32) -> PyResult<usize> {
    let idx = index as usize;
    if idx < len {
        Ok(idx)
    } else {
        Err(value_error("invalid option code"))
    }
}

#[inline(never)]
fn arg_enum_idx(args: &Bound<'_, PyTuple>, index: usize, len: usize) -> PyResult<usize> {
    enum_index(len, arg_u32(args, index)?)
}

#[inline(never)]
fn arg_opt_enum_idx(
    args: &Bound<'_, PyTuple>,
    index: usize,
    len: usize,
) -> PyResult<Option<usize>> {
    match arg_opt_u32(args, index)? {
        Some(code) => Ok(Some(enum_index(len, code)?)),
        None => Ok(None),
    }
}

#[inline]
pub(crate) fn arg_enum<T: Copy>(all: &[T], args: &Bound<'_, PyTuple>, index: usize) -> PyResult<T> {
    Ok(all[arg_enum_idx(args, index, all.len())?])
}

#[inline]
pub(crate) fn arg_opt_enum<T: Copy>(
    all: &[T],
    args: &Bound<'_, PyTuple>,
    index: usize,
) -> PyResult<Option<T>> {
    Ok(arg_opt_enum_idx(args, index, all.len())?.map(|idx| all[idx]))
}

#[inline(never)]
fn parse_color_tuple(val: Borrowed<'_, '_, PyAny>) -> PyResult<[u8; 3]> {
    let tuple = as_tuple(val)?;
    Ok([
        arg_u32(&tuple, 0)? as u8,
        arg_u32(&tuple, 1)? as u8,
        arg_u32(&tuple, 2)? as u8,
    ])
}

#[inline(never)]
fn parse_opt_color(val: Borrowed<'_, '_, PyAny>) -> PyResult<Option<[u8; 3]>> {
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(parse_color_tuple(val)?))
}

#[inline(never)]
fn parse_formats(val: Borrowed<'_, '_, PyAny>) -> PyResult<Option<Vec<ImageFormat>>> {
    if val.is_none() {
        return Ok(None);
    }
    let list = as_tuple(val)?;
    let mut out = Vec::with_capacity(list.len());
    for i in 0..list.len() {
        out.push(arg_enum(ImageFormat::ALL, &list, i)?);
    }
    Ok(Some(out))
}

#[inline(never)]
pub(crate) fn decode_options_from(
    val: Borrowed<'_, '_, PyAny>,
) -> PyResult<anyfiles_image::DecodeOptions> {
    let mut options = anyfiles_image::DecodeOptions::default();
    if val.is_none() {
        return Ok(options);
    }
    let tuple = as_tuple(val)?;
    options.max_pixels = arg_u64(&tuple, 1)?;
    // None, which a palette preset can read as "ignore", is "apply" here.
    if let Some(orientation) = arg_opt_enum(Orientation::ALL, &tuple, 2)? {
        options.orientation = orientation;
    }
    let mut png = CorePngDecodeOptions::default();
    png.check_crc = arg_bool(&tuple, 3)?;
    options.png = png;
    options.formats = parse_formats(arg(&tuple, 0)?)?;
    Ok(options)
}

#[inline(never)]
pub(crate) fn encode_options_from(
    val: Borrowed<'_, '_, PyAny>,
) -> PyResult<anyfiles_image::EncodeOptions> {
    let tuple = as_tuple(val)?;
    match arg_u32(&tuple, 0)? {
        0 => {
            let mut options = CorePngEncodeOptions::default();
            options.color_type = arg_opt_enum(PngEncodeColorType::ALL, &tuple, 1)?;
            options.compression = arg_enum(PngCompression::ALL, &tuple, 2)?;
            options.filter = arg_opt_enum(PngFilter::ALL, &tuple, 3)?;
            options.background = parse_opt_color(arg(&tuple, 4)?)?;
            Ok(anyfiles_image::EncodeOptions::Png(options))
        }
        1 => {
            let mut options = CoreJpegEncodeOptions::default();
            options.quality = arg_u32(&tuple, 1)? as u8;
            options.progressive = arg_bool(&tuple, 2)?;
            options.chroma_subsampling = arg_enum(JpegChromaSubsampling::ALL, &tuple, 3)?;
            options.color_type = arg_enum(JpegEncodeColorType::ALL, &tuple, 4)?;
            options.background = parse_opt_color(arg(&tuple, 5)?)?;
            Ok(anyfiles_image::EncodeOptions::Jpeg(options))
        }
        _ => Err(value_error("invalid encode options")),
    }
}

#[inline(never)]
fn diff_output_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<DiffOutput> {
    if val.is_none() {
        return Ok(DiffOutput::None);
    }
    if let Ok(b) = val.cast::<PyBool>() {
        return Ok(if b.is_true() {
            DiffOutput::Raw
        } else {
            DiffOutput::None
        });
    }
    Ok(DiffOutput::Encoded(encode_options_from(val)?))
}

#[inline(never)]
fn image_output_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<ImageOutput> {
    if val.is_none() {
        return Ok(ImageOutput::Raw);
    }
    Ok(ImageOutput::Encoded(encode_options_from(val)?))
}

pub(crate) enum Input<'py> {
    Raw(u32, u32, Bound<'py, PyBytes>),
    Encoded(Bound<'py, PyBytes>),
}

impl<'py> Input<'py> {
    #[inline(never)]
    pub(crate) fn from_py(val: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        if let Ok(bytes) = val.cast::<PyBytes>() {
            return Ok(Self::Encoded(bytes.to_owned()));
        }
        let tuple = as_tuple(val)?;
        Ok(Self::Raw(
            arg_u32(&tuple, 0)?,
            arg_u32(&tuple, 1)?,
            arg_bytes(&tuple, 2)?.to_owned(),
        ))
    }

    pub(crate) fn core(&self) -> ImageInput<'_> {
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
    image: Borrowed<'_, '_, PyAny>,
    decode: Borrowed<'_, '_, PyAny>,
    f: &mut (dyn FnMut(anyfiles_image::RawImageRef<'_>) -> Result<(), ImageError> + Send),
) -> PyResult<()> {
    let input = Input::from_py(image)?;
    let decode = decode_options_from(decode)?;
    let input = input.core();
    py.detach(|| {
        let loaded = input.load(&decode)?;
        f(loaded.image())
    })
    .map_err(|error| to_py_err(py, error))
}

#[inline(never)]
fn transform_image(
    py: Python<'_>,
    image: Borrowed<'_, '_, PyAny>,
    decode: Borrowed<'_, '_, PyAny>,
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
    let bounds = result
        .diff_bounds
        .map(|rect| rect_to_py(py, rect))
        .transpose()?;
    let dec_a = decoded_a
        .map(|image| raw_image_to_py(py, image))
        .transpose()?;
    let dec_b = decoded_b
        .map(|image| raw_image_to_py(py, image))
        .transpose()?;
    let mut t = TupleBuilder::with_capacity(py, 10);
    t.push_u32(result.width);
    t.push_u32(result.height);
    t.push_u64(result.diff_pixels);
    t.push_u64(result.antialiased_pixels);
    match result.window_diff_pixels {
        Some(value) => t.push_u64(value),
        None => t.push_none(),
    }
    t.push_opt(bounds);
    t.push_opt(diff_image);
    t.push_opt(diff_encoded);
    t.push_opt(dec_a);
    t.push_opt(dec_b);
    t.finish()
}

#[inline(never)]
fn compare_images_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let mut compare = anyfiles_image::compare::CompareOptions::default();
    compare.algorithm = arg_enum(Algorithm::ALL, args, 2)?;
    compare.threshold = arg_f64(args, 3)?;
    compare.include_aa = arg_bool(args, 4)?;
    compare.alpha = arg_f64(args, 5)?;
    compare.aa_color = parse_color_tuple(arg(args, 6)?)?;
    compare.diff_color = parse_color_tuple(arg(args, 7)?)?;
    compare.diff_color_alt = parse_opt_color(arg(args, 8)?)?;
    compare.diff_mask = arg_bool(args, 9)?;
    compare.checkerboard = arg_bool(args, 10)?;
    compare.window_size = arg_opt_u32(args, 11)?;
    let mask_arg = arg(args, 12)?;
    let ignore_mask = if mask_arg.is_none() {
        None
    } else {
        Some(as_bytes(mask_arg)?)
    };
    compare.ignore_mask = ignore_mask.as_ref().map(|mask| mask.as_bytes());

    let mut options = CompareImagesOptions::default();
    options.compare = compare;
    options.diff = diff_output_from(arg(args, 14)?)?;
    options.decoded = arg_bool(args, 15)?;
    options.decode = decode_options_from(arg(args, 13)?)?;
    let in_a = Input::from_py(arg(args, 0)?)?;
    let in_b = Input::from_py(arg(args, 1)?)?;
    let (a, b) = (in_a.core(), in_b.core());
    if let DiffOutput::Raw = options.diff {
        let (a, b) = py
            .detach(|| ImageInput::load_pair(a, b, &options.decode))
            .map_err(|error| to_py_err(py, error))?;
        let (image_a, image_b) = (a.image(), b.image());
        let mut result = None;
        let data = PyBytes::new_with(py, image_a.data().len(), |output| {
            let compared = py.detach(|| {
                anyfiles_image::compare::compare(image_a, image_b, Some(output), &options.compare)
            });
            result = Some(compared.map_err(|error| to_py_err(py, error))?);
            Ok(())
        })?;
        let result = result.expect("set when new_with succeeds");
        let mut diff_image = TupleBuilder::with_capacity(py, 3);
        diff_image.push_u32(image_a.width());
        diff_image.push_u32(image_a.height());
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

    let CompareImagesResult {
        result,
        diff_image,
        diff_encoded,
        decoded_a,
        decoded_b,
        ..
    } = py
        .detach(|| anyfiles_image::compare::compare_images(a, b, &options))
        .map_err(|error| to_py_err(py, error))?;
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
    fn from_py(py: Python<'_>, val: Borrowed<'_, '_, PyAny>) -> PyResult<Self> {
        if let Ok(hex) = val.cast::<PyString>() {
            return Ok(Self::Hex(hex.to_str()?.to_owned()));
        }
        let tuple = as_tuple(val)?;
        let rows = arg_u32(&tuple, 0)?;
        let columns = arg_u32(&tuple, 1)?;
        let hex_obj = arg(&tuple, 2)?;
        let hex = as_str(&hex_obj)?;
        let algorithm = arg_opt_enum(HashAlgorithm::ALL, &tuple, 3)?;
        let hash = CoreImageHash::from_hex(hex, Some(rows), Some(columns), algorithm)
            .map_err(|error| to_py_err(py, error))?;
        Ok(Self::Hash(hash))
    }
}

#[inline(never)]
fn hash_image_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let specs_tuple = as_tuple(arg(args, 1)?)?;
    let mut options = Vec::with_capacity(specs_tuple.len());
    for i in 0..specs_tuple.len() {
        let tuple = as_tuple(arg(&specs_tuple, i)?)?;
        let algorithm = arg_enum(HashAlgorithm::ALL, &tuple, 0)?;
        let mut spec = HashOptions::new(algorithm);
        spec.hash_size = arg_opt_u32(&tuple, 1)?;
        spec.high_freq_factor = arg_opt_u32(&tuple, 2)?;
        spec.image_scale = arg_opt_u32(&tuple, 3)?;
        spec.wavelet = arg_opt_enum(Wavelet::ALL, &tuple, 4)?;
        spec.remove_max_haar_ll = arg_opt_bool(&tuple, 5)?;
        spec.bin_bits = arg_opt_u32(&tuple, 6)?;
        spec.check().map_err(|error| to_py_err(py, error))?;
        options.push(spec);
    }
    let mut results = Vec::new();
    with_loaded(py, arg(args, 0)?, arg(args, 2)?, &mut |image| {
        results = anyfiles_image::hash::hash_image_many(image, &options)?;
        Ok(())
    })?;
    let mut out = TupleBuilder::with_capacity(py, results.len());
    for hash in &results {
        out.push(hash_to_py(py, hash)?);
    }
    out.finish()
}

#[pyfunction]
#[pyo3(signature = (*call_args))]
fn invoke(py: Python<'_>, call_args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let op = arg_u32(call_args, 0)?;
    let args = as_tuple(arg(call_args, 1)?)?;
    match op {
        OP_DETECT => {
            let data = arg_bytes(&args, 0)?;
            detected_to_py(py, anyfiles::image::detect(data.as_bytes()))
        }
        OP_DETECT_PREFIX_LEN => {
            let data = arg_bytes(&args, 0)?;
            Ok(py_u64(
                py,
                anyfiles::image::detect_prefix_len(data.as_bytes()) as u64,
            ))
        }
        OP_DETECT_FILE => {
            let path = arg(&args, 0)?;
            let file: PathBuf = path.extract()?;
            let format = py
                .detach(|| anyfiles::image::detect_file(&file))
                .map_err(|error| io_error(error, &path))?;
            detected_to_py(py, format)
        }
        OP_FORMAT_SUPPORT => {
            let mut outer = TupleBuilder::with_capacity(py, ImageFormat::ALL.len());
            for &format in ImageFormat::ALL {
                let item = anyfiles_image::format_support(format);
                let mut row = TupleBuilder::with_capacity(py, 5);
                row.push_str(format.as_str());
                row.push_str(format.mime_type());
                row.push_bool(item.read_info);
                row.push_bool(item.decode);
                row.push_bool(item.encode);
                outer.push(row.finish()?);
            }
            outer.finish()
        }
        OP_READ_IMAGE_INFO => {
            let data = arg_bytes(&args, 0)?;
            let mut options = anyfiles_image::ReadInfoOptions::default();
            options.formats = parse_formats(arg(&args, 1)?)?;
            let bytes = data.as_bytes();
            let info = py
                .detach(|| anyfiles_image::read_info(bytes, &options))
                .map_err(|error| to_py_err(py, error))?;
            info_to_py(py, info)
        }
        OP_READ_IMAGE_INFO_FILE => {
            let path = arg(&args, 0)?;
            let mut options = anyfiles_image::ReadInfoOptions::default();
            options.formats = parse_formats(arg(&args, 1)?)?;
            let file: PathBuf = path.extract()?;
            let info = py
                .detach(|| anyfiles_image::read_info_file(&file, &options))
                .map_err(|error| io_error(error, &path))?
                .map_err(|error| to_py_err(py, error))?;
            info_to_py(py, info)
        }
        OP_DECODE => {
            let data = arg_bytes(&args, 0)?;
            let options = decode_options_from(arg(&args, 1)?)?;
            let bytes = data.as_bytes();
            let decoded = py
                .detach(|| anyfiles_image::decode(bytes, &options))
                .map_err(|error| to_py_err(py, error))?;
            decoded_to_py(py, decoded)
        }
        OP_DECODE_FILE => {
            let path = arg(&args, 0)?;
            let options = decode_options_from(arg(&args, 1)?)?;
            let file: PathBuf = path.extract()?;
            let decoded = py
                .detach(|| anyfiles_image::decode_file(&file, &options))
                .map_err(|error| io_error(error, &path))?
                .map_err(|error| to_py_err(py, error))?;
            decoded_to_py(py, decoded)
        }
        OP_ENCODE => {
            let raw_tuple = as_tuple(arg(&args, 0)?)?;
            let width = arg_u32(&raw_tuple, 0)?;
            let height = arg_u32(&raw_tuple, 1)?;
            let data = arg_bytes(&raw_tuple, 2)?;
            let options = encode_options_from(arg(&args, 1)?)?;
            let raw = raw_ref(width, height, data.as_bytes());
            let encoded = py
                .detach(|| anyfiles_image::encode(raw, &options))
                .map_err(|error| to_py_err(py, error))?;
            Ok(py_bytes(py, &encoded))
        }
        OP_COMPARE_IMAGES => compare_images_op(py, &args),
        OP_SSIM => {
            let mut options = anyfiles_image::ssim::SsimOptions::default();
            options.map = arg_bool(&args, 2)?;
            options.decode = decode_options_from(arg(&args, 3)?)?;
            let a = Input::from_py(arg(&args, 0)?)?;
            let b = Input::from_py(arg(&args, 1)?)?;
            let (a, b) = (a.core(), b.core());
            let result = py
                .detach(|| anyfiles_image::ssim::ssim_images(a, b, &options))
                .map_err(|error| to_py_err(py, error))?;
            let map = result
                .map
                .map(|image| raw_image_to_py(py, image))
                .transpose()?;
            let mut out = TupleBuilder::with_capacity(py, 2);
            out.push_f64(result.ssim);
            out.push_opt(map);
            out.finish()
        }
        OP_RESIZE => {
            let mut options =
                anyfiles_image::ResizeOptions::new(arg_opt_u32(&args, 1)?, arg_opt_u32(&args, 2)?);
            options.fit = arg_enum(ResizeFit::ALL, &args, 3)?;
            options.filter = arg_enum(ResizeFilter::ALL, &args, 4)?;
            let output = image_output_from(arg(&args, 6)?)?;
            transform_image(py, arg(&args, 0)?, arg(&args, 5)?, output, &|image| {
                anyfiles_image::resize(image, &options)
            })
        }
        OP_CROP => {
            let rect = anyfiles_image::Rect {
                x: arg_u32(&args, 1)?,
                y: arg_u32(&args, 2)?,
                width: arg_u32(&args, 3)?,
                height: arg_u32(&args, 4)?,
            };
            let output = image_output_from(arg(&args, 6)?)?;
            transform_image(py, arg(&args, 0)?, arg(&args, 5)?, output, &|image| {
                anyfiles_image::crop(image, rect)
            })
        }
        OP_ALPHA_BOUNDS => {
            let min_alpha = arg_u32(&args, 1)? as u8;
            let mut rect = None;
            with_loaded(py, arg(&args, 0)?, arg(&args, 2)?, &mut |image| {
                rect = anyfiles_image::alpha_bounds(image, min_alpha);
                Ok(())
            })?;
            match rect {
                Some(rect) => rect_to_py(py, rect),
                None => Ok(py.None()),
            }
        }
        OP_HASH_IMAGE => hash_image_op(py, &args),
        OP_HASH_FROM_HEX => {
            let hex_obj = arg(&args, 0)?;
            let hex = as_str(&hex_obj)?;
            let rows = arg_opt_u32(&args, 1)?;
            let columns = arg_opt_u32(&args, 2)?;
            let algorithm = arg_opt_enum(HashAlgorithm::ALL, &args, 3)?;
            let hash = CoreImageHash::from_hex(hex, rows, columns, algorithm)
                .map_err(|error| to_py_err(py, error))?;
            hash_to_py(py, &hash)
        }
        OP_HASH_DISTANCE => {
            let a = HashOperand::from_py(py, arg(&args, 0)?)?;
            let b = HashOperand::from_py(py, arg(&args, 1)?)?;
            let result = py.detach(|| match (&a, &b) {
                (HashOperand::Hash(a), HashOperand::Hash(b)) => a.distance(b),
                (HashOperand::Hash(a), HashOperand::Hex(b)) => a.distance_to_hex(b),
                (HashOperand::Hex(a), HashOperand::Hash(b)) => b.distance_to_hex(a),
                (HashOperand::Hex(a), HashOperand::Hex(b)) => {
                    anyfiles_image::hash::hex_distance(a, b)
                }
            });
            let dist = result.map_err(|error| to_py_err(py, error))?;
            Ok(py_u32(py, dist))
        }
        _ => palette::invoke(py, op, &args),
    }
}

#[pymodule(name = "_native")]
fn anyfiles_image_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(invoke, m)?)?;
    Ok(())
}
