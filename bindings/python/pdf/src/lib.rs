//! Python binding for the pdf family of `anyformat`.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Component, Path, PathBuf};

use anyformat_pdf::{
    CopyOptions, ErrorKind, FormFields, MergeOptions, PageAngles, PageRange, Part, Password,
    RotateMode, SelectionItem, SplitBy, SplitOptions, WriteOptions,
};
use pyo3::create_exception;
use pyo3::exceptions::{PyBlockingIOError, PyIndexError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{
    PyBool, PyByteArray, PyBytes, PyDict, PyFloat, PyFrozenSet, PyInt, PyList, PySlice, PyString,
    PyTuple, PyType,
};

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

/// Returns `True` when the file at `path` starts with a PDF file header.
/// Reads only the first 1031 bytes.
#[pyfunction]
fn is_pdf_file(path: &Bound<'_, PyAny>) -> PyResult<bool> {
    let file: PathBuf = path.extract()?;
    path.py()
        .detach(|| anyformat::pdf::detect_file(&file).map(|format| format.is_some()))
        .map_err(|error| io_error(error, path))
}

/// Reads the version, for example `"1.7"`, from the PDF header of the file at
/// `path`. Reads only the first 1031 bytes.
///
/// Returns `None` when the first 1024 bytes of the file do not contain a PDF
/// header.
#[pyfunction]
fn detect_version_file(path: &Bound<'_, PyAny>) -> PyResult<Option<String>> {
    let file: PathBuf = path.extract()?;
    let version = path
        .py()
        .detach(|| anyformat::pdf::detect_version_file(&file))
        .map_err(|error| io_error(error, path))?;
    Ok(version.map(|version| version.to_string()))
}

/// Returns `True` when the seekable binary file object `f` starts with a PDF
/// file header. Reads up to 1031 bytes from the position of `f`, and then
/// seeks back to that position.
#[pyfunction]
fn is_pdf_stream(f: &Bound<'_, PyAny>) -> PyResult<bool> {
    let data = read_stream_prefix(
        f,
        |_| anyformat::pdf::HEADER_PREFIX_LEN,
        "read a prefix of 1031 bytes and call is_pdf",
    )?;
    Ok(anyformat::pdf::detect(&data).is_some())
}

pyo3::import_exception!(io, UnsupportedOperation);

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

/// Reads the leading bytes that `prefix_len` asks for from the binary file
/// object `f`, and seeks back to the position of `f` before the call.
/// `fallback` tells what to do when `f` is not seekable.
fn read_stream_prefix(
    f: &Bound<'_, PyAny>,
    prefix_len: impl Fn(&[u8]) -> usize,
    fallback: &str,
) -> PyResult<Vec<u8>> {
    if !f.call_method0("seekable")?.is_truthy()? {
        return Err(UnsupportedOperation::new_err(format!(
            "the file object is not seekable; {fallback}"
        )));
    }
    let position = f.call_method0("tell")?;
    let result = read_prefix(f, prefix_len);
    // Seek back also after an error of `read`.
    let seek = f.call_method1("seek", (position,));
    let data = result?;
    seek?;
    Ok(data)
}

fn read_prefix(f: &Bound<'_, PyAny>, prefix_len: impl Fn(&[u8]) -> usize) -> PyResult<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        let len = prefix_len(&data);
        if data.len() >= len {
            return Ok(data);
        }
        while data.len() < len {
            let chunk = f.call_method1("read", (len - data.len(),))?;
            if chunk.is_none() {
                return Err(PyBlockingIOError::new_err(
                    "the file object is in non-blocking mode and has no data",
                ));
            }
            let chunk = chunk.cast_into::<PyBytes>()?;
            if chunk.as_bytes().is_empty() {
                return Ok(data);
            }
            data.extend_from_slice(chunk.as_bytes());
        }
    }
}

// ---------------------------------------------------------------------------
// Page functions
// ---------------------------------------------------------------------------

create_exception!(
    anyformat_pdf,
    PdfError,
    PyValueError,
    "The base class of the errors of the page functions. An argument error of one input of `merge_pdfs` (for example two passwords for one source) is a `PdfError` too, with `input`."
);
create_exception!(
    anyformat_pdf,
    PdfParseError,
    PdfError,
    "The data is not a PDF file that the parser can read."
);
create_exception!(
    anyformat_pdf,
    PdfPasswordError,
    PdfError,
    "The file is encrypted, and the password does not open it."
);
create_exception!(
    anyformat_pdf,
    UnsupportedPdfError,
    PdfError,
    "The file uses a feature that the functions do not support, for example an unknown security handler."
);

/// The type of `PageIndexError`. It is a subclass of `PdfError` and of
/// `IndexError`. `create_exception!` makes a type with one base only, so the
/// module makes this type with `type()` when it is first used.
static PAGE_INDEX_ERROR: PyOnceLock<Py<PyType>> = PyOnceLock::new();

fn page_index_error_type(py: Python<'_>) -> PyResult<&Bound<'_, PyType>> {
    PAGE_INDEX_ERROR
        .get_or_try_init(py, || {
            let namespace = PyDict::new(py);
            namespace.set_item("__module__", "anyformat_pdf")?;
            namespace.set_item("__doc__", "A page index is not in the document.")?;
            let bases = PyTuple::new(
                py,
                [py.get_type::<PdfError>(), py.get_type::<PyIndexError>()],
            )?;
            let error_type = py
                .get_type::<PyType>()
                .call1(("PageIndexError", bases, namespace))?
                .cast_into::<PyType>()?;
            Ok(error_type.unbind())
        })
        .map(|error_type| error_type.bind(py))
}

/// Converts an error of the `anyformat_pdf` crate to a Python exception.
fn pdf_error(py: Python<'_>, error: anyformat_pdf::Error) -> PyErr {
    let make = || -> PyResult<PyErr> {
        let message = error.message().to_owned();
        let err = match error.kind() {
            ErrorKind::Parse => PdfParseError::new_err(message),
            ErrorKind::Password => PdfPasswordError::new_err(message),
            ErrorKind::Unsupported => UnsupportedPdfError::new_err(message),
            ErrorKind::PageIndex { page, page_count } => {
                let value = page_index_error_type(py)?.call1((message,))?;
                value.setattr("page", *page)?;
                value.setattr("page_count", *page_count)?;
                PyErr::from_value(value)
            }
            _ => PdfError::new_err(message),
        };
        err.value(py).setattr("input", error.input())?;
        Ok(err)
    };
    make().unwrap_or_else(|other| other)
}

/// Sets the attribute `input` of the exception `error`.
fn with_input(py: Python<'_>, error: PyErr, input: usize) -> PyErr {
    match error.value(py).setattr("input", input) {
        Ok(()) => error,
        Err(other) => other,
    }
}

static OPERATOR_INDEX: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static PATH_LIKE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
static MAPPING: PyOnceLock<Py<PyType>> = PyOnceLock::new();

fn type_name(value: &Bound<'_, PyAny>) -> String {
    value
        .get_type()
        .name()
        .map_or_else(|_| "?".to_owned(), |name| name.to_string())
}

/// Returns `value` unless it is `None`.
fn given<'a, 'py>(value: Option<&'a Bound<'py, PyAny>>) -> Option<&'a Bound<'py, PyAny>> {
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
fn clamped(int: &Bound<'_, PyInt>) -> PyResult<i64> {
    match int.extract::<i64>() {
        Ok(value) => Ok(value),
        Err(_) => Ok(if int.lt(0)? { i64::MIN } else { i64::MAX }),
    }
}

/// Reads an `int`-like option (an object with `__index__`), or `None`.
fn index_option<'py>(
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

fn bool_option(name: &str, value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<bool>> {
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

fn str_option(name: &str, value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<String>> {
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
fn name_option<T: Copy>(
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

const ROTATE_MODES: &[(&str, RotateMode)] = &[("add", RotateMode::Add), ("set", RotateMode::Set)];
const FORM_FIELDS: &[(&str, FormFields)] =
    &[("rename", FormFields::Rename), ("join", FormFields::Join)];

fn password_option(value: Option<&Bound<'_, PyAny>>) -> PyResult<Option<Password>> {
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

fn write_options(
    object_streams: Option<&Bound<'_, PyAny>>,
    version: Option<&Bound<'_, PyAny>>,
) -> PyResult<WriteOptions> {
    Ok(WriteOptions {
        object_streams: bool_option("object_streams", object_streams)?,
        version: str_option("version", version)?,
    })
}

fn copy_options(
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
fn direct_item(value: &Bound<'_, PyAny>) -> PyResult<Option<SelectionItem>> {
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
        return Ok(Some(SelectionItem::Index(clamped(int)?)));
    }
    Ok(None)
}

fn selection_item(value: &Bound<'_, PyAny>) -> PyResult<SelectionItem> {
    if let Some(item) = direct_item(value)? {
        return Ok(item);
    }
    match index_of(value)? {
        Some(int) => Ok(SelectionItem::Index(clamped(&int)?)),
        None => Err(PyTypeError::new_err(format!(
            "an item of a page selection must be an int or a slice, not {}",
            type_name(value)
        ))),
    }
}

/// Reads a page selection: an index, a slice, or an iterable of them. A
/// generator is read once.
fn selection(value: &Bound<'_, PyAny>) -> PyResult<Vec<SelectionItem>> {
    if let Some(item) = direct_item(value)? {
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
            .map(|item| selection_item(&item?))
            .collect::<PyResult<Vec<_>>>(),
        Err(error) if error.is_instance_of::<PyTypeError>(py) => match index_of(value)? {
            Some(int) => Ok(vec![SelectionItem::Index(clamped(&int)?)]),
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
fn selection_to_py<'py>(py: Python<'py>, items: &[SelectionItem]) -> PyResult<Bound<'py, PyList>> {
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

fn angle(value: &Bound<'_, PyAny>) -> PyResult<i64> {
    let Some(int) = index_of(value)? else {
        return Err(PyTypeError::new_err(format!(
            "an angle must be an int, not {}",
            type_name(value)
        )));
    };
    let angle = int
        .extract::<i64>()
        .map_err(|_| PyValueError::new_err(format!("the angle {int} is too large")))?;
    anyformat_pdf::check_angle(angle).map_err(|error| pdf_error(value.py(), error))?;
    Ok(angle)
}

fn page_angles(
    angles: &Bound<'_, PyAny>,
    pages: Option<&Bound<'_, PyAny>>,
) -> PyResult<PageAngles> {
    let py = angles.py();
    let pages = given(pages);
    let uniform = |angle: i64| -> PyResult<PageAngles> {
        Ok(PageAngles::Uniform {
            angle,
            pages: pages.map(selection).transpose()?,
        })
    };
    if angles.is_instance_of::<PyInt>() {
        return uniform(angle(angles)?);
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
            map.push((clamped(&index)?, angle(&value)?));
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
                uniform(angle(angles)?)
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

// ----- Sources ------------------------------------------------------------

/// A PDF source: the bytes of a buffer object, or the path of a file.
enum Source<'py> {
    Buffer(Bound<'py, PyBytes>),
    Path(PathBuf),
}

/// An error of the argument check of a source. In `merge_pdfs`, a `Value`
/// error becomes a `PdfError` with `input`, and the other errors get the
/// attribute `input`.
enum SourceError {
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
    fn into_py(self) -> PyErr {
        match self {
            Self::Type(message) => PyTypeError::new_err(message),
            Self::Value(message) => PyValueError::new_err(message),
            Self::Python(error) => error,
        }
    }

    fn into_py_with_input(self, py: Python<'_>, input: usize) -> PyErr {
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

/// Makes `path` absolute and removes `.` and `..` components without
/// reading the file system, as `os.path.abspath` does, so that `in.pdf`,
/// `./in.pdf`, and `dir/../in.pdf` are the same source. Symbolic links are
/// not resolved.
fn source_key(path: &Path) -> PathBuf {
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

static MEMORYVIEW: PyOnceLock<Py<PyType>> = PyOnceLock::new();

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
enum BufferUse {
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
fn source<'py>(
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
fn with_source<T: Send>(
    data: &Bound<'_, PyAny>,
    run: impl Send + FnOnce(&[u8]) -> anyformat_pdf::Result<T>,
) -> PyResult<T> {
    let py = data.py();
    let result = match source(data, BufferUse::Read).map_err(SourceError::into_py)? {
        Source::Buffer(buffer) => {
            let bytes = buffer.as_bytes();
            py.detach(|| run(bytes))
        }
        Source::Path(path) => py
            .detach(|| std::fs::read(&path).map(|bytes| run(&bytes)))
            .map_err(|error| io_error(error, data))?,
    };
    result.map_err(|error| pdf_error(py, error))
}

// ----- Result classes ------------------------------------------------------

/// Hashes a float so that `0.0` and `-0.0`, which are equal, have the same
/// hash.
fn hash_f64<H: Hasher>(value: f64, state: &mut H) {
    let value = if value == 0.0 { 0.0 } else { value };
    value.to_bits().hash(state);
}

fn float_repr(py: Python<'_>, value: f64) -> PyResult<String> {
    Ok(PyFloat::new(py, value).repr()?.to_string())
}

fn py_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

/// A rectangle in PDF user space. `x` and `y` are the lower-left corner.
#[pyclass(frozen, eq, hash, module = "anyformat_pdf")]
#[derive(Clone, Copy, PartialEq)]
struct PdfRect(anyformat_pdf::Rect);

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
#[pyclass(frozen, eq, hash, module = "anyformat_pdf")]
#[derive(Clone, PartialEq)]
struct PdfPageInfo(anyformat_pdf::PageInfo);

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
#[pyclass(frozen, eq, hash, module = "anyformat_pdf")]
struct PdfInfo {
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

// ----- PdfPart ------------------------------------------------------------

/// The pages of one input of `merge_pdfs`.
#[pyclass(frozen, module = "anyformat_pdf")]
struct PdfPart {
    data: Py<PyAny>,
    pages: Option<Vec<SelectionItem>>,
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
        Ok(Self {
            data: data.clone().unbind(),
            pages: given(pages).map(selection).transpose()?,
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

// ----- Functions ----------------------------------------------------------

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
fn parse_page_ranges<'py>(
    py: Python<'py>,
    text: &str,
    page_count: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyList>> {
    let page_count = match index_option("page_count", page_count)? {
        Some(count) => match count.extract::<usize>() {
            Ok(count) if count <= anyformat_pdf::MAX_PAGE_COUNT => Some(count),
            _ => {
                return Err(PyValueError::new_err(format!(
                    "page_count must be an integer from 0 to {}, not {count}",
                    anyformat_pdf::MAX_PAGE_COUNT
                )));
            }
        },
        None => None,
    };
    let items =
        anyformat_pdf::parse_page_ranges(text, page_count).map_err(|error| pdf_error(py, error))?;
    selection_to_py(py, &items)
}

/// Reads the version, the page count, and the boxes and rotations of the
/// pages. Raises `PdfPasswordError` when the password, or the empty
/// password, does not open the file.
#[pyfunction]
#[pyo3(signature = (data, *, password = None), text_signature = "(data, *, password=None)")]
fn read_pdf_info(
    py: Python<'_>,
    data: &Bound<'_, PyAny>,
    password: Option<&Bound<'_, PyAny>>,
) -> PyResult<PdfInfo> {
    let password = password_option(password)?;
    let info = with_source(data, |bytes| {
        anyformat_pdf::read_pdf_info(bytes, password.as_ref())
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

/// Returns true when `inputs` is one source and not a list of sources.
fn is_one_source(inputs: &Bound<'_, PyAny>) -> PyResult<bool> {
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
fn merge_pdfs<'py>(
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
    // Keep each input object alive, so that its address stays its identity.
    let mut objects = Vec::new();
    for (input, item) in iter.enumerate() {
        let item = item?;
        let (data, mut part) = match item.cast::<PdfPart>() {
            Ok(part) => {
                let part = part.get();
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
                Some(path) => std::fs::read(path).map_err(|error| Err((index, error)))?,
                None => Vec::new(),
            });
        }
        let data: Vec<&[u8]> = buffers
            .iter()
            .zip(&files)
            .map(|(buffer, file)| buffer.unwrap_or(file.as_slice()))
            .collect();
        anyformat_pdf::merge_pdfs(&data, &parts, &options).map_err(Ok)
    });
    drop(objects);
    match result {
        Ok(output) => Ok(PyBytes::new(py, &output)),
        Err(Ok(error)) => Err(pdf_error(py, error)),
        Err(Err((index, error))) => match &sources[index] {
            MergeSource::Path { object, input, .. } => {
                Err(with_input(py, io_error(error, object), *input))
            }
            MergeSource::Buffer(_) => Err(error.into()),
        },
    }
}

/// Makes a copy of the document with only the selected pages, in the order
/// of the selection. The output keeps all document-level data.
#[pyfunction]
#[pyo3(
    signature = (data, pages, *, password = None, outlines = None, page_labels = None, form_fields = None, object_streams = None, version = None),
    text_signature = "(data, pages, *, password=None, outlines=True, page_labels=True, form_fields='rename', object_streams=None, version=None)"
)]
#[allow(clippy::too_many_arguments)]
fn select_pages<'py>(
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
    let pages = selection(pages)?;
    let password = password_option(password)?;
    let options = copy_options(outlines, page_labels, form_fields, object_streams, version)?;
    let output = with_source(data, |bytes| {
        anyformat_pdf::select_pages(bytes, &pages, password.as_ref(), &options)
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
fn remove_pages<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyAny>,
    pages: &Bound<'py, PyAny>,
    password: Option<&Bound<'py, PyAny>>,
    object_streams: Option<&Bound<'py, PyAny>>,
    version: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyBytes>> {
    let pages = selection(pages)?;
    let password = password_option(password)?;
    let options = write_options(object_streams, version)?;
    let output = with_source(data, |bytes| {
        anyformat_pdf::remove_pages(bytes, &pages, password.as_ref(), &options)
    })?;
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
fn split_pdf<'py>(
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
                .map(|selection_value| selection(&selection_value?))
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
        anyformat_pdf::split_pdf(bytes, password.as_ref(), &options)
    })?;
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
fn rotate_pages<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyAny>,
    angles: &Bound<'py, PyAny>,
    pages: Option<&Bound<'py, PyAny>>,
    mode: Option<&Bound<'py, PyAny>>,
    password: Option<&Bound<'py, PyAny>>,
    object_streams: Option<&Bound<'py, PyAny>>,
    version: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyBytes>> {
    let angles = page_angles(angles, pages)?;
    let mode = name_option("mode", mode, ROTATE_MODES)?.unwrap_or_default();
    let password = password_option(password)?;
    let options = write_options(object_streams, version)?;
    let output = with_source(data, |bytes| {
        anyformat_pdf::rotate_pages(bytes, &angles, mode, password.as_ref(), &options)
    })?;
    Ok(PyBytes::new(py, &output))
}

#[pymodule(name = "_native")]
fn anyformat_pdf_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add_function(wrap_pyfunction!(is_pdf, m)?)?;
    m.add_function(wrap_pyfunction!(detect_version, m)?)?;
    m.add_function(wrap_pyfunction!(detect_version_file, m)?)?;
    m.add_function(wrap_pyfunction!(is_pdf_file, m)?)?;
    m.add_function(wrap_pyfunction!(is_pdf_stream, m)?)?;

    let pdf_error = py.get_type::<PdfError>();
    // A class default, so that the attribute exists on every error, also
    // on an error that code creates itself.
    pdf_error.setattr("input", py.None())?;
    m.add("PdfError", pdf_error)?;
    m.add("PdfParseError", py.get_type::<PdfParseError>())?;
    m.add("PdfPasswordError", py.get_type::<PdfPasswordError>())?;
    m.add("UnsupportedPdfError", py.get_type::<UnsupportedPdfError>())?;
    m.add("PageIndexError", page_index_error_type(py)?)?;
    m.add_class::<PdfRect>()?;
    m.add_class::<PdfPageInfo>()?;
    m.add_class::<PdfInfo>()?;
    m.add_class::<PdfPart>()?;
    m.add_function(wrap_pyfunction!(parse_page_ranges, m)?)?;
    m.add_function(wrap_pyfunction!(read_pdf_info, m)?)?;
    m.add_function(wrap_pyfunction!(merge_pdfs, m)?)?;
    m.add_function(wrap_pyfunction!(select_pages, m)?)?;
    m.add_function(wrap_pyfunction!(remove_pages, m)?)?;
    m.add_function(wrap_pyfunction!(split_pdf, m)?)?;
    m.add_function(wrap_pyfunction!(rotate_pages, m)?)?;
    Ok(())
}
