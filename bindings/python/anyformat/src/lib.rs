//! Python binding for `anyformat`.

use anyformat::{Family, Format};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyString, PyTuple};

/// A file format identified by `detect`, with its family.
#[pyclass(frozen, eq, hash, module = "anyformat_core")]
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
/// families in the order image, video, audio, font, pdf, office, and returns
/// the first match.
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
        None => anyformat::detect(data.as_bytes()),
        Some(families) => anyformat::detect_in(data.as_bytes(), &families),
    };
    Ok(format.map(DetectedFile::from))
}

#[pymodule(name = "_native")]
fn anyformat_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_class::<DetectedFile>()?;
    let formats = anyformat::supported_formats()
        .into_iter()
        .map(|format| Py::new(py, DetectedFile::from(format)))
        .collect::<PyResult<Vec<_>>>()?;
    m.add("SUPPORTED_FORMATS", PyTuple::new(py, formats)?)?;
    m.add_function(wrap_pyfunction!(detect, m)?)?;
    Ok(())
}
