//! Python binding for the video family of `anyfiles`.

use std::io;
use std::path::PathBuf;

use anyfiles::video::VideoFormat;
use anyfiles_malloc as _;
use pyo3::exceptions::PyBlockingIOError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

/// A format identified by `detect`.
#[pyclass(frozen, eq, hash, get_all, module = "anyfiles_video")]
#[derive(PartialEq, Eq, Hash)]
struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"mp4"`.
    format: &'static str,
    /// The most common MIME type of the format.
    mime_type: &'static str,
}

impl From<VideoFormat> for DetectedFormat {
    fn from(format: VideoFormat) -> Self {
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

/// Identifies the video format of `data` from its leading bytes.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect(data: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let prefix = anyfiles_pyo3::prefix_of(data, anyfiles::video::detect_prefix_len)?;
    Ok(anyfiles::video::detect(&prefix).map(DetectedFormat::from))
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[pyfunction]
fn detect_prefix_len(data: &Bound<'_, PyAny>) -> PyResult<usize> {
    let prefix = anyfiles_pyo3::prefix_of(data, anyfiles::video::detect_prefix_len)?;
    Ok(anyfiles::video::detect_prefix_len(&prefix))
}

/// Identifies the video format of the file at `path`. Reads only the leading
/// bytes that `detect_prefix_len` asks for.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_file(path: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let file: PathBuf = path.extract()?;
    let format = path
        .py()
        .detach(|| anyfiles::video::detect_file(&file))
        .map_err(|error| io_error(error, path))?;
    Ok(format.map(DetectedFormat::from))
}

/// Identifies the video format of the seekable binary file object `f`. Reads
/// the bytes that `detect_prefix_len` asks for from the position of `f`, and
/// then seeks back to that position.
///
/// Returns `None` when the format is not recognized.
#[pyfunction]
fn detect_stream(f: &Bound<'_, PyAny>) -> PyResult<Option<DetectedFormat>> {
    let data = read_stream_prefix(
        f,
        anyfiles::video::detect_prefix_len,
        "read a prefix of detect_prefix_len(data) bytes and call detect",
    )?;
    Ok(anyfiles::video::detect(&data).map(DetectedFormat::from))
}

/// Returns the identifiers of every format that `detect` can return.
#[pyfunction]
fn supported_formats() -> Vec<&'static str> {
    VideoFormat::ALL
        .iter()
        .copied()
        .map(VideoFormat::as_str)
        .collect()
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

#[pymodule(name = "_native")]
fn anyfiles_video_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<DetectedFormat>()?;
    m.add_function(wrap_pyfunction!(_movie, m)?)?;
    m.add_function(wrap_pyfunction!(_movie_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect, m)?)?;
    m.add_function(wrap_pyfunction!(detect_file, m)?)?;
    m.add_function(wrap_pyfunction!(detect_prefix_len, m)?)?;
    m.add_function(wrap_pyfunction!(detect_stream, m)?)?;
    m.add_function(wrap_pyfunction!(supported_formats, m)?)?;
    Ok(())
}

fn movie_result(
    result: io::Result<anyfiles_video::VideoInfo>,
    path: Option<&Bound<'_, PyAny>>,
) -> PyResult<String> {
    use pyo3::exceptions::PyValueError;
    let info = result.map_err(|error| {
        if let Some(path) = path
            && !matches!(
                error.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::Unsupported
            )
        {
            return io_error(error, path);
        }
        PyValueError::new_err(error.to_string())
    })?;
    serde_json::to_string(&info).map_err(|e| PyValueError::new_err(e.to_string()))
}
#[pyfunction]
fn _movie(data: &Bound<'_, PyAny>) -> PyResult<String> {
    if let Ok(bytes) = data.cast::<PyBytes>() {
        let mut input = bytes.as_bytes();
        return movie_result(
            data.py().detach(|| anyfiles_video::read_info(&mut input)),
            None,
        );
    }
    // Read the ranges that the parser needs, not a copy of the whole buffer.
    // This needs the GIL.
    let mut source = anyfiles_pyo3::BufferSource::new(data)?;
    match anyfiles_video::read_info(&mut source) {
        Err(error) => match anyfiles_pyo3::py_err_of(error) {
            Ok(error) => Err(error),
            Err(error) => movie_result(Err(error), None),
        },
        result => movie_result(result, None),
    }
}
#[pyfunction]
fn _movie_file(path: &Bound<'_, PyAny>) -> PyResult<String> {
    let file: PathBuf = path.extract()?;
    movie_result(
        path.py().detach(|| anyfiles_video::read_info_file(file)),
        Some(path),
    )
}
