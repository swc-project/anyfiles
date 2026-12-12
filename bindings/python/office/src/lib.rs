//! Python binding for the office family of `anyfiles`.

mod xlsx;

use std::io;
use std::path::PathBuf;

use anyfiles::office::OfficeFormat;
use anyfiles::source::ByteSource;
use anyfiles_malloc as _;
use pyo3::exceptions::PyBlockingIOError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

/// A format identified by `detect`.
#[pyclass(frozen, eq, hash, get_all, module = "anyfiles_office")]
#[derive(PartialEq, Eq, Hash)]
struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"docx"`.
    format: &'static str,
    /// The most common MIME type of the format.
    mime_type: &'static str,
}

impl From<OfficeFormat> for DetectedFormat {
    fn from(format: OfficeFormat) -> Self {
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

/// Identifies the office document format of `data` from its leading bytes.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect(data: &[u8]) -> Option<DetectedFormat> {
    anyfiles::office::detect(data).map(DetectedFormat::from)
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[pyfunction]
fn detect_prefix_len(data: &[u8]) -> usize {
    anyfiles::office::detect_prefix_len(data)
}

/// Identifies the office document format of the file at `path`. Reads the prefix and may
/// check the ZIP central directory.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_file(path: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let file: PathBuf = path.extract()?;
    let format = path
        .py()
        .detach(|| anyfiles::office::detect_file(&file))
        .map_err(|error| io_error(error, path))?;
    Ok(format.map(DetectedFormat::from))
}

/// Identifies the office document format of the seekable binary file object `f`. Reads
/// the detection prefix from the position of `f`, checks the ZIP directory
/// when needed, and then seeks back to that position.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_stream(f: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    if !f.call_method0("seekable")?.is_truthy()? {
        return Err(UnsupportedOperation::new_err(
            "the file object is not seekable; read a prefix of detect_prefix_len(data) bytes and call detect",
        ));
    }
    let position = f.call_method0("tell")?;
    let result = (|| {
        let data = read_prefix(f, anyfiles::office::detect_prefix_len)?;
        if !anyfiles::office::needs_zip_directory(&data) {
            return Ok(anyfiles::office::detect(&data));
        }
        let start = position.extract::<u64>()?;
        f.call_method1("seek", (0, 2))?;
        let end = f.call_method0("tell")?.extract::<u64>()?;
        let mut source = StreamSource {
            file: f,
            start,
            len: end.saturating_sub(start),
        };
        anyfiles::office::detect_source(&mut source).map_err(|error| {
            if error.get_ref().is_some_and(|cause| cause.is::<PyErr>()) {
                *error.into_inner().unwrap().downcast::<PyErr>().unwrap()
            } else {
                error.into()
            }
        })
    })();
    let seek = f.call_method1("seek", (position,));
    let format = result?;
    seek?;
    Ok(format.map(DetectedFormat::from))
}

/// Returns the identifiers of every format that `detect` can return.
#[pyfunction]
fn supported_formats() -> Vec<&'static str> {
    OfficeFormat::ALL
        .iter()
        .copied()
        .map(OfficeFormat::as_str)
        .collect()
}

pyo3::import_exception!(io, UnsupportedOperation);

/// Makes the `OSError` subclass for an I/O error on the file at `path`, as
/// `open` does. For example, a missing file gives `FileNotFoundError`, and
/// the `filename` of the exception is `path`.
pub(crate) fn io_error(error: io::Error, path: &Bound<'_, PyAny>) -> PyErr {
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

struct StreamSource<'a, 'py> {
    file: &'a Bound<'py, PyAny>,
    start: u64,
    len: u64,
}

impl ByteSource for StreamSource<'_, '_> {
    fn len(&self) -> u64 {
        self.len
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let len = (buf.len() as u64).min(self.len.saturating_sub(offset)) as usize;
        if len == 0 {
            return Ok(0);
        }
        self.file
            .call_method1("seek", (self.start + offset,))
            .map_err(io::Error::other)?;
        let chunk = read_binary(self.file, len).map_err(io::Error::other)?;
        let chunk = chunk.as_bytes();
        if chunk.len() > len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "read returned more bytes than requested",
            ));
        }
        buf[..chunk.len()].copy_from_slice(chunk);
        Ok(chunk.len())
    }
}

fn read_binary<'py>(f: &Bound<'py, PyAny>, len: usize) -> PyResult<Bound<'py, PyBytes>> {
    let chunk = f.call_method1("read", (len,))?;
    if chunk.is_none() {
        return Err(PyBlockingIOError::new_err(
            "the file object is in non-blocking mode and has no data",
        ));
    }
    Ok(chunk.cast_into::<PyBytes>()?)
}

fn read_prefix(f: &Bound<'_, PyAny>, prefix_len: impl Fn(&[u8]) -> usize) -> PyResult<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        let len = prefix_len(&data);
        if data.len() >= len {
            return Ok(data);
        }
        while data.len() < len {
            let chunk = read_binary(f, len - data.len())?;
            if chunk.as_bytes().is_empty() {
                return Ok(data);
            }
            data.extend_from_slice(chunk.as_bytes());
        }
    }
}

#[pymodule(name = "_native")]
fn anyfiles_office_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<DetectedFormat>()?;
    m.add_function(wrap_pyfunction!(detect, m)?)?;
    m.add_function(wrap_pyfunction!(detect_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect_prefix_len, m)?)?;
    m.add_function(wrap_pyfunction!(detect_stream, m)?)?;
    m.add_function(wrap_pyfunction!(supported_formats, m)?)?;
    xlsx::register(m)?;
    Ok(())
}
