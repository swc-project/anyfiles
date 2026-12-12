//! Python entry point for immutable font snapshots and detached processing.
use super::io_error;
use anyfiles_font::{
    self as font,
    operations::{Request, Response, Source},
};
use pyo3::{
    exceptions::PyValueError,
    prelude::*,
    types::{PyBytes, PyString},
};

pyo3::create_exception!(anyfiles_font, FontError, PyValueError);
pyo3::create_exception!(anyfiles_font, FontParseError, FontError);
pyo3::create_exception!(anyfiles_font, FontFaceError, FontError);
pyo3::create_exception!(anyfiles_font, FontLimitError, FontError);
pyo3::create_exception!(anyfiles_font, UnsupportedFontError, FontError);

#[pyclass(frozen, module = "anyfiles_font")]
struct FontFile {
    inner: font::FontFile,
}

#[pymethods]
impl FontFile {
    #[getter]
    pub fn format(&self) -> &'static str {
        self.inner.format().as_str()
    }

    #[getter]
    pub fn face_count(&self) -> u32 {
        self.inner.face_count() as u32
    }
}

#[pyfunction]
fn process_font(input: &Bound<'_, PyAny>, request: String) -> PyResult<Py<PyAny>> {
    let py = input.py();
    let source = if let Ok(file) = input.cast::<FontFile>() {
        Source::File(file.get().inner.clone())
    } else if let Ok(bytes) = input.cast::<PyBytes>() {
        if bytes.as_bytes().len() > font::MAX_INPUT {
            return Err(FontLimitError::new_err("font exceeds the size limit"));
        }
        Source::Bytes(bytes.as_bytes().into())
    } else {
        Source::Path(input.extract()?)
    };
    let result = py
        .detach(|| Request::execute(&source, &request))
        .map_err(|e| match e {
            font::Error::Io(err) => io_error(err, input),
            font::Error::Parse(msg) => FontParseError::new_err(msg),
            font::Error::Face(msg) => FontFaceError::new_err(msg),
            font::Error::Unsupported(msg) => UnsupportedFontError::new_err(msg),
            font::Error::Value(msg) => PyValueError::new_err(msg),
            font::Error::Limit => FontLimitError::new_err(e.to_string()),
        })?;
    Ok(match result {
        Response::File(inner) => Py::new(py, FontFile { inner })?.into_any(),
        Response::Bytes(data) => PyBytes::new(py, &data).into_any().unbind(),
        Response::Records(data) => PyString::new(py, &data).into_any().unbind(),
    })
}

pub(super) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<FontFile>()?;
    m.add_function(wrap_pyfunction!(process_font, m)?)?;
    let py = m.py();
    m.add("FontError", py.get_type::<FontError>())?;
    m.add("FontParseError", py.get_type::<FontParseError>())?;
    m.add("FontFaceError", py.get_type::<FontFaceError>())?;
    m.add("FontLimitError", py.get_type::<FontLimitError>())?;
    m.add(
        "UnsupportedFontError",
        py.get_type::<UnsupportedFontError>(),
    )?;
    Ok(())
}
