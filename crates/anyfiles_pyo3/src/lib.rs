//! Binary inputs for Python format detection.

#![deny(unsafe_code)]

use std::io;

use anyfiles::source::ByteSource;
use pyo3::exceptions::{PyBlockingIOError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyString};

pyo3::import_exception!(io, UnsupportedOperation);

/// Returns the bytes of a bytes-like object. `bytes` is not copied. Other
/// objects that support the buffer protocol are copied once.
pub fn bytes_of<'py>(data: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyBytes>> {
    if let Ok(bytes) = data.cast::<PyBytes>() {
        return Ok(bytes.clone());
    }
    if data.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(
            "expected a bytes-like object, not str",
        ));
    }
    let builtins = data.py().import("builtins")?;
    let view = builtins
        .getattr("memoryview")?
        .call1((data,))
        .map_err(|_| {
            PyTypeError::new_err(format!(
                "expected a bytes-like object, not {}",
                data.get_type()
                    .name()
                    .map_or_else(|_| "?".to_owned(), |n| n.to_string())
            ))
        })?;
    Ok(view.call_method0("tobytes")?.cast_into::<PyBytes>()?)
}

/// Detect from the current position, then restore it even after a read error.
/// Only seek to the end if a ZIP descriptor prevents prefix detection.
pub fn detect_stream<T>(
    f: &Bound<'_, PyAny>,
    prefix_len: impl Fn(&[u8]) -> usize,
    check_zip: bool,
    detect: impl FnOnce(&[u8]) -> Option<T>,
    detect_source: impl FnOnce(&mut dyn ByteSource) -> io::Result<Option<T>>,
) -> PyResult<Option<T>> {
    if !f.call_method0("seekable")?.is_truthy()? {
        return Err(UnsupportedOperation::new_err(
            "the file object is not seekable; read a prefix of detect_prefix_len(data) bytes and call detect",
        ));
    }
    let position = f.call_method0("tell")?;
    let result = (|| {
        let data = read_prefix(f, prefix_len)?;
        if !check_zip || !anyfiles::office::needs_zip_directory(&data) {
            return Ok(detect(&data));
        }
        let start = position.extract::<u64>()?;
        f.call_method1("seek", (0, 2))?;
        let end = f.call_method0("tell")?.extract::<u64>()?;
        let mut source = StreamSource {
            file: f,
            start,
            len: end.saturating_sub(start),
        };
        detect_source(&mut source).map_err(|error| {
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
    Ok(format)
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
