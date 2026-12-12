//! Private adapters for the public archive processing module.
use std::fs::File;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyfiles_archive::{self as core, Archive, MemberReader, Source, adapter};
use core::adapter::{WriterEvent, WriterSession};
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyModule};

pyo3::create_exception!(
    anyfiles_archive,
    ArchiveError,
    PyValueError,
    "An archive processing error."
);
pub(super) fn error(py: Python<'_>, e: core::Error) -> PyErr {
    if let Some(io) = e.io {
        return PyErr::from(io);
    }
    let err = ArchiveError::new_err(e.message);
    let obj = err.value(py);
    let set = || -> PyResult<()> {
        obj.setattr("code", e.code)?;
        obj.setattr("index", e.index)?;
        obj.setattr("entry_name", py.None())?;
        Ok(())
    };
    set().err().unwrap_or(err)
}
struct Positioned(Py<PyAny>);
impl core::ReaderAt for Positioned {
    fn read_at(&self, buf: &mut [u8], offset: u64) -> io::Result<usize> {
        Python::attach(|py| -> PyResult<usize> {
            let bytes = self
                .0
                .bind(py)
                .call_method1("read_at", (offset, buf.len()))?
                .cast_into::<PyBytes>()?;
            let data = bytes.as_bytes();
            if data.len() > buf.len() {
                return Err(PyValueError::new_err(
                    "range response is larger than requested",
                ));
            }
            buf[..data.len()].copy_from_slice(data);
            Ok(data.len())
        })
        .map_err(io::Error::other)
    }
}

#[pyclass(frozen, module = "anyfiles_archive._native")]
struct NativeReader(Arc<Archive>);
#[pyfunction]
#[pyo3(signature=(options, *, data=None, path=None, positioned=None))]
fn open_reader(
    py: Python<'_>,
    options: &str,
    data: Option<&[u8]>,
    path: Option<PathBuf>,
    positioned: Option<(Py<PyAny>, u64)>,
) -> PyResult<NativeReader> {
    let opts = adapter::open_options(options).map_err(|e| error(py, e))?;
    let source = match (data, path, positioned) {
        (Some(bytes), None, None) => Source::bytes(bytes.to_vec()),
        (None, Some(p), None) => Source::file(File::open(p)?).map_err(|e| error(py, e))?,
        (None, None, Some((p, n))) => Source::new(Positioned(p), n),
        _ => return Err(PyValueError::new_err("expected one archive source")),
    };
    py.detach(|| Archive::open(source, opts))
        .map(|r| NativeReader(Arc::new(r)))
        .map_err(|e| error(py, e))
}
#[pymethods]
impl NativeReader {
    fn info(&self, py: Python<'_>) -> PyResult<String> {
        adapter::archive_info(&self.0).map_err(|e| error(py, e))
    }
    fn entry(&self, py: Python<'_>, index: usize) -> PyResult<String> {
        adapter::entry_info(&self.0, index).map_err(|e| error(py, e))
    }
    fn matching(&self, py: Python<'_>, name: &str) -> Vec<usize> {
        py.detach(|| adapter::matching_indices(&self.0, name))
    }
    fn entries(&self, py: Python<'_>) -> PyResult<String> {
        py.detach(|| adapter::encode(&self.0.entries))
            .map_err(|e| error(py, e))
    }
    fn read<'py>(
        &self,
        py: Python<'py>,
        index: usize,
        follow: bool,
    ) -> PyResult<Bound<'py, PyBytes>> {
        py.detach(|| self.0.read(index, follow))
            .map(|bytes| PyBytes::new(py, &bytes))
            .map_err(|e| error(py, e))
    }
    #[pyo3(signature=(index,start,end,follow))]
    fn member(
        &self,
        py: Python<'_>,
        index: usize,
        start: u64,
        end: Option<u64>,
        follow: bool,
    ) -> PyResult<NativeMember> {
        py.detach(|| self.0.stream(index, start, end, follow))
            .map(|r| NativeMember(Mutex::new(r)))
            .map_err(|e| error(py, e))
    }
    fn find(&self, py: Python<'_>, name: &str) -> PyResult<usize> {
        self.0.find(name).map_err(|e| error(py, e))
    }
    fn resolved_index(&self, py: Python<'_>, index: usize, follow: bool) -> PyResult<usize> {
        self.0.resolve(index, follow).map_err(|e| error(py, e))
    }
    fn verify(&self, py: Python<'_>) -> PyResult<()> {
        py.detach(|| self.0.verify()).map_err(|e| error(py, e))
    }
}
#[pyclass(frozen, module = "anyfiles_archive._native")]
struct NativeMember(Mutex<MemberReader>);
#[pymethods]
impl NativeMember {
    fn chunk<'py>(&self, py: Python<'py>, length: usize) -> PyResult<Bound<'py, PyBytes>> {
        let bytes = py
            .detach(|| -> core::Result<Vec<u8>> {
                let mut r = self
                    .0
                    .lock()
                    .map_err(|_| std::io::Error::other("archive operation interrupted"))?;
                let mut data = vec![0; length.min(64 * 1024)];
                let n = r.read(&mut data).map_err(|e| core::Error {
                    code: "INTEGRITY",
                    message: e.to_string(),
                    index: None,
                    io: None,
                })?;
                data.truncate(n);
                Ok(data)
            })
            .map_err(|e| error(py, e))?;
        Ok(PyBytes::new(py, &bytes))
    }
}
fn locked<T>(state: &Mutex<T>) -> PyResult<std::sync::MutexGuard<'_, T>> {
    state
        .lock()
        .map_err(|_| PyRuntimeError::new_err("archive operation interrupted"))
}

type WriterReply<'py> = (&'static str, Option<Bound<'py, PyBytes>>, Option<String>);

#[pyclass(frozen, module = "anyfiles_archive._native")]
struct NativeWriter(Mutex<WriterSession>);
#[pymethods]
impl NativeWriter {
    #[new]
    fn new(py: Python<'_>, options: &str) -> PyResult<Self> {
        adapter::create_options(options)
            .and_then(WriterSession::new)
            .map(|w| Self(Mutex::new(w)))
            .map_err(|e| error(py, e))
    }
    #[staticmethod]
    fn extraction(py: Python<'_>, path: PathBuf, options: &str, limits: &str) -> PyResult<Self> {
        WriterSession::extraction(path, options, limits)
            .map(|s| Self(Mutex::new(s)))
            .map_err(|e| error(py, e))
    }
    #[pyo3(signature=(metadata))]
    fn extract_entry(&self, py: Python<'_>, metadata: Option<&str>) -> PyResult<()> {
        locked(&self.0)?
            .extract_entry(metadata)
            .map_err(|e| error(py, e))
    }
    fn close(&self, py: Python<'_>) -> PyResult<()> {
        py.detach(|| {
            locked(&self.0)?.close();
            Ok(())
        })
    }
    #[pyo3(signature=(metadata))]
    fn entry(&self, py: Python<'_>, metadata: Option<&str>) -> PyResult<()> {
        let meta = metadata
            .map(adapter::decode)
            .transpose()
            .map_err(|e| error(py, e))?;
        locked(&self.0)?.entry(meta).map_err(|e| error(py, e))
    }
    #[pyo3(signature=(data))]
    fn data(&self, py: Python<'_>, data: Option<&[u8]>) -> PyResult<()> {
        locked(&self.0)?
            .data(data.map(<[u8]>::to_vec))
            .map_err(|e| error(py, e))
    }
    fn event<'py>(&self, py: Python<'py>) -> PyResult<WriterReply<'py>> {
        let event = py
            .detach(|| -> PyResult<_> { Ok(locked(&self.0)?.event()) })?
            .map_err(|e| error(py, e))?;
        Ok(match event {
            WriterEvent::Extracted(status) => (status, None, None),
            WriterEvent::Entry => ("entry", None, None),
            WriterEvent::Data => ("data", None, None),
            WriterEvent::Output(b) => ("output", Some(PyBytes::new(py, &b)), None),
            WriterEvent::Completed(e) => (
                "completed",
                None,
                Some(adapter::encode(&e).map_err(|e| error(py, e))?),
            ),
            WriterEvent::Done => ("done", None, None),
        })
    }
}
#[pyfunction]
fn planned_length(py: Python<'_>, options: &str, entries: &str) -> PyResult<Option<u64>> {
    adapter::planned_length(options, entries).map_err(|e| error(py, e))
}
pub(super) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("ArchiveError", m.py().get_type::<ArchiveError>())?;
    m.add_function(wrap_pyfunction!(open_reader, m)?)?;
    m.add_class::<NativeReader>()?;
    m.add_function(wrap_pyfunction!(planned_length, m)?)?;
    m.add_class::<NativeWriter>()?;
    m.add_class::<NativeMember>()?;
    Ok(())
}
