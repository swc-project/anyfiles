//! Event adapter for sequential scans.
use anyfiles_archive::{adapter, scan::ScanSession};
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;
use std::sync::Mutex;

#[pyclass(frozen, module = "anyfiles_archive._native")]
pub struct NativeScan(Mutex<ScanSession>);
type Reply<'py> = (
    &'static str,
    Option<u64>,
    usize,
    Option<String>,
    Option<Bound<'py, PyBytes>>,
);
#[pymethods]
impl NativeScan {
    #[new]
    #[pyo3(signature=(size, options))]
    fn new(py: Python<'_>, size: Option<u64>, options: &str) -> PyResult<Self> {
        let s = adapter::open_options(options)
            .and_then(|opts| ScanSession::new(size, opts))
            .map_err(|e| super::processing::error(py, e))?;
        Ok(Self(Mutex::new(s)))
    }
    fn request(&self, py: Python<'_>, chunk: bool) -> PyResult<()> {
        let mut s = self
            .0
            .lock()
            .map_err(|_| PyRuntimeError::new_err("scan interrupted"))?;
        (if chunk { s.chunk() } else { s.advance() }).map_err(|e| super::processing::error(py, e))
    }
    fn data(&self, py: Python<'_>, bytes: &[u8]) -> PyResult<()> {
        self.0
            .lock()
            .map_err(|_| PyRuntimeError::new_err("scan interrupted"))?
            .data(bytes.to_vec())
            .map_err(|e| super::processing::error(py, e))
    }
    fn event<'py>(&self, py: Python<'py>) -> PyResult<Reply<'py>> {
        let reply = py
            .detach(|| -> PyResult<_> {
                let mut s = self
                    .0
                    .lock()
                    .map_err(|_| PyRuntimeError::new_err("scan interrupted"))?;
                Ok(adapter::scan_reply(&mut s))
            })?
            .map_err(|e| super::processing::error(py, e))?;
        Ok((
            reply.kind,
            reply.offset,
            reply.length,
            reply.metadata,
            reply.bytes.map(|b| PyBytes::new(py, &b)),
        ))
    }
}
