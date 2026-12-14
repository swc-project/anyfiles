//! Binary inputs for Python format detection.

#![deny(unsafe_code)]

use std::io;

use anyfiles::source::ByteSource;
use pyo3::exceptions::{PyBlockingIOError, PyTypeError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PySlice, PyString};

pyo3::import_exception!(io, UnsupportedOperation);

/// Returns the bytes of a bytes-like object. `bytes` is not copied. Other
/// objects that support the buffer protocol are copied once as a whole. To
/// copy only the leading bytes, use [`prefix_of`] or [`BufferSource`].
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
        .map_err(|_| not_bytes_like(data))?;
    Ok(view.call_method0("tobytes")?.cast_into::<PyBytes>()?)
}

/// The type error for an object that does not support the buffer protocol.
fn not_bytes_like(data: &Bound<'_, PyAny>) -> PyErr {
    PyTypeError::new_err(format!(
        "expected a bytes-like object, not {}",
        data.get_type()
            .name()
            .map_or_else(|_| "?".to_owned(), |n| n.to_string())
    ))
}

/// Gives the bytes of a Python buffer, such as a `bytearray` or a
/// `memoryview`, at any offset, and copies only the ranges that are read.
///
/// Every buffer layout works. The bytes are in logical order, as
/// `memoryview.tobytes()` gives them. A multi-dimensional buffer that is not
/// C-contiguous is the exception: it is copied once as a whole.
pub struct BufferSource<'py> {
    layout: Layout<'py>,
}

enum Layout<'py> {
    /// A one-dimensional view. Slices of the view copy the ranges.
    View {
        view: Bound<'py, PyAny>,
        /// The view that `view` was cast from, if any.
        base: Option<Bound<'py, PyAny>>,
        itemsize: u64,
        len: u64,
    },
    Copy(Vec<u8>),
}

impl<'py> BufferSource<'py> {
    /// Opens `data`. Raises `TypeError` when `data` is a `str` or does not
    /// support the buffer protocol.
    pub fn new(data: &Bound<'py, PyAny>) -> PyResult<Self> {
        if data.is_instance_of::<PyString>() {
            return Err(PyTypeError::new_err(
                "expected a bytes-like object, not str",
            ));
        }
        let builtins = data.py().import("builtins")?;
        let base = builtins
            .getattr("memoryview")?
            .call1((data,))
            .map_err(|_| not_bytes_like(data))?;
        let ndim = base.getattr("ndim")?.extract::<usize>()?;
        let len = base.getattr("nbytes")?.extract::<u64>()?;
        let itemsize = base.getattr("itemsize")?.extract::<u64>()?;
        let layout = if ndim == 1 && itemsize > 0 {
            Layout::View {
                view: base,
                base: None,
                itemsize,
                len,
            }
        } else if ndim > 1
            && itemsize > 0
            && base.getattr("c_contiguous")?.is_truthy()?
            && let Ok(view) = base.call_method1("cast", ("B",))
        {
            Layout::View {
                view,
                base: Some(base),
                itemsize: 1,
                len,
            }
        } else {
            let bytes = base.call_method0("tobytes")?.cast_into::<PyBytes>()?;
            let copy = bytes.as_bytes().to_vec();
            let _ = base.call_method0("release");
            Layout::Copy(copy)
        };
        Ok(Self { layout })
    }
}

impl Drop for BufferSource<'_> {
    fn drop(&mut self) {
        // Let go of the buffer at once, as the view would do when dropped.
        if let Layout::View { view, base, .. } = &self.layout {
            let _ = view.call_method0("release");
            if let Some(base) = base {
                let _ = base.call_method0("release");
            }
        }
    }
}

impl ByteSource for BufferSource<'_> {
    fn len(&self) -> u64 {
        match &self.layout {
            Layout::View { len, .. } => *len,
            Layout::Copy(data) => data.len() as u64,
        }
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let (view, itemsize) = match &self.layout {
            Layout::View { view, itemsize, .. } => (view, *itemsize),
            Layout::Copy(data) => return (&data[..]).read_at(offset, buf),
        };
        let total = self.len();
        let len = (buf.len() as u64).min(total.saturating_sub(offset)) as usize;
        if len == 0 {
            return Ok(0);
        }
        // A slice counts items, so read the whole items that cover the range.
        let first = offset / itemsize;
        let last = (offset + len as u64).div_ceil(itemsize);
        let skip = (offset - first * itemsize) as usize;
        let chunk = (|| {
            let slice = PySlice::new(view.py(), first as isize, last as isize, 1);
            let chunk = view.get_item(slice)?;
            chunk
                .call_method0("tobytes")?
                .cast_into::<PyBytes>()
                .map_err(PyErr::from)
        })()
        .map_err(io::Error::other)?;
        let chunk = chunk.as_bytes();
        let Some(chunk) = chunk.get(skip..skip + len) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the buffer changed while it was read",
            ));
        };
        buf[..len].copy_from_slice(chunk);
        Ok(len)
    }
}

/// Converts an I/O error back to the Python exception that `BufferSource` or
/// `StreamSource` raised. Gives the error back when it has another cause.
pub fn py_err_of(error: io::Error) -> Result<PyErr, io::Error> {
    if error.get_ref().is_some_and(|cause| cause.is::<PyErr>()) {
        Ok(*error.into_inner().unwrap().downcast::<PyErr>().unwrap())
    } else {
        Err(error)
    }
}

/// The leading bytes of a bytes-like object.
pub enum Prefix<'py> {
    /// A `bytes` object, which is the whole input.
    Bytes(Bound<'py, PyBytes>),
    /// The prefix that was copied from another buffer.
    Copied(Vec<u8>),
}

impl std::ops::Deref for Prefix<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Bytes(bytes) => bytes.as_bytes(),
            Self::Copied(data) => data,
        }
    }
}

/// Returns the leading bytes of a bytes-like object that `prefix_len` asks
/// for, as `anyfiles::source::read_prefix` reads them. `bytes` is not copied
/// and is the whole input. Another buffer is copied only up to the length of
/// the prefix, not as a whole, and the result is the whole input when it is
/// shorter.
pub fn prefix_of<'py>(
    data: &Bound<'py, PyAny>,
    prefix_len: impl Fn(&[u8]) -> usize,
) -> PyResult<Prefix<'py>> {
    if let Ok(bytes) = data.cast::<PyBytes>() {
        return Ok(Prefix::Bytes(bytes.clone()));
    }
    let mut source = BufferSource::new(data)?;
    anyfiles::source::read_prefix(&mut source, prefix_len)
        .map(Prefix::Copied)
        .map_err(|error| py_err_of(error).unwrap_or_else(PyErr::from))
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
        detect_source(&mut source).map_err(|error| py_err_of(error).unwrap_or_else(PyErr::from))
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
