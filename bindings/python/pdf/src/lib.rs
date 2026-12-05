//! Python binding for the pdf family of `anyformat`.

use pyo3::prelude::*;

/// Returns `True` when `data` starts with a PDF file header.
#[pyfunction]
fn is_pdf(data: &[u8]) -> bool {
    anyformat::pdf::detect(data).is_some()
}

/// Reads the version, for example `"1.7"`, from the PDF header of `data`.
///
/// Returns `None` when the first 1024 bytes of `data` do not contain a PDF
/// header.
#[pyfunction]
fn detect_version(data: &[u8]) -> Option<String> {
    anyformat::pdf::detect_version(data).map(|version| version.to_string())
}

#[pymodule(name = "_native")]
fn anyformat_pdf_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(is_pdf, m)?)?;
    m.add_function(wrap_pyfunction!(detect_version, m)?)?;
    Ok(())
}
