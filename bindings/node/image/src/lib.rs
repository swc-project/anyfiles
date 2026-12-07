//! Node.js binding for `anyfiles_image`.

#![deny(clippy::all)]

use std::io;

use anyfiles::image::ImageFormat;
use anyfiles::source::errno_name;
use anyfiles_image::compare::{
    Algorithm, CompareImagesOptions, DiffOutput, ImageInput as CoreImageInput,
};
use anyfiles_image::hash::{
    HashAlgorithm, HashOptions, ImageHash as CoreImageHash, MAX_BIN_BITS, MAX_HASH_IMAGE_SIZE,
    MAX_HASH_SIZE, Wavelet,
};
use anyfiles_image::jpeg::{JpegChromaSubsampling, JpegEncodeColorType, JpegEncodeOptions};
use anyfiles_image::png::{
    PngCompression, PngDecodeOptions, PngEncodeColorType, PngEncodeOptions, PngFilter,
};
use anyfiles_image::{
    CompareInput, FormatDetails, ImageError, ImageOutput, Orientation, OutputImage, PixelFormat,
    ResizeFilter, ResizeFit,
};
use anyfiles_napi::async_task;
use napi::ScopedTask;
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Object field helpers
// ---------------------------------------------------------------------------

// Shared `#[inline(never)]` accessors replace `#[napi(object)]` derives across
// all internal input and output objects so property lookup and construction
// code is compiled once per value type instead of once per field.

#[inline(never)]
fn get_str(object: &Object<'_>, field: &str) -> Result<Option<String>> {
    object.get(field)
}

#[inline(never)]
fn get_req_str(object: &Object<'_>, field: &str) -> Result<String> {
    get_str(object, field)?.ok_or_else(|| Error::from_status(Status::StringExpected))
}

#[inline(never)]
fn get_f64(object: &Object<'_>, field: &str) -> Result<Option<f64>> {
    object.get(field)
}

#[inline(never)]
fn get_req_f64(object: &Object<'_>, field: &str) -> Result<f64> {
    get_f64(object, field)?.ok_or_else(|| Error::from_status(Status::NumberExpected))
}

#[inline(never)]
fn get_bool(object: &Object<'_>, field: &str) -> Result<Option<bool>> {
    object.get(field)
}

#[inline(never)]
fn get_f64_vec(object: &Object<'_>, field: &str) -> Result<Option<Vec<f64>>> {
    object.get(field)
}

#[inline(never)]
fn get_strings(object: &Object<'_>, field: &str) -> Result<Option<Vec<String>>> {
    object.get(field)
}

#[inline(never)]
fn get_bytes(object: &Object<'_>, field: &str) -> Result<Option<Uint8Array>> {
    object.get(field)
}

#[inline(never)]
fn get_req_bytes(object: &Object<'_>, field: &str) -> Result<Uint8Array> {
    get_bytes(object, field)?.ok_or_else(|| Error::from_status(Status::ObjectExpected))
}

#[inline(never)]
fn get_object<'env>(object: &Object<'env>, field: &str) -> Result<Option<Object<'env>>> {
    object.get(field)
}

#[inline(never)]
fn set_str(object: &mut Object<'_>, field: &str, value: &str) -> Result<()> {
    object.set(field, value)
}

#[inline(never)]
fn set_u32(object: &mut Object<'_>, field: &str, value: u32) -> Result<()> {
    object.set(field, value)
}

#[inline(never)]
fn set_f64(object: &mut Object<'_>, field: &str, value: f64) -> Result<()> {
    object.set(field, value)
}

#[inline(never)]
fn set_bool(object: &mut Object<'_>, field: &str, value: bool) -> Result<()> {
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
fn set_opt_unknown<'env>(
    env: &'env Env,
    object: &mut Object<'env>,
    field: &str,
    value: Option<Unknown<'env>>,
) -> Result<()> {
    let value = match value {
        Some(value) => value,
        None => null_value(env)?,
    };
    set_unknown(object, field, value)
}

#[inline(never)]
fn arg_req_bytes(args: &Array<'_>, index: u32) -> Result<Uint8Array> {
    args.get::<Option<Uint8Array>>(index)?
        .flatten()
        .ok_or_else(|| Error::from_status(Status::ObjectExpected))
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
fn arg_opt_f64(args: &Array<'_>, index: u32) -> Result<Option<f64>> {
    Ok(args.get::<Option<f64>>(index)?.flatten())
}

#[inline(never)]
fn arg_opt_strings(args: &Array<'_>, index: u32) -> Result<Option<Vec<String>>> {
    Ok(args.get::<Option<Vec<String>>>(index)?.flatten())
}

#[inline(never)]
fn arg_opt_object<'env>(args: &Array<'env>, index: u32) -> Result<Option<Object<'env>>> {
    Ok(args.get::<Option<Object<'env>>>(index)?.flatten())
}

#[inline(never)]
fn arg_req_object<'env>(args: &Array<'env>, index: u32) -> Result<Object<'env>> {
    arg_opt_object(args, index)?.ok_or_else(|| Error::from_status(Status::ObjectExpected))
}

#[inline(never)]
fn arg_req_array<'env>(args: &Array<'env>, index: u32) -> Result<Array<'env>> {
    args.get::<Option<Array<'env>>>(index)?
        .flatten()
        .ok_or_else(|| Error::from_status(Status::ArrayExpected))
}

// ---------------------------------------------------------------------------
// Native entry points
// ---------------------------------------------------------------------------

const OP_DETECT: u32 = 0;
const OP_DETECT_FILE: u32 = 1;
const OP_READ_IMAGE_INFO: u32 = 2;
const OP_READ_IMAGE_INFO_FILE: u32 = 3;
const OP_DECODE: u32 = 4;
const OP_DECODE_FILE: u32 = 5;
const OP_ENCODE: u32 = 6;
const OP_COMPARE_IMAGES: u32 = 7;
const OP_SSIM: u32 = 8;
const OP_RESIZE: u32 = 9;
const OP_CROP: u32 = 10;
const OP_ALPHA_BOUNDS: u32 = 11;
const OP_HASH_IMAGE: u32 = 12;
const OP_HASH_DISTANCE: u32 = 13;
const OP_FORMAT_SUPPORT: u32 = 14;

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[napi(catch_unwind)]
pub fn detect_prefix_len_sync(data: &[u8]) -> u32 {
    u32::try_from(anyfiles::image::detect_prefix_len(data)).unwrap_or(u32::MAX)
}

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
        OP_DETECT_FILE => {
            let path = arg_req_str(&args, 0)?;
            dispatch_job(env, is_async, Ok(Job::DetectFile(path)))
        }
        OP_READ_IMAGE_INFO => {
            let data = arg_req_bytes(&args, 0)?;
            let formats = arg_opt_strings(&args, 1)?;
            let options = sync_result(env, read_info_options(formats))?;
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
            let formats = arg_opt_strings(&args, 1)?;
            dispatch_job(
                env,
                is_async,
                read_info_options(formats).map(|options| Job::ReadInfoFile { path, options }),
            )
        }
        OP_DECODE => {
            let data = arg_req_bytes(&args, 0)?;
            let options = arg_opt_object(&args, 1)?;
            let options = sync_result(env, parse_decode_options(options))?;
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
            let options = arg_opt_object(&args, 1)?;
            dispatch_job(
                env,
                is_async,
                parse_decode_options(options).map(|options| Job::DecodeFile { path, options }),
            )
        }
        OP_ENCODE => {
            let image = arg_req_object(&args, 0)?;
            let options = arg_req_object(&args, 1)?;
            dispatch_job(
                env,
                is_async,
                EncodeJob::new(image, options).map(Job::Encode),
            )
        }
        OP_COMPARE_IMAGES => {
            let a = arg_req_object(&args, 0)?;
            let b = arg_req_object(&args, 1)?;
            let options = arg_opt_object(&args, 2)?;
            dispatch_job(
                env,
                is_async,
                CompareJob::new(a, b, options).map(Job::Compare),
            )
        }
        OP_SSIM => {
            let a = arg_req_object(&args, 0)?;
            let b = arg_req_object(&args, 1)?;
            let map = arg_opt_bool(&args, 2)?;
            let decode = arg_opt_object(&args, 3)?;
            dispatch_job(
                env,
                is_async,
                SsimJob::new(a, b, map, decode).map(Job::Ssim),
            )
        }
        OP_RESIZE => {
            let image = arg_req_object(&args, 0)?;
            let options = arg_req_object(&args, 1)?;
            dispatch_job(
                env,
                is_async,
                TransformJob::resize(image, options).map(Job::Transform),
            )
        }
        OP_CROP => {
            let image = arg_req_object(&args, 0)?;
            let rect = arg_req_object(&args, 1)?;
            let decode = arg_opt_object(&args, 2)?;
            let output = arg_opt_object(&args, 3)?;
            dispatch_job(
                env,
                is_async,
                TransformJob::crop(image, rect, decode, output).map(Job::Transform),
            )
        }
        OP_ALPHA_BOUNDS => {
            let image = arg_req_object(&args, 0)?;
            let min_alpha = arg_opt_f64(&args, 1)?;
            let decode = arg_opt_object(&args, 2)?;
            dispatch_job(
                env,
                is_async,
                AlphaBoundsJob::new(image, min_alpha, decode).map(Job::AlphaBounds),
            )
        }
        OP_HASH_IMAGE => {
            let image = arg_req_object(&args, 0)?;
            let hashes = arg_req_array(&args, 1)?;
            let many = arg_req_bool(&args, 2)?;
            let decode = arg_opt_object(&args, 3)?;
            dispatch_job(
                env,
                is_async,
                HashJob::new(image, hashes, many, decode).map(Job::Hash),
            )
        }
        OP_HASH_DISTANCE => {
            let a = arg_req_object(&args, 0)?;
            let b = arg_req_object(&args, 1)?;
            let distance = sync_result(env, hash_distance(a, b))?;
            distance.into_unknown(env)
        }
        OP_FORMAT_SUPPORT => list_format_support().into_unknown(env),
        _ => Err(Error::from_status(Status::InvalidArg)),
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// An error of the binding: an error of the family crate, a JavaScript
/// argument that has a bad value, or a napi error from property conversion.
enum BindingError {
    Image(ImageError),
    Argument(String),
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

fn argument(message: impl Into<String>) -> BindingError {
    BindingError::Argument(message.into())
}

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
    if let BindingError::Napi(error) = error {
        return error;
    }
    let build = || -> Result<Error> {
        let (code, message) = match &error {
            BindingError::Image(error) => (error.code(), error.to_string()),
            BindingError::Argument(message) => ("ERR_INVALID_ARG_VALUE", message.clone()),
            BindingError::Napi(_) => unreachable!(),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        set_str(&mut object, "code", code)?;
        if let BindingError::Image(error) = &error {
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
        }
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

fn sync_result<T>(env: &Env, result: BindingResult<T>) -> Result<T> {
    result.map_err(|error| to_js_error(env, error))
}

/// Makes a JavaScript `Error` for an I/O error on the file at `path`. The
/// `code` is the Node.js errno name, for example `ENOENT`, or `ERR_IO` when
/// the error has no such name.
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
// Options
// ---------------------------------------------------------------------------

fn parse_format(name: &str) -> BindingResult<ImageFormat> {
    ImageFormat::ALL
        .iter()
        .copied()
        .find(|format| format.as_str() == name)
        .ok_or_else(|| argument(format!("unknown image format \"{name}\"")))
}

#[inline(never)]
fn parse_formats(names: Option<Vec<String>>) -> BindingResult<Option<Vec<ImageFormat>>> {
    let Some(names) = names else {
        return Ok(None);
    };
    let mut formats = Vec::with_capacity(names.len());
    for name in &names {
        formats.push(parse_format(name)?);
    }
    Ok(Some(formats))
}

/// Lists the names of the values for an error message, for example
/// `'apply' or 'ignore'`.
fn one_of(len: usize, name: &dyn Fn(usize) -> &'static str) -> String {
    let names: Vec<String> = (0..len).map(|i| format!("'{}'", name(i))).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} or {second}"),
        [rest @ .., last] => format!("{}, or {last}", rest.join(", ")),
    }
}

fn parse_name<T: Copy>(
    option: &str,
    value: Option<String>,
    all: &[T],
    as_str: fn(T) -> &'static str,
) -> BindingResult<Option<T>> {
    Ok(find_name(option, value, all.len(), &|i| as_str(all[i]))?.map(|i| all[i]))
}

/// Finds the index of the value whose name is `value`. It is not generic, so
/// that all the enums share one copy of the search and the error message.
#[inline(never)]
fn find_name(
    option: &str,
    value: Option<String>,
    len: usize,
    name: &dyn Fn(usize) -> &'static str,
) -> BindingResult<Option<usize>> {
    let Some(value) = value else {
        return Ok(None);
    };
    match (0..len).find(|&i| name(i) == value) {
        Some(index) => Ok(Some(index)),
        None => Err(argument(format!(
            "{option} must be {}, not \"{value}\"",
            one_of(len, name)
        ))),
    }
}

#[inline(never)]
fn parse_color(option: &str, value: Option<Vec<f64>>) -> BindingResult<Option<[u8; 3]>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let channel = |v: f64| (v.fract() == 0.0 && (0.0..=255.0).contains(&v)).then_some(v as u8);
    match value.as_slice() {
        [r, g, b] => match (channel(*r), channel(*g), channel(*b)) {
            (Some(r), Some(g), Some(b)) => Ok(Some([r, g, b])),
            _ => Err(argument(format!(
                "{option} must have three integers from 0 to 255"
            ))),
        },
        _ => Err(argument(format!(
            "{option} must have three integers from 0 to 255"
        ))),
    }
}

fn parse_dimension(name: &str, value: f64) -> BindingResult<u32> {
    let max = anyfiles_image::MAX_DIMENSION;
    if value.fract() != 0.0 || !(1.0..=f64::from(max)).contains(&value) {
        return Err(BindingError::Image(ImageError::InvalidImage {
            message: integer_message(name, value, 1, max),
        }));
    }
    Ok(value as u32)
}

#[inline(never)]
fn parse_decode_options(
    options: Option<Object<'_>>,
) -> BindingResult<anyfiles_image::DecodeOptions> {
    let mut core = anyfiles_image::DecodeOptions::default();
    let Some(options) = options else {
        return Ok(core);
    };
    core.formats = parse_formats(get_strings(&options, "formats")?)?;
    if let Some(max_pixels) = get_f64(&options, "maxPixels")? {
        if max_pixels.fract() != 0.0 || max_pixels < 1.0 {
            return Err(argument(format!(
                "maxPixels must be a positive integer, not {}",
                format_f64(max_pixels)
            )));
        }
        core.max_pixels = max_pixels as u64;
    }
    if let Some(orientation) = parse_name(
        "orientation",
        get_str(&options, "orientation")?,
        Orientation::ALL,
        Orientation::as_str,
    )? {
        core.orientation = orientation;
    }
    if let Some(pixel_format) = parse_name(
        "pixelFormat",
        get_str(&options, "pixelFormat")?,
        PixelFormat::ALL,
        PixelFormat::as_str,
    )? {
        core.pixel_format = pixel_format;
    }
    if let Some(check_crc) = get_bool(&options, "pngCheckCrc")? {
        let mut png_options = PngDecodeOptions::default();
        png_options.check_crc = check_crc;
        core.png = png_options;
    }
    Ok(core)
}

/// Rejects the options in `options` that are set. They are options of
/// another format than `format`.
fn reject_options(format: ImageFormat, options: &[(&str, bool)]) -> BindingResult<()> {
    match options.iter().find(|(_, set)| *set) {
        Some((name, _)) => Err(argument(format!(
            "{name} is not an option of {}",
            format.as_str()
        ))),
        None => Ok(()),
    }
}

#[inline(never)]
fn parse_encode_options(options: Object<'_>) -> BindingResult<anyfiles_image::EncodeOptions> {
    let format = get_req_str(&options, "format")?;
    let background = get_f64_vec(&options, "background")?;
    let color_type = get_str(&options, "colorType")?;
    let compression = get_str(&options, "compression")?;
    let filter = get_str(&options, "filter")?;
    let quality = get_f64(&options, "quality")?;
    let progressive = get_bool(&options, "progressive")?;
    let chroma_subsampling = get_str(&options, "chromaSubsampling")?;
    match parse_format(&format)? {
        ImageFormat::Png => {
            reject_options(
                ImageFormat::Png,
                &[
                    ("quality", quality.is_some()),
                    ("progressive", progressive.is_some()),
                    ("chromaSubsampling", chroma_subsampling.is_some()),
                ],
            )?;
            let mut png = PngEncodeOptions::default();
            png.background = parse_color("background", background)?;
            if let Some(color_type) = parse_name(
                "colorType",
                color_type,
                PngEncodeColorType::ALL,
                PngEncodeColorType::as_str,
            )? {
                png.color_type = color_type;
            }
            if let Some(compression) = parse_name(
                "compression",
                compression,
                PngCompression::ALL,
                PngCompression::as_str,
            )? {
                png.compression = compression;
            }
            png.filter = parse_name("filter", filter, PngFilter::ALL, PngFilter::as_str)?;
            Ok(anyfiles_image::EncodeOptions::Png(png))
        }
        ImageFormat::Jpeg => {
            reject_options(
                ImageFormat::Jpeg,
                &[
                    ("compression", compression.is_some()),
                    ("filter", filter.is_some()),
                ],
            )?;
            let mut jpeg = JpegEncodeOptions::default();
            jpeg.background = parse_color("background", background)?;
            if let Some(quality) = quality {
                jpeg.quality = parse_integer("quality", quality, 1, 100)? as u8;
            }
            if let Some(progressive) = progressive {
                jpeg.progressive = progressive;
            }
            if let Some(chroma_subsampling) = parse_name(
                "chromaSubsampling",
                chroma_subsampling,
                JpegChromaSubsampling::ALL,
                JpegChromaSubsampling::as_str,
            )? {
                jpeg.chroma_subsampling = chroma_subsampling;
            }
            if let Some(color_type) = parse_name(
                "colorType",
                color_type,
                JpegEncodeColorType::ALL,
                JpegEncodeColorType::as_str,
            )? {
                jpeg.color_type = color_type;
            }
            Ok(anyfiles_image::EncodeOptions::Jpeg(jpeg))
        }
        format => Err(BindingError::Image(ImageError::UnsupportedFormat {
            format: Some(format),
            operation: anyfiles_image::Operation::Encode,
        })),
    }
}

// ---------------------------------------------------------------------------
// Images and info
// ---------------------------------------------------------------------------

/// Bytes from JavaScript. A synchronous call reads the JavaScript buffer.
/// An asynchronous task copies the bytes first, because JavaScript can
/// change or detach the buffer while the task runs on another thread.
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

    /// Copies the bytes. Call it on the JavaScript thread.
    fn into_owned(self) -> Self {
        match self {
            Self::Js(data) => Self::Owned(data.to_vec()),
            Self::Owned(_) => self,
        }
    }
}

/// A validated raw image that keeps a reference to the JavaScript buffer.
struct RawImageHandle {
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    data: Bytes,
}

impl RawImageHandle {
    #[inline(never)]
    fn new(input: &Object<'_>) -> BindingResult<Self> {
        let width = parse_dimension("width", get_f64(input, "width")?.unwrap_or(f64::NAN))?;
        let height = parse_dimension("height", get_f64(input, "height")?.unwrap_or(f64::NAN))?;
        let pixel_format = parse_name(
            "pixelFormat",
            get_str(input, "pixelFormat")?,
            PixelFormat::ALL,
            PixelFormat::as_str,
        )?
        .unwrap_or_default();
        let data = get_req_bytes(input, "data")?;
        let handle = Self {
            width,
            height,
            pixel_format,
            data: Bytes::Js(data),
        };
        handle.image()?;
        Ok(handle)
    }

    fn into_owned(self) -> Self {
        Self {
            data: self.data.into_owned(),
            ..self
        }
    }

    fn image(&self) -> BindingResult<anyfiles_image::RawImageRef<'_>> {
        Ok(anyfiles_image::RawImageRef::new(
            self.width,
            self.height,
            self.pixel_format,
            self.data.as_slice(),
        )?)
    }
}

/// Copies bytes into a Buffer that JavaScript owns. A Buffer that wraps the
/// Rust memory (an external buffer) cannot be transferred to a worker, and V8
/// does not count its memory, so a loop of synchronous calls kept the memory
/// until the event loop ran.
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
    let mut object = Object::new(env)?;
    set_u32(&mut object, "width", image.width())?;
    set_u32(&mut object, "height", image.height())?;
    set_str(&mut object, "pixelFormat", image.pixel_format().as_str())?;
    let data = js_buffer(env, image.data())?;
    set_unknown(&mut object, "data", data)?;
    Ok(object.to_unknown())
}

#[inline(never)]
fn detected_format_to_js<'env>(env: &'env Env, format: ImageFormat) -> Result<Unknown<'env>> {
    let mut object = Object::new(env)?;
    set_str(&mut object, "format", format.as_str())?;
    set_str(&mut object, "mimeType", format.mime_type())?;
    Ok(object.to_unknown())
}

#[inline(never)]
fn image_info_to_js<'env>(
    env: &'env Env,
    info: anyfiles_image::ImageInfo,
) -> Result<Unknown<'env>> {
    let mut object = Object::new(env)?;
    set_str(&mut object, "format", info.format.as_str())?;
    set_str(&mut object, "mimeType", info.format.mime_type())?;
    set_u32(&mut object, "width", info.width)?;
    set_u32(&mut object, "height", info.height)?;
    set_bool(&mut object, "hasAlpha", info.has_alpha)?;
    set_u32(&mut object, "frameCount", info.frame_count)?;
    set_u32(&mut object, "orientation", u32::from(info.orientation))?;
    set_bool(&mut object, "hasIccProfile", info.has_icc_profile)?;
    match info.details {
        FormatDetails::Png(png) => {
            set_u32(&mut object, "bitDepth", u32::from(png.bit_depth))?;
            set_str(&mut object, "colorType", png.color_type.as_str())?;
            set_bool(&mut object, "interlaced", png.interlaced)?;
            match png.gamma {
                Some(gamma) => set_f64(&mut object, "gamma", gamma)?,
                None => set_unknown(&mut object, "gamma", null_value(env)?)?,
            }
        }
        FormatDetails::Jpeg(jpeg) => {
            set_bool(&mut object, "progressive", jpeg.progressive)?;
            set_str(&mut object, "colorSpace", jpeg.color_space.as_str())?;
        }
        _ => {}
    }
    Ok(object.to_unknown())
}

#[inline(never)]
fn decoded_image_to_js<'env>(
    env: &'env Env,
    decoded: anyfiles_image::DecodedImage,
) -> Result<Unknown<'env>> {
    let mut object = Object::new(env)?;
    set_u32(&mut object, "width", decoded.image.width())?;
    set_u32(&mut object, "height", decoded.image.height())?;
    set_str(
        &mut object,
        "pixelFormat",
        decoded.image.pixel_format().as_str(),
    )?;
    let data = js_buffer(env, decoded.image.data())?;
    set_unknown(&mut object, "data", data)?;
    let info = image_info_to_js(env, decoded.info)?;
    set_unknown(&mut object, "info", info)?;
    Ok(object.to_unknown())
}

/// Returns the operations that are available for each format as tab-separated
/// lines `format\tmimeType\tflags` (1 = readInfo, 2 = decode, 4 = encode).
/// `index.js` parses this once at load time into the `formatSupport` constant.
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
// Read info, decode, and encode
// ---------------------------------------------------------------------------

#[inline(never)]
fn read_info_options(
    formats: Option<Vec<String>>,
) -> BindingResult<anyfiles_image::ReadInfoOptions> {
    let mut core = anyfiles_image::ReadInfoOptions::default();
    core.formats = parse_formats(formats)?;
    Ok(core)
}

/// A job of `encode`.
struct EncodeJob {
    image: RawImageHandle,
    options: anyfiles_image::EncodeOptions,
}

impl EncodeJob {
    #[inline(never)]
    fn new(image: Object<'_>, options: Object<'_>) -> BindingResult<Self> {
        Ok(Self {
            image: RawImageHandle::new(&image)?,
            options: parse_encode_options(options)?,
        })
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<Vec<u8>> {
        Ok(anyfiles_image::encode(self.image.image()?, &self.options)?)
    }
}

// ---------------------------------------------------------------------------
// Jobs on the thread pool
// ---------------------------------------------------------------------------

/// A job of an asynchronous function. All the asynchronous functions share
/// one task type, so that the native module has one copy of the code that
/// runs a task.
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

/// The result of a [`Job`].
enum JobOutput {
    Detect(Option<ImageFormat>),
    ReadInfo(anyfiles_image::ImageInfo),
    Decode(anyfiles_image::DecodedImage),
    Encode(Vec<u8>),
    Compare(anyfiles_image::compare::CompareImagesResult),
    Ssim(anyfiles_image::ssim::SsimResult),
    Transform(OutputImage),
    AlphaBounds(Option<anyfiles_image::Rect>),
    Hash {
        many: bool,
        hashes: Vec<CoreImageHash>,
    },
}

impl Job {
    /// Copies the JavaScript buffers for an asynchronous task.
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

    /// Runs the job. The outer error is an I/O error on the file of a job
    /// that reads a file.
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
            Self::Hash(job) => job.run().map(|hashes| JobOutput::Hash {
                many: job.many,
                hashes,
            }),
        })
    }

    /// The path of the file of a job that reads a file.
    fn path(&self) -> &str {
        match self {
            Self::DetectFile(path)
            | Self::ReadInfoFile { path, .. }
            | Self::DecodeFile { path, .. } => path,
            _ => "",
        }
    }
}

/// Converts the result of a [`Job`] into its JavaScript value or throws its
/// error. Shared by synchronous calls and [`JobTask::resolve`].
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
        JobOutput::Transform(output) => image_result_to_js(env, output),
        JobOutput::AlphaBounds(Some(rect)) => rect_to_js(env, rect),
        JobOutput::AlphaBounds(None) => null_value(env),
        JobOutput::Hash { many, hashes } => hash_result_to_js(env, many, hashes),
    }
}

/// The task of every asynchronous function.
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

/// Runs `job` on the thread pool and returns the promise as `Unknown`.
#[inline(never)]
fn spawn_unknown<'env>(env: &'env Env, job: Job) -> Result<Unknown<'env>> {
    async_task(JobTask { job }).into_unknown(env)
}

/// Runs `job` synchronously or on the thread pool depending on `is_async`.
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

/// The compare options without the borrowed ignore mask.
struct ParsedCompareOptions {
    compare: anyfiles_image::compare::CompareOptions<'static>,
    ignore_mask: Option<Bytes>,
    decode: anyfiles_image::DecodeOptions,
    diff: DiffOutput,
    decoded: bool,
}

impl ParsedCompareOptions {
    #[inline(never)]
    fn new(options: Option<Object<'_>>) -> BindingResult<Self> {
        let mut compare = anyfiles_image::compare::CompareOptions::default();
        let Some(options) = options else {
            return Ok(Self {
                compare,
                ignore_mask: None,
                decode: anyfiles_image::DecodeOptions::default(),
                diff: DiffOutput::None,
                decoded: false,
            });
        };
        if let Some(algorithm) = parse_name(
            "algorithm",
            get_str(&options, "algorithm")?,
            Algorithm::ALL,
            Algorithm::as_str,
        )? {
            compare.algorithm = algorithm;
        }
        if let Some(threshold) = get_f64(&options, "threshold")? {
            compare.threshold = threshold;
        }
        if let Some(include_aa) = get_bool(&options, "includeAA")? {
            compare.include_aa = include_aa;
        }
        if let Some(alpha) = get_f64(&options, "alpha")? {
            compare.alpha = alpha;
        }
        if let Some(color) = parse_color("aaColor", get_f64_vec(&options, "aaColor")?)? {
            compare.aa_color = color;
        }
        if let Some(color) = parse_color("diffColor", get_f64_vec(&options, "diffColor")?)? {
            compare.diff_color = color;
        }
        compare.diff_color_alt =
            parse_color("diffColorAlt", get_f64_vec(&options, "diffColorAlt")?)?;
        if let Some(diff_mask) = get_bool(&options, "diffMask")? {
            compare.diff_mask = diff_mask;
        }
        if let Some(checkerboard) = get_bool(&options, "checkerboard")? {
            compare.checkerboard = checkerboard;
        }
        // pixelmatch treats a non-finite windowSize as no window, and uses
        // max(floor(windowSize), 1) otherwise.
        compare.window_size = get_f64(&options, "windowSize")?
            .filter(|size| size.is_finite())
            .map(|size| size.floor().clamp(1.0, f64::from(u32::MAX)) as u32);
        let diff = if get_bool(&options, "diffRaw")?.unwrap_or(false) {
            DiffOutput::Raw
        } else {
            match get_object(&options, "diff")? {
                None => DiffOutput::None,
                Some(encode) => DiffOutput::Encoded(parse_encode_options(encode)?),
            }
        };
        Ok(Self {
            compare,
            ignore_mask: get_bytes(&options, "ignoreMask")?.map(Bytes::Js),
            decode: parse_decode_options(get_object(&options, "decode")?)?,
            diff,
            decoded: get_bool(&options, "decoded")?.unwrap_or(false),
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

enum InputHandle {
    Encoded(Bytes),
    Raw(RawImageHandle),
}

impl InputHandle {
    #[inline(never)]
    fn new(input: Object<'_>) -> BindingResult<Self> {
        if get_f64(&input, "width")?.is_none() && get_f64(&input, "height")?.is_none() {
            Ok(Self::Encoded(Bytes::Js(get_req_bytes(&input, "data")?)))
        } else {
            Ok(Self::Raw(RawImageHandle::new(&input)?))
        }
    }

    /// Makes the handle of an input of a comparison. An error in a raw image
    /// names its input, as a decode error does.
    #[inline(never)]
    fn compared(input: Object<'_>, which: CompareInput) -> BindingResult<Self> {
        Self::new(input).map_err(|error| match error {
            BindingError::Image(error) => BindingError::Image(ImageError::Input {
                input: which,
                error: Box::new(error),
            }),
            BindingError::Argument(message) => {
                BindingError::Argument(format!("input {}: {message}", which.as_str()))
            }
            BindingError::Napi(error) => BindingError::Napi(error),
        })
    }

    fn into_owned(self) -> Self {
        match self {
            Self::Encoded(data) => Self::Encoded(data.into_owned()),
            Self::Raw(image) => Self::Raw(image.into_owned()),
        }
    }

    fn core(&self) -> BindingResult<CoreImageInput<'_>> {
        Ok(match self {
            Self::Encoded(data) => CoreImageInput::Encoded(data.as_slice()),
            Self::Raw(image) => CoreImageInput::Raw(image.image()?),
        })
    }
}

#[inline(never)]
fn rect_to_js<'env>(env: &'env Env, rect: anyfiles_image::Rect) -> Result<Unknown<'env>> {
    let mut object = Object::new(env)?;
    set_u32(&mut object, "x", rect.x)?;
    set_u32(&mut object, "y", rect.y)?;
    set_u32(&mut object, "width", rect.width)?;
    set_u32(&mut object, "height", rect.height)?;
    Ok(object.to_unknown())
}

#[inline(never)]
fn compare_result_to_js<'env>(
    env: &'env Env,
    output: anyfiles_image::compare::CompareImagesResult,
) -> Result<Unknown<'env>> {
    let result = output.result;
    let mut object = Object::new(env)?;
    set_u32(&mut object, "width", result.width)?;
    set_u32(&mut object, "height", result.height)?;
    set_f64(&mut object, "diffPixels", result.diff_pixels as f64)?;
    set_f64(
        &mut object,
        "antialiasedPixels",
        result.antialiased_pixels as f64,
    )?;
    match result.window_diff_pixels {
        Some(count) => set_f64(&mut object, "windowDiffPixels", count as f64)?,
        None => set_unknown(&mut object, "windowDiffPixels", null_value(env)?)?,
    }
    let diff_bounds = result
        .diff_bounds
        .map(|rect| rect_to_js(env, rect))
        .transpose()?;
    set_opt_unknown(env, &mut object, "diffBounds", diff_bounds)?;
    let diff_image = output
        .diff_image
        .map(|image| raw_image_to_js(env, &image))
        .transpose()?;
    set_opt_unknown(env, &mut object, "diffImage", diff_image)?;
    let diff_encoded = output
        .diff_encoded
        .map(|data| js_buffer(env, &data))
        .transpose()?;
    set_opt_unknown(env, &mut object, "diffEncoded", diff_encoded)?;
    // Each image is dropped after its copy, so that the peak memory has only
    // one more image.
    let decoded_a = output
        .decoded_a
        .map(|image| raw_image_to_js(env, &image))
        .transpose()?;
    set_opt_unknown(env, &mut object, "decodedA", decoded_a)?;
    let decoded_b = output
        .decoded_b
        .map(|image| raw_image_to_js(env, &image))
        .transpose()?;
    set_opt_unknown(env, &mut object, "decodedB", decoded_b)?;
    Ok(object.to_unknown())
}

struct CompareJob {
    a: InputHandle,
    b: InputHandle,
    options: ParsedCompareOptions,
}

impl CompareJob {
    #[inline(never)]
    fn new(a: Object<'_>, b: Object<'_>, options: Option<Object<'_>>) -> BindingResult<Self> {
        Ok(Self {
            a: InputHandle::compared(a, CompareInput::A)?,
            b: InputHandle::compared(b, CompareInput::B)?,
            options: ParsedCompareOptions::new(options)?,
        })
    }

    /// Copies the JavaScript buffers for an asynchronous task.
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
            self.a.core()?,
            self.b.core()?,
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
    let mut object = Object::new(env)?;
    set_f64(&mut object, "ssim", result.ssim)?;
    let map = result
        .map
        .map(|image| raw_image_to_js(env, &image))
        .transpose()?;
    set_opt_unknown(env, &mut object, "map", map)?;
    Ok(object.to_unknown())
}

struct SsimJob {
    a: InputHandle,
    b: InputHandle,
    options: anyfiles_image::ssim::SsimOptions,
}

impl SsimJob {
    #[inline(never)]
    fn new(
        a: Object<'_>,
        b: Object<'_>,
        map: Option<bool>,
        decode: Option<Object<'_>>,
    ) -> BindingResult<Self> {
        let a = InputHandle::compared(a, CompareInput::A)?;
        let b = InputHandle::compared(b, CompareInput::B)?;
        let mut core = anyfiles_image::ssim::SsimOptions::default();
        core.map = map.unwrap_or(false);
        core.decode = parse_decode_options(decode)?;
        Ok(Self {
            a,
            b,
            options: core,
        })
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<anyfiles_image::ssim::SsimResult> {
        Ok(anyfiles_image::ssim::ssim_images(
            self.a.core()?,
            self.b.core()?,
            &self.options,
        )?)
    }
}

// ---------------------------------------------------------------------------
// Resize, crop, and alpha bounds
// ---------------------------------------------------------------------------

/// Parses `output`: encode options, or None for 'raw'.
#[inline(never)]
fn parse_output(value: Option<Object<'_>>) -> BindingResult<ImageOutput> {
    match value {
        None => Ok(ImageOutput::Raw),
        Some(options) => Ok(ImageOutput::Encoded(parse_encode_options(options)?)),
    }
}

/// Parses an integer option from `min` to `max`.
fn parse_integer(option: &str, value: f64, min: u32, max: u32) -> BindingResult<u32> {
    if value.fract() != 0.0 || !(f64::from(min)..=f64::from(max)).contains(&value) {
        return Err(integer_error(option, value, min, max));
    }
    Ok(value as u32)
}

/// The error of an integer option that is not an integer from `min` to
/// `max`.
#[cold]
#[inline(never)]
fn integer_error(option: &str, value: f64, min: u32, max: u32) -> BindingError {
    argument(integer_message(option, value, min, max))
}

/// Formats a floating-point value for an error message without linking
/// `core::fmt::float`.
#[cold]
#[inline(never)]
fn format_f64(value: f64) -> String {
    use std::fmt::Write;
    if value.is_nan() {
        return "NaN".to_owned();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_infinite() {
        return format!("{sign}inf");
    }
    let abs = value.abs();
    if abs == 0.0 {
        return format!("{sign}0");
    }
    if abs.fract() == 0.0 && abs < ((1u64 << 53) as f64) {
        return format!("{sign}{}", abs as u64);
    }
    let mut out = String::from(sign);
    let (mantissa, exp) = if (1e-4..1e9).contains(&abs) {
        (abs, None)
    } else {
        let mut m = abs;
        let mut e = 0i32;
        while m >= 10.0 {
            m /= 10.0;
            e += 1;
        }
        while m < 1.0 {
            m *= 10.0;
            e -= 1;
        }
        (m, Some(e))
    };
    const SCALE: u64 = 1_000_000_000;
    let scaled = (mantissa * SCALE as f64).round() as u64;
    let int_part = scaled / SCALE;
    let mut frac = scaled % SCALE;
    let _ = write!(out, "{int_part}");
    if frac != 0 {
        let mut digits = 9usize;
        while frac.is_multiple_of(10) {
            frac /= 10;
            digits -= 1;
        }
        let _ = write!(out, ".{frac:0digits$}");
    }
    if let Some(e) = exp {
        let _ = write!(out, "e{e}");
    }
    out
}

/// The message of an integer option that is not an integer from `min` to
/// `max`. Only the error paths format the `f64` value.
#[cold]
#[inline(never)]
fn integer_message(option: &str, value: f64, min: u32, max: u32) -> String {
    format!(
        "{option} must be an integer from {min} to {max}, not {}",
        format_f64(value)
    )
}

#[inline(never)]
fn image_result_to_js<'env>(env: &'env Env, output: OutputImage) -> Result<Unknown<'env>> {
    match output {
        OutputImage::Raw(image) => raw_image_to_js(env, &image),
        OutputImage::Encoded(data) => js_buffer(env, &data),
    }
}

#[inline(never)]
fn parse_rect(rect: Object<'_>) -> BindingResult<anyfiles_image::Rect> {
    let max = anyfiles_image::MAX_DIMENSION;
    Ok(anyfiles_image::Rect {
        x: parse_integer("rect.x", get_req_f64(&rect, "x")?, 0, max)?,
        y: parse_integer("rect.y", get_req_f64(&rect, "y")?, 0, max)?,
        width: parse_integer("rect.width", get_req_f64(&rect, "width")?, 1, max)?,
        height: parse_integer("rect.height", get_req_f64(&rect, "height")?, 1, max)?,
    })
}

enum Transform {
    Resize(anyfiles_image::ResizeOptions),
    Crop(anyfiles_image::Rect),
}

/// A job of `resize` or `crop`: one input image and one output image.
struct TransformJob {
    input: InputHandle,
    decode: anyfiles_image::DecodeOptions,
    output: ImageOutput,
    transform: Transform,
}

impl TransformJob {
    #[inline(never)]
    fn resize(image: Object<'_>, options: Object<'_>) -> BindingResult<Self> {
        let max = anyfiles_image::MAX_DIMENSION;
        let mut resize = anyfiles_image::ResizeOptions::new(
            get_f64(&options, "width")?
                .map(|value| parse_integer("width", value, 1, max))
                .transpose()?,
            get_f64(&options, "height")?
                .map(|value| parse_integer("height", value, 1, max))
                .transpose()?,
        );
        if let Some(fit) = parse_name(
            "fit",
            get_str(&options, "fit")?,
            ResizeFit::ALL,
            ResizeFit::as_str,
        )? {
            resize.fit = fit;
        }
        if let Some(filter) = parse_name(
            "filter",
            get_str(&options, "filter")?,
            ResizeFilter::ALL,
            ResizeFilter::as_str,
        )? {
            resize.filter = filter;
        }
        Ok(Self {
            input: InputHandle::new(image)?,
            decode: parse_decode_options(get_object(&options, "decode")?)?,
            output: parse_output(get_object(&options, "output")?)?,
            transform: Transform::Resize(resize),
        })
    }

    #[inline(never)]
    fn crop(
        image: Object<'_>,
        rect: Object<'_>,
        decode: Option<Object<'_>>,
        output: Option<Object<'_>>,
    ) -> BindingResult<Self> {
        let rect = parse_rect(rect)?;
        Ok(Self {
            input: InputHandle::new(image)?,
            decode: parse_decode_options(decode)?,
            output: parse_output(output)?,
            transform: Transform::Crop(rect),
        })
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<OutputImage> {
        let loaded = self.input.core()?.load(&self.decode)?;
        let image = match &self.transform {
            Transform::Resize(options) => anyfiles_image::resize(loaded.image(), options)?,
            Transform::Crop(rect) => anyfiles_image::crop(loaded.image(), *rect)?,
        };
        Ok(self.output.write(image)?)
    }
}

/// A job of `alphaBounds`.
struct AlphaBoundsJob {
    input: InputHandle,
    decode: anyfiles_image::DecodeOptions,
    min_alpha: u8,
}

impl AlphaBoundsJob {
    #[inline(never)]
    fn new(
        image: Object<'_>,
        min_alpha: Option<f64>,
        decode: Option<Object<'_>>,
    ) -> BindingResult<Self> {
        let min_alpha = min_alpha
            .map(|value| parse_integer("minAlpha", value, 0, 255))
            .transpose()?
            .unwrap_or(255) as u8;
        Ok(Self {
            input: InputHandle::new(image)?,
            decode: parse_decode_options(decode)?,
            min_alpha,
        })
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<Option<anyfiles_image::Rect>> {
        let loaded = self.input.core()?.load(&self.decode)?;
        Ok(anyfiles_image::alpha_bounds(loaded.image(), self.min_alpha))
    }
}

// ---------------------------------------------------------------------------
// Perceptual hashes
// ---------------------------------------------------------------------------

#[inline(never)]
fn parse_hash_spec(spec: Object<'_>) -> BindingResult<HashOptions> {
    let algorithm = parse_name(
        "algorithm",
        Some(get_req_str(&spec, "algorithm")?),
        HashAlgorithm::ALL,
        HashAlgorithm::as_str,
    )?
    .expect("a name");
    let mut options = HashOptions::new(algorithm);
    options.hash_size = get_f64(&spec, "hashSize")?
        .map(|value| parse_integer("hashSize", value, 2, MAX_HASH_SIZE))
        .transpose()?;
    options.high_freq_factor = get_f64(&spec, "highFreqFactor")?
        .map(|value| parse_integer("highFreqFactor", value, 1, MAX_HASH_IMAGE_SIZE))
        .transpose()?;
    options.image_scale = get_f64(&spec, "imageScale")?
        .map(|value| parse_integer("imageScale", value, 1, MAX_HASH_IMAGE_SIZE))
        .transpose()?;
    options.wavelet = parse_name(
        "wavelet",
        get_str(&spec, "wavelet")?,
        Wavelet::ALL,
        Wavelet::as_str,
    )?;
    options.remove_max_haar_ll = get_bool(&spec, "removeMaxHaarLL")?;
    options.bin_bits = get_f64(&spec, "binBits")?
        .map(|value| parse_integer("binBits", value, 1, MAX_BIN_BITS))
        .transpose()?;
    Ok(options)
}

#[inline(never)]
fn image_hash_to_js<'env>(env: &'env Env, hash: CoreImageHash) -> Result<Unknown<'env>> {
    let mut object = Object::new(env)?;
    set_str(
        &mut object,
        "algorithm",
        hash.algorithm()
            .map(HashAlgorithm::as_str)
            .unwrap_or_default(),
    )?;
    set_u32(&mut object, "rows", hash.rows())?;
    set_u32(&mut object, "columns", hash.columns())?;
    set_str(&mut object, "hex", hash.hex())?;
    Ok(object.to_unknown())
}

enum ParsedHashInput {
    Hash(CoreImageHash),
    Hex(String),
}

#[inline(never)]
fn parse_hash_input(input: Object<'_>) -> BindingResult<ParsedHashInput> {
    let hex = get_req_str(&input, "hex")?;
    let rows = get_f64(&input, "rows")?;
    let columns = get_f64(&input, "columns")?;
    if rows.is_none() && columns.is_none() {
        return Ok(ParsedHashInput::Hex(hex));
    }
    let rows = parse_integer("rows", rows.unwrap_or(f64::NAN), 1, u32::MAX)?;
    let columns = parse_integer("columns", columns.unwrap_or(f64::NAN), 1, u32::MAX)?;
    let algorithm = parse_name(
        "algorithm",
        get_str(&input, "algorithm")?,
        HashAlgorithm::ALL,
        HashAlgorithm::as_str,
    )?;
    Ok(ParsedHashInput::Hash(CoreImageHash::from_hex(
        &hex,
        Some(rows),
        Some(columns),
        algorithm,
    )?))
}

/// A job of `hashImage`.
struct HashJob {
    input: InputHandle,
    decode: anyfiles_image::DecodeOptions,
    options: Vec<HashOptions>,
    many: bool,
}

impl HashJob {
    #[inline(never)]
    fn new(
        image: Object<'_>,
        hashes: Array<'_>,
        many: bool,
        decode: Option<Object<'_>>,
    ) -> BindingResult<Self> {
        let len = hashes.len();
        let mut parsed = Vec::with_capacity(len as usize);
        for index in 0..len {
            let item: Object<'_> = hashes
                .get(index)?
                .ok_or_else(|| Error::from_status(Status::ObjectExpected))?;
            let spec = parse_hash_spec(item)?;
            spec.check()?;
            parsed.push(spec);
        }
        Ok(Self {
            input: InputHandle::new(image)?,
            decode: parse_decode_options(decode)?,
            options: parsed,
            many,
        })
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<Vec<CoreImageHash>> {
        let loaded = self.input.core()?.load(&self.decode)?;
        Ok(anyfiles_image::hash::hash_image_many(
            loaded.image(),
            &self.options,
        )?)
    }
}

#[inline(never)]
fn hash_result_to_js<'env>(
    env: &'env Env,
    many: bool,
    mut hashes: Vec<CoreImageHash>,
) -> Result<Unknown<'env>> {
    if !many {
        return image_hash_to_js(env, hashes.remove(0));
    }
    let mut array = env.create_array(hashes.len() as u32)?;
    for (index, hash) in hashes.into_iter().enumerate() {
        array.set(index as u32, image_hash_to_js(env, hash)?)?;
    }
    Ok(array.coerce_to_object()?.to_unknown())
}

#[inline(never)]
fn hash_distance(a: Object<'_>, b: Object<'_>) -> BindingResult<u32> {
    Ok(match (parse_hash_input(a)?, parse_hash_input(b)?) {
        (ParsedHashInput::Hash(a), ParsedHashInput::Hash(b)) => a.distance(&b)?,
        (ParsedHashInput::Hex(a), ParsedHashInput::Hex(b)) => {
            anyfiles_image::hash::hex_distance(&a, &b)?
        }
        (ParsedHashInput::Hex(a), ParsedHashInput::Hash(b)) => b.distance_to_hex(&a)?,
        (ParsedHashInput::Hash(a), ParsedHashInput::Hex(b)) => a.distance_to_hex(&b)?,
    })
}
