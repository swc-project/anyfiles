//! Python argument parsing for options, page selections, and rotation angles.

use anyfiles_pdf::{
    CopyOptions, FormFields, PageAngles, PageRange, Password, RotateMode, SelectionItem,
    WriteOptions,
};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{
    PyBool, PyByteArray, PyBytes, PyInt, PyList, PySlice, PyString, PyTuple, PyType,
};

use crate::error::{page_index_error_type, pdf_error};

static OPERATOR_INDEX: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static MAPPING: PyOnceLock<Py<PyType>> = PyOnceLock::new();

pub(crate) fn type_name(value: &Bound<'_, PyAny>) -> String {
    value
        .get_type()
        .name()
        .map_or_else(|_| "?".to_owned(), |name| name.to_string())
}

/// Returns `value` unless it is `None`.
pub(crate) fn given<'a, 'py>(
    value: Option<&'a Bound<'py, PyAny>>,
) -> Option<&'a Bound<'py, PyAny>> {
    value.filter(|value| !value.is_none())
}

/// Calls `operator.index(value)`. Returns `None` when `value` has no
/// `__index__`.
fn index_of<'py>(value: &Bound<'py, PyAny>) -> PyResult<Option<Bound<'py, PyInt>>> {
    if let Ok(int) = value.cast::<PyInt>() {
        return Ok(Some(int.clone()));
    }
    let py = value.py();
    match OPERATOR_INDEX
        .import(py, "operator", "index")?
        .call1((value,))
    {
        Ok(int) => Ok(Some(int.cast_into::<PyInt>()?)),
        Err(error) if error.is_instance_of::<PyTypeError>(py) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Converts a Python int to `i64`. A value outside the range of `i64` is
/// clamped: it is outside every document anyway.
pub(crate) fn clamped(int: &Bound<'_, PyInt>) -> PyResult<i64> {
    match int.extract::<i64>() {
        Ok(value) => Ok(value),
        Err(_) => Ok(if int.lt(0)? { i64::MIN } else { i64::MAX }),
    }
}

/// The Python ints that [`clamped`] replaced with the limit of `i64`, or
/// that equal a limit, in the order of the arguments. A page index error
/// reports the index as the caller gave it, so the error conversion looks
/// the original up here.
#[derive(Default)]
pub(crate) struct Originals(Vec<(i64, Py<PyInt>)>);

impl Originals {
    /// Converts a page index like [`clamped`] and keeps the original int
    /// when the result is a limit of `i64`.
    fn index(&mut self, int: &Bound<'_, PyInt>) -> PyResult<i64> {
        let value = clamped(int)?;
        if value == i64::MAX || value == i64::MIN {
            self.0.push((value, int.clone().unbind()));
        }
        Ok(value)
    }

    /// Appends the originals of `other`.
    pub(crate) fn extend_from(&mut self, py: Python<'_>, other: &Self) {
        self.0.extend(
            other
                .0
                .iter()
                .map(|(value, int)| (*value, int.clone_ref(py))),
        );
    }

    /// Puts the original index in the `page` of a `PageIndexError` whose
    /// page is a limit of `i64`. The error comes from the first argument
    /// that has this value, because an index of that size is outside every
    /// document and the page functions stop at the first index that fails.
    pub(crate) fn restore(&self, py: Python<'_>, error: PyErr) -> PyErr {
        let restore = || -> PyResult<()> {
            if self.0.is_empty() || !error.is_instance(py, page_index_error_type(py)?) {
                return Ok(());
            }
            let value = error.value(py);
            let page = value.getattr("page")?.extract::<i64>()?;
            if let Some((_, int)) = self.0.iter().find(|(limit, _)| *limit == page) {
                value.setattr("page", int.bind(py))?;
            }
            Ok(())
        };
        match restore() {
            Ok(()) => error,
            Err(other) => other,
        }
    }
}

/// Reads an `int`-like option (an object with `__index__`), or `None`.
pub(crate) fn index_option<'py>(
    name: &str,
    value: Option<&Bound<'py, PyAny>>,
) -> PyResult<Option<Bound<'py, PyInt>>> {
    let Some(value) = given(value) else {
        return Ok(None);
    };
    match index_of(value)? {
        Some(int) => Ok(Some(int)),
        None => Err(PyTypeError::new_err(format!(
            "{name} must be an int or None, not {}",
            type_name(value)
        ))),
    }
}

pub(crate) fn bool_option(name: &str, value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<bool>> {
    let Some(value) = given(value) else {
        return Ok(None);
    };
    match value.cast::<PyBool>() {
        Ok(value) => Ok(Some(value.is_true())),
        Err(_) => Err(PyTypeError::new_err(format!(
            "{name} must be a bool or None, not {}",
            type_name(value)
        ))),
    }
}

pub(crate) fn str_option(name: &str, value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<String>> {
    let Some(value) = given(value) else {
        return Ok(None);
    };
    match value.cast::<PyString>() {
        Ok(text) => Ok(Some(text.to_str()?.to_owned())),
        Err(_) => Err(PyTypeError::new_err(format!(
            "{name} must be a str or None, not {}",
            type_name(value)
        ))),
    }
}

/// Reads an option whose value is one of `names`.
pub(crate) fn name_option<T: Copy>(
    name: &str,
    value: Option<&Bound<'_, PyAny>>,
    names: &[(&str, T)],
) -> PyResult<Option<T>> {
    let Some(text) = str_option(name, value)? else {
        return Ok(None);
    };
    match names.iter().find(|(candidate, _)| *candidate == text) {
        Some((_, value)) => Ok(Some(*value)),
        None => {
            let list: Vec<String> = names.iter().map(|(name, _)| format!("'{name}'")).collect();
            Err(PyValueError::new_err(format!(
                "{name} must be {}, not '{text}'",
                list.join(" or ")
            )))
        }
    }
}

pub(crate) const ROTATE_MODES: &[(&str, RotateMode)] =
    &[("add", RotateMode::Add), ("set", RotateMode::Set)];
const FORM_FIELDS: &[(&str, FormFields)] =
    &[("rename", FormFields::Rename), ("join", FormFields::Join)];

pub(crate) fn password_option(value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Password>> {
    let Some(value) = given(value) else {
        return Ok(None);
    };
    if let Ok(text) = value.cast::<PyString>() {
        return Ok(Some(Password::Text(text.to_str()?.to_owned())));
    }
    if let Ok(bytes) = value.cast::<PyBytes>() {
        return Ok(Some(Password::Bytes(bytes.as_bytes().to_vec())));
    }
    Err(PyTypeError::new_err(format!(
        "password must be a str, bytes, or None, not {}",
        type_name(value)
    )))
}

pub(crate) fn write_options(
    object_streams: Option<&Bound<'_, PyAny>>,
    version: Option<&Bound<'_, PyAny>>,
) -> PyResult<WriteOptions> {
    Ok(WriteOptions {
        object_streams: bool_option("object_streams", object_streams)?,
        version: str_option("version", version)?,
    })
}

pub(crate) fn copy_options(
    outlines: Option<&Bound<'_, PyAny>>,
    page_labels: Option<&Bound<'_, PyAny>>,
    form_fields: Option<&Bound<'_, PyAny>>,
    object_streams: Option<&Bound<'_, PyAny>>,
    version: Option<&Bound<'_, PyAny>>,
) -> PyResult<CopyOptions> {
    Ok(CopyOptions {
        write: write_options(object_streams, version)?,
        outlines: bool_option("outlines", outlines)?.unwrap_or(true),
        page_labels: bool_option("page_labels", page_labels)?.unwrap_or(true),
        form_fields: name_option("form_fields", form_fields, FORM_FIELDS)?.unwrap_or_default(),
    })
}

// ----- Page selections ------------------------------------------------------

fn tuple_error(what: &str) -> PyErr {
    PyTypeError::new_err(format!(
        "{what} must not be a tuple: use slice(start, end) for a range of pages, or a list for several pages"
    ))
}

/// Reads a bound of a slice: `None` or an object with `__index__`.
fn slice_bound(value: &Bound<'_, PyAny>) -> PyResult<Option<i64>> {
    if value.is_none() {
        return Ok(None);
    }
    match index_of(value)? {
        Some(int) => Ok(Some(clamped(&int)?)),
        None => Err(PyTypeError::new_err(format!(
            "the start, stop, and step of a page slice must be ints or None, not {}",
            type_name(value)
        ))),
    }
}

/// Reads a selection item that is a slice, a tuple (an error), or an `int`.
/// Returns `None` for another object.
fn direct_item(
    value: &Bound<'_, PyAny>,
    originals: &mut Originals,
) -> PyResult<Option<SelectionItem>> {
    if let Ok(slice) = value.cast::<PySlice>() {
        return Ok(Some(SelectionItem::Range(PageRange {
            start: slice_bound(&slice.getattr("start")?)?,
            end: slice_bound(&slice.getattr("stop")?)?,
            step: slice_bound(&slice.getattr("step")?)?,
        })));
    }
    if value.is_instance_of::<PyTuple>() {
        return Err(tuple_error("a page selection"));
    }
    if let Ok(int) = value.cast::<PyInt>() {
        return Ok(Some(SelectionItem::Index(originals.index(int)?)));
    }
    Ok(None)
}

fn selection_item(value: &Bound<'_, PyAny>, originals: &mut Originals) -> PyResult<SelectionItem> {
    if let Some(item) = direct_item(value, originals)? {
        return Ok(item);
    }
    match index_of(value)? {
        Some(int) => Ok(SelectionItem::Index(originals.index(&int)?)),
        None => Err(PyTypeError::new_err(format!(
            "an item of a page selection must be an int or a slice, not {}",
            type_name(value)
        ))),
    }
}

/// Reads a page selection: an index, a slice, or an iterable of them. A
/// generator is read once.
pub(crate) fn selection(
    value: &Bound<'_, PyAny>,
    originals: &mut Originals,
) -> PyResult<Vec<SelectionItem>> {
    if let Some(item) = direct_item(value, originals)? {
        return Ok(vec![item]);
    }
    if value.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(
            "a page selection must not be a str: parse the text with parse_page_ranges",
        ));
    }
    if value.is_instance_of::<PyBytes>() || value.is_instance_of::<PyByteArray>() {
        return Err(PyTypeError::new_err(format!(
            "a page selection must be an int, a slice, or an iterable of them, not {}",
            type_name(value)
        )));
    }
    let py = value.py();
    match value.try_iter() {
        Ok(iter) => iter
            .map(|item| selection_item(&item?, originals))
            .collect::<PyResult<Vec<_>>>(),
        Err(error) if error.is_instance_of::<PyTypeError>(py) => match index_of(value)? {
            Some(int) => Ok(vec![SelectionItem::Index(originals.index(&int)?)]),
            None => Err(PyTypeError::new_err(format!(
                "a page selection must be an int, a slice, or an iterable of them, not {}",
                type_name(value)
            ))),
        },
        Err(error) => Err(error),
    }
}

/// Converts a selection to the Python list that `PdfPart.pages` and
/// `parse_page_ranges` return.
pub(crate) fn selection_to_py<'py>(
    py: Python<'py>,
    items: &[SelectionItem],
) -> PyResult<Bound<'py, PyList>> {
    let list = PyList::empty(py);
    for item in items {
        match item {
            SelectionItem::Index(index) => list.append(*index)?,
            SelectionItem::Range(range) => list.append(py.get_type::<PySlice>().call1((
                range.start,
                range.end,
                range.step,
            ))?)?,
        }
    }
    Ok(list)
}

// ----- Angles -------------------------------------------------------------

pub(crate) fn angle(value: &Bound<'_, PyAny>) -> PyResult<i64> {
    let Some(int) = index_of(value)? else {
        return Err(PyTypeError::new_err(format!(
            "an angle must be an int, not {}",
            type_name(value)
        )));
    };
    let angle = int
        .extract::<i64>()
        .map_err(|_| PyValueError::new_err(format!("the angle {int} is too large")))?;
    anyfiles_pdf::check_angle(angle).map_err(|error| pdf_error(value.py(), error))?;
    Ok(angle)
}

pub(crate) fn page_angles(
    angles: &Bound<'_, PyAny>,
    pages: Option<&Bound<'_, PyAny>>,
    originals: &mut Originals,
) -> PyResult<PageAngles> {
    let py = angles.py();
    let pages = given(pages);
    let uniform = |angle: i64, originals: &mut Originals| -> PyResult<PageAngles> {
        Ok(PageAngles::Uniform {
            angle,
            pages: pages.map(|pages| selection(pages, originals)).transpose()?,
        })
    };
    if angles.is_instance_of::<PyInt>() {
        return uniform(angle(angles)?, originals);
    }
    let no_pages = || -> PyResult<()> {
        match pages {
            Some(_) => Err(PyValueError::new_err(
                "pages must be None when angles is a mapping or a sequence",
            )),
            None => Ok(()),
        }
    };
    if angles.is_instance(MAPPING.import(py, "collections.abc", "Mapping")?)? {
        no_pages()?;
        let mut map = Vec::new();
        for item in angles.call_method0("items")?.try_iter()? {
            let (key, value): (Bound<'_, PyAny>, Bound<'_, PyAny>) = item?.extract()?;
            let Some(index) = index_of(&key)? else {
                return Err(PyTypeError::new_err(format!(
                    "a key of angles must be an int page index, not {}",
                    type_name(&key)
                )));
            };
            map.push((originals.index(&index)?, angle(&value)?));
        }
        return Ok(PageAngles::Map(map));
    }
    if angles.is_instance_of::<PyString>()
        || angles.is_instance_of::<PyBytes>()
        || angles.is_instance_of::<PyByteArray>()
    {
        return Err(angles_type_error(angles));
    }
    match angles.try_iter() {
        Ok(iter) => {
            no_pages()?;
            let list = iter
                .map(|item| {
                    let item = item?;
                    if item.is_none() {
                        Ok(None)
                    } else {
                        angle(&item).map(Some)
                    }
                })
                .collect::<PyResult<Vec<_>>>()?;
            Ok(PageAngles::List(list))
        }
        Err(error) if error.is_instance_of::<PyTypeError>(py) => {
            if index_of(angles)?.is_some() {
                uniform(angle(angles)?, originals)
            } else {
                Err(angles_type_error(angles))
            }
        }
        Err(error) => Err(error),
    }
}

fn angles_type_error(angles: &Bound<'_, PyAny>) -> PyErr {
    PyTypeError::new_err(format!(
        "angles must be an int, a mapping from page index to angle, or a sequence of angles, not {}",
        type_name(angles)
    ))
}
