//! Perceptual hash binding helpers.

use anyfiles_image::compare::ImageInput as CoreImageInput;
use anyfiles_image::hash::{HashAlgorithm, HashOptions, ImageHash as CoreImageHash, Wavelet};
use napi::bindgen_prelude::*;

use crate::codec::{InputHandle, parse_decode_options};
use crate::js::{Args, BindingResult, JsArray, arg_opt_array, arg_req_array};
use crate::{JobInputs, JobOp};

#[inline(never)]
pub(crate) fn parse_hash_job<'env>(args: &Array<'env>) -> BindingResult<(JobInputs<'env>, JobOp)> {
    let specs = arg_req_array(args, 1)?;
    let len = specs.len();
    let mut parsed = Vec::with_capacity(len as usize);
    for index in 0..len {
        let item = arg_req_array(&specs, index)?;
        let mut r = Args::new(&item);
        let algorithm = r.req_enum(HashAlgorithm::ALL, 0);
        let mut spec = HashOptions::new(algorithm);
        spec.hash_size = r.opt_u32(1);
        spec.high_freq_factor = r.opt_u32(2);
        spec.image_scale = r.opt_u32(3);
        spec.wavelet = r.opt_enum(Wavelet::ALL, 4);
        spec.remove_max_haar_ll = r.opt_bool(5);
        spec.bin_bits = r.opt_u32(6);
        r.check()?;
        spec.check()?;
        parsed.push(spec);
    }
    Ok((
        JobInputs::one(InputHandle::new(&arg_req_array(args, 0)?)?),
        JobOp::Hash {
            decode: parse_decode_options(arg_opt_array(args, 2)?)?,
            options: parsed,
        },
    ))
}

#[inline(never)]
pub(crate) fn run_hash(
    input: CoreImageInput<'_>,
    decode: &anyfiles_image::DecodeOptions,
    options: &[HashOptions],
) -> BindingResult<Vec<CoreImageHash>> {
    let loaded = input.load(decode)?;
    Ok(anyfiles_image::hash::hash_image_many(
        loaded.image(),
        options,
    )?)
}

#[inline(never)]
pub(crate) fn hash_result_to_js<'env>(
    env: &'env Env,
    hashes: Vec<CoreImageHash>,
) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, hashes.len() as u32);
    for hash in hashes {
        let mut item = JsArray::new(env, 4);
        item.push_str(
            hash.algorithm()
                .map(HashAlgorithm::as_str)
                .unwrap_or_default(),
        );
        item.push_u32(hash.rows());
        item.push_u32(hash.columns());
        item.push_str(hash.hex());
        let entry = item.finish();
        out.push_result(entry);
    }
    out.finish()
}

enum ParsedHashInput {
    Hash(CoreImageHash),
    Hex(String),
}

#[inline(never)]
fn parse_hash_input(input: &Array<'_>) -> BindingResult<ParsedHashInput> {
    let mut r = Args::new(input);
    let hex = r.req_str(0);
    if input.len() == 1 {
        r.check()?;
        return Ok(ParsedHashInput::Hex(hex));
    }
    let rows = r.req_u32(1);
    let columns = r.req_u32(2);
    let algorithm = r.opt_enum(HashAlgorithm::ALL, 3);
    r.check()?;
    Ok(ParsedHashInput::Hash(CoreImageHash::from_hex(
        &hex,
        Some(rows),
        Some(columns),
        algorithm,
    )?))
}

#[inline(never)]
pub(crate) fn hash_distance(args: &Array<'_>) -> BindingResult<u32> {
    let a = parse_hash_input(&arg_req_array(args, 0)?)?;
    let b = parse_hash_input(&arg_req_array(args, 1)?)?;
    Ok(match (a, b) {
        (ParsedHashInput::Hash(a), ParsedHashInput::Hash(b)) => a.distance(&b)?,
        (ParsedHashInput::Hex(a), ParsedHashInput::Hex(b)) => {
            anyfiles_image::hash::hex_distance(&a, &b)?
        }
        (ParsedHashInput::Hex(a), ParsedHashInput::Hash(b)) => b.distance_to_hex(&a)?,
        (ParsedHashInput::Hash(a), ParsedHashInput::Hex(b)) => a.distance_to_hex(&b)?,
    })
}
