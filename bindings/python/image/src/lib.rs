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

#[cold]
#[inline(never)]
fn lookup_type<'py>(py: Python<'py>, module: &str, name: &str) -> PyResult<Bound<'py, PyType>> {
    py.import(module)?
        .getattr(name)?
        .cast_into::<PyType>()
        .map_err(PyErr::from)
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
        Some(name) => match lookup_type(py, "anyfiles_image", name) {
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

/// Returns the built-in `OSError` subclass name for an I/O error of `kind`.
/// The classes match `impl From<io::Error> for PyErr` in PyO3.
fn os_error_name(kind: io::ErrorKind) -> &'static str {
    match kind {
        io::ErrorKind::BrokenPipe => "BrokenPipeError",
        io::ErrorKind::ConnectionRefused => "ConnectionRefusedError",
        io::ErrorKind::ConnectionAborted => "ConnectionAbortedError",
        io::ErrorKind::ConnectionReset => "ConnectionResetError",
        io::ErrorKind::Interrupted => "InterruptedError",
        io::ErrorKind::NotFound => "FileNotFoundError",
        io::ErrorKind::PermissionDenied => "PermissionError",
        io::ErrorKind::AlreadyExists => "FileExistsError",
        io::ErrorKind::WouldBlock => "BlockingIOError",
        io::ErrorKind::TimedOut => "TimeoutError",
        io::ErrorKind::OutOfMemory => "MemoryError",
        io::ErrorKind::IsADirectory => "IsADirectoryError",
        io::ErrorKind::NotADirectory => "NotADirectoryError",
        _ => "OSError",
    }
}

/// Makes the `OSError` subclass for an I/O error on the file at `path`, as
/// `open` does.
#[cold]
#[inline(never)]
fn io_error(error: io::Error, path: &Bound<'_, PyAny>) -> PyErr {
    let py = path.py();
    let class = match lookup_type(py, "builtins", os_error_name(error.kind())) {
        Ok(class) => class,
        Err(other) => return other,
    };
    let message = error.to_string();
    let mut args = TupleBuilder::with_capacity(py, 4);
    match error.raw_os_error() {
        Some(code) => {
            let suffix = format!(" (os error {code})");
            let strerror = message.strip_suffix(&suffix).unwrap_or(&message);
            if cfg!(windows) {
                // Python finds `errno` from the Windows error code.
                args.push_none();
                args.push_str(strerror);
                args.push(path.clone().unbind());
                args.push(py_i32(py, code));
            } else {
                args.push(py_i32(py, code));
                args.push_str(strerror);
                args.push(path.clone().unbind());
            }
        }
        None => {
            args.push_str(&message);
            args.push(path.clone().unbind());
        }
    }
    match args.finish() {
        Ok(args) => PyErr::from_type(class, args),
        Err(other) => other,
    }
}

// ---------------------------------------------------------------------------
// Conversion helpers
// ---------------------------------------------------------------------------

#[inline(never)]
fn py_tuple(py: Python<'_>, items: Vec<Py<PyAny>>) -> PyResult<Py<PyAny>> {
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
    pub(crate) fn finish(self) -> PyResult<Py<PyAny>> {
        py_tuple(self.py, self.items)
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
fn opt_raw_image_to_py(
    py: Python<'_>,
    image: Option<anyfiles_image::RawImage>,
) -> PyResult<Py<PyAny>> {
    match image {
        Some(image) => raw_image_to_py(py, image),
        None => Ok(py.None()),
    }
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

/// Reads items from a Python tuple while keeping the first error sticky until
/// [`check`] or [`finish`], avoiding per-field `?` branches and unwind drop glue.
pub(crate) struct TupleArgs<'a, 'py> {
    tuple: &'a Bound<'py, PyTuple>,
    err: Option<PyErr>,
}

impl<'a, 'py> TupleArgs<'a, 'py> {
    #[inline]
    pub(crate) fn new(tuple: &'a Bound<'py, PyTuple>) -> Self {
        Self { tuple, err: None }
    }

    #[inline(never)]
    pub(crate) fn fail(&mut self, err: PyErr) {
        if self.err.is_none() {
            self.err = Some(err);
        }
    }

    #[inline]
    fn capture<T>(&mut self, result: PyResult<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(err) => {
                self.fail(err);
                None
            }
        }
    }

    #[inline(never)]
    pub(crate) fn item(&mut self, index: usize) -> Option<Borrowed<'a, 'py, PyAny>> {
        if self.err.is_some() {
            return None;
        }
        self.capture(self.tuple.get_borrowed_item(index))
    }

    #[inline(never)]
    pub(crate) fn opt_item(&mut self, index: usize) -> Option<Borrowed<'a, 'py, PyAny>> {
        let val = self.item(index)?;
        if val.is_none() { None } else { Some(val) }
    }

    #[inline(never)]
    pub(crate) fn u64(&mut self, index: usize) -> u64 {
        let Some(val) = self.item(index) else {
            return 0;
        };
        self.capture(extract_u64(val)).unwrap_or(0)
    }

    #[inline(never)]
    pub(crate) fn u32(&mut self, index: usize) -> u32 {
        let Some(val) = self.item(index) else {
            return 0;
        };
        self.capture(extract_u32(val)).unwrap_or(0)
    }

    #[inline(never)]
    pub(crate) fn opt_u32(&mut self, index: usize) -> Option<u32> {
        let val = self.opt_item(index)?;
        self.capture(extract_u32(val))
    }

    #[inline(never)]
    pub(crate) fn opt_u8(&mut self, index: usize) -> Option<u8> {
        // `__init__.py` checks the range.
        self.opt_u32(index).map(|value| value as u8)
    }

    #[inline(never)]
    pub(crate) fn bool(&mut self, index: usize) -> bool {
        let Some(val) = self.item(index) else {
            return false;
        };
        self.capture(extract_bool(val)).unwrap_or(false)
    }

    #[inline(never)]
    pub(crate) fn opt_bool(&mut self, index: usize) -> Option<bool> {
        let val = self.opt_item(index)?;
        self.capture(extract_bool(val))
    }

    #[inline(never)]
    pub(crate) fn f64(&mut self, index: usize) -> f64 {
        let Some(val) = self.item(index) else {
            return 0.0;
        };
        self.capture(extract_f64(val)).unwrap_or(0.0)
    }

    #[inline(never)]
    pub(crate) fn opt_f64(&mut self, index: usize) -> Option<f64> {
        let val = self.opt_item(index)?;
        self.capture(extract_f64(val))
    }

    #[inline(never)]
    pub(crate) fn bytes(&mut self, index: usize) -> Option<Borrowed<'a, 'py, PyBytes>> {
        let val = self.item(index)?;
        self.capture(as_bytes(val))
    }

    #[inline(never)]
    pub(crate) fn opt_bytes(&mut self, index: usize) -> Option<Borrowed<'a, 'py, PyBytes>> {
        let val = self.opt_item(index)?;
        self.capture(as_bytes(val))
    }

    #[inline(never)]
    pub(crate) fn opt_tuple(&mut self, index: usize) -> Option<Borrowed<'a, 'py, PyTuple>> {
        let val = self.opt_item(index)?;
        self.capture(as_tuple(val))
    }

    #[inline(never)]
    fn enum_idx(&mut self, len: usize, index: usize) -> usize {
        let idx = self.u32(index) as usize;
        if self.err.is_some() {
            return 0;
        }
        if idx < len {
            idx
        } else {
            self.fail(value_error("invalid option code"));
            0
        }
    }

    #[inline(never)]
    fn opt_enum_idx(&mut self, len: usize, index: usize) -> Option<usize> {
        let code = self.opt_u32(index)? as usize;
        if code < len {
            Some(code)
        } else {
            self.fail(value_error("invalid option code"));
            None
        }
    }

    #[inline]
    pub(crate) fn enum_val<T: Copy>(&mut self, all: &[T], index: usize) -> T {
        all[self.enum_idx(all.len(), index)]
    }

    #[inline]
    pub(crate) fn opt_enum<T: Copy>(&mut self, all: &[T], index: usize) -> Option<T> {
        self.opt_enum_idx(all.len(), index).map(|idx| all[idx])
    }

    #[inline(never)]
    pub(crate) fn check(self) -> PyResult<()> {
        match self.err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    #[inline]
    pub(crate) fn finish<T>(self, value: T) -> PyResult<T> {
        self.check()?;
        Ok(value)
    }
}

#[cold]
#[inline(never)]
fn checked_none() -> ! {
    unreachable!("TupleArgs::check succeeded")
}

#[inline]
pub(crate) fn take<T>(value: Option<T>) -> T {
    match value {
        Some(value) => value,
        None => checked_none(),
    }
}

#[inline(never)]
fn extract_path(val: Borrowed<'_, '_, PyAny>) -> PyResult<PathBuf> {
    val.extract()
}

#[inline(never)]
pub(crate) fn arg_opt_enum_idx(
    args: &Bound<'_, PyTuple>,
    index: usize,
    len: usize,
) -> PyResult<Option<usize>> {
    let mut r = TupleArgs::new(args);
    let idx = r.opt_enum_idx(len, index);
    r.finish(idx)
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
pub(crate) fn arg_bytes<'a, 'py>(
    args: &'a Bound<'py, PyTuple>,
    index: usize,
) -> PyResult<Borrowed<'a, 'py, PyBytes>> {
    as_bytes(arg(args, index)?)
}

#[inline(never)]
fn parse_color_tuple(val: Borrowed<'_, '_, PyAny>) -> PyResult<[u8; 3]> {
    let tuple = as_tuple(val)?;
    let mut r = TupleArgs::new(&tuple);
    let rgb = [r.u32(0) as u8, r.u32(1) as u8, r.u32(2) as u8];
    r.finish(rgb)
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
    let mut r = TupleArgs::new(&list);
    let mut out = Vec::with_capacity(list.len());
    for i in 0..list.len() {
        out.push(r.enum_val(ImageFormat::ALL, i));
    }
    r.finish(Some(out))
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
    let mut r = TupleArgs::new(&tuple);
    let formats = r.item(0);
    options.max_pixels = r.u64(1);
    // None, which a palette preset can read as "ignore", is "apply" here.
    if let Some(orientation) = r.opt_enum(Orientation::ALL, 2) {
        options.orientation = orientation;
    }
    let mut png = CorePngDecodeOptions::default();
    png.check_crc = r.bool(3);
    options.png = png;
    r.check()?;
    options.formats = parse_formats(take(formats))?;
    Ok(options)
}

#[inline(never)]
pub(crate) fn encode_options_from(
    val: Borrowed<'_, '_, PyAny>,
) -> PyResult<anyfiles_image::EncodeOptions> {
    let tuple = as_tuple(val)?;
    let mut r = TupleArgs::new(&tuple);
    match r.u32(0) {
        0 => {
            let mut options = CorePngEncodeOptions::default();
            options.color_type = r.opt_enum(PngEncodeColorType::ALL, 1);
            options.compression = r.enum_val(PngCompression::ALL, 2);
            options.filter = r.opt_enum(PngFilter::ALL, 3);
            let bg = r.item(4);
            r.check()?;
            options.background = parse_opt_color(take(bg))?;
            Ok(anyfiles_image::EncodeOptions::Png(options))
        }
        1 => {
            let mut options = CoreJpegEncodeOptions::default();
            options.quality = r.u32(1) as u8;
            options.progressive = r.bool(2);
            options.chroma_subsampling = r.enum_val(JpegChromaSubsampling::ALL, 3);
            options.color_type = r.enum_val(JpegEncodeColorType::ALL, 4);
            let bg = r.item(5);
            r.check()?;
            options.background = parse_opt_color(take(bg))?;
            Ok(anyfiles_image::EncodeOptions::Jpeg(options))
        }
        _ => {
            r.check()?;
            Err(value_error("invalid encode options"))
        }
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
        let mut r = TupleArgs::new(&tuple);
        let width = r.u32(0);
        let height = r.u32(1);
        let data = r.bytes(2);
        r.check()?;
        Ok(Self::Raw(width, height, take(data).to_owned()))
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
    diff_image: Py<PyAny>,
    diff_encoded: Py<PyAny>,
    decoded_a: Option<anyfiles_image::RawImage>,
    decoded_b: Option<anyfiles_image::RawImage>,
) -> PyResult<Py<PyAny>> {
    let mut t = TupleBuilder::with_capacity(py, 10);
    t.push_u32(result.width);
    t.push_u32(result.height);
    t.push_u64(result.diff_pixels);
    t.push_u64(result.antialiased_pixels);
    match result.window_diff_pixels {
        Some(value) => t.push_u64(value),
        None => t.push_none(),
    }
    t.push(match result.diff_bounds {
        Some(rect) => rect_to_py(py, rect)?,
        None => py.None(),
    });
    t.push(diff_image);
    t.push(diff_encoded);
    t.push(opt_raw_image_to_py(py, decoded_a)?);
    t.push(opt_raw_image_to_py(py, decoded_b)?);
    t.finish()
}

#[inline(never)]
fn compare_images_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let mut r = TupleArgs::new(args);
    let a_arg = r.item(0);
    let b_arg = r.item(1);
    let mut compare = anyfiles_image::compare::CompareOptions::default();
    compare.algorithm = r.enum_val(Algorithm::ALL, 2);
    compare.threshold = r.f64(3);
    compare.include_aa = r.bool(4);
    compare.alpha = r.f64(5);
    let aa_color = r.item(6);
    let diff_color = r.item(7);
    let diff_color_alt = r.item(8);
    compare.diff_mask = r.bool(9);
    compare.checkerboard = r.bool(10);
    compare.window_size = r.opt_u32(11);
    let ignore_mask = r.opt_bytes(12);
    let decode_arg = r.item(13);
    let diff_arg = r.item(14);
    let decoded = r.bool(15);
    r.check()?;

    compare.aa_color = parse_color_tuple(take(aa_color))?;
    compare.diff_color = parse_color_tuple(take(diff_color))?;
    compare.diff_color_alt = parse_opt_color(take(diff_color_alt))?;
    compare.ignore_mask = ignore_mask.as_ref().map(|mask| mask.as_bytes());

    let mut options = CompareImagesOptions::default();
    options.compare = compare;
    options.diff = diff_output_from(take(diff_arg))?;
    options.decoded = decoded;
    options.decode = decode_options_from(take(decode_arg))?;
    let in_a = Input::from_py(take(a_arg))?;
    let in_b = Input::from_py(take(b_arg))?;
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
            diff_image,
            py.None(),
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
    let diff_image = opt_raw_image_to_py(py, diff_image)?;
    let diff_encoded = match diff_encoded {
        Some(data) => py_bytes(py, &data),
        None => py.None(),
    };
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
        let mut r = TupleArgs::new(&tuple);
        let rows = r.u32(0);
        let columns = r.u32(1);
        let hex_obj = r.item(2);
        let algorithm = r.opt_enum(HashAlgorithm::ALL, 3);
        r.check()?;
        let hex_obj = take(hex_obj);
        let hex = as_str(&hex_obj)?;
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
        let mut r = TupleArgs::new(&tuple);
        let algorithm = r.enum_val(HashAlgorithm::ALL, 0);
        let mut spec = HashOptions::new(algorithm);
        spec.hash_size = r.opt_u32(1);
        spec.high_freq_factor = r.opt_u32(2);
        spec.image_scale = r.opt_u32(3);
        spec.wavelet = r.opt_enum(Wavelet::ALL, 4);
        spec.remove_max_haar_ll = r.opt_bool(5);
        spec.bin_bits = r.opt_u32(6);
        r.check()?;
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

#[inline(never)]
fn transform_op(py: Python<'_>, args: &Bound<'_, PyTuple>, is_crop: bool) -> PyResult<Py<PyAny>> {
    let mut r = TupleArgs::new(args);
    let image_arg = r.item(0);
    let decode_arg = r.item(5);
    let output_arg = r.item(6);
    if is_crop {
        let rect = anyfiles_image::Rect {
            x: r.u32(1),
            y: r.u32(2),
            width: r.u32(3),
            height: r.u32(4),
        };
        r.check()?;
        let output = image_output_from(take(output_arg))?;
        transform_image(py, take(image_arg), take(decode_arg), output, &|image| {
            anyfiles_image::crop(image, rect)
        })
    } else {
        let mut options = anyfiles_image::ResizeOptions::new(r.opt_u32(1), r.opt_u32(2));
        options.fit = r.enum_val(ResizeFit::ALL, 3);
        options.filter = r.enum_val(ResizeFilter::ALL, 4);
        r.check()?;
        let output = image_output_from(take(output_arg))?;
        transform_image(py, take(image_arg), take(decode_arg), output, &|image| {
            anyfiles_image::resize(image, &options)
        })
    }
}

#[pyfunction]
#[pyo3(signature = (*call_args))]
fn invoke(py: Python<'_>, call_args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    invoke_inner(py, call_args)
}

#[inline(never)]
fn invoke_inner(py: Python<'_>, call_args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let op = extract_u32(arg(call_args, 0)?)?;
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
            let file = extract_path(path)?;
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
            let file = extract_path(path)?;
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
            let file = extract_path(path)?;
            let decoded = py
                .detach(|| anyfiles_image::decode_file(&file, &options))
                .map_err(|error| io_error(error, &path))?
                .map_err(|error| to_py_err(py, error))?;
            decoded_to_py(py, decoded)
        }
        OP_ENCODE => {
            let raw_tuple = as_tuple(arg(&args, 0)?)?;
            let mut rr = TupleArgs::new(&raw_tuple);
            let width = rr.u32(0);
            let height = rr.u32(1);
            let data = rr.bytes(2);
            rr.check()?;
            let options = encode_options_from(arg(&args, 1)?)?;
            let data = take(data);
            let raw = raw_ref(width, height, data.as_bytes());
            let encoded = py
                .detach(|| anyfiles_image::encode(raw, &options))
                .map_err(|error| to_py_err(py, error))?;
            Ok(py_bytes(py, &encoded))
        }
        OP_COMPARE_IMAGES => compare_images_op(py, &args),
        OP_SSIM => {
            let mut options = anyfiles_image::ssim::SsimOptions::default();
            options.map = extract_bool(arg(&args, 2)?)?;
            options.decode = decode_options_from(arg(&args, 3)?)?;
            let a = Input::from_py(arg(&args, 0)?)?;
            let b = Input::from_py(arg(&args, 1)?)?;
            let (a, b) = (a.core(), b.core());
            let result = py
                .detach(|| anyfiles_image::ssim::ssim_images(a, b, &options))
                .map_err(|error| to_py_err(py, error))?;
            let mut out = TupleBuilder::with_capacity(py, 2);
            out.push_f64(result.ssim);
            out.push(opt_raw_image_to_py(py, result.map)?);
            out.finish()
        }
        OP_RESIZE | OP_CROP => transform_op(py, &args, op == OP_CROP),
        OP_ALPHA_BOUNDS => {
            let min_alpha = extract_u32(arg(&args, 1)?)? as u8;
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
            let mut r = TupleArgs::new(&args);
            let hex_obj = r.item(0);
            let rows = r.opt_u32(1);
            let columns = r.opt_u32(2);
            let algorithm = r.opt_enum(HashAlgorithm::ALL, 3);
            r.check()?;
            let hex_obj = take(hex_obj);
            let hex = as_str(&hex_obj)?;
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
