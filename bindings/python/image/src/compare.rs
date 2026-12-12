//! Image comparison (pixelmatch) binding operation.

use anyfiles_image::LoadedImage;
use anyfiles_image::compare::{
    Algorithm, CompareImagesOptions, CompareImagesResult, DiffOutput, ImageInput,
};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyBytes, PyTuple};

use crate::codec::{
    Input, decode_options_from, encode_options_from, opt_raw_image_to_py, parse_color_tuple,
    parse_opt_color, rect_to_py,
};
use crate::error::to_py_err;
use crate::py::{TupleArgs, TupleBuilder, py_bytes, take};

#[inline(never)]
fn diff_output_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<DiffOutput> {
    if val.is_none() {
        return Ok(DiffOutput::None);
    }
    if let Ok(b) = val.cast::<PyBool>() {
        return Ok(if b.is_true() {
            DiffOutput::Raw
        } else {
            DiffOutput::None
        });
    }
    Ok(DiffOutput::Encoded(encode_options_from(val)?))
}

#[inline(never)]
fn compare_result_to_py(
    py: Python<'_>,
    result: anyfiles_image::compare::CompareResult,
    diff_image: Py<PyAny>,
    diff_encoded: Py<PyAny>,
    decoded_a: Option<anyfiles_image::RawImage>,
    decoded_b: Option<anyfiles_image::RawImage>,
) -> PyResult<Py<PyAny>> {
    let mut t = TupleBuilder::with_capacity(py, 10);
    t.push_u32(result.width);
    t.push_u32(result.height);
    t.push_u64(result.diff_pixels);
    t.push_u64(result.antialiased_pixels);
    match result.window_diff_pixels {
        Some(value) => t.push_u64(value),
        None => t.push_none(),
    }
    t.push(match result.diff_bounds {
        Some(rect) => rect_to_py(py, rect)?,
        None => py.None(),
    });
    t.push(diff_image);
    t.push(diff_encoded);
    t.push(opt_raw_image_to_py(py, decoded_a)?);
    t.push(opt_raw_image_to_py(py, decoded_b)?);
    t.finish()
}

#[inline(never)]
pub(crate) fn compare_images_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let mut r = TupleArgs::new(args);
    let a_arg = r.item(0);
    let b_arg = r.item(1);
    let mut compare = anyfiles_image::compare::CompareOptions::default();
    compare.algorithm = r.enum_val(Algorithm::ALL, 2);
    compare.threshold = r.f64(3);
    compare.include_aa = r.bool(4);
    compare.alpha = r.f64(5);
    let aa_color = r.item(6);
    let diff_color = r.item(7);
    let diff_color_alt = r.item(8);
    compare.diff_mask = r.bool(9);
    compare.checkerboard = r.bool(10);
    compare.window_size = r.opt_u32(11);
    let ignore_mask = r.opt_bytes(12);
    let decode_arg = r.item(13);
    let diff_arg = r.item(14);
    let decoded = r.bool(15);
    r.check()?;

    compare.aa_color = parse_color_tuple(take(aa_color))?;
    compare.diff_color = parse_color_tuple(take(diff_color))?;
    compare.diff_color_alt = parse_opt_color(take(diff_color_alt))?;
    compare.ignore_mask = ignore_mask.as_ref().map(|mask| mask.as_bytes());

    let mut options = CompareImagesOptions::default();
    options.compare = compare;
    options.diff = diff_output_from(take(diff_arg))?;
    options.decoded = decoded;
    options.decode = decode_options_from(take(decode_arg))?;
    let in_a = Input::from_py(take(a_arg))?;
    let in_b = Input::from_py(take(b_arg))?;
    let (a, b) = (in_a.core(), in_b.core());
    if let DiffOutput::Raw = options.diff {
        let (a, b) = py
            .detach(|| ImageInput::load_pair(a, b, &options.decode))
            .map_err(|error| to_py_err(py, error))?;
        let (image_a, image_b) = (a.image(), b.image());
        let mut result = None;
        let data = PyBytes::new_with(py, image_a.data().len(), |output| {
            let compared = py.detach(|| {
                anyfiles_image::compare::compare(image_a, image_b, Some(output), &options.compare)
            });
            result = Some(compared.map_err(|error| to_py_err(py, error))?);
            Ok(())
        })?;
        let result = result.expect("set when new_with succeeds");
        let mut diff_image = TupleBuilder::with_capacity(py, 3);
        diff_image.push_u32(image_a.width());
        diff_image.push_u32(image_a.height());
        diff_image.push(data.into_any().unbind());
        let diff_image = diff_image.finish()?;
        let take_decoded = |image: LoadedImage<'_>| match image {
            LoadedImage::Owned(image) if options.decoded => Some(image),
            _ => None,
        };
        return compare_result_to_py(
            py,
            result,
            diff_image,
            py.None(),
            take_decoded(a),
            take_decoded(b),
        );
    }

    let CompareImagesResult {
        result,
        diff_image,
        diff_encoded,
        decoded_a,
        decoded_b,
        ..
    } = py
        .detach(|| anyfiles_image::compare::compare_images(a, b, &options))
        .map_err(|error| to_py_err(py, error))?;
    let diff_image = opt_raw_image_to_py(py, diff_image)?;
    let diff_encoded = match diff_encoded {
        Some(data) => py_bytes(py, &data),
        None => py.None(),
    };
    compare_result_to_py(py, result, diff_image, diff_encoded, decoded_a, decoded_b)
}
