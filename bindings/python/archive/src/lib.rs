//! Python binding for the archive family of `anyfiles`.

mod processing;
mod scan;

use std::io;
use std::path::PathBuf;

use anyfiles::archive::ArchiveFormat;
use anyfiles_malloc as _;
use pyo3::prelude::*;

/// A format identified by `detect`.
#[pyclass(frozen, eq, hash, get_all, module = "anyfiles_archive")]
#[derive(PartialEq, Eq, Hash)]
struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"zip"`.
    format: &'static str,
    /// The most common MIME type of the format.
    mime_type: &'static str,
}

impl From<ArchiveFormat> for DetectedFormat {
    fn from(format: ArchiveFormat) -> Self {
        Self {
            format: format.as_str(),
            mime_type: format.mime_type(),
        }
    }
}

#[pymethods]
impl DetectedFormat {
    fn __repr__(&self) -> String {
        format!(
            "DetectedFormat(format='{}', mime_type='{}')",
            self.format, self.mime_type
        )
    }
}

/// Identifies the archive format of `data` from its leading bytes.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect(data: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let bytes = anyfiles_pyo3::bytes_of(data)?;
    Ok(anyfiles::archive::detect(bytes.as_bytes()).map(DetectedFormat::from))
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[pyfunction]
fn detect_prefix_len(data: &Bound<'_, PyAny>) -> PyResult<usize> {
    let bytes = anyfiles_pyo3::bytes_of(data)?;
    Ok(anyfiles::archive::detect_prefix_len(bytes.as_bytes()))
}

/// Identifies the archive format of the file at `path`. Reads the prefix and may
/// check the ZIP central directory.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_file(path: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let file: PathBuf = path.extract()?;
    let format = path
        .py()
        .detach(|| anyfiles::archive::detect_file(&file))
        .map_err(|error| io_error(error, path))?;
    Ok(format.map(DetectedFormat::from))
}

/// Detects the format from the current position of a seekable binary file.
/// Checks the ZIP directory if necessary and restores the original position.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_stream(f: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let format = anyfiles_pyo3::detect_stream(
        f,
        anyfiles::archive::detect_prefix_len,
        true,
        anyfiles::archive::detect,
        |source| anyfiles::archive::detect_source(source),
    )?;
    Ok(format.map(DetectedFormat::from))
}

/// Returns the identifiers of every format that `detect` can return.
#[pyfunction]
fn supported_formats() -> Vec<&'static str> {
    ArchiveFormat::ALL
        .iter()
        .copied()
        .map(ArchiveFormat::as_str)
        .collect()
}

/// Makes the `OSError` subclass for an I/O error on the file at `path`, as
/// `open` does. For example, a missing file gives `FileNotFoundError`, and
/// the `filename` of the exception is `path`.
fn io_error(error: io::Error, path: &Bound<'_, PyAny>) -> PyErr {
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
        None => class.call1((message, path)),
    };
    match result {
        Ok(value) => PyErr::from_value(value),
        Err(error) => error,
    }
}

#[pymodule(name = "_native")]
fn anyfiles_archive_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    processing::register(m)?;
    m.add_class::<scan::NativeScan>()?;
    m.add_class::<DetectedFormat>()?;
    m.add_function(wrap_pyfunction!(detect, m)?)?;
    m.add_function(wrap_pyfunction!(detect_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect_prefix_len, m)?)?;
    m.add_function(wrap_pyfunction!(detect_stream, m)?)?;
    m.add_function(wrap_pyfunction!(supported_formats, m)?)?;
    Ok(())
}
