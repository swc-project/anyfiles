//! Node.js binding for `anyfiles_image`.

#![deny(clippy::all)]

use std::io;

use anyfiles::image::ImageFormat;
use anyfiles::source::errno_name;
use anyfiles_image::compare::{
    Algorithm, CompareImagesOptions, DiffOutput, ImageInput as CoreImageInput,
};
use anyfiles_image::hash::{HashAlgorithm, HashOptions, ImageHash as CoreImageHash, Wavelet};
use anyfiles_image::jpeg::{JpegChromaSubsampling, JpegEncodeColorType, JpegEncodeOptions};
use anyfiles_image::png::{
    PngCompression, PngDecodeOptions, PngEncodeColorType, PngEncodeOptions, PngFilter,
};
use anyfiles_image::{
    FormatDetails, ImageError, ImageOutput, Orientation, OutputImage, PixelFormat, ResizeFilter,
    ResizeFit,
};
use anyfiles_napi::async_task;
use napi::ScopedTask;
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Array and value helpers
// ---------------------------------------------------------------------------

#[inline(never)]
fn set_str(object: &mut Object<'_>, field: &str, value: &str) -> Result<()> {
    object.set(field, value)
}

#[inline(never)]
fn set_u32(object: &mut Object<'_>, field: &str, value: u32) -> Result<()> {
    object.set(field, value)
}

#[inline(never)]
fn set_unknown(object: &mut Object<'_>, field: &str, value: Unknown<'_>) -> Result<()> {
    object.set(field, value)
}

#[inline(never)]
fn null_value<'env>(env: &'env Env) -> Result<Unknown<'env>> {
    Null.into_unknown(env)
}

#[inline(never)]
fn js_str<'env>(env: &'env Env, value: &str) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
fn js_u32<'env>(env: &'env Env, value: u32) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
fn js_f64<'env>(env: &'env Env, value: f64) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
fn js_bool<'env>(env: &'env Env, value: bool) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
fn js_array<'env>(env: &'env Env, items: Vec<Unknown<'env>>) -> Result<Unknown<'env>> {
    let mut array = env.create_array(items.len() as u32)?;
    for (index, item) in items.into_iter().enumerate() {
        array.set(index as u32, item)?;
    }
    Ok(array.coerce_to_object()?.to_unknown())
}

#[inline(never)]
fn arg_opt_bytes(args: &Array<'_>, index: u32) -> Result<Option<Uint8Array>> {
    Ok(args.get::<Option<Uint8Array>>(index)?.flatten())
}

#[inline(never)]
fn arg_req_bytes(args: &Array<'_>, index: u32) -> Result<Uint8Array> {
    arg_opt_bytes(args, index)?.ok_or_else(|| Error::from_status(Status::ObjectExpected))
}

#[inline(never)]
fn arg_req_str(args: &Array<'_>, index: u32) -> Result<String> {
    args.get::<Option<String>>(index)?
        .flatten()
        .ok_or_else(|| Error::from_status(Status::StringExpected))
}

#[inline(never)]
fn arg_opt_bool(args: &Array<'_>, index: u32) -> Result<Option<bool>> {
    Ok(args.get::<Option<bool>>(index)?.flatten())
}

#[inline(never)]
fn arg_req_bool(args: &Array<'_>, index: u32) -> Result<bool> {
    arg_opt_bool(args, index)?.ok_or_else(|| Error::from_status(Status::BooleanExpected))
}

#[inline(never)]
fn arg_opt_u32(args: &Array<'_>, index: u32) -> Result<Option<u32>> {
    Ok(args.get::<Option<u32>>(index)?.flatten())
}

#[inline(never)]
fn arg_req_u32(args: &Array<'_>, index: u32) -> Result<u32> {
    arg_opt_u32(args, index)?.ok_or_else(|| Error::from_status(Status::NumberExpected))
}

#[inline(never)]
fn arg_req_f64(args: &Array<'_>, index: u32) -> Result<f64> {
    args.get::<Option<f64>>(index)?
        .flatten()
        .ok_or_else(|| Error::from_status(Status::NumberExpected))
}

#[inline(never)]
fn arg_opt_array<'env>(args: &Array<'env>, index: u32) -> Result<Option<Array<'env>>> {
    Ok(args.get::<Option<Array<'env>>>(index)?.flatten())
}

#[inline(never)]
fn arg_req_array<'env>(args: &Array<'env>, index: u32) -> Result<Array<'env>> {
    arg_opt_array(args, index)?.ok_or_else(|| Error::from_status(Status::ArrayExpected))
}

fn enum_at<T: Copy>(all: &[T], index: u32) -> Result<T> {
    all.get(index as usize)
        .copied()
        .ok_or_else(|| Error::from_status(Status::InvalidArg))
}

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

/// Dispatches all image operations through a single native entry point so
/// `catch_unwind` and napi callback boilerplate are compiled once.
#[napi(catch_unwind)]
pub fn invoke<'env>(
    env: &'env Env,
    op: u32,
    is_async: bool,
    args: Array<'env>,
) -> Result<Unknown<'env>> {
    match op {
        OP_DETECT => {
            let data = arg_req_bytes(&args, 0)?;
            if is_async {
                let len = anyfiles::image::detect_prefix_len(&data).min(data.len());
                spawn_unknown(env, Job::Detect(data[..len].to_vec()))
            } else {
                resolve_job_output(
                    env,
                    Ok(Ok(JobOutput::Detect(anyfiles::image::detect(&data)))),
                    "",
                )
            }
        }
        OP_DETECT_PREFIX_LEN => {
            let data = arg_req_bytes(&args, 0)?;
            let len = u32::try_from(anyfiles::image::detect_prefix_len(&data)).unwrap_or(u32::MAX);
            js_u32(env, len)
        }
        OP_DETECT_FILE => {
            let path = arg_req_str(&args, 0)?;
            dispatch_job(env, is_async, Ok(Job::DetectFile(path)))
        }
        OP_FORMAT_SUPPORT => js_str(env, &list_format_support()),
        OP_READ_IMAGE_INFO => {
            let data = arg_req_bytes(&args, 0)?;
            let options = read_info_options(arg_opt_array(&args, 1)?)?;
            if is_async {
                spawn_unknown(
                    env,
                    Job::ReadInfo {
                        data: data.to_vec(),
                        options,
                    },
                )
            } else {
                let output = Ok(anyfiles_image::read_info(&data, &options)
                    .map(JobOutput::ReadInfo)
                    .map_err(BindingError::from));
                resolve_job_output(env, output, "")
            }
        }
        OP_READ_IMAGE_INFO_FILE => {
            let path = arg_req_str(&args, 0)?;
            let options = read_info_options(arg_opt_array(&args, 1)?)?;
            dispatch_job(env, is_async, Ok(Job::ReadInfoFile { path, options }))
        }
        OP_DECODE => {
            let data = arg_req_bytes(&args, 0)?;
            let options = parse_decode_options(arg_opt_array(&args, 1)?)?;
            if is_async {
                spawn_unknown(
                    env,
                    Job::Decode {
                        data: data.to_vec(),
                        options,
                    },
                )
            } else {
                let output = Ok(anyfiles_image::decode(&data, &options)
                    .map(JobOutput::Decode)
                    .map_err(BindingError::from));
                resolve_job_output(env, output, "")
            }
        }
        OP_DECODE_FILE => {
            let path = arg_req_str(&args, 0)?;
            let options = parse_decode_options(arg_opt_array(&args, 1)?)?;
            dispatch_job(env, is_async, Ok(Job::DecodeFile { path, options }))
        }
        OP_ENCODE => {
            let image = RawImageHandle::new(&arg_req_array(&args, 0)?)?;
            let options = parse_encode_options(&arg_req_array(&args, 1)?)?;
            dispatch_job(env, is_async, Ok(Job::Encode(EncodeJob { image, options })))
        }
        OP_COMPARE_IMAGES => {
            let job = CompareJob::new(&args)?;
            dispatch_job(env, is_async, Ok(Job::Compare(job)))
        }
        OP_SSIM => {
            let job = SsimJob::new(&args)?;
            dispatch_job(env, is_async, Ok(Job::Ssim(job)))
        }
        OP_RESIZE => {
            let job = TransformJob::resize(&args)?;
            dispatch_job(env, is_async, Ok(Job::Transform(job)))
        }
        OP_CROP => {
            let job = TransformJob::crop(&args)?;
            dispatch_job(env, is_async, Ok(Job::Transform(job)))
        }
        OP_ALPHA_BOUNDS => {
            let job = AlphaBoundsJob::new(&args)?;
            dispatch_job(env, is_async, Ok(Job::AlphaBounds(job)))
        }
        OP_HASH_IMAGE => {
            let job = HashJob::new(&args);
            dispatch_job(env, is_async, job.map(Job::Hash))
        }
        OP_HASH_DISTANCE => {
            let distance = sync_result(env, hash_distance(&args))?;
            js_u32(env, distance)
        }
        _ => Err(Error::from_status(Status::InvalidArg)),
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

enum BindingError {
    Image(ImageError),
    Napi(Error),
}

impl From<ImageError> for BindingError {
    fn from(error: ImageError) -> Self {
        Self::Image(error)
    }
}

impl From<Error> for BindingError {
    fn from(error: Error) -> Self {
        Self::Napi(error)
    }
}

type BindingResult<T> = std::result::Result<T, BindingError>;

fn dimensions_object<'env>(
    env: &'env Env,
    dimensions: anyfiles_image::Dimensions,
) -> Result<Unknown<'env>> {
    let mut object = Object::new(env)?;
    set_u32(&mut object, "width", dimensions.width)?;
    set_u32(&mut object, "height", dimensions.height)?;
    Ok(object.to_unknown())
}

/// Makes a JavaScript `Error` with a `code` property, and the `format`,
/// `input`, `expected`, and `actual` properties when they apply.
#[cold]
#[inline(never)]
fn to_js_error(env: &Env, error: BindingError) -> Error {
    let error = match error {
        BindingError::Napi(error) => return error,
        BindingError::Image(error) => error,
    };
    let build = || -> Result<Error> {
        let mut object = env.create_error(Error::from_reason(error.to_string()))?;
        set_str(&mut object, "code", error.code())?;
        if let Some(format) = error.format() {
            set_str(&mut object, "format", format.as_str())?;
        }
        if let Some(input) = error.input() {
            set_str(&mut object, "input", input.as_str())?;
        }
        if let ImageError::SizeMismatch { expected, actual } = error.without_input() {
            let expected = dimensions_object(env, *expected)?;
            let actual = dimensions_object(env, *actual)?;
            set_unknown(&mut object, "expected", expected)?;
            set_unknown(&mut object, "actual", actual)?;
        }
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

fn sync_result<T>(env: &Env, result: BindingResult<T>) -> Result<T> {
    result.map_err(|error| to_js_error(env, error))
}

/// Makes a JavaScript `Error` for an I/O error on the file at `path`.
#[cold]
#[inline(never)]
fn io_error(env: &Env, error: io::Error, path: &str) -> Error {
    let build = || -> Result<Error> {
        let code = errno_name(&error);
        let message = match code {
            Some(code) => format!("{code}: {error}, '{path}'"),
            None => format!("{error}, '{path}'"),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        set_str(&mut object, "code", code.unwrap_or("ERR_IO"))?;
        set_str(&mut object, "path", path)?;
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

// ---------------------------------------------------------------------------
// Option decoding (from validated JS arrays)
// ---------------------------------------------------------------------------

#[inline(never)]
fn parse_formats(formats: Option<Array<'_>>) -> Result<Option<Vec<ImageFormat>>> {
    let Some(formats) = formats else {
        return Ok(None);
    };
    let len = formats.len();
    let mut out = Vec::with_capacity(len as usize);
    for index in 0..len {
        out.push(enum_at(ImageFormat::ALL, arg_req_u32(&formats, index)?)?);
    }
    Ok(Some(out))
}

#[inline(never)]
fn read_info_options(formats: Option<Array<'_>>) -> Result<anyfiles_image::ReadInfoOptions> {
    let mut core = anyfiles_image::ReadInfoOptions::default();
    core.formats = parse_formats(formats)?;
    Ok(core)
}

#[inline(never)]
fn parse_decode_options(options: Option<Array<'_>>) -> Result<anyfiles_image::DecodeOptions> {
    let mut core = anyfiles_image::DecodeOptions::default();
    let Some(options) = options else {
        return Ok(core);
    };
    core.formats = parse_formats(arg_opt_array(&options, 0)?)?;
    core.max_pixels = arg_req_f64(&options, 1)? as u64;
    core.orientation = enum_at(Orientation::ALL, arg_req_u32(&options, 2)?)?;
    let mut png = PngDecodeOptions::default();
    png.check_crc = arg_req_bool(&options, 3)?;
    core.png = png;
    Ok(core)
}

#[inline(never)]
fn parse_color_array(color: &Array<'_>) -> Result<[u8; 3]> {
    Ok([
        arg_req_u32(color, 0)? as u8,
        arg_req_u32(color, 1)? as u8,
        arg_req_u32(color, 2)? as u8,
    ])
}

#[inline(never)]
fn parse_opt_color(args: &Array<'_>, index: u32) -> Result<Option<[u8; 3]>> {
    match arg_opt_array(args, index)? {
        Some(color) => Ok(Some(parse_color_array(&color)?)),
        None => Ok(None),
    }
}

#[inline(never)]
fn parse_encode_options(options: &Array<'_>) -> Result<anyfiles_image::EncodeOptions> {
    match arg_req_u32(options, 0)? {
        0 => {
            let mut png = PngEncodeOptions::default();
            png.color_type = Some(enum_at(PngEncodeColorType::ALL, arg_req_u32(options, 1)?)?);
            png.compression = enum_at(PngCompression::ALL, arg_req_u32(options, 2)?)?;
            png.filter = arg_opt_u32(options, 3)?
                .map(|code| enum_at(PngFilter::ALL, code))
                .transpose()?;
            png.background = parse_opt_color(options, 4)?;
            Ok(anyfiles_image::EncodeOptions::Png(png))
        }
        1 => {
            let mut jpeg = JpegEncodeOptions::default();
            jpeg.quality = arg_req_u32(options, 1)? as u8;
            jpeg.progressive = arg_req_bool(options, 2)?;
            jpeg.chroma_subsampling =
                enum_at(JpegChromaSubsampling::ALL, arg_req_u32(options, 3)?)?;
            jpeg.color_type = enum_at(JpegEncodeColorType::ALL, arg_req_u32(options, 4)?)?;
            jpeg.background = parse_opt_color(options, 5)?;
            Ok(anyfiles_image::EncodeOptions::Jpeg(jpeg))
        }
        _ => Err(Error::from_status(Status::InvalidArg)),
    }
}

#[inline(never)]
fn parse_output(options: Option<Array<'_>>) -> Result<ImageOutput> {
    match options {
        None => Ok(ImageOutput::Raw),
        Some(options) => Ok(ImageOutput::Encoded(parse_encode_options(&options)?)),
    }
}

// ---------------------------------------------------------------------------
// Images and info
// ---------------------------------------------------------------------------

enum Bytes {
    Js(Uint8Array),
    Owned(Vec<u8>),
}

impl Bytes {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Js(data) => data,
            Self::Owned(data) => data,
        }
    }

    fn into_owned(self) -> Self {
        match self {
            Self::Js(data) => Self::Owned(data.to_vec()),
            Self::Owned(_) => self,
        }
    }
}

struct RawImageHandle {
    width: u32,
    height: u32,
    data: Bytes,
}

impl RawImageHandle {
    #[inline(never)]
    fn new(input: &Array<'_>) -> Result<Self> {
        Ok(Self {
            width: arg_req_u32(input, 0)?,
            height: arg_req_u32(input, 1)?,
            data: Bytes::Js(arg_req_bytes(input, 2)?),
        })
    }

    fn into_owned(self) -> Self {
        Self {
            data: self.data.into_owned(),
            ..self
        }
    }

    fn image(&self) -> anyfiles_image::RawImageRef<'_> {
        match anyfiles_image::RawImageRef::new(
            self.width,
            self.height,
            PixelFormat::Rgba8,
            self.data.as_slice(),
        ) {
            Ok(image) => image,
            Err(_) => unreachable!("checked in index.js"),
        }
    }
}

enum InputHandle {
    Encoded(Bytes),
    Raw(RawImageHandle),
}

impl InputHandle {
    #[inline(never)]
    fn new(input: &Array<'_>) -> Result<Self> {
        if input.len() == 1 {
            Ok(Self::Encoded(Bytes::Js(arg_req_bytes(input, 0)?)))
        } else {
            Ok(Self::Raw(RawImageHandle::new(input)?))
        }
    }

    fn into_owned(self) -> Self {
        match self {
            Self::Encoded(data) => Self::Encoded(data.into_owned()),
            Self::Raw(image) => Self::Raw(image.into_owned()),
        }
    }

    fn core(&self) -> CoreImageInput<'_> {
        match self {
            Self::Encoded(data) => CoreImageInput::Encoded(data.as_slice()),
            Self::Raw(image) => CoreImageInput::Raw(image.image()),
        }
    }
}

#[inline(never)]
fn js_buffer<'env>(env: &'env Env, data: &[u8]) -> Result<Unknown<'env>> {
    BufferSlice::copy_from(env, data)?
        .into_buffer(env)?
        .into_unknown(env)
}

#[inline(never)]
fn raw_image_to_js<'env>(
    env: &'env Env,
    image: &anyfiles_image::RawImage,
) -> Result<Unknown<'env>> {
    js_array(
        env,
        vec![
            js_u32(env, image.width())?,
            js_u32(env, image.height())?,
            js_buffer(env, image.data())?,
        ],
    )
}

#[inline(never)]
fn rect_to_js<'env>(env: &'env Env, rect: anyfiles_image::Rect) -> Result<Unknown<'env>> {
    js_array(
        env,
        vec![
            js_u32(env, rect.x)?,
            js_u32(env, rect.y)?,
            js_u32(env, rect.width)?,
            js_u32(env, rect.height)?,
        ],
    )
}

#[inline(never)]
fn detected_format_to_js<'env>(env: &'env Env, format: ImageFormat) -> Result<Unknown<'env>> {
    js_array(
        env,
        vec![
            js_str(env, format.as_str())?,
            js_str(env, format.mime_type())?,
        ],
    )
}

#[inline(never)]
fn image_info_to_js<'env>(
    env: &'env Env,
    info: anyfiles_image::ImageInfo,
) -> Result<Unknown<'env>> {
    let details = match info.details {
        FormatDetails::Png(png) => {
            let gamma = match png.gamma {
                Some(gamma) => js_f64(env, gamma)?,
                None => null_value(env)?,
            };
            js_array(
                env,
                vec![
                    js_u32(env, 0)?,
                    js_u32(env, u32::from(png.bit_depth))?,
                    js_str(env, png.color_type.as_str())?,
                    js_bool(env, png.interlaced)?,
                    gamma,
                ],
            )?
        }
        FormatDetails::Jpeg(jpeg) => js_array(
            env,
            vec![
                js_u32(env, 1)?,
                js_bool(env, jpeg.progressive)?,
                js_str(env, jpeg.color_space.as_str())?,
            ],
        )?,
        _ => null_value(env)?,
    };
    js_array(
        env,
        vec![
            js_str(env, info.format.as_str())?,
            js_str(env, info.format.mime_type())?,
            js_u32(env, info.width)?,
            js_u32(env, info.height)?,
            js_bool(env, info.has_alpha)?,
            js_u32(env, info.frame_count)?,
            js_u32(env, u32::from(info.orientation))?,
            js_bool(env, info.has_icc_profile)?,
            details,
        ],
    )
}

#[inline(never)]
fn decoded_image_to_js<'env>(
    env: &'env Env,
    decoded: anyfiles_image::DecodedImage,
) -> Result<Unknown<'env>> {
    let width = js_u32(env, decoded.image.width())?;
    let height = js_u32(env, decoded.image.height())?;
    let data = js_buffer(env, decoded.image.data())?;
    let info = image_info_to_js(env, decoded.info)?;
    js_array(env, vec![width, height, data, info])
}

#[inline(never)]
fn list_format_support() -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for (index, &format) in ImageFormat::ALL.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let support = anyfiles_image::format_support(format);
        let flags = u8::from(support.read_info)
            | (u8::from(support.decode) << 1)
            | (u8::from(support.encode) << 2);
        let _ = write!(out, "{}\t{}\t{flags}", format.as_str(), format.mime_type());
    }
    out
}

// ---------------------------------------------------------------------------
// Jobs on the thread pool
// ---------------------------------------------------------------------------

struct EncodeJob {
    image: RawImageHandle,
    options: anyfiles_image::EncodeOptions,
}

impl EncodeJob {
    #[inline(never)]
    fn run(&self) -> BindingResult<Vec<u8>> {
        Ok(anyfiles_image::encode(self.image.image(), &self.options)?)
    }
}

enum Job {
    Detect(Vec<u8>),
    DetectFile(String),
    ReadInfo {
        data: Vec<u8>,
        options: anyfiles_image::ReadInfoOptions,
    },
    ReadInfoFile {
        path: String,
        options: anyfiles_image::ReadInfoOptions,
    },
    Decode {
        data: Vec<u8>,
        options: anyfiles_image::DecodeOptions,
    },
    DecodeFile {
        path: String,
        options: anyfiles_image::DecodeOptions,
    },
    Encode(EncodeJob),
    Compare(CompareJob),
    Ssim(SsimJob),
    Transform(TransformJob),
    AlphaBounds(AlphaBoundsJob),
    Hash(HashJob),
}

enum JobOutput {
    Detect(Option<ImageFormat>),
    ReadInfo(anyfiles_image::ImageInfo),
    Decode(anyfiles_image::DecodedImage),
    Encode(Vec<u8>),
    Compare(anyfiles_image::compare::CompareImagesResult),
    Ssim(anyfiles_image::ssim::SsimResult),
    Transform(OutputImage),
    AlphaBounds(Option<anyfiles_image::Rect>),
    Hash(Vec<CoreImageHash>),
}

impl Job {
    #[inline(never)]
    fn into_owned(self) -> Self {
        match self {
            Self::Encode(job) => Self::Encode(EncodeJob {
                image: job.image.into_owned(),
                ..job
            }),
            Self::Compare(job) => Self::Compare(job.into_owned()),
            Self::Ssim(job) => Self::Ssim(SsimJob {
                a: job.a.into_owned(),
                b: job.b.into_owned(),
                ..job
            }),
            Self::Transform(job) => Self::Transform(TransformJob {
                input: job.input.into_owned(),
                ..job
            }),
            Self::AlphaBounds(job) => Self::AlphaBounds(AlphaBoundsJob {
                input: job.input.into_owned(),
                ..job
            }),
            Self::Hash(job) => Self::Hash(HashJob {
                input: job.input.into_owned(),
                ..job
            }),
            job => job,
        }
    }

    #[inline(never)]
    fn run(&self) -> io::Result<BindingResult<JobOutput>> {
        Ok(match self {
            Self::Detect(prefix) => Ok(JobOutput::Detect(anyfiles::image::detect(prefix))),
            Self::DetectFile(path) => Ok(JobOutput::Detect(anyfiles::image::detect_file(path)?)),
            Self::ReadInfo { data, options } => anyfiles_image::read_info(data, options)
                .map(JobOutput::ReadInfo)
                .map_err(BindingError::from),
            Self::ReadInfoFile { path, options } => anyfiles_image::read_info_file(path, options)?
                .map(JobOutput::ReadInfo)
                .map_err(BindingError::from),
            Self::Decode { data, options } => anyfiles_image::decode(data, options)
                .map(JobOutput::Decode)
                .map_err(BindingError::from),
            Self::DecodeFile { path, options } => anyfiles_image::decode_file(path, options)?
                .map(JobOutput::Decode)
                .map_err(BindingError::from),
            Self::Encode(job) => job.run().map(JobOutput::Encode),
            Self::Compare(job) => job.run().map(JobOutput::Compare),
            Self::Ssim(job) => job.run().map(JobOutput::Ssim),
            Self::Transform(job) => job.run().map(JobOutput::Transform),
            Self::AlphaBounds(job) => job.run().map(JobOutput::AlphaBounds),
            Self::Hash(job) => job.run().map(JobOutput::Hash),
        })
    }

    fn path(&self) -> &str {
        match self {
            Self::DetectFile(path)
            | Self::ReadInfoFile { path, .. }
            | Self::DecodeFile { path, .. } => path,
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
    }
}

struct JobTask {
    job: Job,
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
fn spawn_unknown<'env>(env: &'env Env, job: Job) -> Result<Unknown<'env>> {
    async_task(JobTask { job }).into_unknown(env)
}

#[inline(never)]
fn dispatch_job<'env>(
    env: &'env Env,
    is_async: bool,
    job: BindingResult<Job>,
) -> Result<Unknown<'env>> {
    let job = sync_result(env, job)?;
    if is_async {
        spawn_unknown(env, job.into_owned())
    } else {
        let output = job.run();
        resolve_job_output(env, output, job.path())
    }
}

// ---------------------------------------------------------------------------
// Compare
// ---------------------------------------------------------------------------

struct ParsedCompareOptions {
    compare: anyfiles_image::compare::CompareOptions<'static>,
    ignore_mask: Option<Bytes>,
    decode: anyfiles_image::DecodeOptions,
    diff: DiffOutput,
    decoded: bool,
}

impl ParsedCompareOptions {
    #[inline(never)]
    fn from_args(args: &Array<'_>) -> Result<Self> {
        let mut compare = anyfiles_image::compare::CompareOptions::default();
        compare.algorithm = enum_at(Algorithm::ALL, arg_req_u32(args, 2)?)?;
        compare.threshold = arg_req_f64(args, 3)?;
        compare.include_aa = arg_req_bool(args, 4)?;
        compare.alpha = arg_req_f64(args, 5)?;
        compare.aa_color = parse_color_array(&arg_req_array(args, 6)?)?;
        compare.diff_color = parse_color_array(&arg_req_array(args, 7)?)?;
        compare.diff_color_alt = parse_opt_color(args, 8)?;
        compare.diff_mask = arg_req_bool(args, 9)?;
        compare.checkerboard = arg_req_bool(args, 10)?;
        compare.window_size = arg_opt_u32(args, 11)?;
        let ignore_mask = arg_opt_bytes(args, 12)?.map(Bytes::Js);
        let decode = parse_decode_options(arg_opt_array(args, 13)?)?;
        let diff = if arg_req_bool(args, 14)? {
            DiffOutput::Raw
        } else {
            match arg_opt_array(args, 15)? {
                None => DiffOutput::None,
                Some(encode) => DiffOutput::Encoded(parse_encode_options(&encode)?),
            }
        };
        let decoded = arg_req_bool(args, 16)?;
        Ok(Self {
            compare,
            ignore_mask,
            decode,
            diff,
            decoded,
        })
    }

    fn core(&self) -> CompareImagesOptions<'_> {
        let mut compare = self.compare.clone();
        compare.ignore_mask = self.ignore_mask.as_ref().map(Bytes::as_slice);
        let mut options = CompareImagesOptions::default();
        options.compare = compare;
        options.decode = self.decode.clone();
        options.diff = self.diff.clone();
        options.decoded = self.decoded;
        options
    }
}

#[inline(never)]
fn compare_result_to_js<'env>(
    env: &'env Env,
    output: anyfiles_image::compare::CompareImagesResult,
) -> Result<Unknown<'env>> {
    let result = output.result;
    let window_diff = match result.window_diff_pixels {
        Some(count) => js_f64(env, count as f64)?,
        None => null_value(env)?,
    };
    let diff_bounds = match result.diff_bounds {
        Some(rect) => rect_to_js(env, rect)?,
        None => null_value(env)?,
    };
    let diff_image = match output.diff_image {
        Some(image) => raw_image_to_js(env, &image)?,
        None => null_value(env)?,
    };
    let diff_encoded = match output.diff_encoded {
        Some(data) => js_buffer(env, &data)?,
        None => null_value(env)?,
    };
    let decoded_a = match output.decoded_a {
        Some(image) => raw_image_to_js(env, &image)?,
        None => null_value(env)?,
    };
    let decoded_b = match output.decoded_b {
        Some(image) => raw_image_to_js(env, &image)?,
        None => null_value(env)?,
    };
    js_array(
        env,
        vec![
            js_u32(env, result.width)?,
            js_u32(env, result.height)?,
            js_f64(env, result.diff_pixels as f64)?,
            js_f64(env, result.antialiased_pixels as f64)?,
            window_diff,
            diff_bounds,
            diff_image,
            diff_encoded,
            decoded_a,
            decoded_b,
        ],
    )
}

struct CompareJob {
    a: InputHandle,
    b: InputHandle,
    options: ParsedCompareOptions,
}

impl CompareJob {
    #[inline(never)]
    fn new(args: &Array<'_>) -> Result<Self> {
        Ok(Self {
            a: InputHandle::new(&arg_req_array(args, 0)?)?,
            b: InputHandle::new(&arg_req_array(args, 1)?)?,
            options: ParsedCompareOptions::from_args(args)?,
        })
    }

    fn into_owned(self) -> Self {
        Self {
            a: self.a.into_owned(),
            b: self.b.into_owned(),
            options: ParsedCompareOptions {
                ignore_mask: self.options.ignore_mask.map(Bytes::into_owned),
                ..self.options
            },
        }
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<anyfiles_image::compare::CompareImagesResult> {
        Ok(anyfiles_image::compare::compare_images(
            self.a.core(),
            self.b.core(),
            &self.options.core(),
        )?)
    }
}

// ---------------------------------------------------------------------------
// SSIM
// ---------------------------------------------------------------------------

#[inline(never)]
fn ssim_result_to_js<'env>(
    env: &'env Env,
    result: anyfiles_image::ssim::SsimResult,
) -> Result<Unknown<'env>> {
    let map = match result.map {
        Some(image) => raw_image_to_js(env, &image)?,
        None => null_value(env)?,
    };
    js_array(env, vec![js_f64(env, result.ssim)?, map])
}

struct SsimJob {
    a: InputHandle,
    b: InputHandle,
    options: anyfiles_image::ssim::SsimOptions,
}

impl SsimJob {
    #[inline(never)]
    fn new(args: &Array<'_>) -> Result<Self> {
        let mut core = anyfiles_image::ssim::SsimOptions::default();
        core.map = arg_req_bool(args, 2)?;
        core.decode = parse_decode_options(arg_opt_array(args, 3)?)?;
        Ok(Self {
            a: InputHandle::new(&arg_req_array(args, 0)?)?,
            b: InputHandle::new(&arg_req_array(args, 1)?)?,
            options: core,
        })
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<anyfiles_image::ssim::SsimResult> {
        Ok(anyfiles_image::ssim::ssim_images(
            self.a.core(),
            self.b.core(),
            &self.options,
        )?)
    }
}

// ---------------------------------------------------------------------------
// Resize, crop, and alpha bounds
// ---------------------------------------------------------------------------

enum Transform {
    Resize(anyfiles_image::ResizeOptions),
    Crop(anyfiles_image::Rect),
}

struct TransformJob {
    input: InputHandle,
    decode: anyfiles_image::DecodeOptions,
    output: ImageOutput,
    transform: Transform,
}

impl TransformJob {
    #[inline(never)]
    fn resize(args: &Array<'_>) -> Result<Self> {
        let mut resize =
            anyfiles_image::ResizeOptions::new(arg_opt_u32(args, 1)?, arg_opt_u32(args, 2)?);
        resize.fit = enum_at(ResizeFit::ALL, arg_req_u32(args, 3)?)?;
        resize.filter = enum_at(ResizeFilter::ALL, arg_req_u32(args, 4)?)?;
        Ok(Self {
            input: InputHandle::new(&arg_req_array(args, 0)?)?,
            decode: parse_decode_options(arg_opt_array(args, 5)?)?,
            output: parse_output(arg_opt_array(args, 6)?)?,
            transform: Transform::Resize(resize),
        })
    }

    #[inline(never)]
    fn crop(args: &Array<'_>) -> Result<Self> {
        let rect = anyfiles_image::Rect {
            x: arg_req_u32(args, 1)?,
            y: arg_req_u32(args, 2)?,
            width: arg_req_u32(args, 3)?,
            height: arg_req_u32(args, 4)?,
        };
        Ok(Self {
            input: InputHandle::new(&arg_req_array(args, 0)?)?,
            decode: parse_decode_options(arg_opt_array(args, 5)?)?,
            output: parse_output(arg_opt_array(args, 6)?)?,
            transform: Transform::Crop(rect),
        })
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<OutputImage> {
        let loaded = self.input.core().load(&self.decode)?;
        let image = match &self.transform {
            Transform::Resize(options) => anyfiles_image::resize(loaded.image(), options)?,
            Transform::Crop(rect) => anyfiles_image::crop(loaded.image(), *rect)?,
        };
        Ok(self.output.write(image)?)
    }
}

struct AlphaBoundsJob {
    input: InputHandle,
    decode: anyfiles_image::DecodeOptions,
    min_alpha: u8,
}

impl AlphaBoundsJob {
    #[inline(never)]
    fn new(args: &Array<'_>) -> Result<Self> {
        Ok(Self {
            input: InputHandle::new(&arg_req_array(args, 0)?)?,
            min_alpha: arg_req_u32(args, 1)? as u8,
            decode: parse_decode_options(arg_opt_array(args, 2)?)?,
        })
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<Option<anyfiles_image::Rect>> {
        let loaded = self.input.core().load(&self.decode)?;
        Ok(anyfiles_image::alpha_bounds(loaded.image(), self.min_alpha))
    }
}

// ---------------------------------------------------------------------------
// Perceptual hashes
// ---------------------------------------------------------------------------

struct HashJob {
    input: InputHandle,
    decode: anyfiles_image::DecodeOptions,
    options: Vec<HashOptions>,
}

impl HashJob {
    #[inline(never)]
    fn new(args: &Array<'_>) -> BindingResult<Self> {
        let specs = arg_req_array(args, 1)?;
        let len = specs.len();
        let mut parsed = Vec::with_capacity(len as usize);
        for index in 0..len {
            let item = arg_req_array(&specs, index)?;
            let algorithm = enum_at(HashAlgorithm::ALL, arg_req_u32(&item, 0)?)?;
            let mut spec = HashOptions::new(algorithm);
            spec.hash_size = arg_opt_u32(&item, 1)?;
            spec.high_freq_factor = arg_opt_u32(&item, 2)?;
            spec.image_scale = arg_opt_u32(&item, 3)?;
            spec.wavelet = arg_opt_u32(&item, 4)?
                .map(|code| enum_at(Wavelet::ALL, code))
                .transpose()?;
            spec.remove_max_haar_ll = arg_opt_bool(&item, 5)?;
            spec.bin_bits = arg_opt_u32(&item, 6)?;
            spec.check()?;
            parsed.push(spec);
        }
        Ok(Self {
            input: InputHandle::new(&arg_req_array(args, 0)?)?,
            decode: parse_decode_options(arg_opt_array(args, 2)?)?,
            options: parsed,
        })
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<Vec<CoreImageHash>> {
        let loaded = self.input.core().load(&self.decode)?;
        Ok(anyfiles_image::hash::hash_image_many(
            loaded.image(),
            &self.options,
        )?)
    }
}

#[inline(never)]
fn hash_result_to_js<'env>(env: &'env Env, hashes: Vec<CoreImageHash>) -> Result<Unknown<'env>> {
    let mut items = Vec::with_capacity(hashes.len());
    for hash in hashes {
        items.push(js_array(
            env,
            vec![
                js_str(
                    env,
                    hash.algorithm()
                        .map(HashAlgorithm::as_str)
                        .unwrap_or_default(),
                )?,
                js_u32(env, hash.rows())?,
                js_u32(env, hash.columns())?,
                js_str(env, hash.hex())?,
            ],
        )?);
    }
    js_array(env, items)
}

enum ParsedHashInput {
    Hash(CoreImageHash),
    Hex(String),
}

#[inline(never)]
fn parse_hash_input(input: &Array<'_>) -> BindingResult<ParsedHashInput> {
    let hex = arg_req_str(input, 0)?;
    if input.len() == 1 {
        return Ok(ParsedHashInput::Hex(hex));
    }
    let rows = arg_req_u32(input, 1)?;
    let columns = arg_req_u32(input, 2)?;
    let algorithm = arg_opt_u32(input, 3)?
        .map(|code| enum_at(HashAlgorithm::ALL, code))
        .transpose()?;
    Ok(ParsedHashInput::Hash(CoreImageHash::from_hex(
        &hex,
        Some(rows),
        Some(columns),
        algorithm,
    )?))
}

#[inline(never)]
fn hash_distance(args: &Array<'_>) -> BindingResult<u32> {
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
