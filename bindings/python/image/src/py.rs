//! PyO3 tuple building and argument extraction helpers.

use std::path::PathBuf;

use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyString, PyTuple};

use crate::error::value_error;

#[inline(never)]
fn py_tuple(py: Python<'_>, items: Vec<Py<PyAny>>) -> PyResult<Py<PyAny>> {
    Ok(PyTuple::new(py, items)?.into_any().unbind())
}

/// Builds a Python tuple incrementally so error paths drop one `Vec` instead
/// of generating partial-array drop glue for every `?`.
pub(crate) struct TupleBuilder<'py> {
    py: Python<'py>,
    items: Vec<Py<PyAny>>,
}

impl<'py> TupleBuilder<'py> {
    #[inline(never)]
    pub(crate) fn with_capacity(py: Python<'py>, cap: usize) -> Self {
        Self {
            py,
            items: Vec::with_capacity(cap),
        }
    }

    #[inline(never)]
    pub(crate) fn push(&mut self, value: Py<PyAny>) {
        self.items.push(value);
    }

    #[inline(never)]
    pub(crate) fn push_none(&mut self) {
        self.items.push(self.py.None());
    }

    #[inline(never)]
    pub(crate) fn push_u64(&mut self, value: u64) {
        self.items.push(py_u64(self.py, value));
    }

    #[inline]
    pub(crate) fn push_u32(&mut self, value: u32) {
        self.push_u64(u64::from(value));
    }

    #[inline(never)]
    pub(crate) fn push_f64(&mut self, value: f64) {
        self.items.push(py_f64(self.py, value));
    }

    #[inline(never)]
    pub(crate) fn push_opt_f64(&mut self, value: Option<f64>) {
        match value {
            Some(value) => self.push_f64(value),
            None => self.push_none(),
        }
    }

    #[inline(never)]
    pub(crate) fn push_str(&mut self, value: &str) {
        self.items.push(py_str(self.py, value));
    }

    #[inline(never)]
    pub(crate) fn push_bool(&mut self, value: bool) {
        self.items.push(py_bool(self.py, value));
    }

    #[inline(never)]
    pub(crate) fn push_bytes(&mut self, data: &[u8]) {
        self.items.push(py_bytes(self.py, data));
    }

    #[inline(never)]
    pub(crate) fn finish(self) -> PyResult<Py<PyAny>> {
        py_tuple(self.py, self.items)
    }
}

#[inline(never)]
pub(crate) fn py_str(py: Python<'_>, value: &str) -> Py<PyAny> {
    PyString::new(py, value).into_any().unbind()
}

#[inline(never)]
pub(crate) fn py_opt_str(py: Python<'_>, value: Option<&str>) -> Py<PyAny> {
    match value {
        Some(value) => py_str(py, value),
        None => py.None(),
    }
}

#[inline(never)]
pub(crate) fn py_bool(py: Python<'_>, value: bool) -> Py<PyAny> {
    PyBool::new(py, value).to_owned().into_any().unbind()
}

#[inline]
pub(crate) fn py_u32(py: Python<'_>, value: u32) -> Py<PyAny> {
    py_u64(py, u64::from(value))
}

#[inline(never)]
pub(crate) fn py_i32(py: Python<'_>, value: i32) -> Py<PyAny> {
    let Ok(obj) = value.into_pyobject(py);
    obj.into_any().unbind()
}

#[inline(never)]
pub(crate) fn py_u64(py: Python<'_>, value: u64) -> Py<PyAny> {
    let Ok(obj) = value.into_pyobject(py);
    obj.into_any().unbind()
}

#[inline(never)]
pub(crate) fn py_f64(py: Python<'_>, value: f64) -> Py<PyAny> {
    let Ok(obj) = value.into_pyobject(py);
    obj.into_any().unbind()
}

#[inline(never)]
pub(crate) fn py_bytes(py: Python<'_>, data: &[u8]) -> Py<PyAny> {
    PyBytes::new(py, data).into_any().unbind()
}

#[inline(never)]
pub(crate) fn as_tuple<'a, 'py>(
    val: Borrowed<'a, 'py, PyAny>,
) -> PyResult<Borrowed<'a, 'py, PyTuple>> {
    Ok(val.cast::<PyTuple>()?)
}

#[inline(never)]
pub(crate) fn as_bytes<'a, 'py>(
    val: Borrowed<'a, 'py, PyAny>,
) -> PyResult<Borrowed<'a, 'py, PyBytes>> {
    Ok(val.cast::<PyBytes>()?)
}

#[inline(never)]
pub(crate) fn as_str<'a>(val: &'a Bound<'_, PyAny>) -> PyResult<&'a str> {
    val.cast::<PyString>()?.to_str()
}

#[inline(never)]
pub(crate) fn arg<'a, 'py>(
    args: &'a Bound<'py, PyTuple>,
    index: usize,
) -> PyResult<Borrowed<'a, 'py, PyAny>> {
    args.get_borrowed_item(index)
}

#[inline(never)]
pub(crate) fn extract_u64(val: Borrowed<'_, '_, PyAny>) -> PyResult<u64> {
    val.extract()
}

#[inline(never)]
pub(crate) fn extract_u32(val: Borrowed<'_, '_, PyAny>) -> PyResult<u32> {
    u32::try_from(extract_u64(val)?).map_err(|_| value_error("integer out of range"))
}

#[inline(never)]
pub(crate) fn extract_bool(val: Borrowed<'_, '_, PyAny>) -> PyResult<bool> {
    Ok(val.cast::<PyBool>()?.is_true())
}

#[inline(never)]
pub(crate) fn extract_f64(val: Borrowed<'_, '_, PyAny>) -> PyResult<f64> {
    val.extract()
}

#[inline(never)]
pub(crate) fn extract_path(val: Borrowed<'_, '_, PyAny>) -> PyResult<PathBuf> {
    val.extract()
}

/// Reads items from a Python tuple while keeping the first error sticky until
/// [`check`] or [`finish`], avoiding per-field `?` branches and unwind drop glue.
pub(crate) struct TupleArgs<'a, 'py> {
    tuple: &'a Bound<'py, PyTuple>,
    err: Option<PyErr>,
}

impl<'a, 'py> TupleArgs<'a, 'py> {
    #[inline]
    pub(crate) fn new(tuple: &'a Bound<'py, PyTuple>) -> Self {
        Self { tuple, err: None }
    }

    #[inline(never)]
    pub(crate) fn fail(&mut self, err: PyErr) {
        if self.err.is_none() {
            self.err = Some(err);
        }
    }

    #[inline]
    fn capture<T>(&mut self, result: PyResult<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(err) => {
                self.fail(err);
                None
            }
        }
    }

    #[inline(never)]
    pub(crate) fn item(&mut self, index: usize) -> Option<Borrowed<'a, 'py, PyAny>> {
        if self.err.is_some() {
            return None;
        }
        self.capture(self.tuple.get_borrowed_item(index))
    }

    #[inline(never)]
    pub(crate) fn opt_item(&mut self, index: usize) -> Option<Borrowed<'a, 'py, PyAny>> {
        let val = self.item(index)?;
        if val.is_none() { None } else { Some(val) }
    }

    #[inline(never)]
    pub(crate) fn u64(&mut self, index: usize) -> u64 {
        let Some(val) = self.item(index) else {
            return 0;
        };
        self.capture(extract_u64(val)).unwrap_or(0)
    }

    #[inline(never)]
    pub(crate) fn u32(&mut self, index: usize) -> u32 {
        let Some(val) = self.item(index) else {
            return 0;
        };
        self.capture(extract_u32(val)).unwrap_or(0)
    }

    #[inline(never)]
    pub(crate) fn opt_u32(&mut self, index: usize) -> Option<u32> {
        let val = self.opt_item(index)?;
        self.capture(extract_u32(val))
    }

    #[inline(never)]
    pub(crate) fn opt_u8(&mut self, index: usize) -> Option<u8> {
        // `__init__.py` checks the range.
        self.opt_u32(index).map(|value| value as u8)
    }

    #[inline(never)]
    pub(crate) fn bool(&mut self, index: usize) -> bool {
        let Some(val) = self.item(index) else {
            return false;
        };
        self.capture(extract_bool(val)).unwrap_or(false)
    }

    #[inline(never)]
    pub(crate) fn opt_bool(&mut self, index: usize) -> Option<bool> {
        let val = self.opt_item(index)?;
        self.capture(extract_bool(val))
    }

    #[inline(never)]
    pub(crate) fn f64(&mut self, index: usize) -> f64 {
        let Some(val) = self.item(index) else {
            return 0.0;
        };
        self.capture(extract_f64(val)).unwrap_or(0.0)
    }

    #[inline(never)]
    pub(crate) fn opt_f64(&mut self, index: usize) -> Option<f64> {
        let val = self.opt_item(index)?;
        self.capture(extract_f64(val))
    }

    #[inline(never)]
    pub(crate) fn bytes(&mut self, index: usize) -> Option<Borrowed<'a, 'py, PyBytes>> {
        let val = self.item(index)?;
        self.capture(as_bytes(val))
    }

    #[inline(never)]
    pub(crate) fn opt_bytes(&mut self, index: usize) -> Option<Borrowed<'a, 'py, PyBytes>> {
        let val = self.opt_item(index)?;
        self.capture(as_bytes(val))
    }

    #[inline(never)]
    pub(crate) fn opt_tuple(&mut self, index: usize) -> Option<Borrowed<'a, 'py, PyTuple>> {
        let val = self.opt_item(index)?;
        self.capture(as_tuple(val))
    }

    #[inline(never)]
    fn enum_idx(&mut self, len: usize, index: usize) -> usize {
        let idx = self.u32(index) as usize;
        if self.err.is_some() {
            return 0;
        }
        if idx < len {
            idx
        } else {
            self.fail(value_error("invalid option code"));
            0
        }
    }

    #[inline(never)]
    fn opt_enum_idx(&mut self, len: usize, index: usize) -> Option<usize> {
        let code = self.opt_u32(index)? as usize;
        if code < len {
            Some(code)
        } else {
            self.fail(value_error("invalid option code"));
            None
        }
    }

    #[inline]
    pub(crate) fn enum_val<T: Copy>(&mut self, all: &[T], index: usize) -> T {
        all[self.enum_idx(all.len(), index)]
    }

    #[inline]
    pub(crate) fn opt_enum<T: Copy>(&mut self, all: &[T], index: usize) -> Option<T> {
        self.opt_enum_idx(all.len(), index).map(|idx| all[idx])
    }

    #[inline(never)]
    pub(crate) fn check(self) -> PyResult<()> {
        match self.err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    #[inline]
    pub(crate) fn finish<T>(self, value: T) -> PyResult<T> {
        self.check()?;
        Ok(value)
    }
}

#[cold]
#[inline(never)]
fn checked_none() -> ! {
    unreachable!("TupleArgs::check succeeded")
}

#[inline]
pub(crate) fn take<T>(value: Option<T>) -> T {
    match value {
        Some(value) => value,
        None => checked_none(),
    }
}

#[inline(never)]
pub(crate) fn arg_opt_enum_idx(
    args: &Bound<'_, PyTuple>,
    index: usize,
    len: usize,
) -> PyResult<Option<usize>> {
    let mut r = TupleArgs::new(args);
    let idx = r.opt_enum_idx(len, index);
    r.finish(idx)
}

#[inline]
pub(crate) fn arg_opt_enum<T: Copy>(
    all: &[T],
    args: &Bound<'_, PyTuple>,
    index: usize,
) -> PyResult<Option<T>> {
    Ok(arg_opt_enum_idx(args, index, all.len())?.map(|idx| all[idx]))
}

#[inline(never)]
pub(crate) fn arg_bytes<'a, 'py>(
    args: &'a Bound<'py, PyTuple>,
    index: usize,
) -> PyResult<Borrowed<'a, 'py, PyBytes>> {
    as_bytes(arg(args, index)?)
}
