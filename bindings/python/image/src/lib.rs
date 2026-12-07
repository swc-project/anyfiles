//! Python binding for `anyformat_image`.

use std::collections::hash_map::DefaultHasher;
use std::ffi::CStr;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::PathBuf;

use anyformat::image::ImageFormat;
use anyformat_image::compare::{
    Algorithm, CompareImagesOptions, CompareImagesResult, DiffOutput, ImageInput,
};
use anyformat_image::hash::{
    HashAlgorithm, HashOptions, ImageHash as CoreImageHash, MAX_BIN_BITS, MAX_HASH_IMAGE_SIZE,
    MAX_HASH_SIZE, Wavelet,
};
use anyformat_image::jpeg::{
    JpegChromaSubsampling, JpegEncodeColorType, JpegEncodeOptions as CoreJpegEncodeOptions,
};
use anyformat_image::png::{
    PngCompression, PngDecodeOptions as CorePngDecodeOptions, PngEncodeColorType,
    PngEncodeOptions as CorePngEncodeOptions, PngFilter,
};
use anyformat_image::{
    CompareInput, FormatDetails, ImageError, ImageOutput, LoadedImage, Orientation, OutputImage,
    PixelFormat, ResizeFilter, ResizeFit,
};
use pyo3::basic::CompareOp;
use pyo3::exceptions::{PyBlockingIOError, PyOverflowError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyBytes, PyDict, PyList, PyString, PyType};

/// The exception classes of the module, in the order of `ErrorClass`: the
/// name, the qualified name, and the docstring. Each class is a subclass of
/// `ValueError`.
const ERROR_CLASSES: [(&str, &CStr, &CStr); 6] = [
    (
        "UnsupportedFormatError",
        c"anyformat_image.UnsupportedFormatError",
        c"The format is unknown, has no implementation of the operation, or is not allowed.",
    ),
    (
        "ImageDecodeError",
        c"anyformat_image.ImageDecodeError",
        c"The data is not a valid file of its format.",
    ),
    (
        "ImageEncodeError",
        c"anyformat_image.ImageEncodeError",
        c"The encoder cannot encode the image with the options.",
    ),
    (
        "ImageLimitError",
        c"anyformat_image.ImageLimitError",
        c"The image has more pixels than `max_pixels` allows.",
    ),
    (
        "InvalidImageError",
        c"anyformat_image.InvalidImageError",
        c"The dimensions or the pixel data of a raw image are not valid.",
    ),
    (
        "ImageSizeMismatchError",
        c"anyformat_image.ImageSizeMismatchError",
        c"The two images have different dimensions.",
    ),
];

/// An index in `ERROR_CLASSES`.
#[derive(Clone, Copy)]
enum ErrorClass {
    UnsupportedFormat,
    Decode,
    Encode,
    Limit,
    InvalidImage,
    SizeMismatch,
}

/// The exception classes of `ERROR_CLASSES`. One cell for all classes
/// instead of one `create_exception!` for each class makes the module
/// smaller.
static ERROR_TYPES: PyOnceLock<Vec<Py<PyType>>> = PyOnceLock::new();

fn error_types(py: Python<'_>) -> PyResult<&[Py<PyType>]> {
    let types = ERROR_TYPES.get_or_try_init(py, || {
        let base = py.get_type::<PyValueError>();
        let mut types = Vec::with_capacity(ERROR_CLASSES.len());
        for (_, name, doc) in ERROR_CLASSES {
            types.push(PyErr::new_type(py, name, Some(doc), Some(&base), None)?);
        }
        Ok::<_, PyErr>(types)
    })?;
    Ok(types)
}

/// Makes an exception of a class of `ERROR_CLASSES`, or of `ValueError` for
/// `None`.
#[cold]
#[inline(never)]
fn new_error(py: Python<'_>, class: Option<ErrorClass>, message: String) -> PyErr {
    let class = match class {
        Some(class) => match error_types(py) {
            Ok(types) => types[class as usize].bind(py).clone(),
            Err(error) => return error,
        },
        None => py.get_type::<PyValueError>(),
    };
    PyErr::from_type(class, message)
}

/// Converts an error of the family crate to a Python exception.
#[cold]
#[inline(never)]
fn to_py_err(py: Python<'_>, error: ImageError) -> PyErr {
    let message = error.to_string();
    let class = match error.without_input() {
        ImageError::UnsupportedFormat { .. } => Some(ErrorClass::UnsupportedFormat),
        ImageError::Decode { .. } => Some(ErrorClass::Decode),
        ImageError::Encode { .. } => Some(ErrorClass::Encode),
        ImageError::Limit { .. } => Some(ErrorClass::Limit),
        ImageError::InvalidImage { .. } => Some(ErrorClass::InvalidImage),
        ImageError::SizeMismatch { .. } => Some(ErrorClass::SizeMismatch),
        _ => None,
    };
    let err = new_error(py, class, message);
    let value = err.value(py);
    let set = || -> PyResult<()> {
        if !matches!(
            error.without_input(),
            ImageError::InvalidImage { .. } | ImageError::InvalidArgument { .. }
        ) {
            value.setattr("format", error.format().map(ImageFormat::as_str))?;
            value.setattr("input", error.input().map(CompareInput::as_str))?;
        }
        if let ImageError::SizeMismatch { expected, actual } = error.without_input() {
            value.setattr("expected", (expected.width, expected.height))?;
            value.setattr("actual", (actual.width, actual.height))?;
        }
        Ok(())
    };
    match set() {
        Ok(()) => err,
        Err(other) => other,
    }
}

#[cold]
#[inline(never)]
fn invalid_image(py: Python<'_>, message: String) -> PyErr {
    new_error(
        py,
        Some(ErrorClass::InvalidImage),
        format!("invalid image: {message}"),
    )
}

/// Hashes the numbers and then the strings with `DefaultHasher`. The result
/// is the hash of `#[derive(Hash)]` for a struct with these fields in this
/// order. The `__hash__` methods call this one function, so that the module
/// does not have an inlined hasher for each class.
#[inline(never)]
fn hash_fields(numbers: &[u32], strings: &[&str]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for number in numbers {
        number.hash(&mut hasher);
    }
    for string in strings {
        string.hash(&mut hasher);
    }
    hasher.finish()
}

/// A format identified by `detect`.
#[pyclass(frozen, eq, get_all, module = "anyformat_image")]
#[derive(PartialEq, Eq)]
struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"png"`.
    format: &'static str,
    /// The most common MIME type of the format.
    mime_type: &'static str,
}

#[pymethods]
impl DetectedFormat {
    fn __hash__(&self) -> u64 {
        hash_fields(&[], &[self.format, self.mime_type])
    }

    fn __repr__(&self) -> String {
        format!(
            "DetectedFormat(format='{}', mime_type='{}')",
            self.format, self.mime_type
        )
    }
}

/// Identifies the image format of `data` from its leading bytes.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect(data: &Bound<'_, PyAny>) -> PyResult<Option<Py<DetectedFormat>>> {
    let data = bytes_of(data)?;
    detected_format(data.py(), anyformat::image::detect(data.as_bytes()))
}

/// Returns the identifiers of every format that `detect` can return.
#[pyfunction]
fn supported_formats(py: Python<'_>) -> PyResult<Bound<'_, PyList>> {
    format_names(py, ImageFormat::ALL)
}

/// Makes a list of the identifiers of `formats`.
#[inline(never)]
fn format_names<'py>(py: Python<'py>, formats: &[ImageFormat]) -> PyResult<Bound<'py, PyList>> {
    let list = PyList::empty(py);
    for format in formats {
        list.append(format.as_str())?;
    }
    Ok(list)
}

/// Makes the result of `detect`, `detect_file`, and `detect_stream`.
#[inline(never)]
fn detected_format(
    py: Python<'_>,
    format: Option<ImageFormat>,
) -> PyResult<Option<Py<DetectedFormat>>> {
    let Some(format) = format else {
        return Ok(None);
    };
    let detected = DetectedFormat {
        format: format.as_str(),
        mime_type: format.mime_type(),
    };
    Py::new(py, detected).map(Some)
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[pyfunction]
fn detect_prefix_len(data: &Bound<'_, PyAny>) -> PyResult<usize> {
    let data = bytes_of(data)?;
    Ok(anyformat::image::detect_prefix_len(data.as_bytes()))
}

/// Identifies the image format of the file at `path`. Reads only the leading
/// bytes that `detect_prefix_len` asks for.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_file(path: &Bound<'_, PyAny>) -> PyResult<Option<Py<DetectedFormat>>> {
    let file: PathBuf = path.extract()?;
    let format = path
        .py()
        .detach(|| anyformat::image::detect_file(&file))
        .map_err(|error| io_error(error, path))?;
    detected_format(path.py(), format)
}

/// Identifies the image format of the seekable binary file object `f`. Reads
/// the bytes that `detect_prefix_len` asks for from the position of `f`, and
/// then seeks back to that position.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_stream(f: &Bound<'_, PyAny>) -> PyResult<Option<Py<DetectedFormat>>> {
    let data = read_stream_prefix(
        f,
        anyformat::image::detect_prefix_len,
        "read a prefix of detect_prefix_len(data) bytes and call detect",
    )?;
    detected_format(f.py(), anyformat::image::detect(&data))
}

// ---------------------------------------------------------------------------
// Arguments
// ---------------------------------------------------------------------------

/// Returns the bytes of a bytes-like object. `bytes` is not copied. Other
/// objects that support the buffer protocol are copied once.
fn bytes_of<'py>(data: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyBytes>> {
    if let Ok(bytes) = data.cast::<PyBytes>() {
        return Ok(bytes.clone());
    }
    if data.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(
            "expected a bytes-like object, not str",
        ));
    }
    let builtins = data.py().import("builtins")?;
    let view = builtins
        .getattr("memoryview")?
        .call1((data,))
        .map_err(|_| {
            type_error(format!(
                "expected a bytes-like object, not {}",
                data.get_type()
                    .name()
                    .map_or_else(|_| "?".to_owned(), |n| n.to_string())
            ))
        })?;
    Ok(view.call_method0("tobytes")?.cast_into::<PyBytes>()?)
}

/// Makes a `ValueError`. The error paths call this function and do not
/// inline the constructor, so that the module is smaller.
#[cold]
#[inline(never)]
fn value_error(message: String) -> PyErr {
    PyValueError::new_err(message)
}

/// Makes a `TypeError`, as `value_error` makes a `ValueError`.
#[cold]
#[inline(never)]
fn type_error(message: String) -> PyErr {
    PyTypeError::new_err(message)
}

/// Raises `TypeError` for a `bool`, which is a subclass of `int`.
fn reject_bool(option: &str, value: &Bound<'_, PyAny>) -> PyResult<()> {
    if value.is_instance_of::<PyBool>() {
        return Err(type_error(format!("{option} must be an integer, not bool")));
    }
    Ok(())
}

fn parse_format(name: &str) -> PyResult<ImageFormat> {
    ImageFormat::ALL
        .iter()
        .copied()
        .find(|format| format.as_str() == name)
        .ok_or_else(|| value_error(format!("unknown image format '{name}'")))
}

/// Returns the items of a sequence, for example a list or a tuple. The
/// function is not generic, so that the module has one copy of the sequence
/// extraction of PyO3 for all callers.
#[inline(never)]
fn sequence_items<'py>(value: &Bound<'py, PyAny>) -> PyResult<Vec<Bound<'py, PyAny>>> {
    value.extract()
}

/// Extracts `formats`: a sequence of format names, or None.
fn parse_formats(names: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Vec<ImageFormat>>> {
    let Some(names) = names else {
        return Ok(None);
    };
    let message = "formats must be a sequence of format names, for example ['png']";
    if names.is_instance_of::<PyString>() {
        return Err(type_error(format!("{message}, not a string")));
    }
    let items = sequence_items(names).map_err(|_| type_error(message.to_owned()))?;
    // Check the type of every item before the first name.
    let mut names = Vec::with_capacity(items.len());
    for item in &items {
        let name = item
            .cast::<PyString>()
            .ok()
            .and_then(|name| name.to_str().ok());
        names.push(name.ok_or_else(|| type_error(message.to_owned()))?);
    }
    let mut formats = Vec::with_capacity(names.len());
    for name in names {
        formats.push(parse_format(name)?);
    }
    Ok(Some(formats))
}

/// Lists the names of the values for an error message, for example
/// `'apply' or 'ignore'`.
fn one_of(count: usize, name: &dyn Fn(usize) -> &'static str) -> String {
    let names: Vec<String> = (0..count)
        .map(|index| format!("'{}'", name(index)))
        .collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} or {second}"),
        [rest @ .., last] => format!("{}, or {last}", rest.join(", ")),
    }
}

/// Finds the index of `value` in the names of `count` values. The function
/// is not generic, so that the module has one copy for all enums.
#[inline(never)]
fn find_name(
    option: &str,
    value: &str,
    count: usize,
    name: &dyn Fn(usize) -> &'static str,
) -> PyResult<usize> {
    match (0..count).find(|&index| name(index) == value) {
        Some(index) => Ok(index),
        None => Err(value_error(format!(
            "{option} must be {}, not '{value}'",
            one_of(count, name)
        ))),
    }
}

fn parse_name<T: Copy>(
    option: &str,
    value: &str,
    all: &[T],
    as_str: fn(T) -> &'static str,
) -> PyResult<T> {
    find_name(option, value, all.len(), &|index| as_str(all[index])).map(|index| all[index])
}

/// Extracts an integer from 1 to `max`. A Python integer out of the range
/// of the Rust type raises `ValueError`, not `OverflowError`.
fn positive_int(option: &str, value: &Bound<'_, PyAny>, max: u64) -> PyResult<u64> {
    reject_bool(option, value)?;
    let range_error = || value_error(format!("{option} must be an integer from 1 to {max}"));
    match value.extract::<u64>() {
        Ok(value) if (1..=max).contains(&value) => Ok(value),
        Ok(_) => Err(range_error()),
        Err(error) if error.is_instance_of::<PyOverflowError>(value.py()) => Err(range_error()),
        Err(error) => Err(error),
    }
}

/// Extracts an integer as `i64`. Returns `None` for an integer that does
/// not fit, which raises `OverflowError` in PyO3. The callers share this one
/// function, so that the module is smaller.
#[inline(never)]
fn extract_i64(value: &Bound<'_, PyAny>) -> PyResult<Option<i64>> {
    match value.extract::<i64>() {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.is_instance_of::<PyOverflowError>(value.py()) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Extracts an integer from `min` to `max`. A value of the wrong type raises
/// `TypeError`, and a value out of the range raises `ValueError`.
fn int_in_range(option: &str, value: &Bound<'_, PyAny>, min: u32, max: u32) -> PyResult<u32> {
    reject_bool(option, value)?;
    extract_i64(value)?
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| (min..=max).contains(value))
        .ok_or_else(|| value_error(format!("{option} must be an integer from {min} to {max}")))
}

/// Extracts a number from 0 to 1. An integer too large for a float raises
/// `ValueError`, not `OverflowError`.
fn fraction(option: &str, value: &Bound<'_, PyAny>) -> PyResult<f64> {
    match value.extract::<f64>() {
        Ok(value) => Ok(value),
        Err(error) if error.is_instance_of::<PyOverflowError>(value.py()) => {
            Err(value_error(format!("{option} must be from 0 to 1")))
        }
        Err(error) => Err(error),
    }
}

/// Extracts a color: a sequence of three integers from 0 to 255, for
/// example a tuple or a list.
fn parse_color(option: &str, value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<[u8; 3]>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let message = || format!("{option} must be a sequence of three integers from 0 to 255");
    if value.is_instance_of::<PyString>() {
        return Err(type_error(message()));
    }
    let items = sequence_items(value).map_err(|_| type_error(message()))?;
    let mut color = [0u8; 3];
    if items.len() != 3 {
        return Err(value_error(message()));
    }
    for (channel, item) in color.iter_mut().zip(&items) {
        *channel = match extract_i64(item) {
            Ok(value) => value
                .and_then(|value| u8::try_from(value).ok())
                .ok_or_else(|| value_error(message()))?,
            Err(_) => return Err(type_error(message())),
        };
    }
    Ok(Some(color))
}

/// Extracts a width or a height. A value of the wrong type raises
/// `TypeError`, and a value out of the range raises `InvalidImageError`, also
/// when it does not fit a Rust integer.
fn dimension(name: &str, value: &Bound<'_, PyAny>) -> PyResult<u32> {
    let py = value.py();
    reject_bool(name, value)?;
    let value = extract_i64(value)?.unwrap_or(i64::MAX);
    u32::try_from(value)
        .ok()
        .filter(|value| (1..=anyformat_image::MAX_DIMENSION).contains(value))
        .ok_or_else(|| {
            invalid_image(
                py,
                format!(
                    "{name} must be an integer from 1 to {}, not {value}",
                    anyformat_image::MAX_DIMENSION
                ),
            )
        })
}

// ---------------------------------------------------------------------------
// Classes
// ---------------------------------------------------------------------------

/// The operations that are available for a format.
#[pyclass(frozen, eq, get_all, module = "anyformat_image")]
#[derive(PartialEq, Eq)]
struct FormatSupport {
    /// The format.
    format: &'static str,
    /// The MIME type of the format.
    mime_type: &'static str,
    /// `read_image_info` can read files of the format.
    read_info: bool,
    /// `decode` can decode files of the format.
    decode: bool,
    /// `encode` can encode files of the format.
    encode: bool,
}

#[pymethods]
impl FormatSupport {
    fn __repr__(&self) -> String {
        format!(
            "FormatSupport(format='{}', read_info={}, decode={}, encode={})",
            self.format,
            py_bool(self.read_info),
            py_bool(self.decode),
            py_bool(self.encode)
        )
    }
}

fn py_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

/// A decoded image: pixels in memory, not an encoded file.
///
/// "rgba8" is 8-bit RGBA, non-premultiplied, row-major, with no padding
/// between rows. The constructor copies `data` unless it is `bytes`, and
/// checks that it has `width * height * 4` bytes.
#[pyclass(frozen, subclass, module = "anyformat_image")]
struct RawImage {
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    data: Py<PyBytes>,
}

/// Copies a raw image of the family crate to a new `RawImage` object. The
/// image is dropped after its copy.
#[inline(never)]
fn raw_image_py(py: Python<'_>, image: anyformat_image::RawImage) -> PyResult<Py<RawImage>> {
    Py::new(py, RawImage::from_core(py, image))
}

impl RawImage {
    fn from_core(py: Python<'_>, image: anyformat_image::RawImage) -> Self {
        Self {
            width: image.width(),
            height: image.height(),
            pixel_format: image.pixel_format(),
            data: PyBytes::new(py, image.data()).unbind(),
        }
    }

    fn image<'a>(&self, data: &'a [u8]) -> anyformat_image::RawImageRef<'a> {
        match anyformat_image::RawImageRef::new(self.width, self.height, self.pixel_format, data) {
            Ok(image) => image,
            // `unreachable!` does not format the error, so that the module
            // does not need the `Debug` implementation of `ImageError`.
            Err(_) => unreachable!("checked in the constructor"),
        }
    }
}

#[pymethods]
impl RawImage {
    #[new]
    #[pyo3(text_signature = "(width, height, data, pixel_format='rgba8')")]
    #[pyo3(signature = (width, height, data, pixel_format = None))]
    fn new(
        width: &Bound<'_, PyAny>,
        height: &Bound<'_, PyAny>,
        data: &Bound<'_, PyAny>,
        pixel_format: Option<&str>,
    ) -> PyResult<Self> {
        let py = data.py();
        let width = dimension("width", width)?;
        let height = dimension("height", height)?;
        let pixel_format = pixel_format
            .map(|name| parse_name("pixel_format", name, PixelFormat::ALL, PixelFormat::as_str))
            .transpose()?
            .unwrap_or_default();
        let data = bytes_of(data)?;
        anyformat_image::RawImageRef::new(width, height, pixel_format, data.as_bytes())
            .map_err(|error| to_py_err(py, error))?;
        Ok(Self {
            width,
            height,
            pixel_format,
            data: data.unbind(),
        })
    }

    /// The width in pixels.
    #[getter]
    fn width(&self) -> u32 {
        self.width
    }

    /// The height in pixels.
    #[getter]
    fn height(&self) -> u32 {
        self.height
    }

    /// The pixel format.
    #[getter]
    fn pixel_format(&self) -> &'static str {
        self.pixel_format.as_str()
    }

    /// The pixel data.
    #[getter]
    fn data(&self, py: Python<'_>) -> Py<PyBytes> {
        self.data.clone_ref(py)
    }

    fn __repr__(&self) -> String {
        format!(
            "RawImage(width={}, height={}, pixel_format='{}')",
            self.width,
            self.height,
            self.pixel_format.as_str()
        )
    }
}

/// The header and the metadata of an encoded image.
#[pyclass(frozen, subclass, get_all, module = "anyformat_image")]
struct ImageInfo {
    /// The format of the file.
    format: &'static str,
    /// The MIME type of the format.
    mime_type: &'static str,
    /// The width that the file stores, before the orientation is applied.
    width: u32,
    /// The height that the file stores, before the orientation is applied.
    height: u32,
    /// The image has an alpha channel or a tRNS chunk.
    has_alpha: bool,
    /// The number of frames, pages, or sub-images. 1 for a still image.
    frame_count: u32,
    /// The EXIF orientation from 1 to 8. 1 when the file has no orientation.
    orientation: u8,
    /// The file contains an ICC profile.
    has_icc_profile: bool,
}

#[pymethods]
impl ImageInfo {
    fn __repr__(&self) -> String {
        format!(
            "ImageInfo(format='{}', width={}, height={})",
            self.format, self.width, self.height
        )
    }
}

/// The info of a PNG file.
#[pyclass(frozen, extends = ImageInfo, get_all, module = "anyformat_image")]
struct PngInfo {
    /// The bit depth of each sample: 1, 2, 4, 8, or 16.
    bit_depth: u8,
    /// The color type: "gray", "gray-alpha", "rgb", "rgba", or "indexed".
    color_type: &'static str,
    /// The file uses Adam7 interlacing.
    interlaced: bool,
    /// The value of the gAMA chunk, or None when there is none or its value is 0.
    gamma: Option<f64>,
}

#[pymethods]
impl PngInfo {
    fn __repr__(slf: &Bound<'_, Self>) -> String {
        let base = slf.as_super().get();
        let png = slf.get();
        format!(
            "PngInfo(width={}, height={}, bit_depth={}, color_type='{}')",
            base.width, base.height, png.bit_depth, png.color_type
        )
    }
}

/// The info of a JPEG file.
#[pyclass(frozen, extends = ImageInfo, get_all, module = "anyformat_image")]
struct JpegInfo {
    /// The file uses progressive coding.
    progressive: bool,
    /// The color space of the samples: "gray", "ycbcr", "rgb", "cmyk", or "ycck".
    color_space: &'static str,
}

#[pymethods]
impl JpegInfo {
    fn __repr__(slf: &Bound<'_, Self>) -> String {
        let base = slf.as_super().get();
        let jpeg = slf.get();
        let progressive = if jpeg.progressive { "True" } else { "False" };
        format!(
            "JpegInfo(width={}, height={}, progressive={progressive}, color_space='{}')",
            base.width, base.height, jpeg.color_space
        )
    }
}

fn info_to_py(py: Python<'_>, info: anyformat_image::ImageInfo) -> PyResult<Py<PyAny>> {
    let base = ImageInfo {
        format: info.format.as_str(),
        mime_type: info.format.mime_type(),
        width: info.width,
        height: info.height,
        has_alpha: info.has_alpha,
        frame_count: info.frame_count,
        orientation: info.orientation,
        has_icc_profile: info.has_icc_profile,
    };
    match info.details {
        FormatDetails::Png(png) => {
            let initializer = PyClassInitializer::from(base).add_subclass(PngInfo {
                bit_depth: png.bit_depth,
                color_type: png.color_type.as_str(),
                interlaced: png.interlaced,
                gamma: png.gamma,
            });
            Ok(Py::new(py, initializer)?.into_any())
        }
        FormatDetails::Jpeg(jpeg) => {
            let initializer = PyClassInitializer::from(base).add_subclass(JpegInfo {
                progressive: jpeg.progressive,
                color_space: jpeg.color_space.as_str(),
            });
            Ok(Py::new(py, initializer)?.into_any())
        }
        _ => Ok(Py::new(py, base)?.into_any()),
    }
}

/// A decoded image and the metadata of its file.
#[pyclass(frozen, extends = RawImage, module = "anyformat_image")]
struct DecodedImage {
    info: Py<PyAny>,
}

#[pymethods]
impl DecodedImage {
    /// The metadata of the file.
    #[getter]
    fn info(&self, py: Python<'_>) -> Py<PyAny> {
        self.info.clone_ref(py)
    }

    fn __repr__(slf: &Bound<'_, Self>) -> String {
        let base = slf.as_super().get();
        format!(
            "DecodedImage(width={}, height={}, pixel_format='{}')",
            base.width,
            base.height,
            base.pixel_format.as_str()
        )
    }
}

/// Decode options for PNG files.
#[pyclass(frozen, get_all, module = "anyformat_image")]
struct PngDecodeOptions {
    /// True: reject a bad CRC in IHDR, PLTE, or IDAT, and ignore an ancillary
    /// chunk with a bad CRC. False: use every chunk without a CRC check.
    check_crc: bool,
}

#[pymethods]
impl PngDecodeOptions {
    #[new]
    #[pyo3(text_signature = "(*, check_crc=True)")]
    #[pyo3(signature = (*, check_crc = None))]
    fn new(check_crc: Option<bool>) -> Self {
        Self {
            check_crc: check_crc.unwrap_or(true),
        }
    }

    fn __repr__(&self) -> String {
        let check_crc = if self.check_crc { "True" } else { "False" };
        format!("PngDecodeOptions(check_crc={check_crc})")
    }
}

fn decode_options(
    formats: Option<&Bound<'_, PyAny>>,
    max_pixels: Option<&Bound<'_, PyAny>>,
    orientation: Option<&str>,
    pixel_format: Option<&str>,
    png: Option<CorePngDecodeOptions>,
) -> PyResult<anyformat_image::DecodeOptions> {
    let mut options = anyformat_image::DecodeOptions::default();
    options.formats = parse_formats(formats)?;
    if let Some(max_pixels) = max_pixels {
        options.max_pixels = positive_int("max_pixels", max_pixels, u64::MAX)?;
    }
    if let Some(orientation) = orientation {
        options.orientation = parse_name(
            "orientation",
            orientation,
            Orientation::ALL,
            Orientation::as_str,
        )?;
    }
    if let Some(pixel_format) = pixel_format {
        options.pixel_format = parse_name(
            "pixel_format",
            pixel_format,
            PixelFormat::ALL,
            PixelFormat::as_str,
        )?;
    }
    if let Some(png) = png {
        options.png = png;
    }
    Ok(options)
}

/// Extracts a `png` argument: `PngDecodeOptions` or None. The wrappers call
/// this one function through `from_py_with`, so that the module has one copy
/// of the type check. The error is the error of a `PyRef` argument.
#[inline(never)]
fn png_decode_arg(value: &Bound<'_, PyAny>) -> PyResult<Option<CorePngDecodeOptions>> {
    if value.is_none() {
        return Ok(None);
    }
    let mut options = CorePngDecodeOptions::default();
    options.check_crc = value.cast::<PngDecodeOptions>()?.get().check_crc;
    Ok(Some(options))
}

/// Options of `decode`, for `compare_images`.
#[pyclass(frozen, module = "anyformat_image")]
struct DecodeOptions {
    options: anyformat_image::DecodeOptions,
}

#[pymethods]
impl DecodeOptions {
    #[new]
    #[pyo3(
        text_signature = "(*, formats=None, max_pixels=268435456, orientation='apply', pixel_format='rgba8', png=None)"
    )]
    #[pyo3(signature = (
        *,
        formats = None,
        max_pixels = None,
        orientation = None,
        pixel_format = None,
        png = None,
    ))]
    fn new(
        formats: Option<&Bound<'_, PyAny>>,
        max_pixels: Option<&Bound<'_, PyAny>>,
        orientation: Option<&str>,
        pixel_format: Option<&str>,
        #[pyo3(from_py_with = png_decode_arg)] png: Option<CorePngDecodeOptions>,
    ) -> PyResult<Self> {
        let options = decode_options(formats, max_pixels, orientation, pixel_format, png)?;
        Ok(Self { options })
    }

    /// The formats to accept, or None for every format that has a decoder.
    #[getter]
    fn formats<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyList>>> {
        self.options
            .formats
            .as_deref()
            .map(|formats| format_names(py, formats))
            .transpose()
    }

    /// The maximum value of `width * height`.
    #[getter]
    fn max_pixels(&self) -> u64 {
        self.options.max_pixels
    }

    /// "apply" or "ignore".
    #[getter]
    fn orientation(&self) -> &'static str {
        self.options.orientation.as_str()
    }

    /// The pixel format of the result.
    #[getter]
    fn pixel_format(&self) -> &'static str {
        self.options.pixel_format.as_str()
    }

    /// The options for PNG files.
    #[getter]
    fn png(&self) -> PngDecodeOptions {
        PngDecodeOptions {
            check_crc: self.options.png.check_crc,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "DecodeOptions(formats={}, max_pixels={}, orientation='{}', pixel_format='{}', png={})",
            self.formats_repr(),
            self.options.max_pixels,
            self.options.orientation.as_str(),
            self.options.pixel_format.as_str(),
            self.png().__repr__()
        )
    }
}

impl DecodeOptions {
    /// Returns the `formats` part of the `repr`, for example
    /// `['png', 'jpeg']`.
    fn formats_repr(&self) -> String {
        let Some(formats) = &self.options.formats else {
            return "None".to_owned();
        };
        let mut text = String::from("[");
        for (index, format) in formats.iter().enumerate() {
            if index > 0 {
                text.push_str(", ");
            }
            text.push('\'');
            text.push_str(format.as_str());
            text.push('\'');
        }
        text.push(']');
        text
    }
}

/// Extracts a `decode` argument: the options of a `DecodeOptions`, or the
/// default options for None. The wrappers call this one function through
/// `from_py_with`, so that the module has one copy of the type check. The
/// error is the error of a `PyRef` argument.
#[inline(never)]
fn decode_arg(value: &Bound<'_, PyAny>) -> PyResult<anyformat_image::DecodeOptions> {
    if value.is_none() {
        return Ok(anyformat_image::DecodeOptions::default());
    }
    Ok(value.cast::<DecodeOptions>()?.get().options.clone())
}

/// Encode options for PNG files.
#[pyclass(frozen, module = "anyformat_image")]
struct PngEncodeOptions {
    options: CorePngEncodeOptions,
}

#[pymethods]
impl PngEncodeOptions {
    #[new]
    #[pyo3(
        text_signature = "(*, color_type='rgba', compression='balanced', filter=None, background=None)"
    )]
    #[pyo3(signature = (*, color_type = None, compression = None, filter = None, background = None))]
    fn new(
        color_type: Option<&str>,
        compression: Option<&str>,
        filter: Option<&str>,
        background: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let mut options = CorePngEncodeOptions::default();
        if let Some(color_type) = color_type {
            options.color_type = parse_name(
                "color_type",
                color_type,
                PngEncodeColorType::ALL,
                PngEncodeColorType::as_str,
            )?;
        }
        if let Some(compression) = compression {
            options.compression = parse_name(
                "compression",
                compression,
                PngCompression::ALL,
                PngCompression::as_str,
            )?;
        }
        options.filter = filter
            .map(|filter| parse_name("filter", filter, PngFilter::ALL, PngFilter::as_str))
            .transpose()?;
        options.background = parse_color("background", background)?;
        Ok(Self { options })
    }

    /// The output format, "png".
    #[getter]
    fn format(&self) -> &'static str {
        "png"
    }

    /// The color type of the file.
    #[getter]
    fn color_type(&self) -> &'static str {
        self.options.color_type.as_str()
    }

    /// The compression level.
    #[getter]
    fn compression(&self) -> &'static str {
        self.options.compression.as_str()
    }

    /// The scanline filter, or None for the filter that suits the compression level.
    #[getter]
    fn filter(&self) -> Option<&'static str> {
        self.options.filter.map(PngFilter::as_str)
    }

    /// The background color for an output without alpha, or None for white.
    #[getter]
    fn background(&self) -> Option<(u8, u8, u8)> {
        self.options.background.map(|[r, g, b]| (r, g, b))
    }

    fn __repr__(&self) -> String {
        format!(
            "PngEncodeOptions(color_type='{}', compression='{}', filter={}, background={})",
            self.options.color_type.as_str(),
            self.options.compression.as_str(),
            self.options.filter.map_or_else(
                || "None".to_owned(),
                |filter| format!("'{}'", filter.as_str())
            ),
            self.options
                .background
                .map_or_else(|| "None".to_owned(), |[r, g, b]| format!("({r}, {g}, {b})"))
        )
    }
}

/// Encode options for JPEG files.
#[pyclass(frozen, module = "anyformat_image")]
struct JpegEncodeOptions {
    options: CoreJpegEncodeOptions,
}

#[pymethods]
impl JpegEncodeOptions {
    #[new]
    #[pyo3(
        text_signature = "(*, quality=80, progressive=False, chroma_subsampling='4:2:0', color_type='rgb', background=None)"
    )]
    #[pyo3(signature = (
        *,
        quality = None,
        progressive = None,
        chroma_subsampling = None,
        color_type = None,
        background = None,
    ))]
    fn new(
        quality: Option<&Bound<'_, PyAny>>,
        progressive: Option<bool>,
        chroma_subsampling: Option<&str>,
        color_type: Option<&str>,
        background: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        let mut options = CoreJpegEncodeOptions::default();
        if let Some(quality) = quality {
            // The value is from 1 to 100, so it fits in u8.
            options.quality = positive_int("quality", quality, 100)? as u8;
        }
        if let Some(progressive) = progressive {
            options.progressive = progressive;
        }
        if let Some(chroma_subsampling) = chroma_subsampling {
            options.chroma_subsampling = parse_name(
                "chroma_subsampling",
                chroma_subsampling,
                JpegChromaSubsampling::ALL,
                JpegChromaSubsampling::as_str,
            )?;
        }
        if let Some(color_type) = color_type {
            options.color_type = parse_name(
                "color_type",
                color_type,
                JpegEncodeColorType::ALL,
                JpegEncodeColorType::as_str,
            )?;
        }
        options.background = parse_color("background", background)?;
        Ok(Self { options })
    }

    /// The output format, "jpeg".
    #[getter]
    fn format(&self) -> &'static str {
        "jpeg"
    }

    /// The quality from 1 to 100.
    #[getter]
    fn quality(&self) -> u8 {
        self.options.quality
    }

    /// The file uses progressive coding.
    #[getter]
    fn progressive(&self) -> bool {
        self.options.progressive
    }

    /// The chroma subsampling.
    #[getter]
    fn chroma_subsampling(&self) -> &'static str {
        self.options.chroma_subsampling.as_str()
    }

    /// The color type of the file.
    #[getter]
    fn color_type(&self) -> &'static str {
        self.options.color_type.as_str()
    }

    /// The background color that replaces the alpha channel, or None for white.
    #[getter]
    fn background(&self) -> Option<(u8, u8, u8)> {
        self.options.background.map(|[r, g, b]| (r, g, b))
    }

    fn __repr__(&self) -> String {
        format!(
            "JpegEncodeOptions(quality={}, progressive={}, chroma_subsampling='{}', color_type='{}', background={})",
            self.options.quality,
            if self.options.progressive {
                "True"
            } else {
                "False"
            },
            self.options.chroma_subsampling.as_str(),
            self.options.color_type.as_str(),
            self.options
                .background
                .map_or_else(|| "None".to_owned(), |[r, g, b]| format!("({r}, {g}, {b})"))
        )
    }
}

fn encode_options(options: &Bound<'_, PyAny>) -> PyResult<anyformat_image::EncodeOptions> {
    if let Ok(png) = options.cast::<PngEncodeOptions>() {
        return Ok(anyformat_image::EncodeOptions::Png(
            png.get().options.clone(),
        ));
    }
    if let Ok(jpeg) = options.cast::<JpegEncodeOptions>() {
        return Ok(anyformat_image::EncodeOptions::Jpeg(
            jpeg.get().options.clone(),
        ));
    }
    Err(PyTypeError::new_err(
        "options must be encode options, for example PngEncodeOptions() or JpegEncodeOptions()",
    ))
}

/// A rectangle in pixels.
#[pyclass(frozen, eq, get_all, module = "anyformat_image")]
#[derive(PartialEq, Eq)]
struct Rect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl From<anyformat_image::Rect> for Rect {
    fn from(rect: anyformat_image::Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

impl Rect {
    fn to_core(&self) -> anyformat_image::Rect {
        anyformat_image::Rect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

#[pymethods]
impl Rect {
    #[new]
    #[pyo3(text_signature = "(x, y, width, height)")]
    fn new(
        x: &Bound<'_, PyAny>,
        y: &Bound<'_, PyAny>,
        width: &Bound<'_, PyAny>,
        height: &Bound<'_, PyAny>,
    ) -> PyResult<Self> {
        let max = anyformat_image::MAX_DIMENSION;
        Ok(Self {
            x: int_in_range("x", x, 0, max)?,
            y: int_in_range("y", y, 0, max)?,
            width: int_in_range("width", width, 0, max)?,
            height: int_in_range("height", height, 0, max)?,
        })
    }

    fn __hash__(&self) -> u64 {
        hash_fields(&[self.x, self.y, self.width, self.height], &[])
    }

    fn __repr__(&self) -> String {
        format!(
            "Rect(x={}, y={}, width={}, height={})",
            self.x, self.y, self.width, self.height
        )
    }
}

/// The result of `compare_images`.
#[pyclass(frozen, get_all, module = "anyformat_image")]
struct CompareResult {
    /// The width of the images.
    width: u32,
    /// The height of the images.
    height: u32,
    /// The number of different pixels.
    diff_pixels: u64,
    /// The number of different pixels that the comparison ignored as anti-aliasing.
    antialiased_pixels: u64,
    /// The largest number of different pixels in any window, or None.
    window_diff_pixels: Option<u64>,
    /// The smallest rectangle that contains all different pixels, or None.
    diff_bounds: Option<Py<Rect>>,
    /// The diff image when `diff` is "raw", otherwise None.
    diff_image: Option<Py<RawImage>>,
    /// The encoded diff image when `diff` is encode options, otherwise None.
    diff_encoded: Option<Py<PyBytes>>,
    /// The decoded pixels of input a when `decoded` is True and input a is an encoded file, otherwise None.
    decoded_a: Option<Py<RawImage>>,
    /// The decoded pixels of input b when `decoded` is True and input b is an encoded file, otherwise None.
    decoded_b: Option<Py<RawImage>>,
}

#[pymethods]
impl CompareResult {
    fn __repr__(&self) -> String {
        format!(
            "CompareResult(width={}, height={}, diff_pixels={})",
            self.width, self.height, self.diff_pixels
        )
    }
}

impl CompareResult {
    fn from_core(py: Python<'_>, output: CompareImagesResult) -> PyResult<Self> {
        let diff_image = output
            .diff_image
            .map(|image| raw_image_py(py, image))
            .transpose()?;
        let diff_encoded = output
            .diff_encoded
            .map(|data| PyBytes::new(py, &data).unbind());
        Self::new(
            py,
            output.result,
            diff_image,
            diff_encoded,
            output.decoded_a,
            output.decoded_b,
        )
    }

    fn new(
        py: Python<'_>,
        result: anyformat_image::compare::CompareResult,
        diff_image: Option<Py<RawImage>>,
        diff_encoded: Option<Py<PyBytes>>,
        decoded_a: Option<anyformat_image::RawImage>,
        decoded_b: Option<anyformat_image::RawImage>,
    ) -> PyResult<Self> {
        let mut output = Self {
            width: result.width,
            height: result.height,
            diff_pixels: result.diff_pixels,
            antialiased_pixels: result.antialiased_pixels,
            window_diff_pixels: result.window_diff_pixels,
            diff_bounds: None,
            diff_image,
            diff_encoded,
            decoded_a: None,
            decoded_b: None,
        };
        // An error drops `output` with the objects that it has. One drop of
        // the struct makes the module smaller than a drop of each object.
        if let Some(rect) = result.diff_bounds {
            output.diff_bounds = Some(Py::new(py, Rect::from(rect))?);
        }
        // Each image is dropped after its copy, so that the peak memory has
        // only one more image.
        if let Some(image) = decoded_a {
            output.decoded_a = Some(raw_image_py(py, image)?);
        }
        if let Some(image) = decoded_b {
            output.decoded_b = Some(raw_image_py(py, image)?);
        }
        Ok(output)
    }
}

/// The result of `ssim`.
#[pyclass(frozen, get_all, module = "anyformat_image")]
struct SsimResult {
    /// The mean SSIM, from -1 to 1. Images with identical luma give 1.
    ssim: f64,
    /// The SSIM map when `map` is True, otherwise None.
    map: Option<Py<RawImage>>,
}

#[pymethods]
impl SsimResult {
    fn __repr__(&self) -> String {
        // Debug formats a float as Python does, for example `1.0`.
        format!("SsimResult(ssim={:?})", self.ssim)
    }
}

// ---------------------------------------------------------------------------
// Functions
// ---------------------------------------------------------------------------

/// Parses the header and the metadata of an encoded image. Does not
/// decompress the pixel data.
#[pyfunction]
#[pyo3(signature = (data, *, formats = None))]
fn read_image_info(
    py: Python<'_>,
    data: &Bound<'_, PyAny>,
    formats: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let mut options = anyformat_image::ReadInfoOptions::default();
    options.formats = parse_formats(formats)?;
    let data = bytes_of(data)?;
    let bytes = data.as_bytes();
    let info = py
        .detach(|| anyformat_image::read_info(bytes, &options))
        .map_err(|error| to_py_err(py, error))?;
    info_to_py(py, info)
}

/// Parses the header and the metadata of the image in the file at `path`.
/// Reads only the byte ranges that it needs. For PNG, it stops at the first
/// `IDAT` chunk. For JPEG, it stops at the end of the first `SOS` header.
#[pyfunction]
#[pyo3(signature = (path, *, formats = None))]
fn read_image_info_file(
    py: Python<'_>,
    path: &Bound<'_, PyAny>,
    formats: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let mut options = anyformat_image::ReadInfoOptions::default();
    options.formats = parse_formats(formats)?;
    let file: PathBuf = path.extract()?;
    let info = py
        .detach(|| anyformat_image::read_info_file(&file, &options))
        .map_err(|error| io_error(error, path))?
        .map_err(|error| to_py_err(py, error))?;
    info_to_py(py, info)
}

/// Decodes an encoded image. Detects the format with `detect`.
#[pyfunction]
#[pyo3(
    text_signature = "(data, *, formats=None, max_pixels=268435456, orientation='apply', pixel_format='rgba8', png=None)"
)]
#[pyo3(signature = (
    data,
    *,
    formats = None,
    max_pixels = None,
    orientation = None,
    pixel_format = None,
    png = None,
))]
fn decode(
    py: Python<'_>,
    data: &Bound<'_, PyAny>,
    formats: Option<&Bound<'_, PyAny>>,
    max_pixels: Option<&Bound<'_, PyAny>>,
    orientation: Option<&str>,
    pixel_format: Option<&str>,
    #[pyo3(from_py_with = png_decode_arg)] png: Option<CorePngDecodeOptions>,
) -> PyResult<Py<DecodedImage>> {
    let options = decode_options(formats, max_pixels, orientation, pixel_format, png)?;
    let data = bytes_of(data)?;
    let bytes = data.as_bytes();
    let decoded = py
        .detach(|| anyformat_image::decode(bytes, &options))
        .map_err(|error| to_py_err(py, error))?;
    decoded_to_py(py, decoded)
}

/// Makes the `DecodedImage` object of the result of `decode` or
/// `decode_file`.
#[inline(never)]
fn decoded_to_py(
    py: Python<'_>,
    decoded: anyformat_image::DecodedImage,
) -> PyResult<Py<DecodedImage>> {
    let info = info_to_py(py, decoded.info)?;
    let initializer = PyClassInitializer::from(RawImage::from_core(py, decoded.image))
        .add_subclass(DecodedImage { info });
    Py::new(py, initializer)
}

/// Decodes the image in the file at `path`. Reads the whole file only when
/// the format has a decoder and is in `formats`.
#[pyfunction]
#[pyo3(
    text_signature = "(path, *, formats=None, max_pixels=268435456, orientation='apply', pixel_format='rgba8', png=None)"
)]
#[pyo3(signature = (
    path,
    *,
    formats = None,
    max_pixels = None,
    orientation = None,
    pixel_format = None,
    png = None,
))]
fn decode_file(
    py: Python<'_>,
    path: &Bound<'_, PyAny>,
    formats: Option<&Bound<'_, PyAny>>,
    max_pixels: Option<&Bound<'_, PyAny>>,
    orientation: Option<&str>,
    pixel_format: Option<&str>,
    #[pyo3(from_py_with = png_decode_arg)] png: Option<CorePngDecodeOptions>,
) -> PyResult<Py<DecodedImage>> {
    let options = decode_options(formats, max_pixels, orientation, pixel_format, png)?;
    let file: PathBuf = path.extract()?;
    let decoded = py
        .detach(|| anyformat_image::decode_file(&file, &options))
        .map_err(|error| io_error(error, path))?
        .map_err(|error| to_py_err(py, error))?;
    decoded_to_py(py, decoded)
}

/// Encodes a raw image in the format that `options` selects.
#[pyfunction]
fn encode(
    py: Python<'_>,
    image: PyRef<'_, RawImage>,
    options: &Bound<'_, PyAny>,
) -> PyResult<Py<PyBytes>> {
    let options = encode_options(options)?;
    let data = image.data.bind(py);
    let raw = image.image(data.as_bytes());
    let encoded = py
        .detach(|| anyformat_image::encode(raw, &options))
        .map_err(|error| to_py_err(py, error))?;
    Ok(PyBytes::new(py, &encoded).unbind())
}

/// An input of `compare_images` with its bytes.
enum Input<'py> {
    Raw(PyRef<'py, RawImage>, Bound<'py, PyBytes>),
    Encoded(Bound<'py, PyBytes>),
}

impl<'py> Input<'py> {
    fn new(value: &Bound<'py, PyAny>) -> PyResult<Self> {
        if let Ok(image) = value.cast::<RawImage>() {
            let image = image.borrow();
            let data = image.data.bind(value.py()).clone();
            return Ok(Self::Raw(image, data));
        }
        Ok(Self::Encoded(bytes_of(value)?))
    }

    fn core(&self) -> ImageInput<'_> {
        match self {
            Self::Raw(image, data) => ImageInput::Raw(image.image(data.as_bytes())),
            Self::Encoded(data) => ImageInput::Encoded(data.as_bytes()),
        }
    }
}

/// Compares two images pixel by pixel with the algorithm of pixelmatch.
///
/// Each input is a `RawImage` or an encoded file.
#[pyfunction]
#[pyo3(
    text_signature = "(a, b, *, algorithm='pixelmatch8', threshold=0.1, include_aa=False, alpha=0.1, aa_color=(255, 255, 0), diff_color=(255, 0, 0), diff_color_alt=None, diff_mask=False, checkerboard=True, window_size=None, ignore_mask=None, decode=None, diff=None, decoded=False)"
)]
#[pyo3(signature = (
    a,
    b,
    *,
    algorithm = None,
    threshold = None,
    include_aa = None,
    alpha = None,
    aa_color = None,
    diff_color = None,
    diff_color_alt = None,
    diff_mask = None,
    checkerboard = None,
    window_size = None,
    ignore_mask = None,
    decode = Default::default(),
    diff = None,
    decoded = None,
))]
#[allow(clippy::too_many_arguments)]
fn compare_images(
    py: Python<'_>,
    a: &Bound<'_, PyAny>,
    b: &Bound<'_, PyAny>,
    algorithm: Option<&str>,
    threshold: Option<&Bound<'_, PyAny>>,
    include_aa: Option<bool>,
    alpha: Option<&Bound<'_, PyAny>>,
    aa_color: Option<&Bound<'_, PyAny>>,
    diff_color: Option<&Bound<'_, PyAny>>,
    diff_color_alt: Option<&Bound<'_, PyAny>>,
    diff_mask: Option<bool>,
    checkerboard: Option<bool>,
    window_size: Option<&Bound<'_, PyAny>>,
    ignore_mask: Option<&Bound<'_, PyAny>>,
    #[pyo3(from_py_with = decode_arg)] decode: anyformat_image::DecodeOptions,
    diff: Option<&Bound<'_, PyAny>>,
    decoded: Option<bool>,
) -> PyResult<CompareResult> {
    let window_size = window_size
        .map(|size| {
            // The value is from 1 to `u32::MAX`, so it fits in u32.
            positive_int("window_size", size, u64::from(u32::MAX)).map(|size| size as u32)
        })
        .transpose()?;
    let ignore_mask = ignore_mask.map(bytes_of).transpose()?;
    let diff = match diff {
        None => DiffOutput::None,
        Some(value) if value.is_instance_of::<PyString>() => {
            let name: String = value.extract()?;
            if name != "raw" {
                return Err(value_error(format!(
                    "diff must be 'raw', encode options, or None, not '{name}'"
                )));
            }
            DiffOutput::Raw
        }
        Some(value) => DiffOutput::Encoded(encode_options(value)?),
    };
    let a = Input::new(a)?;
    let b = Input::new(b)?;

    let mut compare = anyformat_image::compare::CompareOptions::default();
    if let Some(algorithm) = algorithm {
        compare.algorithm = parse_name("algorithm", algorithm, Algorithm::ALL, Algorithm::as_str)?;
    }
    if let Some(threshold) = threshold {
        compare.threshold = fraction("threshold", threshold)?;
    }
    if let Some(include_aa) = include_aa {
        compare.include_aa = include_aa;
    }
    if let Some(alpha) = alpha {
        compare.alpha = fraction("alpha", alpha)?;
    }
    if let Some(color) = parse_color("aa_color", aa_color)? {
        compare.aa_color = color;
    }
    if let Some(color) = parse_color("diff_color", diff_color)? {
        compare.diff_color = color;
    }
    compare.diff_color_alt = parse_color("diff_color_alt", diff_color_alt)?;
    if let Some(diff_mask) = diff_mask {
        compare.diff_mask = diff_mask;
    }
    if let Some(checkerboard) = checkerboard {
        compare.checkerboard = checkerboard;
    }
    compare.window_size = window_size;
    compare.ignore_mask = ignore_mask.as_ref().map(|mask| mask.as_bytes());
    let mut options = CompareImagesOptions::default();
    options.compare = compare;
    options.decode = decode;
    options.diff = diff;
    options.decoded = decoded.unwrap_or(false);

    let (a, b) = (a.core(), b.core());
    if let DiffOutput::Raw = options.diff {
        return compare_with_raw_diff(py, a, b, &options);
    }
    let output = py
        .detach(|| anyformat_image::compare::compare_images(a, b, &options))
        .map_err(|error| to_py_err(py, error))?;
    CompareResult::from_core(py, output)
}

/// `compare_images` with `diff="raw"`.
///
/// `compare_images` of the crate returns the diff image in a `Vec`, and a
/// copy to `bytes` would allocate and write a second buffer of the same
/// size. This function draws the diff image directly into the `bytes`
/// object of the result.
fn compare_with_raw_diff(
    py: Python<'_>,
    a: ImageInput<'_>,
    b: ImageInput<'_>,
    options: &CompareImagesOptions<'_>,
) -> PyResult<CompareResult> {
    let (a, b) = py
        .detach(|| ImageInput::load_pair(a, b, &options.decode))
        .map_err(|error| to_py_err(py, error))?;
    let (image_a, image_b) = (a.image(), b.image());
    let mut result = None;
    let data = PyBytes::new_with(py, image_a.data().len(), |output| {
        let compared = py.detach(|| {
            anyformat_image::compare::compare(image_a, image_b, Some(output), &options.compare)
        });
        result = Some(compared.map_err(|error| to_py_err(py, error))?);
        Ok(())
    })?;
    let result = result.expect("set when new_with succeeds");
    let diff_image = Py::new(
        py,
        RawImage {
            width: image_a.width(),
            height: image_a.height(),
            pixel_format: PixelFormat::Rgba8,
            data: data.unbind(),
        },
    )?;
    let decoded = |image: LoadedImage<'_>| match image {
        LoadedImage::Owned(image) if options.decoded => Some(image),
        _ => None,
    };
    CompareResult::new(py, result, Some(diff_image), None, decoded(a), decoded(b))
}

/// Calculates the structural similarity (SSIM) of two images.
///
/// Each input is a `RawImage` or an encoded file. The images must have the
/// same size, and each side must be 11 pixels or more.
#[pyfunction]
#[pyo3(text_signature = "(a, b, *, map=False, decode=None)")]
#[pyo3(signature = (a, b, *, map = None, decode = Default::default()))]
fn ssim(
    py: Python<'_>,
    a: &Bound<'_, PyAny>,
    b: &Bound<'_, PyAny>,
    map: Option<bool>,
    #[pyo3(from_py_with = decode_arg)] decode: anyformat_image::DecodeOptions,
) -> PyResult<SsimResult> {
    let a = Input::new(a)?;
    let b = Input::new(b)?;
    let mut options = anyformat_image::ssim::SsimOptions::default();
    options.map = map.unwrap_or(false);
    options.decode = decode;

    let (a, b) = (a.core(), b.core());
    let result = py
        .detach(|| anyformat_image::ssim::ssim_images(a, b, &options))
        .map_err(|error| to_py_err(py, error))?;
    Ok(SsimResult {
        ssim: result.ssim,
        map: result
            .map
            .map(|image| raw_image_py(py, image))
            .transpose()?,
    })
}

/// Extracts `output`: "raw", encode options, or None for "raw".
fn image_output(value: Option<&Bound<'_, PyAny>>) -> PyResult<ImageOutput> {
    match value {
        None => Ok(ImageOutput::Raw),
        Some(value) if value.is_instance_of::<PyString>() => {
            let name: String = value.extract()?;
            if name != "raw" {
                return Err(value_error(format!(
                    "output must be 'raw', encode options, or None, not '{name}'"
                )));
            }
            Ok(ImageOutput::Raw)
        }
        Some(value) => Ok(ImageOutput::Encoded(encode_options(value)?)),
    }
}

fn output_to_py(py: Python<'_>, output: OutputImage) -> PyResult<Py<PyAny>> {
    Ok(match output {
        OutputImage::Raw(image) => raw_image_py(py, image)?.into_any(),
        OutputImage::Encoded(data) => PyBytes::new(py, &data).into_any().unbind(),
    })
}

/// Loads the input, a `RawImage` or an encoded file, and calls `f` with its
/// pixels without the GIL. `f` takes `&mut dyn FnMut`, so that the module
/// has one copy of this function for all callers.
fn with_loaded(
    py: Python<'_>,
    image: &Bound<'_, PyAny>,
    decode: anyformat_image::DecodeOptions,
    f: &mut (dyn FnMut(anyformat_image::RawImageRef<'_>) -> Result<(), ImageError> + Send),
) -> PyResult<()> {
    let input = Input::new(image)?;
    let input = input.core();
    py.detach(|| {
        let loaded = input.load(&decode)?;
        f(loaded.image())
    })
    .map_err(|error| to_py_err(py, error))
}

/// Loads the input, applies `transform` without the GIL, and makes the output.
fn transform_image(
    py: Python<'_>,
    image: &Bound<'_, PyAny>,
    decode: anyformat_image::DecodeOptions,
    output: ImageOutput,
    transform: &(
         dyn Fn(anyformat_image::RawImageRef<'_>) -> Result<anyformat_image::RawImage, ImageError>
             + Sync
     ),
) -> PyResult<Py<PyAny>> {
    let mut result = None;
    with_loaded(py, image, decode, &mut |image| {
        result = Some(output.write(transform(image)?)?);
        Ok(())
    })?;
    match result {
        Some(result) => output_to_py(py, result),
        None => unreachable!("set when with_loaded succeeds"),
    }
}

/// Resizes an image that is a `RawImage` or an encoded file.
///
/// Set `width`, `height`, or both. When only one is set, the other keeps the
/// aspect ratio. An image that already has the target size gives a copy of
/// its pixels. Returns a `RawImage`, or `bytes` when `output` is encode
/// options.
#[pyfunction]
#[pyo3(
    text_signature = "(image, *, width=None, height=None, fit='fill', filter='box', decode=None, output='raw')"
)]
#[pyo3(signature = (
    image,
    *,
    width = None,
    height = None,
    fit = None,
    filter = None,
    decode = Default::default(),
    output = None,
))]
#[allow(clippy::too_many_arguments)]
fn resize(
    py: Python<'_>,
    image: &Bound<'_, PyAny>,
    width: Option<&Bound<'_, PyAny>>,
    height: Option<&Bound<'_, PyAny>>,
    fit: Option<&str>,
    filter: Option<&str>,
    #[pyo3(from_py_with = decode_arg)] decode: anyformat_image::DecodeOptions,
    output: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let max = anyformat_image::MAX_DIMENSION;
    let mut options = anyformat_image::ResizeOptions::new(
        width
            .map(|value| int_in_range("width", value, 1, max))
            .transpose()?,
        height
            .map(|value| int_in_range("height", value, 1, max))
            .transpose()?,
    );
    if let Some(fit) = fit {
        options.fit = parse_name("fit", fit, ResizeFit::ALL, ResizeFit::as_str)?;
    }
    if let Some(filter) = filter {
        options.filter = parse_name("filter", filter, ResizeFilter::ALL, ResizeFilter::as_str)?;
    }
    let output = image_output(output)?;
    transform_image(py, image, decode, output, &|image| {
        anyformat_image::resize(image, &options)
    })
}

/// Copies the pixels in `rect` to a new image. The input is a `RawImage` or
/// an encoded file.
///
/// `rect` must be inside the image, and its width and height must be 1 or
/// more. The result of `alpha_bounds` is a valid `rect`. Returns a
/// `RawImage`, or `bytes` when `output` is encode options.
#[pyfunction]
#[pyo3(text_signature = "(image, rect, *, decode=None, output='raw')")]
#[pyo3(signature = (image, rect, *, decode = Default::default(), output = None))]
fn crop(
    py: Python<'_>,
    image: &Bound<'_, PyAny>,
    rect: PyRef<'_, Rect>,
    #[pyo3(from_py_with = decode_arg)] decode: anyformat_image::DecodeOptions,
    output: Option<&Bound<'_, PyAny>>,
) -> PyResult<Py<PyAny>> {
    let rect = rect.to_core();
    let output = image_output(output)?;
    transform_image(py, image, decode, output, &|image| {
        anyformat_image::crop(image, rect)
    })
}

/// Returns the smallest rectangle that contains every pixel whose alpha is
/// `min_alpha` or more. Returns `None` when there is no such pixel.
///
/// The input is a `RawImage` or an encoded file.
#[pyfunction]
#[pyo3(text_signature = "(image, *, min_alpha=255, decode=None)")]
#[pyo3(signature = (image, *, min_alpha = None, decode = Default::default()))]
fn alpha_bounds(
    py: Python<'_>,
    image: &Bound<'_, PyAny>,
    min_alpha: Option<&Bound<'_, PyAny>>,
    #[pyo3(from_py_with = decode_arg)] decode: anyformat_image::DecodeOptions,
) -> PyResult<Option<Rect>> {
    let min_alpha = min_alpha
        .map(|value| int_in_range("min_alpha", value, 0, 255))
        .transpose()?
        .unwrap_or(255) as u8;
    let mut rect = None;
    with_loaded(py, image, decode, &mut |image| {
        rect = anyformat_image::alpha_bounds(image, min_alpha);
        Ok(())
    })?;
    Ok(rect.map(Rect::from))
}

// ---------------------------------------------------------------------------
// Perceptual hashes
// ---------------------------------------------------------------------------

/// Makes the options of one hash from the keyword arguments.
#[allow(clippy::too_many_arguments)]
fn hash_options(
    algorithm: &str,
    hash_size: Option<&Bound<'_, PyAny>>,
    high_freq_factor: Option<&Bound<'_, PyAny>>,
    image_scale: Option<&Bound<'_, PyAny>>,
    wavelet: Option<&str>,
    remove_max_haar_ll: Option<bool>,
    bin_bits: Option<&Bound<'_, PyAny>>,
) -> PyResult<HashOptions> {
    let algorithm = parse_name(
        "algorithm",
        algorithm,
        HashAlgorithm::ALL,
        HashAlgorithm::as_str,
    )?;
    let mut options = HashOptions::new(algorithm);
    options.hash_size = hash_size
        .map(|value| int_in_range("hash_size", value, 2, MAX_HASH_SIZE))
        .transpose()?;
    options.high_freq_factor = high_freq_factor
        .map(|value| int_in_range("high_freq_factor", value, 1, MAX_HASH_IMAGE_SIZE))
        .transpose()?;
    options.image_scale = image_scale
        .map(|value| int_in_range("image_scale", value, 1, MAX_HASH_IMAGE_SIZE))
        .transpose()?;
    options.wavelet = wavelet
        .map(|value| parse_name("wavelet", value, Wavelet::ALL, Wavelet::as_str))
        .transpose()?;
    options.remove_max_haar_ll = remove_max_haar_ll;
    options.bin_bits = bin_bits
        .map(|value| int_in_range("bin_bits", value, 1, MAX_BIN_BITS))
        .transpose()?;
    Ok(options)
}

/// The algorithm and the options of one hash of `hash_image`.
#[pyclass(frozen, module = "anyformat_image")]
struct HashSpec {
    options: HashOptions,
}

#[pymethods]
impl HashSpec {
    #[new]
    #[pyo3(
        text_signature = "(algorithm, *, hash_size=None, high_freq_factor=None, image_scale=None, wavelet=None, remove_max_haar_ll=None, bin_bits=None)"
    )]
    #[pyo3(signature = (
        algorithm,
        *,
        hash_size = None,
        high_freq_factor = None,
        image_scale = None,
        wavelet = None,
        remove_max_haar_ll = None,
        bin_bits = None,
    ))]
    fn new(
        algorithm: &str,
        hash_size: Option<&Bound<'_, PyAny>>,
        high_freq_factor: Option<&Bound<'_, PyAny>>,
        image_scale: Option<&Bound<'_, PyAny>>,
        wavelet: Option<&str>,
        remove_max_haar_ll: Option<bool>,
        bin_bits: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        Ok(Self {
            options: hash_options(
                algorithm,
                hash_size,
                high_freq_factor,
                image_scale,
                wavelet,
                remove_max_haar_ll,
                bin_bits,
            )?,
        })
    }

    /// The algorithm.
    #[getter]
    fn algorithm(&self) -> &'static str {
        self.options.algorithm.as_str()
    }

    /// The hash size, or `None` for the default.
    #[getter]
    fn hash_size(&self) -> Option<u32> {
        self.options.hash_size
    }

    /// The high-frequency factor, or `None` for the default.
    #[getter]
    fn high_freq_factor(&self) -> Option<u32> {
        self.options.high_freq_factor
    }

    /// The image scale, or `None` for the default.
    #[getter]
    fn image_scale(&self) -> Option<u32> {
        self.options.image_scale
    }

    /// The wavelet, or `None` for the default.
    #[getter]
    fn wavelet(&self) -> Option<&'static str> {
        self.options.wavelet.map(Wavelet::as_str)
    }

    /// Whether to remove the lowest Haar frequency, or `None` for the default.
    #[getter]
    fn remove_max_haar_ll(&self) -> Option<bool> {
        self.options.remove_max_haar_ll
    }

    /// The bits of each bin, or `None` for the default.
    #[getter]
    fn bin_bits(&self) -> Option<u32> {
        self.options.bin_bits
    }

    /// The arguments of the constructor, for `pickle` and `copy`.
    fn __getnewargs_ex__<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<((&'static str,), Bound<'py, PyDict>)> {
        let options = &self.options;
        let kwargs = PyDict::new(py);
        kwargs.set_item("hash_size", options.hash_size)?;
        kwargs.set_item("high_freq_factor", options.high_freq_factor)?;
        kwargs.set_item("image_scale", options.image_scale)?;
        kwargs.set_item("wavelet", options.wavelet.map(Wavelet::as_str))?;
        kwargs.set_item("remove_max_haar_ll", options.remove_max_haar_ll)?;
        kwargs.set_item("bin_bits", options.bin_bits)?;
        Ok(((options.algorithm.as_str(),), kwargs))
    }

    fn __repr__(&self) -> String {
        use std::fmt::Write;

        let options = &self.options;
        let mut text = format!("HashSpec('{}'", options.algorithm.as_str());
        // Writing to a `String` does not fail.
        let number = |text: &mut String, name: &str, value: Option<u32>| {
            if let Some(value) = value {
                let _ = write!(text, ", {name}={value}");
            }
        };
        number(&mut text, "hash_size", options.hash_size);
        number(&mut text, "high_freq_factor", options.high_freq_factor);
        number(&mut text, "image_scale", options.image_scale);
        if let Some(wavelet) = options.wavelet {
            let _ = write!(text, ", wavelet='{}'", wavelet.as_str());
        }
        if let Some(remove) = options.remove_max_haar_ll {
            let _ = write!(text, ", remove_max_haar_ll={}", py_bool(remove));
        }
        number(&mut text, "bin_bits", options.bin_bits);
        text.push(')');
        text
    }
}

/// A perceptual hash: a matrix of bits.
#[pyclass(frozen, module = "anyformat_image")]
struct ImageHash {
    hash: CoreImageHash,
}

/// A hash or a hash in hexadecimal form, as `hash_distance` takes it.
enum HashOperand {
    Hash(CoreImageHash),
    Hex(String),
}

impl HashOperand {
    fn new(name: &str, value: &Bound<'_, PyAny>) -> PyResult<Self> {
        if let Ok(hash) = value.cast::<ImageHash>() {
            return Ok(Self::Hash(hash.get().hash.clone()));
        }
        if let Ok(hex) = value.cast::<PyString>() {
            return Ok(Self::Hex(hex.to_str()?.to_owned()));
        }
        Err(type_error(format!(
            "{name} must be an ImageHash or a str, not {}",
            value.get_type().name()?
        )))
    }
}

/// Counts the bits that differ. Releases the GIL while it compares.
fn distance(py: Python<'_>, a: &HashOperand, b: &HashOperand) -> PyResult<u32> {
    let result = py.detach(|| match (a, b) {
        (HashOperand::Hash(a), HashOperand::Hash(b)) => a.distance(b),
        (HashOperand::Hash(a), HashOperand::Hex(b)) => a.distance_to_hex(b),
        (HashOperand::Hex(a), HashOperand::Hash(b)) => b.distance_to_hex(a),
        (HashOperand::Hex(a), HashOperand::Hex(b)) => anyformat_image::hash::hex_distance(a, b),
    });
    result.map_err(|error| to_py_err(py, error))
}

#[pymethods]
impl ImageHash {
    #[new]
    #[pyo3(text_signature = "(hex, *, rows=None, columns=None, algorithm=None)")]
    #[pyo3(signature = (hex, *, rows = None, columns = None, algorithm = None))]
    fn new(
        py: Python<'_>,
        hex: &str,
        rows: Option<&Bound<'_, PyAny>>,
        columns: Option<&Bound<'_, PyAny>>,
        algorithm: Option<&str>,
    ) -> PyResult<Self> {
        let rows = rows
            .map(|value| int_in_range("rows", value, 1, u32::MAX))
            .transpose()?;
        let columns = columns
            .map(|value| int_in_range("columns", value, 1, u32::MAX))
            .transpose()?;
        let algorithm = algorithm
            .map(|value| {
                parse_name(
                    "algorithm",
                    value,
                    HashAlgorithm::ALL,
                    HashAlgorithm::as_str,
                )
            })
            .transpose()?;
        let hash = CoreImageHash::from_hex(hex, rows, columns, algorithm)
            .map_err(|error| to_py_err(py, error))?;
        Ok(Self { hash })
    }

    /// The algorithm that made the hash, or `None` when it is unknown.
    #[getter]
    fn algorithm(&self) -> Option<&'static str> {
        self.hash.algorithm().map(HashAlgorithm::as_str)
    }

    /// The number of rows of the bit matrix.
    #[getter]
    fn rows(&self) -> u32 {
        self.hash.rows()
    }

    /// The number of columns of the bit matrix.
    #[getter]
    fn columns(&self) -> u32 {
        self.hash.columns()
    }

    /// The hexadecimal form, the same string as `str()` of an imagehash
    /// `ImageHash`.
    #[getter]
    fn hex(&self) -> &str {
        self.hash.hex()
    }

    /// Returns the number of bits that differ from `other`.
    fn distance(&self, py: Python<'_>, other: &Bound<'_, PyAny>) -> PyResult<u32> {
        let other = HashOperand::new("other", other)?;
        distance(py, &HashOperand::Hash(self.hash.clone()), &other)
    }

    fn __sub__(&self, py: Python<'_>, other: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
        if !other.is_instance_of::<ImageHash>() && !other.is_instance_of::<PyString>() {
            return Ok(py.NotImplemented());
        }
        Ok(self
            .distance(py, other)?
            .into_pyobject(py)?
            .into_any()
            .unbind())
    }

    fn __richcmp__(&self, other: &Bound<'_, PyAny>, op: CompareOp) -> Py<PyAny> {
        let py = other.py();
        let Ok(other) = other.cast::<ImageHash>() else {
            return py.NotImplemented();
        };
        let other = &other.get().hash;
        let equal = (self.hash.rows(), self.hash.columns(), self.hash.hex())
            == (other.rows(), other.columns(), other.hex());
        match op {
            CompareOp::Eq => PyBool::new(py, equal).to_owned().into_any().unbind(),
            CompareOp::Ne => PyBool::new(py, !equal).to_owned().into_any().unbind(),
            _ => py.NotImplemented(),
        }
    }

    fn __hash__(&self) -> u64 {
        hash_fields(&[self.hash.rows(), self.hash.columns()], &[self.hash.hex()])
    }

    fn __str__(&self) -> &str {
        self.hash.hex()
    }

    /// The arguments of the constructor, for `pickle` and `copy`.
    fn __getnewargs_ex__<'py>(&self, py: Python<'py>) -> PyResult<((String,), Bound<'py, PyDict>)> {
        let kwargs = PyDict::new(py);
        kwargs.set_item("rows", self.hash.rows())?;
        kwargs.set_item("columns", self.hash.columns())?;
        kwargs.set_item(
            "algorithm",
            self.hash.algorithm().map(HashAlgorithm::as_str),
        )?;
        Ok(((self.hash.hex().to_owned(),), kwargs))
    }

    fn __repr__(&self) -> String {
        let algorithm = match self.hash.algorithm() {
            Some(algorithm) => format!("'{}'", algorithm.as_str()),
            None => "None".to_owned(),
        };
        format!(
            "ImageHash('{}', rows={}, columns={}, algorithm={algorithm})",
            self.hash.hex(),
            self.hash.rows(),
            self.hash.columns()
        )
    }
}

/// Computes the perceptual hash of an image with the algorithm of
/// imagehash, or several hashes with `hashes`.
///
/// The input is a `RawImage` or an encoded file.
#[pyfunction]
#[pyo3(
    text_signature = "(image, *, algorithm=None, hash_size=None, high_freq_factor=None, image_scale=None, wavelet=None, remove_max_haar_ll=None, bin_bits=None, hashes=None, decode=None)"
)]
#[pyo3(signature = (
    image,
    *,
    algorithm = None,
    hash_size = None,
    high_freq_factor = None,
    image_scale = None,
    wavelet = None,
    remove_max_haar_ll = None,
    bin_bits = None,
    hashes = None,
    decode = Default::default(),
))]
#[allow(clippy::too_many_arguments)]
fn hash_image(
    py: Python<'_>,
    image: &Bound<'_, PyAny>,
    algorithm: Option<&str>,
    hash_size: Option<&Bound<'_, PyAny>>,
    high_freq_factor: Option<&Bound<'_, PyAny>>,
    image_scale: Option<&Bound<'_, PyAny>>,
    wavelet: Option<&str>,
    remove_max_haar_ll: Option<bool>,
    bin_bits: Option<&Bound<'_, PyAny>>,
    hashes: Option<&Bound<'_, PyAny>>,
    #[pyo3(from_py_with = decode_arg)] decode: anyformat_image::DecodeOptions,
) -> PyResult<Py<PyAny>> {
    let single_options = hash_size.is_some()
        || high_freq_factor.is_some()
        || image_scale.is_some()
        || wavelet.is_some()
        || remove_max_haar_ll.is_some()
        || bin_bits.is_some();
    let options = match (algorithm, hashes) {
        (Some(_), Some(_)) => {
            return Err(PyValueError::new_err("give algorithm or hashes, not both"));
        }
        (None, Some(_)) if single_options => {
            return Err(PyValueError::new_err(
                "with hashes, give the options of each hash in its HashSpec",
            ));
        }
        (None, None) => {
            return Err(PyValueError::new_err("give algorithm or hashes"));
        }
        (Some(algorithm), None) => vec![hash_options(
            algorithm,
            hash_size,
            high_freq_factor,
            image_scale,
            wavelet,
            remove_max_haar_ll,
            bin_bits,
        )?],
        (None, Some(hashes)) => {
            if hashes.is_instance_of::<PyString>() || hashes.is_instance_of::<HashSpec>() {
                return Err(PyTypeError::new_err(
                    "hashes must be a sequence of HashSpec",
                ));
            }
            let mut options = Vec::new();
            for item in hashes.try_iter()? {
                let item = item?;
                let spec = item.cast::<HashSpec>().map_err(|_| {
                    type_error(format!(
                        "each item of hashes must be a HashSpec, not {}",
                        item.get_type()
                            .name()
                            .map(|n| n.to_string())
                            .unwrap_or_default()
                    ))
                })?;
                options.push(spec.get().options.clone());
            }
            options
        }
    };
    for options in &options {
        options.check().map_err(|error| to_py_err(py, error))?;
    }
    let mut results = Vec::new();
    with_loaded(py, image, decode, &mut |image| {
        results = anyformat_image::hash::hash_image_many(image, &options)?;
        Ok(())
    })?;
    if hashes.is_none() {
        let hash = results.into_iter().next().expect("one hash");
        return Ok(Py::new(py, ImageHash { hash })?.into_any());
    }
    let list = PyList::empty(py);
    for hash in results {
        list.append(Py::new(py, ImageHash { hash })?)?;
    }
    Ok(list.into_any().unbind())
}

/// Returns the number of bits that differ between two hashes. Each hash is
/// an `ImageHash` or its hexadecimal form.
#[pyfunction]
fn hash_distance(py: Python<'_>, a: &Bound<'_, PyAny>, b: &Bound<'_, PyAny>) -> PyResult<u32> {
    let a = HashOperand::new("a", a)?;
    let b = HashOperand::new("b", b)?;
    distance(py, &a, &b)
}

pyo3::import_exception!(io, UnsupportedOperation);

/// Returns the `OSError` subclass for an I/O error of `kind`. The classes
/// are the classes of `impl From<io::Error> for PyErr` in PyO3. This
/// function does not make an exception, so the module does not need the
/// constructors of that implementation.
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
/// `open` does. For example, a missing file gives `FileNotFoundError`, and
/// the `filename` of the exception is `path`.
fn io_error(error: io::Error, path: &Bound<'_, PyAny>) -> PyErr {
    let py = path.py();
    let class = os_error_class(py, error.kind());
    let message = error.to_string();
    let result = match error.raw_os_error() {
        Some(code) => {
            let suffix = format!(" (os error {code})");
            let strerror = message.strip_suffix(&suffix).unwrap_or(&message);
            if cfg!(windows) {
                // Python finds `errno` from the Windows error code.
                class.call1((py.None(), strerror, path, code))
            } else {
                class.call1((code, strerror, path))
            }
        }
        None => class.call1((message, path)),
    };
    match result {
        Ok(value) => PyErr::from_value(value),
        Err(error) => error,
    }
}

/// Reads the leading bytes that `prefix_len` asks for from the binary file
/// object `f`, and seeks back to the position of `f` before the call.
/// `fallback` tells what to do when `f` is not seekable.
fn read_stream_prefix(
    f: &Bound<'_, PyAny>,
    prefix_len: impl Fn(&[u8]) -> usize,
    fallback: &str,
) -> PyResult<Vec<u8>> {
    if !f.call_method0("seekable")?.is_truthy()? {
        return Err(UnsupportedOperation::new_err(format!(
            "the file object is not seekable; {fallback}"
        )));
    }
    let position = f.call_method0("tell")?;
    let result = read_prefix(f, prefix_len);
    // Seek back also after an error of `read`.
    let seek = f.call_method1("seek", (position,));
    let data = result?;
    seek?;
    Ok(data)
}

fn read_prefix(f: &Bound<'_, PyAny>, prefix_len: impl Fn(&[u8]) -> usize) -> PyResult<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        let len = prefix_len(&data);
        if data.len() >= len {
            return Ok(data);
        }
        while data.len() < len {
            let chunk = f.call_method1("read", (len - data.len(),))?;
            if chunk.is_none() {
                return Err(PyBlockingIOError::new_err(
                    "the file object is in non-blocking mode and has no data",
                ));
            }
            let chunk = chunk.cast_into::<PyBytes>()?;
            if chunk.as_bytes().is_empty() {
                return Ok(data);
            }
            data.extend_from_slice(chunk.as_bytes());
        }
    }
}

#[pymodule(name = "_native")]
fn anyformat_image_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<DetectedFormat>()?;
    m.add_class::<FormatSupport>()?;
    m.add_class::<RawImage>()?;
    m.add_class::<ImageInfo>()?;
    m.add_class::<PngInfo>()?;
    m.add_class::<JpegInfo>()?;
    m.add_class::<DecodedImage>()?;
    m.add_class::<PngDecodeOptions>()?;
    m.add_class::<DecodeOptions>()?;
    m.add_class::<PngEncodeOptions>()?;
    m.add_class::<JpegEncodeOptions>()?;
    m.add_class::<Rect>()?;
    m.add_class::<CompareResult>()?;
    m.add_class::<SsimResult>()?;
    m.add_class::<HashSpec>()?;
    m.add_class::<ImageHash>()?;
    // Class defaults, so that the attributes exist on an exception that
    // code creates itself, for example in a test.
    for ((name, _, _), error_type) in ERROR_CLASSES.iter().zip(error_types(py)?) {
        let error_type = error_type.bind(py);
        m.add(*name, error_type)?;
        error_type.setattr("format", py.None())?;
        error_type.setattr("input", py.None())?;
    }

    let support = PyList::empty(py);
    for &format in ImageFormat::ALL {
        let operations = anyformat_image::format_support(format);
        let item = FormatSupport {
            format: format.as_str(),
            mime_type: format.mime_type(),
            read_info: operations.read_info,
            decode: operations.decode,
            encode: operations.encode,
        };
        support.append(Py::new(py, item)?)?;
    }
    m.add("FORMAT_SUPPORT", support.to_tuple())?;
    m.add("DEFAULT_MAX_PIXELS", anyformat_image::DEFAULT_MAX_PIXELS)?;

    m.add_function(wrap_pyfunction!(detect, m)?)?;
    m.add_function(wrap_pyfunction!(detect_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect_prefix_len, m)?)?;
    m.add_function(wrap_pyfunction!(detect_stream, m)?)?;
    m.add_function(wrap_pyfunction!(supported_formats, m)?)?;
    m.add_function(wrap_pyfunction!(read_image_info, m)?)?;
    m.add_function(wrap_pyfunction!(read_image_info_file, m)?)?;
    m.add_function(wrap_pyfunction!(decode, m)?)?;
    m.add_function(wrap_pyfunction!(decode_file, m)?)?;
    m.add_function(wrap_pyfunction!(encode, m)?)?;
    m.add_function(wrap_pyfunction!(compare_images, m)?)?;
    m.add_function(wrap_pyfunction!(ssim, m)?)?;
    m.add_function(wrap_pyfunction!(resize, m)?)?;
    m.add_function(wrap_pyfunction!(crop, m)?)?;
    m.add_function(wrap_pyfunction!(alpha_bounds, m)?)?;
    m.add_function(wrap_pyfunction!(hash_image, m)?)?;
    m.add_function(wrap_pyfunction!(hash_distance, m)?)?;
    Ok(())
}
