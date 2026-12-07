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
use pyo3::types::{PyBool, PyBytes, PyList, PyString, PyTuple, PyType};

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
fn python_message(mut message: String) -> String {
    for (node, python) in PYTHON_NAMES {
        if message.contains(node) {
            message = message.replace(node, python);
        }
    }
    message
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
            .and_then(|obj| obj.cast_into::<PyType>().map_err(PyErr::from))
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
            value.setattr("format", error.format().map(ImageFormat::as_str))?;
            value.setattr("input", error.input().map(CompareInput::as_str))?;
        }
        if !matches!(inner, ImageError::InvalidArgument { .. }) {
            let index = match error.index() {
                Some(index) => py_u64(py, index as u64)?,
                None => py.None(),
            };
            value.setattr("index", index)?;
        }
        if let ImageError::Quality { quality, min } = inner {
            value.setattr("quality", py_f64(py, *quality)?)?;
            value.setattr("quality_min", py_f64(py, *min)?)?;
        }
        if let ImageError::SizeMismatch { expected, actual } = inner {
            let expected_obj = py_tuple(
                py,
                &[py_u32(py, expected.width)?, py_u32(py, expected.height)?],
            )?;
            let actual_obj =
                py_tuple(py, &[py_u32(py, actual.width)?, py_u32(py, actual.height)?])?;
            value.setattr("expected", expected_obj)?;
            value.setattr("actual", actual_obj)?;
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
                        py_str(py, strerror)?,
                        path.clone().unbind(),
                        py_i32(py, code)?,
                    ]
                } else {
                    vec![
                        py_i32(py, code)?,
                        py_str(py, strerror)?,
                        path.clone().unbind(),
                    ]
                }
            }
            None => vec![py_str(py, &message)?, path.clone().unbind()],
        };
        let args = PyTuple::new(py, items)?;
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
    let data = py_bytes(py, image.data());
    py_tuple(
        py,
        &[
            py_u32(py, image.width())?,
            py_u32(py, image.height())?,
            data,
        ],
    )
}

#[inline(never)]
fn rect_to_py(py: Python<'_>, rect: anyfiles_image::Rect) -> PyResult<Py<PyAny>> {
    py_tuple(
        py,
        &[
            py_u32(py, rect.x)?,
            py_u32(py, rect.y)?,
            py_u32(py, rect.width)?,
            py_u32(py, rect.height)?,
        ],
    )
}

#[inline(never)]
fn detected_to_py(py: Python<'_>, format: Option<ImageFormat>) -> PyResult<Py<PyAny>> {
    match format {
        Some(format) => py_tuple(
            py,
            &[
                py_str(py, format.as_str())?,
                py_str(py, format.mime_type())?,
            ],
        ),
        None => Ok(py.None()),
    }
}

#[inline(never)]
fn info_to_py(py: Python<'_>, info: anyfiles_image::ImageInfo) -> PyResult<Py<PyAny>> {
    let details = match info.details {
        FormatDetails::Png(png) => {
            let gamma = match png.gamma {
                Some(g) => py_f64(py, g)?,
                None => py.None(),
            };
            py_tuple(
                py,
                &[
                    py_u32(py, 0)?,
                    py_u32(py, u32::from(png.bit_depth))?,
                    py_str(py, png.color_type.as_str())?,
                    py_bool(py, png.interlaced),
                    gamma,
                ],
            )?
        }
        FormatDetails::Jpeg(jpeg) => py_tuple(
            py,
            &[
                py_u32(py, 1)?,
                py_bool(py, jpeg.progressive),
                py_str(py, jpeg.color_space.as_str())?,
            ],
        )?,
        _ => py.None(),
    };
    py_tuple(
        py,
        &[
            py_str(py, info.format.as_str())?,
            py_str(py, info.format.mime_type())?,
            py_u32(py, info.width)?,
            py_u32(py, info.height)?,
            py_bool(py, info.has_alpha),
            py_u32(py, info.frame_count)?,
            py_u32(py, u32::from(info.orientation))?,
            py_bool(py, info.has_icc_profile),
            details,
        ],
    )
}

#[inline(never)]
fn decoded_to_py(py: Python<'_>, decoded: anyfiles_image::DecodedImage) -> PyResult<Py<PyAny>> {
    let data = py_bytes(py, decoded.image.data());
    let width = py_u32(py, decoded.image.width())?;
    let height = py_u32(py, decoded.image.height())?;
    let info = info_to_py(py, decoded.info)?;
    py_tuple(py, &[width, height, data, info])
}

#[inline(never)]
fn hash_to_py(py: Python<'_>, hash: &CoreImageHash) -> PyResult<Py<PyAny>> {
    py_tuple(
        py,
        &[
            py_opt_str(py, hash.algorithm().map(HashAlgorithm::as_str))?,
            py_u32(py, hash.rows())?,
            py_u32(py, hash.columns())?,
            py_str(py, hash.hex())?,
        ],
    )
}

#[inline(never)]
fn arg<'py>(args: &Bound<'py, PyTuple>, index: usize) -> PyResult<Bound<'py, PyAny>> {
    args.get_item(index)
}

#[inline(never)]
fn arg_u32(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<u32> {
    arg(args, index)?.extract()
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
    Ok(Some(val.extract()?))
}

#[inline(never)]
fn arg_bool(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<bool> {
    arg(args, index)?.extract()
}

#[inline(never)]
fn arg_opt_bool(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<bool>> {
    let val = arg(args, index)?;
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(val.extract()?))
}

#[inline(never)]
fn arg_f64(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<f64> {
    arg(args, index)?.extract()
}

#[inline(never)]
fn arg_opt_f64(args: &Bound<'_, PyTuple>, index: usize) -> PyResult<Option<f64>> {
    let val = arg(args, index)?;
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(val.extract()?))
}

#[inline(never)]
fn arg_bytes<'py>(args: &Bound<'py, PyTuple>, index: usize) -> PyResult<Bound<'py, PyBytes>> {
    Ok(arg(args, index)?.cast_into::<PyBytes>()?)
}

fn enum_at<T: Copy>(all: &[T], index: u32) -> PyResult<T> {
    all.get(index as usize)
        .copied()
        .ok_or_else(|| value_error("invalid option code"))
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
        out.push(enum_at(ImageFormat::ALL, item.extract::<u32>()?)?);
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
    if val.is_instance_of::<PyBool>() {
        return Ok(if val.extract::<bool>()? {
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
    py.detach(|| {
        let loaded = input.load(&decode)?;
        f(loaded.image())
    })
    .map_err(|error| to_py_err(py, error))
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
    let window_diff = match result.window_diff_pixels {
        Some(value) => py_u64(py, value)?,
        None => py.None(),
    };
    let diff_bounds = match result.diff_bounds {
        Some(rect) => rect_to_py(py, rect)?,
        None => py.None(),
    };
    let decoded_a = match decoded_a {
        Some(image) => raw_image_to_py(py, image)?,
        None => py.None(),
    };
    let decoded_b = match decoded_b {
        Some(image) => raw_image_to_py(py, image)?,
        None => py.None(),
    };
    py_tuple(
        py,
        &[
            py_u32(py, result.width)?,
            py_u32(py, result.height)?,
            py_u64(py, result.diff_pixels)?,
            py_u64(py, result.antialiased_pixels)?,
            window_diff,
            diff_bounds,
            diff_image.unwrap_or_else(|| py.None()),
            diff_encoded.unwrap_or_else(|| py.None()),
            decoded_a,
            decoded_b,
        ],
    )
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
        let diff_image = py_tuple(
            py,
            &[
                py_u32(py, image_a.width())?,
                py_u32(py, image_a.height())?,
                data.into_any().unbind(),
            ],
        )?;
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
            let file: PathBuf = path.extract()?;
            let format = py
                .detach(|| anyfiles::image::detect_file(&file))
                .map_err(|error| io_error(error, &path))?;
            detected_to_py(py, format)
        }
        OP_FORMAT_SUPPORT => {
            let mut items = Vec::with_capacity(ImageFormat::ALL.len());
            for &format in ImageFormat::ALL {
                let item = anyfiles_image::format_support(format);
                items.push(py_tuple(
                    py,
                    &[
                        py_str(py, format.as_str())?,
                        py_str(py, format.mime_type())?,
                        py_bool(py, item.read_info),
                        py_bool(py, item.decode),
                        py_bool(py, item.encode),
                    ],
                )?);
            }
            py_tuple(py, &items)
        }
        OP_READ_IMAGE_INFO => {
            let data = arg_bytes(args, 0)?;
            let mut options = anyfiles_image::ReadInfoOptions::default();
            options.formats = parse_formats(&arg(args, 1)?)?;
            let bytes = data.as_bytes();
            let info = py
                .detach(|| anyfiles_image::read_info(bytes, &options))
                .map_err(|error| to_py_err(py, error))?;
            info_to_py(py, info)
        }
        OP_READ_IMAGE_INFO_FILE => {
            let path = arg(args, 0)?;
            let mut options = anyfiles_image::ReadInfoOptions::default();
            options.formats = parse_formats(&arg(args, 1)?)?;
            let file: PathBuf = path.extract()?;
            let info = py
                .detach(|| anyfiles_image::read_info_file(&file, &options))
                .map_err(|error| io_error(error, &path))?
                .map_err(|error| to_py_err(py, error))?;
            info_to_py(py, info)
        }
        OP_DECODE => {
            let data = arg_bytes(args, 0)?;
            let options = decode_options_from(&arg(args, 1)?)?;
            let bytes = data.as_bytes();
            let decoded = py
                .detach(|| anyfiles_image::decode(bytes, &options))
                .map_err(|error| to_py_err(py, error))?;
            decoded_to_py(py, decoded)
        }
        OP_DECODE_FILE => {
            let path = arg(args, 0)?;
            let options = decode_options_from(&arg(args, 1)?)?;
            let file: PathBuf = path.extract()?;
            let decoded = py
                .detach(|| anyfiles_image::decode_file(&file, &options))
                .map_err(|error| io_error(error, &path))?
                .map_err(|error| to_py_err(py, error))?;
            decoded_to_py(py, decoded)
        }
        OP_ENCODE => {
            let raw_arg = arg(args, 0)?;
            let raw_tuple = raw_arg.cast::<PyTuple>()?;
            let width = arg_u32(raw_tuple, 0)?;
            let height = arg_u32(raw_tuple, 1)?;
            let data = arg_bytes(raw_tuple, 2)?;
            let options = encode_options_from(&arg(args, 1)?)?;
            let raw = raw_ref(width, height, data.as_bytes());
            let encoded = py
                .detach(|| anyfiles_image::encode(raw, &options))
                .map_err(|error| to_py_err(py, error))?;
            Ok(py_bytes(py, &encoded))
        }
        OP_COMPARE_IMAGES => compare_images_op(py, args),
        OP_SSIM => {
            let a = Input::from_py(&arg(args, 0)?)?;
            let b = Input::from_py(&arg(args, 1)?)?;
            let mut options = anyfiles_image::ssim::SsimOptions::default();
            options.map = arg_bool(args, 2)?;
            options.decode = decode_options_from(&arg(args, 3)?)?;
            let (a, b) = (a.core(), b.core());
            let result = py
                .detach(|| anyfiles_image::ssim::ssim_images(a, b, &options))
                .map_err(|error| to_py_err(py, error))?;
            let map = match result.map {
                Some(image) => raw_image_to_py(py, image)?,
                None => py.None(),
            };
            py_tuple(py, &[py_f64(py, result.ssim)?, map])
        }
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
        OP_HASH_DISTANCE => {
            let a = HashOperand::from_py(py, &arg(args, 0)?)?;
            let b = HashOperand::from_py(py, &arg(args, 1)?)?;
            let result = py.detach(|| match (&a, &b) {
                (HashOperand::Hash(a), HashOperand::Hash(b)) => a.distance(b),
                (HashOperand::Hash(a), HashOperand::Hex(b)) => a.distance_to_hex(b),
                (HashOperand::Hex(a), HashOperand::Hash(b)) => b.distance_to_hex(a),
                (HashOperand::Hex(a), HashOperand::Hex(b)) => {
                    anyfiles_image::hash::hex_distance(a, b)
                }
            });
            let dist = result.map_err(|error| to_py_err(py, error))?;
            py_u32(py, dist)
        }
        _ => palette::invoke(py, op, args),
    }
}

#[pymodule(name = "_native")]
fn anyfiles_image_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(invoke, m)?)?;
    Ok(())
}
