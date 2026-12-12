//! Perceptual hash binding operations.

use anyfiles_image::hash::{HashAlgorithm, HashOptions, ImageHash as CoreImageHash, Wavelet};
use pyo3::prelude::*;
use pyo3::types::{PyString, PyTuple};

use crate::codec::with_loaded;
use crate::error::to_py_err;
use crate::py::{TupleArgs, TupleBuilder, arg, as_str, as_tuple, py_opt_str, py_u32, take};

#[inline(never)]
fn hash_to_py(py: Python<'_>, hash: &CoreImageHash) -> PyResult<Py<PyAny>> {
    let mut t = TupleBuilder::with_capacity(py, 4);
    t.push(py_opt_str(py, hash.algorithm().map(HashAlgorithm::as_str)));
    t.push_u32(hash.rows());
    t.push_u32(hash.columns());
    t.push_str(hash.hex());
    t.finish()
}

enum HashOperand {
    Hash(CoreImageHash),
    Hex(String),
}

impl HashOperand {
    #[inline(never)]
    fn from_py(py: Python<'_>, val: Borrowed<'_, '_, PyAny>) -> PyResult<Self> {
        if let Ok(hex) = val.cast::<PyString>() {
            return Ok(Self::Hex(hex.to_str()?.to_owned()));
        }
        let tuple = as_tuple(val)?;
        let mut r = TupleArgs::new(&tuple);
        let rows = r.u32(0);
        let columns = r.u32(1);
        let hex_obj = r.item(2);
        let algorithm = r.opt_enum(HashAlgorithm::ALL, 3);
        r.check()?;
        let hex_obj = take(hex_obj);
        let hex = as_str(&hex_obj)?;
        let hash = CoreImageHash::from_hex(hex, Some(rows), Some(columns), algorithm)
            .map_err(|error| to_py_err(py, error))?;
        Ok(Self::Hash(hash))
    }
}

#[inline(never)]
pub(crate) fn hash_image_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let specs_tuple = as_tuple(arg(args, 1)?)?;
    let mut options = Vec::with_capacity(specs_tuple.len());
    for i in 0..specs_tuple.len() {
        let tuple = as_tuple(arg(&specs_tuple, i)?)?;
        let mut r = TupleArgs::new(&tuple);
        let algorithm = r.enum_val(HashAlgorithm::ALL, 0);
        let mut spec = HashOptions::new(algorithm);
        spec.hash_size = r.opt_u32(1);
        spec.high_freq_factor = r.opt_u32(2);
        spec.image_scale = r.opt_u32(3);
        spec.wavelet = r.opt_enum(Wavelet::ALL, 4);
        spec.remove_max_haar_ll = r.opt_bool(5);
        spec.bin_bits = r.opt_u32(6);
        r.check()?;
        spec.check().map_err(|error| to_py_err(py, error))?;
        options.push(spec);
    }
    let mut results = Vec::new();
    with_loaded(py, arg(args, 0)?, arg(args, 2)?, &mut |image| {
        results = anyfiles_image::hash::hash_image_many(image, &options)?;
        Ok(())
    })?;
    let mut out = TupleBuilder::with_capacity(py, results.len());
    for hash in &results {
        out.push(hash_to_py(py, hash)?);
    }
    out.finish()
}

#[inline(never)]
pub(crate) fn hash_from_hex_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let mut r = TupleArgs::new(args);
    let hex_obj = r.item(0);
    let rows = r.opt_u32(1);
    let columns = r.opt_u32(2);
    let algorithm = r.opt_enum(HashAlgorithm::ALL, 3);
    r.check()?;
    let hex_obj = take(hex_obj);
    let hex = as_str(&hex_obj)?;
    let hash = CoreImageHash::from_hex(hex, rows, columns, algorithm)
        .map_err(|error| to_py_err(py, error))?;
    hash_to_py(py, &hash)
}

#[inline(never)]
pub(crate) fn hash_distance_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let a = HashOperand::from_py(py, arg(args, 0)?)?;
    let b = HashOperand::from_py(py, arg(args, 1)?)?;
    let result = py.detach(|| match (&a, &b) {
        (HashOperand::Hash(a), HashOperand::Hash(b)) => a.distance(b),
        (HashOperand::Hash(a), HashOperand::Hex(b)) => a.distance_to_hex(b),
        (HashOperand::Hex(a), HashOperand::Hash(b)) => b.distance_to_hex(a),
        (HashOperand::Hex(a), HashOperand::Hex(b)) => anyfiles_image::hash::hex_distance(a, b),
    });
    let dist = result.map_err(|error| to_py_err(py, error))?;
    Ok(py_u32(py, dist))
}
