//! Python exception types and error conversion helpers.

use std::io;

use anyfiles_pdf::ErrorKind;
use pyo3::create_exception;
use pyo3::exceptions::{PyIndexError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyDict, PyTuple, PyType};

/// The error number `EFBIG` ("File too large"). It is 27 on Unix and in the
/// C runtime of Windows.
const EFBIG: i32 = 27;

/// Makes the `OSError` subclass for an I/O error on the file at `path`, as
/// `open` does. For example, a missing file gives `FileNotFoundError`, and
/// the `filename` of the exception is `path`.
pub(crate) fn io_error(error: io::Error, path: &Bound<'_, PyAny>) -> PyErr {
    let py = path.py();
    let class = PyErr::from(io::Error::from(error.kind())).get_type(py);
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
        // The read budget of `anyfiles_pdf::read_file` fails without an error
        // code on Windows. Give it the `errno` of `EFBIG` as on other systems.
        None if error.kind() == io::ErrorKind::FileTooLarge => class.call1((EFBIG, message, path)),
        None => class.call1((message, path)),
    };
    match result {
        Ok(value) => PyErr::from_value(value),
        Err(error) => error,
    }
}

create_exception!(
    anyfiles_pdf,
    PdfError,
    PyValueError,
    "The base class of the errors of the page functions. An argument error of one input of `merge_pdfs` (for example two passwords for one source) is a `PdfError` too, with `input`."
);
create_exception!(
    anyfiles_pdf,
    PdfParseError,
    PdfError,
    "The data is not a PDF file that the parser can read."
);
create_exception!(
    anyfiles_pdf,
    PdfPasswordError,
    PdfError,
    "The file is encrypted, and the password does not open it."
);
create_exception!(
    anyfiles_pdf,
    UnsupportedPdfError,
    PdfError,
    "The file uses a feature that the functions do not support, for example an unknown security handler."
);

/// The type of `PageIndexError`. It is a subclass of `PdfError` and of
/// `IndexError`. `create_exception!` makes a type with one base only, so the
/// module makes this type with `type()` when it is first used.
static PAGE_INDEX_ERROR: PyOnceLock<Py<PyType>> = PyOnceLock::new();

pub(crate) fn page_index_error_type(py: Python<'_>) -> PyResult<&Bound<'_, PyType>> {
    PAGE_INDEX_ERROR
        .get_or_try_init(py, || {
            let namespace = PyDict::new(py);
            namespace.set_item("__module__", "anyfiles_pdf")?;
            namespace.set_item("__doc__", "A page index is not in the document.")?;
            let bases = PyTuple::new(
                py,
                [py.get_type::<PdfError>(), py.get_type::<PyIndexError>()],
            )?;
            let error_type = py
                .get_type::<PyType>()
                .call1(("PageIndexError", bases, namespace))?
                .cast_into::<PyType>()?;
            Ok(error_type.unbind())
        })
        .map(|error_type| error_type.bind(py))
}

/// Converts an error of the `anyfiles_pdf` crate to a Python exception.
pub(crate) fn pdf_error(py: Python<'_>, error: anyfiles_pdf::Error) -> PyErr {
    let make = || -> PyResult<PyErr> {
        let message = error.message().to_owned();
        let err = match error.kind() {
            ErrorKind::Parse => PdfParseError::new_err(message),
            ErrorKind::Password => PdfPasswordError::new_err(message),
            ErrorKind::Unsupported => UnsupportedPdfError::new_err(message),
            ErrorKind::PageIndex { page, page_count } => {
                let value = page_index_error_type(py)?.call1((message,))?;
                value.setattr("page", *page)?;
                value.setattr("page_count", *page_count)?;
                PyErr::from_value(value)
            }
            _ => PdfError::new_err(message),
        };
        err.value(py).setattr("input", error.input())?;
        Ok(err)
    };
    make().unwrap_or_else(|other| other)
}

/// Sets the attribute `input` of the exception `error`.
pub(crate) fn with_input(py: Python<'_>, error: PyErr, input: usize) -> PyErr {
    match error.value(py).setattr("input", input) {
        Ok(()) => error,
        Err(other) => other,
    }
}
