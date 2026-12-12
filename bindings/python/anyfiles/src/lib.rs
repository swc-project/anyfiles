//! Python binding for `anyfiles`.

use std::io;
use std::path::PathBuf;

use anyfiles::{Family, Format};
use anyfiles_malloc as _;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyString, PyTuple};

/// A file format identified by `detect`, with its family.
#[pyclass(frozen, eq, hash, module = "anyfiles")]
#[derive(PartialEq, Eq, Hash)]
struct DetectedFile {
    family: &'static str,
    format: &'static str,
    mime_type: &'static str,
    extensions: &'static [&'static str],
}

impl From<Format> for DetectedFile {
    fn from(format: Format) -> Self {
        Self {
            family: format.family().as_str(),
            format: format.as_str(),
            mime_type: format.mime_type(),
            extensions: format.extensions(),
        }
    }
}

#[pymethods]
impl DetectedFile {
    /// The family of the format, for example `"image"`.
    #[getter]
    fn family(&self) -> &'static str {
        self.family
    }

    /// The identifier of the format in its family, for example `"png"`.
    #[getter]
    fn format(&self) -> &'static str {
        self.format
    }

    /// The most common MIME type of the format.
    #[getter]
    fn mime_type(&self) -> &'static str {
        self.mime_type
    }

    /// The usual file extensions of the format, without a dot. The first
    /// extension is the most common one.
    #[getter]
    fn extensions<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyTuple>> {
        PyTuple::new(py, self.extensions)
    }

    fn __repr__(&self) -> String {
        let extensions = self
            .extensions
            .iter()
            .map(|extension| format!("'{extension}'"))
            .collect::<Vec<_>>()
            .join(", ");
        // A tuple with one item has a trailing comma.
        let comma = if self.extensions.len() == 1 { "," } else { "" };
        format!(
            "DetectedFile(family='{}', format='{}', mime_type='{}', extensions=({extensions}{comma}))",
            self.family, self.format, self.mime_type
        )
    }
}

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
            PyTypeError::new_err(format!(
                "expected a bytes-like object, not {}",
                data.get_type()
                    .name()
                    .map_or_else(|_| "?".to_owned(), |n| n.to_string())
            ))
        })?;
    Ok(view.call_method0("tobytes")?.cast_into::<PyBytes>()?)
}

/// Extracts `families`: a sequence of family names, or None.
fn parse_families(names: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Vec<Family>>> {
    let Some(names) = names else {
        return Ok(None);
    };
    let message = "families must be a sequence of family names, for example ['image']";
    if names.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(format!("{message}, not a string")));
    }
    let names: Vec<String> = names.extract().map_err(|_| PyTypeError::new_err(message))?;
    names
        .iter()
        .map(|name| {
            name.parse::<Family>().map_err(|_| {
                let expected = Family::ALL
                    .iter()
                    .map(|family| format!("'{family}'"))
                    .collect::<Vec<_>>()
                    .join(", ");
                PyValueError::new_err(format!(
                    "unknown family '{name}', expected one of {expected}"
                ))
            })
        })
        .collect::<PyResult<_>>()
        .map(Some)
}

/// Identifies the format of `data` from its leading bytes. Tries the
/// families in the order image, video, audio, font, archive, pdf, office,
/// and returns the first match.
///
/// `families` limits the detection to these families. Returns `None` when
/// the format is not recognized.
#[pyfunction]
#[pyo3(signature = (data, *, families = None))]
fn detect(
    data: &Bound<'_, PyAny>,
    families: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<DetectedFile>> {
    let families = parse_families(families)?;
    let data = bytes_of(data)?;
    let format = match families {
        None => anyfiles::detect(data.as_bytes()),
        Some(families) => anyfiles::detect_in(data.as_bytes(), &families),
    };
    Ok(format.map(DetectedFile::from))
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input: the largest value of the families. The value can grow
/// when more bytes are available. The maximum value is 16 MiB.
///
/// `families` limits the count to these families. The value is 0 when
/// `families` is empty.
#[pyfunction]
#[pyo3(signature = (data, *, families = None))]
fn detect_prefix_len(
    data: &Bound<'_, PyAny>,
    families: Option<&Bound<'_, PyAny>>,
) -> PyResult<usize> {
    let families = parse_families(families)?.unwrap_or_else(|| Family::ALL.to_vec());
    let data = bytes_of(data)?;
    Ok(anyfiles::detect_prefix_len_in(data.as_bytes(), &families))
}

/// Identifies the format of the file at `path`. Reads the prefix and may
/// check the ZIP central directory.
///
/// `families` limits the detection to these families. Returns `None` when
/// the format is not recognized.
#[pyfunction]
#[pyo3(signature = (path, *, families = None))]
fn detect_file(
    path: &Bound<'_, PyAny>,
    families: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<DetectedFile>> {
    let families = parse_families(families)?.unwrap_or_else(|| Family::ALL.to_vec());
    let file: PathBuf = path.extract()?;
    let format = path
        .py()
        .detach(|| anyfiles::detect_file_in(&file, &families))
        .map_err(|error| io_error(error, path))?;
    Ok(format.map(DetectedFile::from))
}

/// Detects the format from the current position of a seekable binary file.
/// Checks the ZIP directory if necessary and restores the original position.
///
/// `families` limits the detection to these families. Returns `None` when
/// the format is not recognized.
#[pyfunction]
#[pyo3(signature = (f, *, families = None))]
fn detect_stream(
    f: &Bound<'_, PyAny>,
    families: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<DetectedFile>> {
    let families = parse_families(families)?.unwrap_or_else(|| Family::ALL.to_vec());
    let format = anyfiles_pyo3::detect_stream(
        f,
        |data| anyfiles::detect_prefix_len_in(data, &families),
        families.contains(&Family::Archive) || families.contains(&Family::Office),
        |data| anyfiles::detect_in(data, &families),
        |source| anyfiles::detect_source_in(source, &families),
    )?;
    Ok(format.map(DetectedFile::from))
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
fn anyfiles_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<DetectedFile>()?;
    let formats = anyfiles::supported_formats()
        .into_iter()
        .map(|format| Py::new(py, DetectedFile::from(format)))
        .collect::<PyResult<Vec<_>>>()?;
    m.add("SUPPORTED_FORMATS", PyTuple::new(py, formats)?)?;
    m.add_function(wrap_pyfunction!(detect, m)?)?;
    m.add_function(wrap_pyfunction!(detect_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect_prefix_len, m)?)?;
    m.add_function(wrap_pyfunction!(detect_stream, m)?)?;
    Ok(())
}
