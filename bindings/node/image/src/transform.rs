//! Resize, crop, and alpha bounds binding helpers.

use anyfiles_image::compare::ImageInput as CoreImageInput;
use anyfiles_image::{ImageOutput, OutputImage, ResizeFilter, ResizeFit};
use napi::bindgen_prelude::*;

use crate::codec::{InputHandle, parse_decode_options, parse_output};
use crate::js::{Args, BindingResult};
use crate::{JobInputs, JobOp};

pub(crate) fn resize_dimensions(args: &Array<'_>) -> BindingResult<anyfiles_image::Dimensions> {
    let mut r = Args::new(args);
    let source = anyfiles_image::Dimensions {
        width: r.req_u32(0),
        height: r.req_u32(1),
    };
    let mut options = anyfiles_image::ResizeOptions::new(r.opt_u32(2), r.opt_u32(3));
    options.fit = r.req_enum(ResizeFit::ALL, 4);
    r.check()?;
    Ok(anyfiles_image::resize_dimensions(source, &options)?)
}

pub(crate) enum Transform {
    Resize(anyfiles_image::ResizeOptions),
    Crop(anyfiles_image::Rect),
}

#[inline(never)]
pub(crate) fn parse_transform_job<'env>(
    args: &Array<'env>,
    is_crop: bool,
) -> Result<(JobInputs<'env>, JobOp)> {
    let mut r = Args::new(args);
    let input_arr = r.req_array(0);
    let transform = if is_crop {
        Transform::Crop(anyfiles_image::Rect {
            x: r.req_u32(1),
            y: r.req_u32(2),
            width: r.req_u32(3),
            height: r.req_u32(4),
        })
    } else {
        let mut resize = anyfiles_image::ResizeOptions::new(r.opt_u32(1), r.opt_u32(2));
        resize.fit = r.req_enum(ResizeFit::ALL, 3);
        resize.filter = r.req_enum(ResizeFilter::ALL, 4);
        Transform::Resize(resize)
    };
    let decode_arr = r.opt_array(5);
    let output_arr = r.opt_array(6);
    r.check()?;
    Ok((
        JobInputs::one(InputHandle::new(&input_arr.unwrap())?),
        JobOp::Transform {
            decode: parse_decode_options(decode_arr)?,
            output: parse_output(output_arr)?,
            transform,
        },
    ))
}

#[inline(never)]
pub(crate) fn run_transform(
    input: CoreImageInput<'_>,
    decode: &anyfiles_image::DecodeOptions,
    output: &ImageOutput,
    transform: &Transform,
) -> BindingResult<OutputImage> {
    let loaded = input.load(decode)?;
    let image = match transform {
        Transform::Resize(options) => anyfiles_image::resize(loaded.image(), options)?,
        Transform::Crop(rect) => anyfiles_image::crop(loaded.image(), *rect)?,
    };
    Ok(output.write(image)?)
}

#[inline(never)]
pub(crate) fn parse_alpha_bounds_job<'env>(args: &Array<'env>) -> Result<(JobInputs<'env>, JobOp)> {
    let mut r = Args::new(args);
    let input_arr = r.req_array(0);
    let min_alpha = r.req_u32(1) as u8;
    let decode_arr = r.opt_array(2);
    r.check()?;
    Ok((
        JobInputs::one(InputHandle::new(&input_arr.unwrap())?),
        JobOp::AlphaBounds {
            decode: parse_decode_options(decode_arr)?,
            min_alpha,
        },
    ))
}

#[inline(never)]
pub(crate) fn run_alpha_bounds(
    input: CoreImageInput<'_>,
    decode: &anyfiles_image::DecodeOptions,
    min_alpha: u8,
) -> BindingResult<Option<anyfiles_image::Rect>> {
    let loaded = input.load(decode)?;
    Ok(anyfiles_image::alpha_bounds(loaded.image(), min_alpha))
}
