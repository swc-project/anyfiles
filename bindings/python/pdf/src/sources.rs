//! PDF input source validation and reading helpers for Python.

use std::path::{Component, Path, PathBuf};

use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBytes, PyString, PyType};

use crate::args::type_name;
use crate::error::{PdfError, io_error, pdf_error, with_input};

pub(crate) static PATH_LIKE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
static MEMORYVIEW: PyOnceLock<Py<PyType>> = PyOnceLock::new();

/// A PDF source: the bytes of a buffer object, or the path of a file.
pub(crate) enum Source<'py> {
    Buffer(Bound<'py, PyBytes>),
    Path(PathBuf),
}

/// An error of the argument check of a source. In `merge_pdfs`, a `Value`
/// error becomes a `PdfError` with `input`, and the other errors get the
/// attribute `input`.
pub(crate) enum SourceError {
    Type(String),
    Value(String),
    Python(PyErr),
}

impl From<PyErr> for SourceError {
    fn from(error: PyErr) -> Self {
        Self::Python(error)
    }
}

impl SourceError {
    pub(crate) fn into_py(self) -> PyErr {
        match self {
            Self::Type(message) => PyTypeError::new_err(message),
            Self::Value(message) => PyValueError::new_err(message),
            Self::Python(error) => error,
        }
    }

    pub(crate) fn into_py_with_input(self, py: Python<'_>, input: usize) -> PyErr {
        let error = match self {
            Self::Type(message) => PyTypeError::new_err(message),
            Self::Value(message) => PdfError::new_err(message),
            Self::Python(error) => error,
        };
        with_input(py, error, input)
    }
}

/// The prefixes of a `str` that is not a path, with the hint for each.
const NOT_A_PATH: &[(&str, &str)] = &[
    (
        "%PDF",
        "it looks like the content of a PDF file; pass the content as bytes",
    ),
    (
        "JVBER",
        "it looks like base64 of a PDF file; pass base64.b64decode(text)",
    ),
    (
        "data:",
        "it looks like a data URI; pass base64.b64decode(text.partition(\",\")[2])",
    ),
    (
        "http://",
        "it looks like a URL; pass urllib.request.urlopen(url).read()",
    ),
    (
        "https://",
        "it looks like a URL; pass urllib.request.urlopen(url).read()",
    ),
];

/// Tells if `text` starts with `prefix`. The URL schemes (`data:`,
/// `http://`, `https://`) are compared without regard to ASCII case, as
/// URLs compare them and as the Node.js binding does.
fn has_prefix(text: &str, prefix: &str) -> bool {
    if prefix.ends_with(':') || prefix.ends_with("//") {
        text.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    } else {
        text.starts_with(prefix)
    }
}

/// The identity of the file that `path` names: its canonical path, which
/// resolves symbolic links as the operating system does, so that `in.pdf`,
/// `./in.pdf`, and `dir/../in.pdf` are the same source when `dir` is a
/// directory, and `link/../in.pdf` is another source when `link` is a
/// symbolic link to a directory somewhere else.
///
/// A path that cannot be resolved (the file does not exist) gets a lexical
/// key: [`lexical_key`]. Reading it fails later.
pub(crate) fn source_key(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| lexical_key(path))
}

/// Makes `path` absolute and removes `.` and `..` components without
/// reading the file system, as `os.path.abspath` does.
fn lexical_key(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut key = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    key.components().next_back(),
                    None | Some(Component::RootDir | Component::Prefix(_))
                ) {
                    key.pop();
                }
            }
            component => key.push(component),
        }
    }
    key
}

/// Returns a `memoryview` of `data`, or `None` when `data` does not support
/// the buffer protocol.
fn memoryview<'py>(data: &Bound<'py, PyAny>) -> PyResult<Option<Bound<'py, PyAny>>> {
    let py = data.py();
    match MEMORYVIEW
        .import(py, "builtins", "memoryview")?
        .call1((data,))
    {
        Ok(view) => Ok(Some(view)),
        Err(error) if error.is_instance_of::<PyTypeError>(py) => Ok(None),
        Err(error) => Err(error),
    }
}

/// How `source` handles a buffer object.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum BufferUse {
    /// Only check the type of the source.
    Check,
    /// Get the bytes of the source.
    Read,
}

/// Checks a PDF source, and gets the bytes of a buffer object.
///
/// A `bytes` object is used without a copy: it cannot change, and the
/// caller keeps a reference to it during the call. The binding uses the
/// stable ABI of Python 3.10, which has no buffer protocol, so the bytes of
/// another buffer object (`bytearray`, `memoryview`, `mmap`, a NumPy array)
/// are copied once with `memoryview(data).tobytes()`, while the GIL is held.
///
/// A path is converted as `open()` converts it (`os.fsencode` on POSIX).
pub(crate) fn source<'py>(
    data: &Bound<'py, PyAny>,
    buffer_use: BufferUse,
) -> Result<Source<'py>, SourceError> {
    let py = data.py();
    if let Ok(text) = data.cast::<PyString>() {
        let text = text.to_string_lossy();
        if let Some((prefix, hint)) = NOT_A_PATH
            .iter()
            .find(|(prefix, _)| has_prefix(&text, prefix))
        {
            return Err(SourceError::Value(format!(
                "a str is a file path, and this str starts with '{prefix}': {hint}. To pass a path that starts with '{prefix}', pass a pathlib.Path or write './' in front of it"
            )));
        }
        return Ok(Source::Path(data.extract()?));
    }
    if data.is_instance(PATH_LIKE.import(py, "os", "PathLike")?)? {
        return Ok(Source::Path(data.extract()?));
    }
    if let Ok(bytes) = data.cast::<PyBytes>() {
        return Ok(Source::Buffer(bytes.clone()));
    }
    if let Some(view) = memoryview(data)? {
        let bytes = match buffer_use {
            BufferUse::Check => PyBytes::new(py, &[]),
            BufferUse::Read => view
                .call_method0("tobytes")?
                .cast_into::<PyBytes>()
                .map_err(PyErr::from)?,
        };
        view.call_method0("release")?;
        return Ok(Source::Buffer(bytes));
    }
    if data.hasattr("read")? {
        return Err(SourceError::Type(
            "a file object is not a PDF source: pass f.read(), or bio.getbuffer() for io.BytesIO"
                .to_owned(),
        ));
    }
    Err(SourceError::Type(format!(
        "a PDF source must be a bytes-like object, a str path, or an os.PathLike, not {}",
        type_name(data)
    )))
}

/// Runs `run` on the bytes of the PDF source `data`, without the GIL. A path
/// is read completely into memory first, and the file is closed before
/// `run` starts.
pub(crate) fn with_source<T: Send>(
    data: &Bound<'_, PyAny>,
    run: impl Send + FnOnce(&[u8]) -> anyfiles_pdf::Result<T>,
) -> PyResult<T> {
    let py = data.py();
    let result = match source(data, BufferUse::Read).map_err(SourceError::into_py)? {
        Source::Buffer(buffer) => {
            let bytes = buffer.as_bytes();
            py.detach(|| run(bytes))
        }
        Source::Path(path) => py
            .detach(|| anyfiles_pdf::read_file(&path).map(|bytes| run(&bytes)))
            .map_err(|error| io_error(error, data))?,
    };
    result.map_err(|error| pdf_error(py, error))
}

/// Returns true when `inputs` is one source and not a list of sources.
pub(crate) fn is_one_source(inputs: &Bound<'_, PyAny>) -> PyResult<bool> {
    let py = inputs.py();
    if inputs.is_instance_of::<PyString>()
        || inputs.is_instance_of::<PyBytes>()
        || inputs.is_instance(PATH_LIKE.import(py, "os", "PathLike")?)?
    {
        return Ok(true);
    }
    match memoryview(inputs)? {
        Some(view) => {
            view.call_method0("release")?;
            Ok(true)
        }
        None => Ok(false),
    }
}
