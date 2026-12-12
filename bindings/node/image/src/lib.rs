//! Node.js binding for `anyfiles_image`.

#![deny(clippy::all)]

mod codec;
mod compare;
mod hash;
mod js;
mod palette;
mod ssim;
mod transform;

use std::io;

use anyfiles::image::ImageFormat;
use anyfiles_image::compare::ImageInput as CoreImageInput;
use anyfiles_image::hash::{HashOptions, ImageHash as CoreImageHash};
use anyfiles_image::palette as pal;
use anyfiles_image::{ImageOutput, OutputImage};
use anyfiles_malloc as _;
use anyfiles_napi::async_task;
use napi::ScopedTask;
use napi::bindgen_prelude::*;
use napi_derive::napi;

use crate::codec::{
    Bytes, InputHandle, RawImageHandle, decoded_image_to_js, detected_format_to_js,
    image_info_to_js, list_format_support, parse_decode_options, parse_encode_options,
    raw_image_to_js, read_info_options, rect_to_js,
};
use crate::compare::{ParsedCompareOptions, compare_result_to_js, parse_compare_job, run_compare};
use crate::hash::{hash_distance, hash_result_to_js, parse_hash_job, run_hash};
use crate::js::{
    BindingError, BindingResult, arg_opt_array, arg_req_array, arg_req_bytes, arg_req_str,
    io_error, js_buffer, js_str, js_u32, null_value, sync_result, to_js_error,
};
use crate::palette::{
    EncodeIndexedJob, ExtractKind, PaletteInputHandle, RemapKind, nearest_color,
    palette_colors_to_js, palette_constants, palette_result_to_js, parse_extract_job,
    parse_remap_job, remap_palette, run_extract, run_remap, select_swatches, swatches_to_js,
};
use crate::ssim::{parse_ssim_job, run_ssim, ssim_result_to_js};
use crate::transform::{
    Transform, parse_alpha_bounds_job, parse_transform_job, run_alpha_bounds, run_transform,
};

// ---------------------------------------------------------------------------
// Native entry point
// ---------------------------------------------------------------------------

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
const OP_HASH_DISTANCE: u32 = 15;
const OP_PALETTE_CONSTANTS: u32 = 16;
const OP_EXTRACT_PALETTE: u32 = 17;
const OP_EXTRACT_SWATCHES: u32 = 18;
const OP_SELECT_SWATCHES: u32 = 19;
const OP_APPLY_PALETTE: u32 = 20;
const OP_QUANTIZE: u32 = 21;
const OP_NEAREST_COLOR: u32 = 22;
const OP_REMAP_PALETTE: u32 = 23;
const OP_ENCODE_INDEXED: u32 = 24;
const OP_RESIZE_DIMENSIONS: u32 = 25;

/// Dispatches all image operations through a single native entry point so
/// `catch_unwind` and napi callback boilerplate are compiled once.
#[napi(catch_unwind)]
pub fn invoke<'env>(
    env: &'env Env,
    op: u32,
    is_async: bool,
    args: Array<'env>,
) -> Result<Unknown<'env>> {
    invoke_inner(env, op, is_async, args)
}

#[inline(never)]
fn invoke_inner<'env>(
    env: &'env Env,
    op: u32,
    is_async: bool,
    args: Array<'env>,
) -> Result<Unknown<'env>> {
    match op {
        OP_DETECT_PREFIX_LEN => {
            let data = arg_req_bytes(&args, 0)?;
            let len = u32::try_from(anyfiles::image::detect_prefix_len(data)).unwrap_or(u32::MAX);
            js_u32(env, len)
        }
        OP_RESIZE_DIMENSIONS => {
            let dimensions = sync_result(env, transform::resize_dimensions(&args))?;
            js::dimensions_object(env, dimensions)
        }
        OP_FORMAT_SUPPORT => js_str(env, &list_format_support()),
        OP_HASH_DISTANCE => {
            let distance = sync_result(env, hash_distance(&args))?;
            js_u32(env, distance)
        }
        OP_PALETTE_CONSTANTS => palette_constants(env),
        OP_SELECT_SWATCHES => select_swatches(env, &args),
        OP_NEAREST_COLOR => nearest_color(env, &args),
        OP_REMAP_PALETTE => remap_palette(env, &args),
        _ => dispatch_job(env, is_async, build_job(op, &args)),
    }
}

#[inline(never)]
fn build_job<'env>(op: u32, args: &Array<'env>) -> BindingResult<Job<'env>> {
    let (inputs, op) = match op {
        OP_DETECT => (
            JobInputs::Prefix(Bytes::Borrowed(arg_req_bytes(args, 0)?)),
            JobOp::Detect,
        ),
        OP_DETECT_FILE => (JobInputs::None, JobOp::DetectFile(arg_req_str(args, 0)?)),
        OP_READ_IMAGE_INFO => (
            JobInputs::encoded(arg_req_bytes(args, 0)?),
            JobOp::ReadInfo(read_info_options(arg_opt_array(args, 1)?)?),
        ),
        OP_READ_IMAGE_INFO_FILE => (
            JobInputs::None,
            JobOp::ReadInfoFile {
                path: arg_req_str(args, 0)?,
                options: read_info_options(arg_opt_array(args, 1)?)?,
            },
        ),
        OP_DECODE => (
            JobInputs::encoded(arg_req_bytes(args, 0)?),
            JobOp::Decode(parse_decode_options(arg_opt_array(args, 1)?)?),
        ),
        OP_DECODE_FILE => (
            JobInputs::None,
            JobOp::DecodeFile {
                path: arg_req_str(args, 0)?,
                options: parse_decode_options(arg_opt_array(args, 1)?)?,
            },
        ),
        OP_ENCODE => (
            JobInputs::raw(RawImageHandle::new(&arg_req_array(args, 0)?)?),
            JobOp::Encode(parse_encode_options(&arg_req_array(args, 1)?)?),
        ),
        OP_COMPARE_IMAGES => parse_compare_job(args)?,
        OP_SSIM => parse_ssim_job(args)?,
        OP_RESIZE | OP_CROP => parse_transform_job(args, op == OP_CROP)?,
        OP_ALPHA_BOUNDS => parse_alpha_bounds_job(args)?,
        OP_HASH_IMAGE => parse_hash_job(args)?,
        OP_EXTRACT_PALETTE | OP_EXTRACT_SWATCHES => {
            parse_extract_job(args, op == OP_EXTRACT_SWATCHES)?
        }
        OP_APPLY_PALETTE | OP_QUANTIZE => parse_remap_job(args, op == OP_QUANTIZE)?,
        OP_ENCODE_INDEXED => (
            JobInputs::None,
            JobOp::EncodeIndexed(EncodeIndexedJob::new(args)?),
        ),
        _ => return Err(Error::from_status(Status::InvalidArg).into()),
    };
    Ok(Job { inputs, op })
}

// ---------------------------------------------------------------------------
// Jobs on the thread pool
// ---------------------------------------------------------------------------

pub(crate) enum JobInputs<'env> {
    None,
    Prefix(Bytes<'env>),
    One(PaletteInputHandle<'env>),
    Two {
        a: InputHandle<'env>,
        b: InputHandle<'env>,
        mask: Option<Bytes<'env>>,
    },
    Many(Vec<PaletteInputHandle<'env>>),
}

impl<'env> JobInputs<'env> {
    fn encoded(data: &'env [u8]) -> Self {
        Self::One(PaletteInputHandle {
            input: InputHandle::Encoded(Bytes::Borrowed(data)),
            png_color_type: None,
        })
    }

    fn raw(image: RawImageHandle<'env>) -> Self {
        Self::One(PaletteInputHandle {
            input: InputHandle::Raw(image),
            png_color_type: None,
        })
    }

    pub(crate) fn one(input: InputHandle<'env>) -> Self {
        Self::One(PaletteInputHandle {
            input,
            png_color_type: None,
        })
    }

    #[inline(never)]
    fn into_owned(self) -> JobInputs<'static> {
        match self {
            Self::None => JobInputs::None,
            Self::Prefix(data) => JobInputs::Prefix(data.into_owned_prefix()),
            Self::One(input) => JobInputs::One(input.into_owned()),
            Self::Two { a, b, mask } => JobInputs::Two {
                a: a.into_owned(),
                b: b.into_owned(),
                mask: mask.map(Bytes::into_owned),
            },
            Self::Many(images) => {
                let mut owned = Vec::with_capacity(images.len());
                for image in images {
                    owned.push(image.into_owned());
                }
                JobInputs::Many(owned)
            }
        }
    }

    fn encoded_bytes(&self) -> &[u8] {
        match self {
            Self::Prefix(data)
            | Self::One(PaletteInputHandle {
                input: InputHandle::Encoded(data),
                ..
            }) => data.as_slice(),
            _ => unreachable!(),
        }
    }

    fn raw_image(&self) -> anyfiles_image::RawImageRef<'_> {
        match self {
            Self::One(PaletteInputHandle {
                input: InputHandle::Raw(image),
                ..
            }) => image.image(),
            _ => unreachable!(),
        }
    }

    fn one_core(&self) -> CoreImageInput<'_> {
        match self {
            Self::One(input) => input.input.core(),
            _ => unreachable!(),
        }
    }

    fn one_palette(&self) -> pal::PaletteImage<'_> {
        match self {
            Self::One(input) => input.core(),
            _ => unreachable!(),
        }
    }

    fn two(&self) -> (CoreImageInput<'_>, CoreImageInput<'_>, Option<&[u8]>) {
        match self {
            Self::Two { a, b, mask } => (a.core(), b.core(), mask.as_ref().map(Bytes::as_slice)),
            _ => unreachable!(),
        }
    }

    fn many(&self) -> &[PaletteInputHandle<'env>] {
        match self {
            Self::Many(images) => images,
            _ => unreachable!(),
        }
    }
}

pub(crate) enum JobOp {
    Detect,
    DetectFile(String),
    ReadInfo(anyfiles_image::ReadInfoOptions),
    ReadInfoFile {
        path: String,
        options: anyfiles_image::ReadInfoOptions,
    },
    Decode(anyfiles_image::DecodeOptions),
    DecodeFile {
        path: String,
        options: anyfiles_image::DecodeOptions,
    },
    Encode(anyfiles_image::EncodeOptions),
    Compare(ParsedCompareOptions),
    Ssim(anyfiles_image::ssim::SsimOptions),
    Transform {
        decode: anyfiles_image::DecodeOptions,
        output: ImageOutput,
        transform: Transform,
    },
    AlphaBounds {
        decode: anyfiles_image::DecodeOptions,
        min_alpha: u8,
    },
    Hash {
        decode: anyfiles_image::DecodeOptions,
        options: Vec<HashOptions>,
    },
    EncodeIndexed(EncodeIndexedJob),
    Extract {
        list: bool,
        kind: ExtractKind,
    },
    Remap(RemapKind),
}

struct Job<'env> {
    inputs: JobInputs<'env>,
    op: JobOp,
}

pub(crate) enum JobOutput {
    Detect(Option<ImageFormat>),
    ReadInfo(anyfiles_image::ImageInfo),
    Decode(anyfiles_image::DecodedImage),
    Encode(Vec<u8>),
    Compare(anyfiles_image::compare::CompareImagesResult),
    Ssim(anyfiles_image::ssim::SsimResult),
    Transform(OutputImage),
    AlphaBounds(Option<anyfiles_image::Rect>),
    Hash(Vec<CoreImageHash>),
    Palette(Vec<pal::PaletteColor>),
    Swatches(Box<pal::Swatches>),
    PaletteImage(pal::PaletteResult),
}

impl<'env> Job<'env> {
    fn into_owned(self) -> Job<'static> {
        Job {
            inputs: self.inputs.into_owned(),
            op: self.op,
        }
    }

    #[inline(never)]
    fn run(&self) -> io::Result<BindingResult<JobOutput>> {
        Ok(match &self.op {
            JobOp::Detect => Ok(JobOutput::Detect(anyfiles::image::detect(
                self.inputs.encoded_bytes(),
            ))),
            JobOp::DetectFile(path) => Ok(JobOutput::Detect(anyfiles::image::detect_file(path)?)),
            JobOp::ReadInfo(options) => {
                anyfiles_image::read_info(self.inputs.encoded_bytes(), options)
                    .map(JobOutput::ReadInfo)
                    .map_err(BindingError::from)
            }
            JobOp::ReadInfoFile { path, options } => anyfiles_image::read_info_file(path, options)?
                .map(JobOutput::ReadInfo)
                .map_err(BindingError::from),
            JobOp::Decode(options) => anyfiles_image::decode(self.inputs.encoded_bytes(), options)
                .map(JobOutput::Decode)
                .map_err(BindingError::from),
            JobOp::DecodeFile { path, options } => anyfiles_image::decode_file(path, options)?
                .map(JobOutput::Decode)
                .map_err(BindingError::from),
            JobOp::Encode(options) => anyfiles_image::encode(self.inputs.raw_image(), options)
                .map(JobOutput::Encode)
                .map_err(BindingError::from),
            JobOp::Compare(options) => {
                let (a, b, mask) = self.inputs.two();
                run_compare(a, b, mask, options).map(JobOutput::Compare)
            }
            JobOp::Ssim(options) => {
                let (a, b, _) = self.inputs.two();
                run_ssim(a, b, options).map(JobOutput::Ssim)
            }
            JobOp::Transform {
                decode,
                output,
                transform,
            } => run_transform(self.inputs.one_core(), decode, output, transform)
                .map(JobOutput::Transform),
            JobOp::AlphaBounds { decode, min_alpha } => {
                run_alpha_bounds(self.inputs.one_core(), decode, *min_alpha)
                    .map(JobOutput::AlphaBounds)
            }
            JobOp::Hash { decode, options } => {
                run_hash(self.inputs.one_core(), decode, options).map(JobOutput::Hash)
            }
            JobOp::EncodeIndexed(job) => job.run().map(JobOutput::Encode),
            JobOp::Extract { list, kind } => run_extract(self.inputs.many(), *list, kind),
            JobOp::Remap(kind) => {
                run_remap(self.inputs.one_palette(), kind).map(JobOutput::PaletteImage)
            }
        })
    }

    fn path(&self) -> &str {
        match &self.op {
            JobOp::DetectFile(path)
            | JobOp::ReadInfoFile { path, .. }
            | JobOp::DecodeFile { path, .. } => path,
            _ => "",
        }
    }
}

#[inline(never)]
fn resolve_job_output<'env>(
    env: &'env Env,
    output: io::Result<BindingResult<JobOutput>>,
    path: &str,
) -> Result<Unknown<'env>> {
    let output = match output {
        Ok(result) => result.map_err(|error| to_js_error(env, error))?,
        Err(error) => return Err(io_error(env, error, path)),
    };
    match output {
        JobOutput::Detect(Some(format)) => detected_format_to_js(env, format),
        JobOutput::Detect(None) => null_value(env),
        JobOutput::ReadInfo(info) => image_info_to_js(env, info),
        JobOutput::Decode(decoded) => decoded_image_to_js(env, decoded),
        JobOutput::Encode(data) => js_buffer(env, &data),
        JobOutput::Compare(output) => compare_result_to_js(env, output),
        JobOutput::Ssim(output) => ssim_result_to_js(env, output),
        JobOutput::Transform(OutputImage::Raw(image)) => raw_image_to_js(env, &image),
        JobOutput::Transform(OutputImage::Encoded(data)) => js_buffer(env, &data),
        JobOutput::AlphaBounds(Some(rect)) => rect_to_js(env, rect),
        JobOutput::AlphaBounds(None) => null_value(env),
        JobOutput::Hash(hashes) => hash_result_to_js(env, hashes),
        JobOutput::Palette(colors) => palette_colors_to_js(env, &colors),
        JobOutput::Swatches(swatches) => swatches_to_js(env, &swatches),
        JobOutput::PaletteImage(result) => palette_result_to_js(env, result),
    }
}

struct JobTask {
    job: Job<'static>,
}

impl<'env> ScopedTask<'env> for JobTask {
    type Output = io::Result<BindingResult<JobOutput>>;
    type JsValue = Unknown<'env>;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(self.job.run())
    }

    fn resolve(&mut self, env: &'env Env, output: Self::Output) -> Result<Self::JsValue> {
        resolve_job_output(env, output, self.job.path())
    }
}

#[inline(never)]
fn spawn_unknown<'env>(env: &'env Env, job: Job<'static>) -> Result<Unknown<'env>> {
    async_task(JobTask { job }).into_unknown(env)
}

#[inline(never)]
fn dispatch_job<'env>(
    env: &'env Env,
    is_async: bool,
    job: BindingResult<Job<'env>>,
) -> Result<Unknown<'env>> {
    let job = sync_result(env, job)?;
    if is_async {
        spawn_unknown(env, job.into_owned())
    } else {
        let output = job.run();
        resolve_job_output(env, output, job.path())
    }
}
