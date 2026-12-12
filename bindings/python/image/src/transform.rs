//! Resize, crop, and alpha bounds binding operations.

use anyfiles_image::{ImageError, ImageOutput, OutputImage, ResizeFilter, ResizeFit};
use pyo3::prelude::*;
use pyo3::types::PyTuple;

use crate::codec::{image_output_from, raw_image_to_py, rect_to_py, with_loaded};
use crate::py::{TupleArgs, arg, extract_u32, py_bytes, take};

pub(crate) fn resize_dimensions(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let mut r = TupleArgs::new(args);
    let source = anyfiles_image::Dimensions {
        width: r.u32(0),
        height: r.u32(1),
    };
    let mut options = anyfiles_image::ResizeOptions::new(r.opt_u32(2), r.opt_u32(3));
    options.fit = r.enum_val(ResizeFit::ALL, 4);
    r.check()?;
    let target = anyfiles_image::resize_dimensions(source, &options)
        .map_err(|error| crate::error::to_py_err(py, error))?;
    let mut result = crate::py::TupleBuilder::with_capacity(py, 2);
    result.push_u32(target.width);
    result.push_u32(target.height);
    result.finish()
}

#[inline(never)]
fn transform_image(
    py: Python<'_>,
    image: Borrowed<'_, '_, PyAny>,
    decode: Borrowed<'_, '_, PyAny>,
    output: ImageOutput,
    transform: &(
         dyn Fn(anyfiles_image::RawImageRef<'_>) -> Result<anyfiles_image::RawImage, ImageError>
             + Sync
     ),
) -> PyResult<Py<PyAny>> {
    let mut result = None;
    with_loaded(py, image, decode, &mut |image| {
        result = Some(output.write(transform(image)?)?);
        Ok(())
    })?;
    match result {
        Some(OutputImage::Raw(image)) => raw_image_to_py(py, image),
        Some(OutputImage::Encoded(data)) => Ok(py_bytes(py, &data)),
        None => unreachable!("set when with_loaded succeeds"),
    }
}

#[inline(never)]
pub(crate) fn transform_op(
    py: Python<'_>,
    args: &Bound<'_, PyTuple>,
    is_crop: bool,
) -> PyResult<Py<PyAny>> {
    let mut r = TupleArgs::new(args);
    let image_arg = r.item(0);
    let decode_arg = r.item(5);
    let output_arg = r.item(6);
    if is_crop {
        let rect = anyfiles_image::Rect {
            x: r.u32(1),
            y: r.u32(2),
            width: r.u32(3),
            height: r.u32(4),
        };
        r.check()?;
        let output = image_output_from(take(output_arg))?;
        transform_image(py, take(image_arg), take(decode_arg), output, &|image| {
            anyfiles_image::crop(image, rect)
        })
    } else {
        let mut options = anyfiles_image::ResizeOptions::new(r.opt_u32(1), r.opt_u32(2));
        options.fit = r.enum_val(ResizeFit::ALL, 3);
        options.filter = r.enum_val(ResizeFilter::ALL, 4);
        r.check()?;
        let output = image_output_from(take(output_arg))?;
        transform_image(py, take(image_arg), take(decode_arg), output, &|image| {
            anyfiles_image::resize(image, &options)
        })
    }
}

#[inline(never)]
pub(crate) fn alpha_bounds_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let min_alpha = extract_u32(arg(args, 1)?)? as u8;
    let mut rect = None;
    with_loaded(py, arg(args, 0)?, arg(args, 2)?, &mut |image| {
        rect = anyfiles_image::alpha_bounds(image, min_alpha);
        Ok(())
    })?;
    match rect {
        Some(rect) => rect_to_py(py, rect),
        None => Ok(py.None()),
    }
}
