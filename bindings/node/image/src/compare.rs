//! Image comparison (pixelmatch) binding helpers.

use anyfiles_image::compare::{
    Algorithm, CompareImagesOptions, DiffOutput, ImageInput as CoreImageInput,
};
use napi::bindgen_prelude::*;

use crate::codec::{
    Bytes, InputHandle, parse_color_array, parse_decode_options, parse_encode_options,
    parse_opt_color, rect_to_js,
};
use crate::js::{Args, BindingResult, JsArray};
use crate::{JobInputs, JobOp};

pub(crate) struct ParsedCompareOptions {
    compare: anyfiles_image::compare::CompareOptions<'static>,
    decode: anyfiles_image::DecodeOptions,
    diff: DiffOutput,
    decoded: bool,
}

impl ParsedCompareOptions {
    fn core<'a>(&self, ignore_mask: Option<&'a [u8]>) -> CompareImagesOptions<'a> {
        let mut compare = self.compare.clone();
        compare.ignore_mask = ignore_mask;
        let mut options = CompareImagesOptions::default();
        options.compare = compare;
        options.decode = self.decode.clone();
        options.diff = self.diff.clone();
        options.decoded = self.decoded;
        options
    }
}

#[inline(never)]
pub(crate) fn compare_result_to_js<'env>(
    env: &'env Env,
    output: anyfiles_image::compare::CompareImagesResult,
) -> Result<Unknown<'env>> {
    let result = output.result;
    let mut out = JsArray::new(env, 10);
    out.push_u32(result.width);
    out.push_u32(result.height);
    out.push_f64(result.diff_pixels as f64);
    out.push_f64(result.antialiased_pixels as f64);
    out.push_opt_f64(result.window_diff_pixels.map(|count| count as f64));
    match result.diff_bounds {
        Some(rect) => {
            let v = rect_to_js(env, rect);
            out.push_result(v);
        }
        None => out.push_null(),
    }
    out.push_opt_raw_image(output.diff_image.as_ref());
    out.push_opt_bytes(output.diff_encoded.as_deref());
    out.push_opt_raw_image(output.decoded_a.as_ref());
    out.push_opt_raw_image(output.decoded_b.as_ref());
    out.finish()
}

#[inline(never)]
pub(crate) fn parse_compare_job<'env>(args: &Array<'env>) -> Result<(JobInputs<'env>, JobOp)> {
    let mut r = Args::new(args);
    let a_arr = r.req_array(0);
    let b_arr = r.req_array(1);
    let mut compare = anyfiles_image::compare::CompareOptions::default();
    compare.algorithm = r.req_enum(Algorithm::ALL, 2);
    compare.threshold = r.req_f64(3);
    compare.include_aa = r.req_bool(4);
    compare.alpha = r.req_f64(5);
    let aa_color = r.req_array(6);
    let diff_color = r.req_array(7);
    compare.diff_mask = r.req_bool(9);
    compare.checkerboard = r.req_bool(10);
    compare.window_size = r.opt_u32(11);
    let mask = r.opt_bytes(12).map(Bytes::Borrowed);
    let decode_arr = r.opt_array(13);
    let diff_raw = r.req_bool(14);
    let diff_enc = if diff_raw { None } else { r.opt_array(15) };
    let decoded = r.req_bool(16);
    r.check()?;
    compare.aa_color = parse_color_array(&aa_color.unwrap())?;
    compare.diff_color = parse_color_array(&diff_color.unwrap())?;
    compare.diff_color_alt = parse_opt_color(args, 8)?;
    let decode = parse_decode_options(decode_arr)?;
    let diff = if diff_raw {
        DiffOutput::Raw
    } else {
        match diff_enc {
            None => DiffOutput::None,
            Some(encode) => DiffOutput::Encoded(parse_encode_options(&encode)?),
        }
    };
    Ok((
        JobInputs::Two {
            a: InputHandle::new(&a_arr.unwrap())?,
            b: InputHandle::new(&b_arr.unwrap())?,
            mask,
        },
        JobOp::Compare(ParsedCompareOptions {
            compare,
            decode,
            diff,
            decoded,
        }),
    ))
}

#[inline(never)]
pub(crate) fn run_compare(
    a: CoreImageInput<'_>,
    b: CoreImageInput<'_>,
    mask: Option<&[u8]>,
    options: &ParsedCompareOptions,
) -> BindingResult<anyfiles_image::compare::CompareImagesResult> {
    Ok(anyfiles_image::compare::compare_images(
        a,
        b,
        &options.core(mask),
    )?)
}
