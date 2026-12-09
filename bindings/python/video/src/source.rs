//! The inputs that call Python: a file object and a `read` callable.
//!
//! The read functions parse with the GIL released. Each source takes the GIL
//! for each call to Python. An exception of the call is kept in the source,
//! and the read function raises it unchanged when the parse stops.

use std::io::{self, Read};

use anyfiles_video::{SourceKind, VideoSource};
use pyo3::exceptions::{PyBlockingIOError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyString};

/// The I/O error that stands for a Python exception kept in a source.
fn raised() -> io::Error {
    io::Error::other("the Python call raised an exception")
}

/// Copies the bytes of a buffer object that a Python call returned into
/// `buf`, and returns the length of the buffer. Copies at most `buf.len()`
/// bytes.
fn copy_buffer(value: &Bound<'_, PyAny>, buf: &mut [u8]) -> PyResult<usize> {
    if value.is_none() {
        return Err(PyBlockingIOError::new_err(
            "the file object is in non-blocking mode and has no data",
        ));
    }
    if let Ok(bytes) = value.cast::<PyBytes>() {
        return Ok(copy(bytes.as_bytes(), buf));
    }
    let bytes = crate::bytes_of(value)?;
    Ok(copy(bytes.as_bytes(), buf))
}

fn copy(data: &[u8], buf: &mut [u8]) -> usize {
    let n = data.len().min(buf.len());
    buf[..n].copy_from_slice(&data[..n]);
    data.len()
}

/// A `read(offset, length)` callable: a remote source.
pub(crate) struct CallableSource {
    read: Py<PyAny>,
    size: Option<u64>,
    block_size: usize,
    pub(crate) error: Option<PyErr>,
}

impl CallableSource {
    pub(crate) fn new(read: Py<PyAny>, size: Option<u64>, block_size: usize) -> Self {
        Self {
            read,
            size,
            block_size,
            error: None,
        }
    }
}

impl VideoSource for CallableSource {
    fn size(&self) -> Option<u64> {
        self.size
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Remote
    }

    fn block_size(&self) -> usize {
        self.block_size
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if self.error.is_some() {
            return Err(raised());
        }
        let result = Python::attach(|py| {
            let data = self.read.bind(py).call1((offset, buf.len()))?;
            if data.is_none() || data.is_instance_of::<PyString>() {
                return Err(PyTypeError::new_err(format!(
                    "read must return a bytes-like object, not {}",
                    data.get_type().name()?
                )));
            }
            copy_buffer(&data, buf)
        });
        match result {
            Ok(n) => Ok(n.min(buf.len())),
            Err(error) => {
                self.error = Some(error);
                Err(raised())
            }
        }
    }
}

/// Calls `f.read(size)` and copies the result into `buf`. Returns the
/// length of the result, which can be more than `buf.len()`.
fn read_into(py: Python<'_>, file: &Py<PyAny>, buf: &mut [u8]) -> PyResult<usize> {
    let data = file.bind(py).call_method1("read", (buf.len(),))?;
    if data.is_instance_of::<PyString>() {
        return Err(PyTypeError::new_err(
            "the file object must be opened in binary mode, not text mode",
        ));
    }
    copy_buffer(&data, buf)
}

/// A seekable file object: a local source. Offset 0 is the position of the
/// file object when the read function starts.
pub(crate) struct SeekableSource {
    file: Py<PyAny>,
    start: u64,
    size: u64,
    /// The position of the file object, when it is known.
    position: Option<u64>,
    pub(crate) error: Option<PyErr>,
}

impl SeekableSource {
    /// Finds the start position and the size of `file`, and seeks back to
    /// the start position.
    pub(crate) fn new(file: &Bound<'_, PyAny>) -> PyResult<Self> {
        let start: u64 = file
            .call_method0("tell")?
            .extract()
            .map_err(|_| PyValueError::new_err("tell() must return a non-negative integer"))?;
        let end = file.call_method1("seek", (0, 2)).and_then(|end| {
            end.extract::<u64>()
                .map_err(|_| PyValueError::new_err("seek() must return a non-negative integer"))
        });
        file.call_method1("seek", (start,))?;
        let end = end?;
        Ok(Self {
            file: file.clone().unbind(),
            start,
            size: end.saturating_sub(start),
            position: Some(start),
            error: None,
        })
    }

    /// Seeks the file object back to the start position.
    pub(crate) fn rewind(&self, py: Python<'_>) -> PyResult<()> {
        self.file.bind(py).call_method1("seek", (self.start,))?;
        Ok(())
    }

    fn read(&mut self, py: Python<'_>, offset: u64, buf: &mut [u8]) -> PyResult<usize> {
        let target = self.start.saturating_add(offset);
        if self.position != Some(target) {
            self.position = None;
            self.file.bind(py).call_method1("seek", (target,))?;
            self.position = Some(target);
        }
        let n = read_into(py, &self.file, buf)?;
        self.position = Some(target.saturating_add(n as u64));
        Ok(n.min(buf.len()))
    }
}

impl VideoSource for SeekableSource {
    fn size(&self) -> Option<u64> {
        Some(self.size)
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if self.error.is_some() {
            return Err(raised());
        }
        match Python::attach(|py| self.read(py, offset, buf)) {
            Ok(n) => Ok(n),
            Err(error) => {
                self.error = Some(error);
                Err(raised())
            }
        }
    }
}

/// A file object that the read function reads forward. Wrap it in
/// [`anyfiles_video::ForwardSource`].
pub(crate) struct ForwardFile {
    file: Py<PyAny>,
    /// Bytes that a `read` call returned beyond the size that it was asked
    /// for.
    pending: Vec<u8>,
    pub(crate) error: Option<PyErr>,
}

impl ForwardFile {
    pub(crate) fn new(file: Py<PyAny>) -> Self {
        Self {
            file,
            pending: Vec::new(),
            error: None,
        }
    }
}

impl Read for ForwardFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.error.is_some() {
            return Err(raised());
        }
        if !self.pending.is_empty() {
            let n = self.pending.len().min(buf.len());
            buf[..n].copy_from_slice(&self.pending[..n]);
            self.pending.drain(..n);
            return Ok(n);
        }
        let result = Python::attach(|py| -> PyResult<usize> {
            let data = self.file.bind(py).call_method1("read", (buf.len(),))?;
            if data.is_instance_of::<PyString>() {
                return Err(PyTypeError::new_err(
                    "the file object must be opened in binary mode, not text mode",
                ));
            }
            if data.is_none() {
                return Err(PyBlockingIOError::new_err(
                    "the file object is in non-blocking mode and has no data",
                ));
            }
            let bytes = crate::bytes_of(&data)?;
            let bytes = bytes.as_bytes();
            let n = bytes.len().min(buf.len());
            buf[..n].copy_from_slice(&bytes[..n]);
            self.pending.extend_from_slice(&bytes[n..]);
            Ok(n)
        });
        result.map_err(|error| {
            self.error = Some(error);
            raised()
        })
    }
}
