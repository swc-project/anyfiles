//! Private adapters for the public archive processing module.
use std::fs::File;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyfiles_archive::{self as core, Archive, MemberReader, Source, adapter};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyModule};

pyo3::create_exception!(
    anyfiles_archive,
    ArchiveError,
    PyValueError,
    "An archive processing error."
);
fn error(py: Python<'_>, e: core::Error) -> PyErr {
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
pub(super) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("ArchiveError", m.py().get_type::<ArchiveError>())?;
    m.add_function(wrap_pyfunction!(open_reader, m)?)?;
    m.add_class::<NativeReader>()?;
    m.add_class::<NativeMember>()?;
    Ok(())
}
