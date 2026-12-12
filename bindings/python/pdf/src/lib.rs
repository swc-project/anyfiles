//! Python binding for the pdf family of `anyfiles`.

mod args;
mod detect;
mod error;
mod info;
mod pages;
mod sources;

use anyfiles_malloc as _;
use pyo3::prelude::*;

#[pymodule(name = "_native")]
fn anyfiles_pdf_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_function(wrap_pyfunction!(detect::is_pdf, m)?)?;
    m.add_function(wrap_pyfunction!(detect::detect_version, m)?)?;
    m.add_function(wrap_pyfunction!(detect::detect_version_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect::is_pdf_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect::is_pdf_stream, m)?)?;

    m.add_function(wrap_pyfunction!(detect::detect_version_stream, m)?)?;
    m.add("HEADER_PREFIX_LEN", anyfiles::pdf::HEADER_PREFIX_LEN)?;

    let pdf_error = py.get_type::<error::PdfError>();
    // A class default, so that the attribute exists on every error, also
    // on an error that code creates itself.
    pdf_error.setattr("input", py.None())?;
    m.add("PdfError", pdf_error)?;
    m.add("PdfParseError", py.get_type::<error::PdfParseError>())?;
    m.add("PdfPasswordError", py.get_type::<error::PdfPasswordError>())?;
    m.add(
        "UnsupportedPdfError",
        py.get_type::<error::UnsupportedPdfError>(),
    )?;
    m.add("PageIndexError", error::page_index_error_type(py)?)?;
    m.add_class::<info::PdfRect>()?;
    m.add_class::<info::PdfPageInfo>()?;
    m.add_class::<info::PdfInfo>()?;
    m.add_class::<info::PdfSummary>()?;
    m.add_function(wrap_pyfunction!(info::read_pdf_summary, m)?)?;
    m.add_class::<pages::PdfPart>()?;
    m.add_function(wrap_pyfunction!(pages::parse_page_ranges, m)?)?;
    m.add_function(wrap_pyfunction!(info::read_pdf_info, m)?)?;
    m.add_function(wrap_pyfunction!(pages::merge_pdfs, m)?)?;
    m.add_function(wrap_pyfunction!(pages::select_pages, m)?)?;
    m.add_function(wrap_pyfunction!(pages::select_page_ranges, m)?)?;
    m.add_function(wrap_pyfunction!(pages::remove_pages, m)?)?;
    m.add_function(wrap_pyfunction!(pages::split_pdf, m)?)?;
    m.add_function(wrap_pyfunction!(pages::rotate_pages, m)?)?;
    Ok(())
}
