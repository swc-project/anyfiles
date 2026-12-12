//! Error conversion helpers for the Python image binding.

use std::io;

use anyfiles::image::ImageFormat;
use anyfiles_image::{CompareInput, ImageError};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyType;

use crate::py::{TupleBuilder, py_f64, py_i32, py_opt_str, py_u64};

#[cold]
#[inline(never)]
pub(crate) fn value_error(message: &str) -> PyErr {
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
pub(crate) fn to_py_err(py: Python<'_>, error: ImageError) -> PyErr {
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
pub(crate) fn io_error(error: io::Error, path: &Bound<'_, PyAny>) -> PyErr {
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
