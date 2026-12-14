//! `PdfPart`, `parse_page_ranges`, and PDF page transformation functions.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyfiles_pdf::{
    MergeOptions, Part, Password, RotateMode, SelectionItem, SplitBy, SplitOptions,
};
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyByteArray, PyBytes, PyInt, PyList, PySlice, PyString, PyTuple};

use crate::args::{
    Originals, ROTATE_MODES, angle, bool_option, clamped, copy_options, given, index_option,
    name_option, page_angles, password_option, selection, selection_to_py, str_option, type_name,
    write_options,
};
use crate::error::{io_error, pdf_error, with_input};
use crate::info::py_bool;
use crate::sources::{
    BufferUse, PATH_LIKE, Source, SourceError, is_one_source, source, source_key, with_source,
};

/// The pages of one input of `merge_pdfs`.
#[pyclass(frozen, module = "anyfiles_pdf")]
pub(crate) struct PdfPart {
    data: Py<PyAny>,
    pages: Option<Vec<SelectionItem>>,
    /// The page indices of `pages` that are outside `i64`.
    originals: Originals,
    rotate: i64,
    rotate_mode: RotateMode,
    password: Option<Password>,
    outline: Option<String>,
    outlines: Option<bool>,
    separate: bool,
}

impl PdfPart {
    fn to_part(&self) -> Part {
        Part {
            source: 0,
            pages: self.pages.clone(),
            rotate: self.rotate,
            rotate_mode: self.rotate_mode,
            password: self.password.clone(),
            outline: self.outline.clone(),
            outlines: self.outlines,
            separate: self.separate,
        }
    }
}

fn rotate_mode_name(mode: RotateMode) -> &'static str {
    match mode {
        RotateMode::Add => "add",
        RotateMode::Set => "set",
    }
}

#[pymethods]
impl PdfPart {
    /// Checks the types, the tuple rule, and the multiple of 90 here, and
    /// raises `TypeError` or `ValueError` here. Converts `pages` to a list,
    /// so a generator is read once.
    #[new]
    #[pyo3(
        signature = (data, *, pages = None, rotate = None, rotate_mode = None, password = None, outline = None, outlines = None, separate = None),
        text_signature = "(data, *, pages=None, rotate=0, rotate_mode='add', password=None, outline=None, outlines=None, separate=False)"
    )]
    #[allow(clippy::too_many_arguments)]
    fn new(
        data: &Bound<'_, PyAny>,
        pages: Option<&Bound<'_, PyAny>>,
        rotate: Option<&Bound<'_, PyAny>>,
        rotate_mode: Option<&Bound<'_, PyAny>>,
        password: Option<&Bound<'_, PyAny>>,
        outline: Option<&Bound<'_, PyAny>>,
        outlines: Option<&Bound<'_, PyAny>>,
        separate: Option<&Bound<'_, PyAny>>,
    ) -> PyResult<Self> {
        // Check the source, and release its buffer at once: the part keeps
        // only the object.
        source(data, BufferUse::Check).map_err(SourceError::into_py)?;
        let rotate = match given(rotate) {
            Some(value) => angle(value)?,
            None => 0,
        };
        let mut originals = Originals::default();
        let pages = given(pages)
            .map(|pages| selection(pages, &mut originals))
            .transpose()?;
        Ok(Self {
            data: data.clone().unbind(),
            pages,
            originals,
            rotate,
            rotate_mode: name_option("rotate_mode", rotate_mode, ROTATE_MODES)?.unwrap_or_default(),
            password: password_option(password)?,
            outline: str_option("outline", outline)?,
            outlines: bool_option("outlines", outlines)?,
            separate: bool_option("separate", separate)?.unwrap_or(false),
        })
    }

    /// The object that was given, not a copy.
    #[getter]
    fn data(&self, py: Python<'_>) -> Py<PyAny> {
        self.data.clone_ref(py)
    }

    #[getter]
    fn pages<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyList>>> {
        self.pages
            .as_deref()
            .map(|items| selection_to_py(py, items))
            .transpose()
    }

    #[getter]
    fn rotate(&self) -> i64 {
        self.rotate
    }

    #[getter]
    fn rotate_mode(&self) -> &'static str {
        rotate_mode_name(self.rotate_mode)
    }

    #[getter]
    fn password<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyAny>> {
        self.password.as_ref().map(|password| match password {
            Password::Text(text) => PyString::new(py, text).into_any(),
            Password::Bytes(bytes) => PyBytes::new(py, bytes).into_any(),
        })
    }

    #[getter]
    fn outline(&self) -> Option<&str> {
        self.outline.as_deref()
    }

    /// A value set here overrides the `outlines` option. For the base
    /// document, only the value of `inputs[base]` counts: False removes the
    /// base document's outline; on the other parts of the base document it
    /// has no effect.
    #[getter]
    fn outlines(&self) -> Option<bool> {
        self.outlines
    }

    #[getter]
    fn separate(&self) -> bool {
        self.separate
    }

    fn __repr__(&self, py: Python<'_>) -> PyResult<String> {
        let data = self.data.bind(py);
        let data = if data.is_instance_of::<PyString>()
            || data.is_instance(PATH_LIKE.import(py, "os", "PathLike")?)?
        {
            data.repr()?.to_string()
        } else {
            format!("<{} object>", type_name(data))
        };
        let pages = match &self.pages {
            Some(items) => selection_to_py(py, items)?.repr()?.to_string(),
            None => "None".to_owned(),
        };
        let outline = match &self.outline {
            Some(outline) => PyString::new(py, outline).repr()?.to_string(),
            None => "None".to_owned(),
        };
        let outlines = self.outlines.map_or("None", py_bool);
        Ok(format!(
            "PdfPart({data}, pages={pages}, rotate={}, rotate_mode='{}', outline={outline}, outlines={outlines}, separate={})",
            self.rotate,
            rotate_mode_name(self.rotate_mode),
            py_bool(self.separate)
        ))
    }
}

/// Parses a page selection that a person typed, with 1-based page numbers,
/// for example `"1-3, 5, 8-"`, to a 0-based selection:
/// `[slice(0, 3), 4, slice(7, None)]`.
///
/// With `page_count`, also accepts the items that need the page count, and
/// raises `PageIndexError` for a page number larger than `page_count`.
/// Raises `ValueError` for a text that is not valid, and for an item that
/// needs `page_count` when it is not given.
#[pyfunction]
#[pyo3(signature = (text, *, page_count = None), text_signature = "(text, *, page_count=None)")]
pub(crate) fn parse_page_ranges<'py>(
    py: Python<'py>,
    text: &str,
    page_count: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyList>> {
    let page_count = match index_option("page_count", page_count)? {
        Some(count) => match count.extract::<usize>() {
            Ok(count) if count <= anyfiles_pdf::MAX_PAGE_COUNT => Some(count),
            _ => {
                return Err(PyValueError::new_err(format!(
                    "page_count must be an integer from 0 to {}, not {count}",
                    anyfiles_pdf::MAX_PAGE_COUNT
                )));
            }
        },
        None => None,
    };
    let items =
        anyfiles_pdf::parse_page_ranges(text, page_count).map_err(|error| pdf_error(py, error))?;
    selection_to_py(py, &items)
}

/// A distinct source of `merge_pdfs`.
enum MergeSource<'py> {
    Buffer(Bound<'py, PyBytes>),
    Path {
        path: PathBuf,
        /// The object that was given, for the `filename` of an `OSError`.
        object: Bound<'py, PyAny>,
        /// The index of the first input with this source.
        input: usize,
    },
}

/// Copies the pages of the inputs, in order, to a new PDF file.
///
/// `inputs` must be an iterable of sources or parts: a single `str`,
/// `bytes`, buffer, or `os.PathLike` raises `TypeError`.
#[pyfunction]
#[pyo3(
    signature = (inputs, *, base = None, outlines = None, page_labels = None, form_fields = None, object_streams = None, version = None),
    text_signature = "(inputs, *, base=None, outlines=True, page_labels=True, form_fields='rename', object_streams=None, version=None)"
)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn merge_pdfs<'py>(
    py: Python<'py>,
    inputs: &Bound<'py, PyAny>,
    base: Option<&Bound<'py, PyAny>>,
    outlines: Option<&Bound<'py, PyAny>>,
    page_labels: Option<&Bound<'py, PyAny>>,
    form_fields: Option<&Bound<'py, PyAny>>,
    object_streams: Option<&Bound<'py, PyAny>>,
    version: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyBytes>> {
    let options = MergeOptions {
        copy: copy_options(outlines, page_labels, form_fields, object_streams, version)?,
        base: index_option("base", base)?
            .map(|base| clamped(&base))
            .transpose()?,
    };
    let not_iterable = || {
        PyTypeError::new_err(format!(
            "inputs must be an iterable of PDF sources or PdfPart objects, for example a list, not {}; to copy pages of one file, use select_pages, or pass [data]",
            type_name(inputs)
        ))
    };
    if is_one_source(inputs)? {
        return Err(not_iterable());
    }
    let iter = match inputs.try_iter() {
        Ok(iter) => iter,
        Err(error) if error.is_instance_of::<PyTypeError>(py) => return Err(not_iterable()),
        Err(error) => return Err(error),
    };
    let mut sources: Vec<MergeSource<'py>> = Vec::new();
    let mut by_object: HashMap<usize, usize> = HashMap::new();
    let mut by_path: HashMap<PathBuf, usize> = HashMap::new();
    let mut parts = Vec::new();
    let mut originals = Originals::default();
    // Keep each input object alive, so that its address stays its identity.
    let mut objects = Vec::new();
    for (input, item) in iter.enumerate() {
        let item = item?;
        let (data, mut part) = match item.cast::<PdfPart>() {
            Ok(part) => {
                let part = part.get();
                originals.extend_from(py, &part.originals);
                (part.data.bind(py).clone(), part.to_part())
            }
            Err(_) => (item.clone(), Part::default()),
        };
        let key = data.as_ptr() as usize;
        if let Some(&index) = by_object.get(&key) {
            part.source = index;
            parts.push(part);
            continue;
        }
        let source =
            source(&data, BufferUse::Read).map_err(|error| error.into_py_with_input(py, input))?;
        part.source = match source {
            Source::Buffer(buffer) => {
                sources.push(MergeSource::Buffer(buffer));
                by_object.insert(key, sources.len() - 1);
                sources.len() - 1
            }
            Source::Path(path) => {
                let key = source_key(&path);
                *by_path.entry(key).or_insert_with(|| {
                    sources.push(MergeSource::Path {
                        path,
                        object: data.clone(),
                        input,
                    });
                    sources.len() - 1
                })
            }
        };
        parts.push(part);
        objects.push(data);
    }
    let buffers: Vec<Option<&[u8]>> = sources
        .iter()
        .map(|source| match source {
            MergeSource::Buffer(buffer) => Some(buffer.as_bytes()),
            MergeSource::Path { .. } => None,
        })
        .collect();
    let paths: Vec<Option<&Path>> = sources
        .iter()
        .map(|source| match source {
            MergeSource::Buffer(_) => None,
            MergeSource::Path { path, .. } => Some(path.as_path()),
        })
        .collect();
    let result = py.detach(|| {
        let mut files = Vec::with_capacity(paths.len());
        for (index, path) in paths.iter().enumerate() {
            files.push(match path {
                Some(path) => anyfiles_pdf::read_file(path).map_err(|error| Err((index, error)))?,
                None => Vec::new(),
            });
        }
        let data: Vec<&[u8]> = buffers
            .iter()
            .zip(&files)
            .map(|(buffer, file)| buffer.unwrap_or(file.as_slice()))
            .collect();
        anyfiles_pdf::merge_pdfs(&data, &parts, &options).map_err(Ok)
    });
    drop(objects);
    match result {
        Ok(output) => Ok(PyBytes::new(py, &output)),
        Err(Ok(error)) => Err(originals.restore(py, pdf_error(py, error))),
        Err(Err((index, error))) => match &sources[index] {
            MergeSource::Path { object, input, .. } => {
                Err(with_input(py, io_error(error, object), *input))
            }
            MergeSource::Buffer(_) => Err(error.into()),
        },
    }
}

/// Makes a copy of the document with only the selected pages, in the order
/// of the selection. Use a list such as [1, 2] or a generator, not a tuple.
/// Indices start at zero. The output keeps all document-level data.
#[pyfunction]
#[pyo3(
    signature = (data, pages, *, password = None, outlines = None, page_labels = None, form_fields = None, object_streams = None, version = None),
    text_signature = "(data, pages, *, password=None, outlines=True, page_labels=True, form_fields='rename', object_streams=None, version=None)"
)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn select_pages<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyAny>,
    pages: &Bound<'py, PyAny>,
    password: Option<&Bound<'py, PyAny>>,
    outlines: Option<&Bound<'py, PyAny>>,
    page_labels: Option<&Bound<'py, PyAny>>,
    form_fields: Option<&Bound<'py, PyAny>>,
    object_streams: Option<&Bound<'py, PyAny>>,
    version: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyBytes>> {
    let mut originals = Originals::default();
    let pages = selection(pages, &mut originals)?;
    let password = password_option(password)?;
    let options = copy_options(outlines, page_labels, form_fields, object_streams, version)?;
    let output = with_source(data, |bytes| {
        anyfiles_pdf::select_pages(bytes, &pages, password.as_ref(), &options)
    })
    .map_err(|error| originals.restore(py, error))?;
    Ok(PyBytes::new(py, &output))
}

/// Select pages from one-based range text, for example "1,3-z".
#[pyfunction]
#[pyo3(
    signature = (data, text, *, password = None, outlines = None, page_labels = None, form_fields = None, object_streams = None, version = None),
    text_signature = "(data, text, *, password=None, outlines=True, page_labels=True, form_fields='rename', object_streams=None, version=None)"
)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn select_page_ranges<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyAny>,
    text: &str,
    password: Option<&Bound<'py, PyAny>>,
    outlines: Option<&Bound<'py, PyAny>>,
    page_labels: Option<&Bound<'py, PyAny>>,
    form_fields: Option<&Bound<'py, PyAny>>,
    object_streams: Option<&Bound<'py, PyAny>>,
    version: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyBytes>> {
    let password = password_option(password)?;
    let options = copy_options(outlines, page_labels, form_fields, object_streams, version)?;
    let output = with_source(data, |bytes| {
        anyfiles_pdf::select_page_ranges(bytes, text, password.as_ref(), &options)
    })?;
    Ok(PyBytes::new(py, &output))
}

/// Removes the selected pages. The other pages keep their order and their
/// page labels. The output keeps all document-level data.
#[pyfunction]
#[pyo3(
    signature = (data, pages, *, password = None, object_streams = None, version = None),
    text_signature = "(data, pages, *, password=None, object_streams=None, version=None)"
)]
pub(crate) fn remove_pages<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyAny>,
    pages: &Bound<'py, PyAny>,
    password: Option<&Bound<'py, PyAny>>,
    object_streams: Option<&Bound<'py, PyAny>>,
    version: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyBytes>> {
    let mut originals = Originals::default();
    let pages = selection(pages, &mut originals)?;
    let password = password_option(password)?;
    let options = write_options(object_streams, version)?;
    let output = with_source(data, |bytes| {
        anyfiles_pdf::remove_pages(bytes, &pages, password.as_ref(), &options)
    })
    .map_err(|error| originals.restore(py, error))?;
    Ok(PyBytes::new(py, &output))
}

/// Splits a PDF file into new PDF files: one file for each selection of
/// `ranges`, one file for each `every` pages, or by default one file for
/// each page.
#[pyfunction]
#[pyo3(
    signature = (data, *, ranges = None, every = None, password = None, document_data = None, outlines = None, page_labels = None, form_fields = None, object_streams = None, version = None),
    text_signature = "(data, *, ranges=None, every=None, password=None, document_data=False, outlines=True, page_labels=True, form_fields='rename', object_streams=None, version=None)"
)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn split_pdf<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyAny>,
    ranges: Option<&Bound<'py, PyAny>>,
    every: Option<&Bound<'py, PyAny>>,
    password: Option<&Bound<'py, PyAny>>,
    document_data: Option<&Bound<'py, PyAny>>,
    outlines: Option<&Bound<'py, PyAny>>,
    page_labels: Option<&Bound<'py, PyAny>>,
    form_fields: Option<&Bound<'py, PyAny>>,
    object_streams: Option<&Bound<'py, PyAny>>,
    version: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyList>> {
    let mut originals = Originals::default();
    let ranges = match given(ranges) {
        Some(ranges) => {
            if ranges.is_instance_of::<PyTuple>() {
                return Err(PyTypeError::new_err(
                    "ranges must not be a tuple: it is a list of page selections, so pass [slice(0, 3)] for pages 0 to 2, not (0, 3)",
                ));
            }
            if ranges.is_instance_of::<PyString>()
                || ranges.is_instance_of::<PyBytes>()
                || ranges.is_instance_of::<PyByteArray>()
                || ranges.is_instance_of::<PyInt>()
                || ranges.is_instance_of::<PySlice>()
            {
                return Err(PyTypeError::new_err(format!(
                    "ranges must be an iterable of page selections, for example [slice(0, 3), [3, 5]], not {}",
                    type_name(ranges)
                )));
            }
            let ranges = ranges
                .try_iter()?
                .map(|selection_value| selection(&selection_value?, &mut originals))
                .collect::<PyResult<Vec<_>>>()?;
            Some(ranges)
        }
        None => None,
    };
    let every = match index_option("every", every)? {
        Some(every) => {
            if every.lt(0)? {
                return Err(PyValueError::new_err(format!(
                    "every must be a positive integer, not {every}"
                )));
            }
            Some(every.extract::<usize>().unwrap_or(usize::MAX))
        }
        None => None,
    };
    let by = match (ranges, every) {
        (Some(_), Some(_)) => {
            return Err(PyValueError::new_err(
                "ranges and every must not be set together",
            ));
        }
        (Some(ranges), None) => SplitBy::Ranges(ranges),
        (None, Some(every)) => SplitBy::Every(every),
        (None, None) => SplitBy::EachPage,
    };
    let password = password_option(password)?;
    let options = SplitOptions {
        copy: copy_options(outlines, page_labels, form_fields, object_streams, version)?,
        by,
        document_data: bool_option("document_data", document_data)?.unwrap_or(false),
    };
    let outputs = with_source(data, |bytes| {
        anyfiles_pdf::split_pdf(bytes, password.as_ref(), &options)
    })
    .map_err(|error| originals.restore(py, error))?;
    PyList::new(py, outputs.iter().map(|output| PyBytes::new(py, output)))
}

/// Rotates pages clockwise: by one angle the pages of `pages`, each page of
/// a mapping from page index to angle, or page `i` by item `i` of a
/// sequence (`None` leaves a page unchanged). Each angle is a multiple of
/// 90. Changes only the rotation attribute of the pages.
#[pyfunction]
#[pyo3(
    signature = (data, angles, *, pages = None, mode = None, password = None, object_streams = None, version = None),
    text_signature = "(data, angles, *, pages=None, mode='add', password=None, object_streams=None, version=None)"
)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn rotate_pages<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyAny>,
    angles: &Bound<'py, PyAny>,
    pages: Option<&Bound<'py, PyAny>>,
    mode: Option<&Bound<'py, PyAny>>,
    password: Option<&Bound<'py, PyAny>>,
    object_streams: Option<&Bound<'py, PyAny>>,
    version: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyBytes>> {
    let mut originals = Originals::default();
    let angles = page_angles(angles, pages, &mut originals)?;
    let mode = name_option("mode", mode, ROTATE_MODES)?.unwrap_or_default();
    let password = password_option(password)?;
    let options = write_options(object_streams, version)?;
    let output = with_source(data, |bytes| {
        anyfiles_pdf::rotate_pages(bytes, &angles, mode, password.as_ref(), &options)
    })
    .map_err(|error| originals.restore(py, error))?;
    Ok(PyBytes::new(py, &output))
}
