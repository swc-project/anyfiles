//! `read_pdf_info` and its Python result classes (`PdfRect`, `PdfPageInfo`,
//! `PdfInfo`).

use std::hash::{Hash, Hasher};

use pyo3::prelude::*;
use pyo3::types::{PyFloat, PyFrozenSet, PyList, PyString};

use crate::args::password_option;
use crate::sources::with_source;

/// Hashes a float so that `0.0` and `-0.0`, which are equal, have the same
/// hash.
fn hash_f64<H: Hasher>(value: f64, state: &mut H) {
    let value = if value == 0.0 { 0.0 } else { value };
    value.to_bits().hash(state);
}

fn float_repr(py: Python<'_>, value: f64) -> PyResult<String> {
    Ok(PyFloat::new(py, value).repr()?.to_string())
}

pub(crate) fn py_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

/// A rectangle in PDF user space. `x` and `y` are the lower-left corner.
#[pyclass(frozen, eq, hash, module = "anyfiles_pdf")]
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct PdfRect(anyfiles_pdf::Rect);

impl Hash for PdfRect {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let rect = &self.0;
        for value in [rect.x, rect.y, rect.width, rect.height] {
            hash_f64(value, state);
        }
    }
}

#[pymethods]
impl PdfRect {
    #[getter]
    fn x(&self) -> f64 {
        self.0.x
    }

    #[getter]
    fn y(&self) -> f64 {
        self.0.y
    }

    #[getter]
    fn width(&self) -> f64 {
        self.0.width
    }

    #[getter]
    fn height(&self) -> f64 {
        self.0.height
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "PdfRect(x={}, y={}, width={}, height={})",
            float_repr(py, self.0.x)?,
            float_repr(py, self.0.y)?,
            float_repr(py, self.0.width)?,
            float_repr(py, self.0.height)?
        ))
    }
}

/// The boxes and the rotation of a page.
#[pyclass(frozen, eq, hash, module = "anyfiles_pdf")]
#[derive(Clone, PartialEq)]
pub(crate) struct PdfPageInfo(anyfiles_pdf::PageInfo);

impl Hash for PdfPageInfo {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let info = &self.0;
        hash_f64(info.width, state);
        hash_f64(info.height, state);
        info.rotation.hash(state);
        for rect in [
            info.media_box,
            info.crop_box,
            info.bleed_box,
            info.trim_box,
            info.art_box,
        ] {
            PdfRect(rect).hash(state);
        }
        hash_f64(info.user_unit, state);
        info.defined_boxes.hash(state);
    }
}

#[pymethods]
impl PdfPageInfo {
    /// The width as a viewer shows it, in points: the crop box width, or its
    /// height when `rotation` is 90 or 270, times `user_unit`. It is not the
    /// media box width.
    #[getter]
    fn width(&self) -> f64 {
        self.0.width
    }

    /// The height of the page as a viewer shows it, in points. See `width`.
    #[getter]
    fn height(&self) -> f64 {
        self.0.height
    }

    /// The clockwise rotation of the page: 0, 90, 180, or 270.
    #[getter]
    fn rotation(&self) -> u16 {
        self.0.rotation
    }

    /// The media box.
    #[getter]
    fn media_box(&self) -> PdfRect {
        PdfRect(self.0.media_box)
    }

    /// The crop box intersected with the media box. Default: the media box.
    #[getter]
    fn crop_box(&self) -> PdfRect {
        PdfRect(self.0.crop_box)
    }

    /// The bleed box intersected with the media box. Default: the crop box.
    #[getter]
    fn bleed_box(&self) -> PdfRect {
        PdfRect(self.0.bleed_box)
    }

    /// The trim box intersected with the media box. Default: the crop box.
    #[getter]
    fn trim_box(&self) -> PdfRect {
        PdfRect(self.0.trim_box)
    }

    /// The art box intersected with the media box. Default: the crop box.
    #[getter]
    fn art_box(&self) -> PdfRect {
        PdfRect(self.0.art_box)
    }

    /// The size of a user space unit in points. Default: 1.
    #[getter]
    fn user_unit(&self) -> f64 {
        self.0.user_unit
    }

    /// The boxes that the page, or a `/Pages` node above it, defines with a
    /// valid value. A box that is not in the set has its default value.
    #[getter]
    fn defined_boxes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyFrozenSet>> {
        PyFrozenSet::new(
            py,
            self.0
                .defined_boxes
                .iter()
                .map(|page_box| page_box.as_str()),
        )
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "PdfPageInfo(width={}, height={}, rotation={})",
            float_repr(py, self.0.width)?,
            float_repr(py, self.0.height)?,
            self.0.rotation
        ))
    }
}

/// The result of `read_pdf_info`.
#[pyclass(frozen, eq, hash, module = "anyfiles_pdf")]
pub(crate) struct PdfInfo {
    version: String,
    encrypted: bool,
    repaired: bool,
    page_objects: Vec<Py<PdfPageInfo>>,
}

impl PartialEq for PdfInfo {
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
            && self.encrypted == other.encrypted
            && self.repaired == other.repaired
            && self.page_objects.len() == other.page_objects.len()
            && self
                .page_objects
                .iter()
                .zip(&other.page_objects)
                .all(|(a, b)| a.get() == b.get())
    }
}

impl Hash for PdfInfo {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.version.hash(state);
        self.encrypted.hash(state);
        self.repaired.hash(state);
        self.page_objects.len().hash(state);
        for page in &self.page_objects {
            page.get().hash(state);
        }
    }
}

#[pymethods]
impl PdfInfo {
    /// The version of the PDF header, for example "1.7".
    #[getter]
    fn version(&self) -> &str {
        &self.version
    }

    /// The number of pages: `len(pages)`.
    #[getter]
    fn page_count(&self) -> usize {
        self.page_objects.len()
    }

    /// True when the file has an encryption dictionary, also when the empty
    /// password opens it.
    #[getter]
    fn encrypted(&self) -> bool {
        self.encrypted
    }

    /// True when the parser had to reconstruct the cross-reference table.
    #[getter]
    fn repaired(&self) -> bool {
        self.repaired
    }

    /// One item for each page, from a walk of the page tree.
    /// `len(pages) == page_count`. Each access returns a new list of the same
    /// objects.
    #[getter]
    fn pages<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        PyList::new(py, self.page_objects.iter().map(|page| page.clone_ref(py)))
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        Ok(format!(
            "PdfInfo(version={}, page_count={}, encrypted={}, repaired={})",
            PyString::new(py, &self.version).repr()?,
            self.page_objects.len(),
            py_bool(self.encrypted),
            py_bool(self.repaired)
        ))
    }
}

/// Reads the version, the page count, and the boxes and rotations of the
/// pages. Raises `PdfPasswordError` when the password, or the empty
/// password, does not open the file.
#[pyfunction]
#[pyo3(signature = (data, *, password = None), text_signature = "(data, *, password=None)")]
pub(crate) fn read_pdf_info(
    py: Python<'_>,
    data: &Bound<'_, PyAny>,
    password: Option<&Bound<'_, PyAny>>,
) -> PyResult<PdfInfo> {
    let password = password_option(password)?;
    let info = with_source(data, |bytes| {
        anyfiles_pdf::read_pdf_info(bytes, password.as_ref())
    })?;
    Ok(PdfInfo {
        version: info.version,
        encrypted: info.encrypted,
        repaired: info.repaired,
        page_objects: info
            .pages
            .into_iter()
            .map(|page| Py::new(py, PdfPageInfo(page)))
            .collect::<PyResult<_>>()?,
    })
}

/// Document properties and the page count without per-page geometry.
#[pyclass(frozen, eq, hash, get_all, module = "anyfiles_pdf")]
#[derive(PartialEq, Eq, Hash)]
pub(crate) struct PdfSummary {
    version: String,
    page_count: usize,
    encrypted: bool,
    repaired: bool,
    title: Option<String>,
    author: Option<String>,
    subject: Option<String>,
    keywords: Option<String>,
    creator: Option<String>,
    producer: Option<String>,
    creation_date: Option<String>,
    mod_date: Option<String>,
}

/// Read document properties and the resolved page count. Dates are PDF text.
#[pyfunction]
#[pyo3(signature = (data, *, password = None), text_signature = "(data, *, password=None)")]
pub(crate) fn read_pdf_summary(
    data: &Bound<'_, PyAny>,
    password: Option<&Bound<'_, PyAny>>,
) -> PyResult<PdfSummary> {
    let password = password_option(password)?;
    let summary = with_source(data, |bytes| {
        anyfiles_pdf::read_pdf_summary(bytes, password.as_ref())
    })?;
    Ok(PdfSummary {
        version: summary.version,
        page_count: summary.page_count,
        encrypted: summary.encrypted,
        repaired: summary.repaired,
        title: summary.title,
        author: summary.author,
        subject: summary.subject,
        keywords: summary.keywords,
        creator: summary.creator,
        producer: summary.producer,
        creation_date: summary.creation_date,
        mod_date: summary.mod_date,
    })
}
