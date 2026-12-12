//! SSIM binding operation.

use pyo3::prelude::*;
use pyo3::types::PyTuple;

use crate::codec::{Input, decode_options_from, opt_raw_image_to_py};
use crate::error::to_py_err;
use crate::py::{TupleBuilder, arg, extract_bool};

#[inline(never)]
pub(crate) fn ssim_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let mut options = anyfiles_image::ssim::SsimOptions::default();
    options.map = extract_bool(arg(args, 2)?)?;
    options.decode = decode_options_from(arg(args, 3)?)?;
    let a = Input::from_py(arg(args, 0)?)?;
    let b = Input::from_py(arg(args, 1)?)?;
    let (a, b) = (a.core(), b.core());
    let result = py
        .detach(|| anyfiles_image::ssim::ssim_images(a, b, &options))
        .map_err(|error| to_py_err(py, error))?;
    let mut out = TupleBuilder::with_capacity(py, 2);
    out.push_f64(result.ssim);
    out.push(opt_raw_image_to_py(py, result.map)?);
    out.finish()
}
