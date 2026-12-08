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
use anyfiles_image::palette as pal;
use anyfiles_image::png::{
    PngColorType, PngCompression, PngDecodeOptions, PngEncodeColorType, PngEncodeOptions, PngFilter,
};
use anyfiles_image::{
    FormatDetails, ImageError, ImageOutput, Orientation, OutputImage, PixelFormat, ResizeFilter,
    ResizeFit,
};
use anyfiles_malloc as _;
use anyfiles_napi::async_task;
use napi::ScopedTask;
use napi::bindgen_prelude::*;
use napi_derive::napi;

// ---------------------------------------------------------------------------
// Array and value helpers
// ---------------------------------------------------------------------------

#[inline(never)]
fn set_unknown(object: &mut Object<'_>, field: &str, value: Unknown<'_>) -> Result<()> {
    object.set(field, value)
}

#[inline(never)]
fn set_str(env: &Env, object: &mut Object<'_>, field: &str, value: &str) -> Result<()> {
    let value = js_str(env, value)?;
    set_unknown(object, field, value)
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
fn js_f64<'env>(env: &'env Env, value: f64) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline]
fn js_u32<'env>(env: &'env Env, value: u32) -> Result<Unknown<'env>> {
    js_f64(env, f64::from(value))
}

#[inline(never)]
fn js_bool<'env>(env: &'env Env, value: bool) -> Result<Unknown<'env>> {
    value.into_unknown(env)
}

#[inline(never)]
fn js_buffer<'env>(env: &'env Env, data: &[u8]) -> Result<Unknown<'env>> {
    Ok(BufferSlice::copy_from(env, data)?.to_unknown())
}

/// Builds a JS array while keeping any N-API error sticky until [`finish`],
/// avoiding per-element error branches and intermediate `Vec<Unknown>` buffers.
struct JsArray<'env> {
    env: &'env Env,
    array: Option<Array<'env>>,
    index: u32,
    err: Option<Error>,
}

impl<'env> JsArray<'env> {
    #[inline(never)]
    fn new(env: &'env Env, len: u32) -> Self {
        match env.create_array(len) {
            Ok(array) => Self {
                env,
                array: Some(array),
                index: 0,
                err: None,
            },
            Err(err) => Self {
                env,
                array: None,
                index: 0,
                err: Some(err),
            },
        }
    }

    #[inline(never)]
    fn push_result(&mut self, value: Result<Unknown<'env>>) {
        if self.err.is_some() {
            return;
        }
        let Some(array) = &mut self.array else {
            return;
        };
        match value.and_then(|v| array.set(self.index, v)) {
            Ok(()) => self.index += 1,
            Err(err) => self.err = Some(err),
        }
    }

    #[inline(never)]
    fn push_f64(&mut self, value: f64) {
        let value = js_f64(self.env, value);
        self.push_result(value);
    }

    #[inline]
    fn push_u32(&mut self, value: u32) {
        self.push_f64(f64::from(value));
    }

    #[inline(never)]
    fn push_bool(&mut self, value: bool) {
        let value = js_bool(self.env, value);
        self.push_result(value);
    }

    #[inline(never)]
    fn push_str(&mut self, value: &str) {
        let value = js_str(self.env, value);
        self.push_result(value);
    }

    #[inline(never)]
    fn push_null(&mut self) {
        let value = null_value(self.env);
        self.push_result(value);
    }

    #[inline(never)]
    fn push_bytes(&mut self, data: &[u8]) {
        let value = js_buffer(self.env, data);
        self.push_result(value);
    }

    #[inline(never)]
    fn push_opt_f64(&mut self, value: Option<f64>) {
        match value {
            Some(value) => self.push_f64(value),
            None => self.push_null(),
        }
    }

    #[inline(never)]
    fn push_opt_bytes(&mut self, data: Option<&[u8]>) {
        match data {
            Some(data) => self.push_bytes(data),
            None => self.push_null(),
        }
    }

    #[inline(never)]
    fn push_opt_raw_image(&mut self, image: Option<&anyfiles_image::RawImage>) {
        match image {
            Some(image) => {
                let value = raw_image_to_js(self.env, image);
                self.push_result(value);
            }
            None => self.push_null(),
        }
    }

    #[inline(never)]
    fn finish(self) -> Result<Unknown<'env>> {
        if let Some(err) = self.err {
            return Err(err);
        }
        let array = self
            .array
            .ok_or_else(|| Error::from_status(Status::GenericFailure))?;
        Ok(array.to_unknown())
    }
}

/// Reads elements from a JS array while keeping the first N-API error sticky
/// until [`finish`], avoiding per-field error branches and unwind drop glue.
struct Args<'env, 'a> {
    array: &'a Array<'env>,
    err: Option<Error>,
}

impl<'env, 'a> Args<'env, 'a> {
    #[inline]
    fn new(array: &'a Array<'env>) -> Self {
        Self { array, err: None }
    }

    #[inline(never)]
    fn fail(&mut self, err: Error) {
        if self.err.is_none() {
            self.err = Some(err);
        }
    }

    #[inline]
    fn capture<T>(&mut self, result: Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(err) => {
                self.fail(err);
                None
            }
        }
    }

    #[inline(never)]
    fn elem(&mut self, index: u32) -> Option<Unknown<'env>> {
        if self.err.is_some() {
            return None;
        }
        let value = self.capture(self.array.get::<Unknown<'env>>(index))??;
        match self.capture(value.get_type())? {
            ValueType::Null | ValueType::Undefined => None,
            _ => Some(value),
        }
    }

    #[inline(never)]
    fn opt_bytes(&mut self, index: u32) -> Option<&'env [u8]> {
        let value = self.elem(index)?;
        self.capture(<&'env [u8]>::from_unknown(value))
    }

    #[inline(never)]
    fn req_bytes(&mut self, index: u32) -> &'env [u8] {
        match self.opt_bytes(index) {
            Some(value) => value,
            None => {
                self.fail(Error::from_status(Status::ObjectExpected));
                &[]
            }
        }
    }

    #[inline(never)]
    fn req_str(&mut self, index: u32) -> String {
        let bytes = self.req_bytes(index);
        if self.err.is_some() {
            return String::new();
        }
        match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => {
                self.fail(Error::from_status(Status::StringExpected));
                String::new()
            }
        }
    }

    #[inline(never)]
    fn opt_bool(&mut self, index: u32) -> Option<bool> {
        let value = self.elem(index)?;
        self.capture(bool::from_unknown(value))
    }

    #[inline(never)]
    fn req_bool(&mut self, index: u32) -> bool {
        match self.opt_bool(index) {
            Some(value) => value,
            None => {
                self.fail(Error::from_status(Status::BooleanExpected));
                false
            }
        }
    }

    #[inline(never)]
    fn opt_f64(&mut self, index: u32) -> Option<f64> {
        let value = self.elem(index)?;
        self.capture(f64::from_unknown(value))
    }

    #[inline(never)]
    fn req_f64(&mut self, index: u32) -> f64 {
        match self.opt_f64(index) {
            Some(value) => value,
            None => {
                self.fail(Error::from_status(Status::NumberExpected));
                0.0
            }
        }
    }

    #[inline(never)]
    fn opt_u32(&mut self, index: u32) -> Option<u32> {
        self.opt_f64(index).map(|value| value as u32)
    }

    #[inline(never)]
    fn req_u32(&mut self, index: u32) -> u32 {
        match self.opt_u32(index) {
            Some(value) => value,
            None => {
                self.fail(Error::from_status(Status::NumberExpected));
                0
            }
        }
    }

    #[inline(never)]
    fn opt_u8(&mut self, index: u32) -> Option<u8> {
        self.opt_u32(index).map(|value| value as u8)
    }

    #[inline(never)]
    fn opt_array(&mut self, index: u32) -> Option<Array<'env>> {
        let value = self.elem(index)?;
        self.capture(Array::from_unknown(value))
    }

    #[inline(never)]
    fn req_array(&mut self, index: u32) -> Option<Array<'env>> {
        let value = self.opt_array(index);
        if value.is_none() {
            self.fail(Error::from_status(Status::ArrayExpected));
        }
        value
    }

    #[inline(never)]
    fn req_enum_idx(&mut self, len: usize, index: u32) -> usize {
        let idx = self.req_u32(index) as usize;
        if idx < len {
            idx
        } else {
            self.fail(Error::from_status(Status::InvalidArg));
            0
        }
    }

    #[inline(never)]
    fn opt_enum_idx(&mut self, len: usize, index: u32) -> Option<usize> {
        let code = self.opt_u32(index)? as usize;
        if code < len {
            Some(code)
        } else {
            self.fail(Error::from_status(Status::InvalidArg));
            None
        }
    }

    #[inline]
    fn req_enum<T: Copy>(&mut self, all: &[T], index: u32) -> T {
        all[self.req_enum_idx(all.len(), index)]
    }

    #[inline]
    fn opt_enum<T: Copy>(&mut self, all: &[T], index: u32) -> Option<T> {
        self.opt_enum_idx(all.len(), index).map(|idx| all[idx])
    }

    #[inline(never)]
    fn check(self) -> Result<()> {
        match self.err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    #[inline]
    fn finish<T>(self, value: T) -> Result<T> {
        self.check()?;
        Ok(value)
    }
}

#[inline(never)]
fn arg_req_bytes<'env>(args: &Array<'env>, index: u32) -> Result<&'env [u8]> {
    let mut r = Args::new(args);
    let v = r.req_bytes(index);
    r.finish(v)
}

#[inline(never)]
fn arg_req_str(args: &Array<'_>, index: u32) -> Result<String> {
    let mut r = Args::new(args);
    let v = r.req_str(index);
    r.finish(v)
}

#[inline(never)]
fn arg_opt_array<'env>(args: &Array<'env>, index: u32) -> Result<Option<Array<'env>>> {
    let mut r = Args::new(args);
    let v = r.opt_array(index);
    r.finish(v)
}

#[inline(never)]
fn arg_req_array<'env>(args: &Array<'env>, index: u32) -> Result<Array<'env>> {
    let mut r = Args::new(args);
    let v = r.req_array(index);
    r.check()?;
    Ok(v.unwrap())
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
const OP_PALETTE_CONSTANTS: u32 = 16;
const OP_EXTRACT_PALETTE: u32 = 17;
const OP_EXTRACT_SWATCHES: u32 = 18;
const OP_SELECT_SWATCHES: u32 = 19;
const OP_APPLY_PALETTE: u32 = 20;
const OP_QUANTIZE: u32 = 21;
const OP_NEAREST_COLOR: u32 = 22;
const OP_REMAP_PALETTE: u32 = 23;
const OP_ENCODE_INDEXED: u32 = 24;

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
    let width = js_u32(env, dimensions.width)?;
    let height = js_u32(env, dimensions.height)?;
    set_unknown(&mut object, "width", width)?;
    set_unknown(&mut object, "height", height)?;
    Ok(object.to_unknown())
}

/// Makes a JavaScript `Error` with a `code` property, and the `format`,
/// `input`, `index`, `expected`, `actual`, `quality`, and `qualityMin`
/// properties when they apply.
#[cold]
#[inline(never)]
fn to_js_error(env: &Env, error: BindingError) -> Error {
    let error = match error {
        BindingError::Napi(error) => return error,
        BindingError::Image(error) => error,
    };
    let build = || -> Result<Error> {
        let mut object = env.create_error(Error::from_reason(error.to_string()))?;
        set_str(env, &mut object, "code", error.code())?;
        if let Some(format) = error.format() {
            set_str(env, &mut object, "format", format.as_str())?;
        }
        if let Some(input) = error.input() {
            set_str(env, &mut object, "input", input.as_str())?;
        }
        if let Some(index) = error.index() {
            let index = js_f64(env, index as f64)?;
            set_unknown(&mut object, "index", index)?;
        }
        match error.without_input() {
            ImageError::SizeMismatch { expected, actual } => {
                let expected = dimensions_object(env, *expected)?;
                let actual = dimensions_object(env, *actual)?;
                set_unknown(&mut object, "expected", expected)?;
                set_unknown(&mut object, "actual", actual)?;
            }
            ImageError::Quality { quality, min } => {
                let quality = js_f64(env, *quality)?;
                let min = js_f64(env, *min)?;
                set_unknown(&mut object, "quality", quality)?;
                set_unknown(&mut object, "qualityMin", min)?;
            }
            _ => {}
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
        set_str(env, &mut object, "code", code.unwrap_or("ERR_IO"))?;
        set_str(env, &mut object, "path", path)?;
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
    let mut r = Args::new(&formats);
    let mut out = Vec::with_capacity(len as usize);
    for index in 0..len {
        out.push(r.req_enum(ImageFormat::ALL, index));
    }
    r.finish(Some(out))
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
    let mut r = Args::new(&options);
    let formats = r.opt_array(0);
    core.max_pixels = r.req_f64(1) as u64;
    core.orientation = r.req_enum(Orientation::ALL, 2);
    let mut png = PngDecodeOptions::default();
    png.check_crc = r.req_bool(3);
    core.png = png;
    r.check()?;
    core.formats = parse_formats(formats)?;
    Ok(core)
}

#[inline(never)]
fn parse_color_array(color: &Array<'_>) -> Result<[u8; 3]> {
    let mut r = Args::new(color);
    let rgb = [r.req_u32(0) as u8, r.req_u32(1) as u8, r.req_u32(2) as u8];
    r.finish(rgb)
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
    let mut r = Args::new(options);
    match r.req_u32(0) {
        0 => {
            let mut png = PngEncodeOptions::default();
            // Not set: 'indexed' for an indexed image and for the output of
            // the palette functions, and 'rgba' otherwise.
            png.color_type = r.opt_enum(PngEncodeColorType::ALL, 1);
            png.compression = r.req_enum(PngCompression::ALL, 2);
            png.filter = r.opt_enum(PngFilter::ALL, 3);
            r.check()?;
            png.background = parse_opt_color(options, 4)?;
            Ok(anyfiles_image::EncodeOptions::Png(png))
        }
        1 => {
            let mut jpeg = JpegEncodeOptions::default();
            jpeg.quality = r.req_u32(1) as u8;
            jpeg.progressive = r.req_bool(2);
            jpeg.chroma_subsampling = r.req_enum(JpegChromaSubsampling::ALL, 3);
            jpeg.color_type = r.req_enum(JpegEncodeColorType::ALL, 4);
            r.check()?;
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

enum Bytes<'env> {
    Borrowed(&'env [u8]),
    Owned(Vec<u8>),
}

impl<'env> Bytes<'env> {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Borrowed(data) => data,
            Self::Owned(data) => data,
        }
    }

    #[inline(never)]
    fn into_owned(self) -> Bytes<'static> {
        match self {
            Self::Borrowed(data) => Bytes::Owned(data.to_vec()),
            Self::Owned(data) => Bytes::Owned(data),
        }
    }

    #[inline(never)]
    fn into_owned_prefix(self) -> Bytes<'static> {
        match self {
            Self::Borrowed(data) => {
                let len = anyfiles::image::detect_prefix_len(data).min(data.len());
                Bytes::Owned(data[..len].to_vec())
            }
            Self::Owned(data) => Bytes::Owned(data),
        }
    }
}

struct RawImageHandle<'env> {
    width: u32,
    height: u32,
    data: Bytes<'env>,
}

impl<'env> RawImageHandle<'env> {
    #[inline(never)]
    fn new(input: &Array<'env>) -> Result<Self> {
        let mut r = Args::new(input);
        let width = r.req_u32(0);
        let height = r.req_u32(1);
        let data = r.req_bytes(2);
        r.finish(Self {
            width,
            height,
            data: Bytes::Borrowed(data),
        })
    }

    fn into_owned(self) -> RawImageHandle<'static> {
        RawImageHandle {
            width: self.width,
            height: self.height,
            data: self.data.into_owned(),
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

enum InputHandle<'env> {
    Encoded(Bytes<'env>),
    Raw(RawImageHandle<'env>),
}

impl<'env> InputHandle<'env> {
    #[inline(never)]
    fn new(input: &Array<'env>) -> Result<Self> {
        if input.len() == 1 {
            Ok(Self::Encoded(Bytes::Borrowed(arg_req_bytes(input, 0)?)))
        } else {
            Ok(Self::Raw(RawImageHandle::new(input)?))
        }
    }

    #[inline(never)]
    fn into_owned(self) -> InputHandle<'static> {
        match self {
            Self::Encoded(data) => InputHandle::Encoded(data.into_owned()),
            Self::Raw(image) => InputHandle::Raw(image.into_owned()),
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
fn raw_image_to_js<'env>(
    env: &'env Env,
    image: &anyfiles_image::RawImage,
) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, 3);
    out.push_u32(image.width());
    out.push_u32(image.height());
    out.push_bytes(image.data());
    out.finish()
}

#[inline(never)]
fn rect_to_js<'env>(env: &'env Env, rect: anyfiles_image::Rect) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, 4);
    out.push_u32(rect.x);
    out.push_u32(rect.y);
    out.push_u32(rect.width);
    out.push_u32(rect.height);
    out.finish()
}

#[inline(never)]
fn detected_format_to_js<'env>(env: &'env Env, format: ImageFormat) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, 2);
    out.push_str(format.as_str());
    out.push_str(format.mime_type());
    out.finish()
}

#[inline(never)]
fn image_info_to_js<'env>(
    env: &'env Env,
    info: anyfiles_image::ImageInfo,
) -> Result<Unknown<'env>> {
    let details = match info.details {
        FormatDetails::Png(png) => {
            let mut d = JsArray::new(env, 5);
            d.push_u32(0);
            d.push_u32(u32::from(png.bit_depth));
            d.push_str(png.color_type.as_str());
            d.push_bool(png.interlaced);
            d.push_opt_f64(png.gamma);
            d.finish()
        }
        FormatDetails::Jpeg(jpeg) => {
            let mut d = JsArray::new(env, 3);
            d.push_u32(1);
            d.push_bool(jpeg.progressive);
            d.push_str(jpeg.color_space.as_str());
            d.finish()
        }
        _ => null_value(env),
    };
    let mut out = JsArray::new(env, 9);
    out.push_str(info.format.as_str());
    out.push_str(info.format.mime_type());
    out.push_u32(info.width);
    out.push_u32(info.height);
    out.push_bool(info.has_alpha);
    out.push_u32(info.frame_count);
    out.push_u32(u32::from(info.orientation));
    out.push_bool(info.has_icc_profile);
    out.push_result(details);
    out.finish()
}

#[inline(never)]
fn decoded_image_to_js<'env>(
    env: &'env Env,
    decoded: anyfiles_image::DecodedImage,
) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, 4);
    out.push_u32(decoded.image.width());
    out.push_u32(decoded.image.height());
    out.push_bytes(decoded.image.data());
    let info = image_info_to_js(env, decoded.info);
    out.push_result(info);
    out.finish()
}

#[inline(never)]
fn list_format_support() -> String {
    let mut out = String::new();
    for (index, &format) in ImageFormat::ALL.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let support = anyfiles_image::format_support(format);
        let flags = u8::from(support.read_info)
            | (u8::from(support.decode) << 1)
            | (u8::from(support.encode) << 2);
        out.push_str(format.as_str());
        out.push('\t');
        out.push_str(format.mime_type());
        out.push('\t');
        out.push(char::from(b'0' + flags));
    }
    out
}

// ---------------------------------------------------------------------------
// Jobs on the thread pool
// ---------------------------------------------------------------------------

enum JobInputs<'env> {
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

    fn one(input: InputHandle<'env>) -> Self {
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

enum JobOp {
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

// ---------------------------------------------------------------------------
// Compare
// ---------------------------------------------------------------------------

struct ParsedCompareOptions {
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
fn compare_result_to_js<'env>(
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
fn parse_compare_job<'env>(args: &Array<'env>) -> Result<(JobInputs<'env>, JobOp)> {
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
fn run_compare(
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

// ---------------------------------------------------------------------------
// SSIM
// ---------------------------------------------------------------------------

#[inline(never)]
fn ssim_result_to_js<'env>(
    env: &'env Env,
    result: anyfiles_image::ssim::SsimResult,
) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, 2);
    out.push_f64(result.ssim);
    out.push_opt_raw_image(result.map.as_ref());
    out.finish()
}

#[inline(never)]
fn parse_ssim_job<'env>(args: &Array<'env>) -> Result<(JobInputs<'env>, JobOp)> {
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
fn run_ssim(
    a: CoreImageInput<'_>,
    b: CoreImageInput<'_>,
    options: &anyfiles_image::ssim::SsimOptions,
) -> BindingResult<anyfiles_image::ssim::SsimResult> {
    Ok(anyfiles_image::ssim::ssim_images(a, b, options)?)
}

// ---------------------------------------------------------------------------
// Resize, crop, and alpha bounds
// ---------------------------------------------------------------------------

enum Transform {
    Resize(anyfiles_image::ResizeOptions),
    Crop(anyfiles_image::Rect),
}

#[inline(never)]
fn parse_transform_job<'env>(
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
fn run_transform(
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
fn parse_alpha_bounds_job<'env>(args: &Array<'env>) -> Result<(JobInputs<'env>, JobOp)> {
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
fn run_alpha_bounds(
    input: CoreImageInput<'_>,
    decode: &anyfiles_image::DecodeOptions,
    min_alpha: u8,
) -> BindingResult<Option<anyfiles_image::Rect>> {
    let loaded = input.load(decode)?;
    Ok(anyfiles_image::alpha_bounds(loaded.image(), min_alpha))
}

// ---------------------------------------------------------------------------
// Perceptual hashes
// ---------------------------------------------------------------------------

#[inline(never)]
fn parse_hash_job<'env>(args: &Array<'env>) -> BindingResult<(JobInputs<'env>, JobOp)> {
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
fn run_hash(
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
fn hash_result_to_js<'env>(env: &'env Env, hashes: Vec<CoreImageHash>) -> Result<Unknown<'env>> {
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

// ---------------------------------------------------------------------------
// Palettes
// ---------------------------------------------------------------------------

// The values without an `ALL` constant in the crate, in the order of the
// name lists of index.js.
const PNG_FILE_COLOR_TYPES: &[PngColorType] = &[
    PngColorType::Gray,
    PngColorType::GrayAlpha,
    PngColorType::Rgb,
    PngColorType::Rgba,
    PngColorType::Indexed,
];
const MMCQ_COLOR_SPACES: &[pal::MmcqColorSpace] =
    &[pal::MmcqColorSpace::Rgb, pal::MmcqColorSpace::Oklch];
const RGBQUANT_HISTOGRAMS: &[pal::RgbQuantHistogram] = &[
    pal::RgbQuantHistogram::MinPop,
    pal::RgbQuantHistogram::TopPop,
];
const PNN_BINS: &[pal::PnnBins] = &[pal::PnnBins::Rgb565, pal::PnnBins::Rgb444];
const PALETTE_SORTS: &[pal::PaletteSort] = &[pal::PaletteSort::Population, pal::PaletteSort::None];
const FALLBACKS: &[pal::Fallback] = &[pal::Fallback::None, pal::Fallback::Colorthief];
const QUANTIZE_SORTS: &[pal::QuantizeSort] = &[
    pal::QuantizeSort::None,
    pal::QuantizeSort::Population,
    pal::QuantizeSort::TransparentFirst,
];
const MAPPINGS: &[pal::Mapping] = &[pal::Mapping::Nearest, pal::Mapping::Algorithm];

/// Parses the colors of a palette: r, g, b, and a of each color. index.js
/// checks the channels.
#[inline(never)]
fn parse_colors(data: &[u8]) -> Vec<pal::Color> {
    let (colors, _) = data.as_chunks::<4>();
    let mut out = Vec::with_capacity(colors.len());
    for rgba in colors {
        out.push(pal::Color::from_rgba(*rgba));
    }
    out
}

/// Parses `[code, ...options]` of the algorithm.
#[inline(never)]
fn parse_algorithm(input: &Array<'_>) -> Result<pal::PaletteAlgorithm> {
    let mut r = Args::new(input);
    let alg = match r.req_u32(0) {
        0 => pal::PaletteAlgorithm::Wu {
            bits: r.req_u32(1) as u8,
        },
        1 => pal::PaletteAlgorithm::Mmcq {
            variant: r.req_enum(pal::MmcqVariant::ALL, 1),
            color_space: r.req_enum(MMCQ_COLOR_SPACES, 2),
        },
        2 => pal::PaletteAlgorithm::NeuQuant,
        3 => pal::PaletteAlgorithm::NeuQuantFloat,
        4 => pal::PaletteAlgorithm::RgbQuant {
            histogram: r.req_enum(RGBQUANT_HISTOGRAMS, 1),
        },
        5 => {
            let mut options = pal::PnnOptions::default();
            if let Some(bins) = r.opt_enum(PNN_BINS, 1) {
                options.bins = bins;
            }
            if let Some(sqrt) = r.opt_bool(2) {
                options.sqrt = sqrt;
            }
            options.one_bit_alpha = r.opt_u8(3);
            options.clear_alpha_threshold = r.req_u32(4) as u8;
            options.clear_alpha_color = r.req_u32(5) as u8;
            pal::PaletteAlgorithm::Pnn(options)
        }
        6 => pal::PaletteAlgorithm::MedianCut,
        7 => pal::PaletteAlgorithm::MaxCoverage,
        8 => pal::PaletteAlgorithm::Octree,
        9 => pal::PaletteAlgorithm::Exact,
        10 => pal::PaletteAlgorithm::Colorgram,
        11 => pal::PaletteAlgorithm::Extcolors {
            tolerance: r.req_f64(1),
        },
        _ => return Err(Error::from_status(Status::InvalidArg)),
    };
    r.finish(alg)
}

/// Parses `[kernel, strength, serpentine, minDistance, gimpError,
/// queueSize, propagation]`. A null option has its default value.
#[inline(never)]
fn parse_dither(args: &Array<'_>, index: u32) -> Result<Option<pal::DitherOptions>> {
    let Some(input) = arg_opt_array(args, index)? else {
        return Ok(None);
    };
    let mut r = Args::new(&input);
    let kernel = r.req_enum(pal::DitherKernel::ALL, 0);
    let mut options = pal::DitherOptions::kernel(kernel);
    if let Some(strength) = r.opt_f64(1) {
        options.strength = strength;
    }
    if let Some(serpentine) = r.opt_bool(2) {
        options.serpentine = serpentine;
    }
    if let Some(min_distance) = r.opt_f64(3) {
        options.min_distance = min_distance;
    }
    if let Some(gimp_error) = r.opt_bool(4) {
        options.gimp_error = gimp_error;
    }
    if let Some(queue_size) = r.opt_u32(5) {
        options.queue_size = queue_size;
    }
    if let Some(propagation) = r.opt_f64(6) {
        options.propagation = propagation;
    }
    r.finish(Some(options))
}

/// Parses `[rgb, alpha, oneBitAlpha]`.
#[inline(never)]
fn parse_posterize(args: &Array<'_>, index: u32) -> Result<Option<pal::Posterize>> {
    let Some(input) = arg_opt_array(args, index)? else {
        return Ok(None);
    };
    let mut r = Args::new(&input);
    let posterize = pal::Posterize {
        rgb: r.req_u32(0) as u8,
        alpha: r.req_u32(1) as u8,
        one_bit_alpha: r.opt_u8(2),
    };
    r.finish(Some(posterize))
}

/// Parses `[kind, x, y, width, height]`: kind 0 is a rectangle in pixels,
/// and kind 1 is a rectangle as fractions.
#[inline(never)]
fn parse_region(args: &Array<'_>, index: u32) -> Result<Option<pal::Region>> {
    let Some(input) = arg_opt_array(args, index)? else {
        return Ok(None);
    };
    let mut r = Args::new(&input);
    let region = if r.req_u32(0) == 0 {
        pal::Region::Pixels(anyfiles_image::Rect {
            x: r.req_u32(1),
            y: r.req_u32(2),
            width: r.req_u32(3),
            height: r.req_u32(4),
        })
    } else {
        pal::Region::Fraction(pal::FractionRect {
            x: r.req_f64(1),
            y: r.req_f64(2),
            width: r.req_f64(3),
            height: r.req_f64(4),
        })
    };
    r.finish(Some(region))
}

/// Parses the decode options at `index` and the orientation at `index + 1`,
/// which is null when the caller did not set it.
#[inline(never)]
fn parse_palette_decode(args: &Array<'_>, index: u32) -> Result<pal::PaletteDecode> {
    let mut r = Args::new(args);
    let decode_arr = r.opt_array(index);
    let orientation = r.opt_enum(Orientation::ALL, index + 1);
    r.check()?;
    Ok(pal::PaletteDecode {
        options: parse_decode_options(decode_arr)?,
        orientation,
    })
}

/// Parses the output kind at `index` (0: indexed, 1: raw, 2: encoded) and
/// the encode options at `index + 1`.
#[inline(never)]
fn parse_palette_output(args: &Array<'_>, index: u32) -> Result<pal::PaletteOutput> {
    let mut r = Args::new(args);
    let kind = r.req_u32(index);
    let enc_arr = if kind > 1 {
        r.req_array(index + 1)
    } else {
        None
    };
    r.check()?;
    Ok(match kind {
        0 => pal::PaletteOutput::Indexed,
        1 => pal::PaletteOutput::Raw,
        _ => pal::PaletteOutput::Encoded(parse_encode_options(&enc_arr.unwrap())?),
    })
}

/// Parses the options of `extractPalette`, which are also the palette
/// options of `extractSwatches` and `quantize`. See `encodePaletteOptions`
/// in index.js for the layout.
#[inline(never)]
fn parse_palette_options(input: &Array<'_>) -> Result<pal::PaletteOptions> {
    let mut r = Args::new(input);
    let preset = r.opt_enum(pal::Preset::ALL, 0);
    let colors = r.opt_u32(1);
    let alg_arr = r.opt_array(2);
    let alpha = r.opt_bool(3);
    let distance = r.opt_enum(pal::ColorDistance::ALL, 4);
    let fixed_bytes = r.opt_bytes(5);
    let kmeans = r.opt_u32(6);
    let sort = r.opt_enum(PALETTE_SORTS, 7);
    let fallback = r.opt_enum(FALLBACKS, 8);
    let downscale = r.opt_f64(12);
    let max_dimension = r.opt_u32(13);
    let clear_transparent = r.opt_bool(15);
    let step = r.opt_u32(16);
    let min_alpha = r.opt_u32(17).map(|value| value as u16);
    let white_threshold = r.opt_u8(18);
    let black_threshold = r.opt_u8(19);
    let min_saturation = r.opt_f64(20);
    r.check()?;
    let algorithm = match alg_arr {
        Some(algorithm) => Some(parse_algorithm(&algorithm)?),
        None => None,
    };
    let fixed_colors = fixed_bytes.map(parse_colors).unwrap_or_default();
    Ok(pal::PaletteOptions {
        preset,
        colors,
        algorithm,
        alpha,
        distance,
        fixed_colors,
        kmeans,
        sort,
        fallback,
        decode: parse_palette_decode(input, 9)?,
        sample: pal::SampleSettings {
            region: parse_region(input, 11)?,
            downscale,
            max_dimension,
            posterize: parse_posterize(input, 14)?,
            clear_transparent,
            step,
            min_alpha,
            white_threshold,
            black_threshold,
            min_saturation,
        },
    })
}

/// Parses `[generator, targets]`. `targets` has the 14 targets and weights
/// of node-vibrant in the order of the fields of `SwatchTargets`, or is
/// null.
#[inline(never)]
fn parse_generator(input: &Array<'_>) -> Result<pal::SwatchGenerator> {
    let mut r = Args::new(input);
    let kind = r.req_u32(0);
    let values = if kind == 0 { r.opt_array(1) } else { None };
    r.check()?;
    if kind != 0 {
        return Ok(pal::SwatchGenerator::Colorthief3);
    }
    let mut core = pal::SwatchTargets::default();
    if let Some(values) = values {
        let mut vr = Args::new(&values);
        let targets = [
            &mut core.target_dark_luma,
            &mut core.max_dark_luma,
            &mut core.min_light_luma,
            &mut core.target_light_luma,
            &mut core.min_normal_luma,
            &mut core.target_normal_luma,
            &mut core.max_normal_luma,
            &mut core.target_mutes_saturation,
            &mut core.max_mutes_saturation,
            &mut core.target_vibrant_saturation,
            &mut core.min_vibrant_saturation,
            &mut core.weight_saturation,
            &mut core.weight_luma,
            &mut core.weight_population,
        ];
        for (index, target) in targets.into_iter().enumerate() {
            if let Some(value) = vr.opt_f64(index as u32) {
                *target = value;
            }
        }
        vr.check()?;
    }
    Ok(pal::SwatchGenerator::NodeVibrant(core))
}

/// An input of the palette functions, with the PNG color type of its file
/// when it is a `DecodedImage`: `[data]` or `[width, height, data,
/// pngColorType]`.
struct PaletteInputHandle<'env> {
    input: InputHandle<'env>,
    png_color_type: Option<PngColorType>,
}

impl<'env> PaletteInputHandle<'env> {
    #[inline(never)]
    fn new(input: &Array<'env>) -> Result<Self> {
        let mut r = Args::new(input);
        let png_color_type = r.opt_enum(PNG_FILE_COLOR_TYPES, 3);
        r.check()?;
        Ok(Self {
            png_color_type,
            input: InputHandle::new(input)?,
        })
    }

    fn into_owned(self) -> PaletteInputHandle<'static> {
        PaletteInputHandle {
            input: self.input.into_owned(),
            png_color_type: self.png_color_type,
        }
    }

    fn core(&self) -> pal::PaletteImage<'_> {
        match &self.input {
            InputHandle::Encoded(data) => pal::PaletteImage::Encoded(data.as_slice()),
            InputHandle::Raw(image) => pal::PaletteImage::Raw {
                image: image.image(),
                png_color_type: self.png_color_type,
            },
        }
    }
}

enum ExtractKind {
    Palette(pal::PaletteOptions),
    Swatches(pal::SwatchOptions),
}

/// Takes `[inputs, list, paletteOptions, generator]`. Only
/// `extractSwatches` has the generator.
#[inline(never)]
fn parse_extract_job<'env>(
    args: &Array<'env>,
    swatches: bool,
) -> BindingResult<(JobInputs<'env>, JobOp)> {
    let mut r = Args::new(args);
    let inputs = r.req_array(0);
    let list = r.req_bool(1);
    let palette_arr = r.req_array(2);
    let gen_arr = if swatches { r.req_array(3) } else { None };
    r.check()?;
    let palette = parse_palette_options(&palette_arr.unwrap())?;
    let kind = if swatches {
        ExtractKind::Swatches(pal::SwatchOptions {
            palette,
            generator: parse_generator(&gen_arr.unwrap())?,
        })
    } else {
        ExtractKind::Palette(palette)
    };
    let inputs = inputs.unwrap();
    let len = inputs.len();
    let mut images = Vec::with_capacity(len as usize);
    for index in 0..len {
        images.push(PaletteInputHandle::new(&arg_req_array(&inputs, index)?)?);
    }
    Ok((JobInputs::Many(images), JobOp::Extract { list, kind }))
}

#[inline(never)]
fn run_extract(
    handles: &[PaletteInputHandle<'_>],
    list: bool,
    kind: &ExtractKind,
) -> BindingResult<JobOutput> {
    let mut images = Vec::with_capacity(handles.len());
    for image in handles {
        images.push(image.core());
    }
    let result = match kind {
        ExtractKind::Palette(options) => {
            pal::extract_palette(&images, options).map(JobOutput::Palette)
        }
        ExtractKind::Swatches(options) => pal::extract_swatches(&images, options)
            .map(|swatches| JobOutput::Swatches(Box::new(swatches))),
    };
    result.map_err(|error| match error {
        // One image that is not in a list has no index.
        ImageError::InImage { error, .. } if !list => BindingError::Image(*error),
        error => BindingError::Image(error),
    })
}

enum RemapKind {
    Apply {
        palette: Vec<pal::Color>,
        options: pal::ApplyPaletteOptions,
    },
    Quantize(pal::QuantizeOptions),
}

/// `applyPalette` takes `[input, palette, options]`, where `options` is
/// `[preset, dither, distance, clearTransparent, posterize, decode,
/// orientation, outputKind, outputEncode]`. `quantize` takes `[input,
/// paletteOptions, options]`, where `options` is `[sort, dither, mapping,
/// quality, outputKind, outputEncode]`.
#[inline(never)]
fn parse_remap_job<'env>(
    args: &Array<'env>,
    quantize: bool,
) -> BindingResult<(JobInputs<'env>, JobOp)> {
    let options = arg_req_array(args, 2)?;
    let kind = if quantize {
        let mut r = Args::new(&options);
        let sort = r.opt_enum(QUANTIZE_SORTS, 0);
        let mapping = r.opt_enum(MAPPINGS, 2);
        let quality_arr = r.opt_array(3);
        r.check()?;
        let quality = match quality_arr {
            Some(quality) => {
                let mut qr = Args::new(&quality);
                let q = pal::QualityOptions {
                    min: qr.req_f64(0),
                    target: qr.req_f64(1),
                };
                qr.finish(Some(q))?
            }
            None => None,
        };
        RemapKind::Quantize(pal::QuantizeOptions {
            palette: parse_palette_options(&arg_req_array(args, 1)?)?,
            sort,
            dither: parse_dither(&options, 1)?,
            mapping,
            quality,
            output: parse_palette_output(&options, 4)?,
        })
    } else {
        let mut r = Args::new(&options);
        let preset = r.opt_enum(pal::Preset::ALL, 0);
        let distance = r.opt_enum(pal::ColorDistance::ALL, 2);
        let clear_transparent = r.opt_bool(3);
        r.check()?;
        RemapKind::Apply {
            palette: parse_colors(arg_req_bytes(args, 1)?),
            options: pal::ApplyPaletteOptions {
                preset,
                dither: parse_dither(&options, 1)?,
                distance,
                clear_transparent,
                posterize: parse_posterize(&options, 4)?,
                decode: parse_palette_decode(&options, 5)?,
                output: parse_palette_output(&options, 7)?,
            },
        }
    };
    Ok((
        JobInputs::One(PaletteInputHandle::new(&arg_req_array(args, 0)?)?),
        JobOp::Remap(kind),
    ))
}

#[inline(never)]
fn run_remap(image: pal::PaletteImage<'_>, kind: &RemapKind) -> BindingResult<pal::PaletteResult> {
    Ok(match kind {
        RemapKind::Apply { palette, options } => pal::apply_palette(image, palette, options)?,
        RemapKind::Quantize(options) => pal::quantize(image, options)?,
    })
}

/// Makes an indexed image from `[width, height, palette, data]`. `palette`
/// has r, g, b, and a of each color.
#[inline(never)]
fn parse_indexed_image(input: &Array<'_>) -> BindingResult<pal::IndexedImage> {
    let mut r = Args::new(input);
    let width = r.req_u32(0);
    let height = r.req_u32(1);
    let palette = r.req_bytes(2);
    let data = r.req_bytes(3);
    r.check()?;
    Ok(pal::IndexedImage::new(
        width,
        height,
        parse_colors(palette),
        data.to_vec(),
    )?)
}

/// A job of `encode` with an indexed image. The image owns its data.
struct EncodeIndexedJob {
    image: pal::IndexedImage,
    options: anyfiles_image::EncodeOptions,
}

impl EncodeIndexedJob {
    #[inline(never)]
    fn new(args: &Array<'_>) -> BindingResult<Self> {
        Ok(Self {
            image: parse_indexed_image(&arg_req_array(args, 0)?)?,
            options: parse_encode_options(&arg_req_array(args, 1)?)?,
        })
    }

    #[inline(never)]
    fn run(&self) -> BindingResult<Vec<u8>> {
        Ok(anyfiles_image::encode_indexed(&self.image, &self.options)?)
    }
}

/// Returns `[webPalette, swatchRoles]`: r, g, and b of each color of the
/// Pillow WEB palette, and the swatch roles separated by newlines.
#[inline(never)]
fn palette_constants(env: &Env) -> Result<Unknown<'_>> {
    let mut roles = String::new();
    for role in pal::SwatchRole::ALL {
        if !roles.is_empty() {
            roles.push('\n');
        }
        roles.push_str(role.as_str());
    }
    let mut out = JsArray::new(env, 2);
    out.push_bytes(pal::WEB_PALETTE.as_flattened());
    out.push_str(&roles);
    out.finish()
}

/// Returns h, s, l, population, and proportion of each color, as
/// little-endian `f64` values.
#[inline(never)]
fn palette_values(colors: &[pal::PaletteColor]) -> Vec<u8> {
    let proportions = pal::proportions(colors);
    let mut out = vec![0u8; colors.len() * 5 * 8];
    for ((dst, color), proportion) in out
        .as_chunks_mut::<40>()
        .0
        .iter_mut()
        .zip(colors)
        .zip(proportions)
    {
        let [h, s, l] = color.color.hsl();
        for (slot, value) in dst.as_chunks_mut::<8>().0.iter_mut().zip([
            h,
            s,
            l,
            color.population as f64,
            proportion,
        ]) {
            *slot = value.to_le_bytes();
        }
    }
    out
}

/// Returns `[rgba, values]`: r, g, b, and a of each color, and the values of
/// `palette_values`.
#[inline(never)]
fn palette_colors_to_js<'env>(
    env: &'env Env,
    colors: &[pal::PaletteColor],
) -> Result<Unknown<'env>> {
    let mut rgba = Vec::with_capacity(colors.len() * 4);
    for color in colors {
        rgba.extend_from_slice(&color.color.to_rgba());
    }
    let mut out = JsArray::new(env, 2);
    out.push_bytes(&rgba);
    out.push_bytes(&palette_values(colors));
    out.finish()
}

/// Returns `[width, height, data, paletteData, values, quality]`.
#[inline(never)]
fn indexed_image_to_js<'env>(env: &'env Env, image: &pal::IndexedImage) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, 6);
    out.push_u32(image.width());
    out.push_u32(image.height());
    out.push_bytes(image.data());
    out.push_bytes(&image.palette_data());
    out.push_bytes(&palette_values(image.palette()));
    out.push_opt_f64(image.quality());
    out.finish()
}

/// Returns an indexed image (an array of 6 items), a raw image (an array of
/// 3 items), or an encoded file (a Buffer).
#[inline(never)]
fn palette_result_to_js(env: &Env, result: pal::PaletteResult) -> Result<Unknown<'_>> {
    match result {
        pal::PaletteResult::Indexed(image) => indexed_image_to_js(env, &image),
        pal::PaletteResult::Raw(image) => raw_image_to_js(env, &image),
        pal::PaletteResult::Encoded(data) => js_buffer(env, &data),
        _ => Err(Error::from_status(Status::GenericFailure)),
    }
}

/// Returns the swatch of each role in the order of `swatchRoles`: null, or
/// `[r, g, b, h, s, l, population, proportion, titleTextColor,
/// bodyTextColor, derived]`.
#[inline(never)]
fn swatches_to_js<'env>(env: &'env Env, swatches: &pal::Swatches) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, swatches.len() as u32);
    for swatch in swatches {
        match swatch {
            Some(swatch) => {
                let [h, s, l] = swatch.hsl;
                let mut item = JsArray::new(env, 11);
                item.push_u32(u32::from(swatch.r));
                item.push_u32(u32::from(swatch.g));
                item.push_u32(u32::from(swatch.b));
                item.push_f64(h);
                item.push_f64(s);
                item.push_f64(l);
                item.push_f64(swatch.population);
                item.push_f64(swatch.proportion);
                item.push_str(swatch.title_text_color);
                item.push_str(swatch.body_text_color);
                item.push_bool(swatch.derived);
                let entry = item.finish();
                out.push_result(entry);
            }
            None => out.push_null(),
        }
    }
    out.finish()
}

/// `selectSwatchesSync`: takes `[sources, generator]`. `sources` has r, g,
/// b, and the population of each color as native-endian `f64` values.
#[inline(never)]
fn select_swatches<'env>(env: &'env Env, args: &Array<'_>) -> Result<Unknown<'env>> {
    let data = arg_req_bytes(args, 0)?;
    let generator = parse_generator(&arg_req_array(args, 1)?)?;
    let (values, _) = data.as_chunks::<32>();
    let mut sources = Vec::with_capacity(values.len());
    for source in values {
        let (fields, _) = source.as_chunks::<8>();
        sources.push(pal::SwatchSource {
            r: f64::from_ne_bytes(fields[0]),
            g: f64::from_ne_bytes(fields[1]),
            b: f64::from_ne_bytes(fields[2]),
            population: f64::from_ne_bytes(fields[3]),
        });
    }
    let swatches = sync_result(
        env,
        pal::select_swatches(&sources, &generator).map_err(BindingError::from),
    )?;
    swatches_to_js(env, &swatches)
}

/// `nearestColorSync`: takes `[palette, color, distance]` and returns
/// `[index, distance]`. `palette` and `color` have r, g, b, and a of each
/// color.
#[inline(never)]
fn nearest_color<'env>(env: &'env Env, args: &Array<'_>) -> Result<Unknown<'env>> {
    let mut r = Args::new(args);
    let palette_bytes = r.req_bytes(0);
    let color_bytes = r.req_bytes(1);
    let distance = r.req_enum(pal::ColorDistance::ALL, 2);
    r.check()?;
    let palette = parse_colors(palette_bytes);
    let color = parse_colors(color_bytes);
    let Some(&color) = color.first() else {
        return Err(Error::from_status(Status::InvalidArg));
    };
    let (index, distance) = pal::nearest_color(&palette, color, distance);
    let mut out = JsArray::new(env, 2);
    out.push_u32(u32::try_from(index).unwrap_or(u32::MAX));
    out.push_f64(distance);
    out.finish()
}

/// `remapPaletteSync`: takes `[image, order]`. `order` has native-endian
/// `u32` values.
#[inline(never)]
fn remap_palette<'env>(env: &'env Env, args: &Array<'_>) -> Result<Unknown<'env>> {
    let run = || -> BindingResult<pal::IndexedImage> {
        let image = parse_indexed_image(&arg_req_array(args, 0)?)?;
        let data = arg_req_bytes(args, 1)?;
        let (values, _) = data.as_chunks::<4>();
        let mut order = Vec::with_capacity(values.len());
        for value in values {
            order.push(u32::from_ne_bytes(*value));
        }
        Ok(pal::remap_palette(&image, &order)?)
    };
    let image = sync_result(env, run())?;
    indexed_image_to_js(env, &image)
}
