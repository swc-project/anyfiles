//! Python binding for the pdf family of `anyformat`.

use std::io;
use std::path::PathBuf;

use pyo3::exceptions::PyBlockingIOError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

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

#[pymodule(name = "_native")]
fn anyformat_pdf_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(is_pdf, m)?)?;
    m.add_function(wrap_pyfunction!(detect_version, m)?)?;
    m.add_function(wrap_pyfunction!(detect_version_file, m)?)?;
    m.add_function(wrap_pyfunction!(is_pdf_file, m)?)?;
    m.add_function(wrap_pyfunction!(is_pdf_stream, m)?)?;
    Ok(())
}
