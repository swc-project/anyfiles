//! Python binding for `anyfiles_image`.

mod codec;
mod compare;
mod error;
mod hash;
mod palette;
mod py;
mod ssim;
mod transform;

use anyfiles_malloc as _;
use pyo3::prelude::*;
use pyo3::types::PyTuple;

pub(crate) use crate::codec::{
    Input, decode_options_from, encode_options_from, raw_image_to_py, raw_ref,
};
pub(crate) use crate::error::{to_py_err, value_error};
pub(crate) use crate::py::{
    TupleArgs, TupleBuilder, arg, arg_opt_enum, as_bytes, as_tuple, extract_u64, py_bytes, take,
};

const OP_DETECT: u32 = 0;
const OP_DETECT_PREFIX_LEN: u32 = 1;
const OP_DETECT_FILE: u32 = 2;
const OP_FORMAT_SUPPORT: u32 = 3;
const OP_READ_IMAGE_INFO: u32 = 4;
const OP_READ_IMAGE_INFO_FILE: u32 = 5;
const OP_DECODE: u32 = 6;
const OP_DECODE_FILE: u32 = 7;
const OP_ENCODE: u32 = 8;
const OP_COMPARE_IMAGES: u32 = 9;
const OP_SSIM: u32 = 10;
const OP_RESIZE: u32 = 11;
const OP_CROP: u32 = 12;
const OP_ALPHA_BOUNDS: u32 = 13;
const OP_HASH_IMAGE: u32 = 14;
const OP_HASH_FROM_HEX: u32 = 15;
const OP_HASH_DISTANCE: u32 = 16;
// The palette operations, 17 through 25, are in `palette.rs`.
const OP_RESIZE_DIMENSIONS: u32 = 26;

#[pyfunction]
#[pyo3(signature = (*call_args))]
fn invoke(py: Python<'_>, call_args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    invoke_inner(py, call_args)
}

#[inline(never)]
fn invoke_inner(py: Python<'_>, call_args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let op = py::extract_u32(arg(call_args, 0)?)?;
    let args = as_tuple(arg(call_args, 1)?)?;
    match op {
        OP_DETECT => codec::detect_op(py, &args),
        OP_DETECT_PREFIX_LEN => codec::detect_prefix_len_op(py, &args),
        OP_DETECT_FILE => codec::detect_file_op(py, &args),
        OP_FORMAT_SUPPORT => codec::format_support_op(py),
        OP_READ_IMAGE_INFO => codec::read_image_info_op(py, &args),
        OP_READ_IMAGE_INFO_FILE => codec::read_image_info_file_op(py, &args),
        OP_DECODE => codec::decode_op(py, &args),
        OP_DECODE_FILE => codec::decode_file_op(py, &args),
        OP_ENCODE => codec::encode_op(py, &args),
        OP_COMPARE_IMAGES => compare::compare_images_op(py, &args),
        OP_SSIM => ssim::ssim_op(py, &args),
        OP_RESIZE_DIMENSIONS => transform::resize_dimensions(py, &args),
        OP_RESIZE | OP_CROP => transform::transform_op(py, &args, op == OP_CROP),
        OP_ALPHA_BOUNDS => transform::alpha_bounds_op(py, &args),
        OP_HASH_IMAGE => hash::hash_image_op(py, &args),
        OP_HASH_FROM_HEX => hash::hash_from_hex_op(py, &args),
        OP_HASH_DISTANCE => hash::hash_distance_op(py, &args),
        _ => palette::invoke(py, op, &args),
    }
}

#[pymodule(name = "_native")]
fn anyfiles_image_python(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(invoke, m)?)?;
    Ok(())
}
