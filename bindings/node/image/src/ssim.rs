//! SSIM binding helpers.

use anyfiles_image::compare::ImageInput as CoreImageInput;
use napi::bindgen_prelude::*;

use crate::codec::{InputHandle, parse_decode_options};
use crate::js::{Args, BindingResult, JsArray};
use crate::{JobInputs, JobOp};

#[inline(never)]
pub(crate) fn ssim_result_to_js<'env>(
    env: &'env Env,
    result: anyfiles_image::ssim::SsimResult,
) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, 2);
    out.push_f64(result.ssim);
    out.push_opt_raw_image(result.map.as_ref());
    out.finish()
}

#[inline(never)]
pub(crate) fn parse_ssim_job<'env>(args: &Array<'env>) -> Result<(JobInputs<'env>, JobOp)> {
    let mut r = Args::new(args);
    let a_arr = r.req_array(0);
    let b_arr = r.req_array(1);
    let mut core = anyfiles_image::ssim::SsimOptions::default();
    core.map = r.req_bool(2);
    let decode_arr = r.opt_array(3);
    r.check()?;
    core.decode = parse_decode_options(decode_arr)?;
    Ok((
        JobInputs::Two {
            a: InputHandle::new(&a_arr.unwrap())?,
            b: InputHandle::new(&b_arr.unwrap())?,
            mask: None,
        },
        JobOp::Ssim(core),
    ))
}

#[inline(never)]
pub(crate) fn run_ssim(
    a: CoreImageInput<'_>,
    b: CoreImageInput<'_>,
    options: &anyfiles_image::ssim::SsimOptions,
) -> BindingResult<anyfiles_image::ssim::SsimResult> {
    Ok(anyfiles_image::ssim::ssim_images(a, b, options)?)
}
