//! Node.js binding for `anyformat_image`.

#![deny(clippy::all)]

use std::mem::MaybeUninit;
use std::{io, ptr, slice};

use anyformat::image::ImageFormat;
use anyformat::source::errno_name;
use anyformat_image::compare::{
    Algorithm, CompareImagesOptions, DiffOutput, ImageInput as CoreImageInput,
};
use anyformat_image::hash::{
    HashAlgorithm, HashOptions, ImageHash as CoreImageHash, MAX_BIN_BITS, MAX_HASH_IMAGE_SIZE,
    MAX_HASH_SIZE, Wavelet,
};
use anyformat_image::jpeg::{JpegChromaSubsampling, JpegEncodeColorType, JpegEncodeOptions};
use anyformat_image::png::{
    PngCompression, PngDecodeOptions, PngEncodeColorType, PngEncodeOptions, PngFilter,
};
use anyformat_image::{
    CompareInput, FormatDetails, ImageError, ImageOutput, Orientation, OutputImage, PixelFormat,
    ResizeFilter, ResizeFit,
};
use anyformat_napi::{PanicSafe, async_task};
use napi::bindgen_prelude::*;
use napi_derive::napi;

/// A format identified by `detect`.
#[napi(object, object_from_js = false, object_to_js = false)]
pub struct DetectedFormat {
    /// The stable lowercase identifier of the format, for example `"png"`.
    pub format: &'static str,
    /// The most common MIME type of the format.
    pub mime_type: &'static str,
}

impl From<ImageFormat> for DetectedFormat {
    fn from(format: ImageFormat) -> Self {
        Self {
            format: format.as_str(),
            mime_type: format.mime_type(),
        }
    }
}

/// Identifies the image format of `data` from its leading bytes.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_sync(data: &[u8]) -> Option<DetectedFormat> {
    anyformat::image::detect(data).map(DetectedFormat::from)
}

/// Identifies the image format of `data` from its leading bytes, on the
/// thread pool. Copies only the leading bytes that `detectPrefixLenSync` asks
/// for, so the caller can change `data` after the call.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFormat | null>")]
pub fn detect(data: &[u8]) -> AsyncTask<PanicSafe> {
    let len = anyformat::image::detect_prefix_len(data).min(data.len());
    spawn(Job::Detect(data[..len].to_vec()))
}

/// Returns the identifiers of every format that `detect` can return.
#[napi(catch_unwind)]
pub fn supported_formats() -> Vec<&'static str> {
    ImageFormat::ALL
        .iter()
        .copied()
        .map(ImageFormat::as_str)
        .collect()
}

/// The number of leading bytes that `detect` needs to give its final result
/// for this input. The value can grow when more bytes are available. The
/// maximum value is 16 MiB.
#[napi(catch_unwind)]
pub fn detect_prefix_len_sync(data: &[u8]) -> u32 {
    u32::try_from(anyformat::image::detect_prefix_len(data)).unwrap_or(u32::MAX)
}

/// Identifies the image format of the file at `path`. Reads only the leading
/// bytes that `detectPrefixLenSync` asks for.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind)]
pub fn detect_file_sync(env: Env, path: String) -> Result<Option<DetectedFormat>> {
    anyformat::image::detect_file(&path)
        .map(|format| format.map(DetectedFormat::from))
        .map_err(|error| io_error(&env, error, &path))
}

/// Identifies the image format of the file at `path` on the thread pool.
/// Reads only the leading bytes that `detectPrefixLenSync` asks for.
///
/// Returns `null` when the format is not recognized.
#[napi(catch_unwind, ts_return_type = "Promise<DetectedFormat | null>")]
pub fn detect_file(path: String) -> AsyncTask<PanicSafe> {
    spawn(Job::DetectFile(path))
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// An error of the binding: an error of the family crate, or a JavaScript
/// argument that has a bad value.
pub enum BindingError {
    Image(ImageError),
    Argument(String),
}

impl From<ImageError> for BindingError {
    fn from(error: ImageError) -> Self {
        Self::Image(error)
    }
}

type BindingResult<T> = std::result::Result<T, BindingError>;

fn argument(message: impl Into<String>) -> BindingError {
    BindingError::Argument(message.into())
}

fn dimensions_object(env: &Env, dimensions: anyformat_image::Dimensions) -> Result<Object<'_>> {
    let mut object = Object::new(env)?;
    object.set_c_named_property(c"width", dimensions.width)?;
    object.set_c_named_property(c"height", dimensions.height)?;
    Ok(object)
}

/// Makes a JavaScript `Error` with a `code` property, and the `format`,
/// `input`, `expected`, and `actual` properties when they apply.
fn to_js_error(env: &Env, error: BindingError) -> Error {
    let build = || -> Result<Error> {
        let (code, message) = match &error {
            BindingError::Image(error) => (error.code(), error.to_string()),
            BindingError::Argument(message) => ("ERR_INVALID_ARG_VALUE", message.clone()),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        object.set_c_named_property(c"code", code)?;
        if let BindingError::Image(error) = &error {
            if let Some(format) = error.format() {
                object.set_c_named_property(c"format", format.as_str())?;
            }
            if let Some(input) = error.input() {
                object.set_c_named_property(c"input", input.as_str())?;
            }
            if let ImageError::SizeMismatch { expected, actual } = error.without_input() {
                object.set_c_named_property(c"expected", dimensions_object(env, *expected)?)?;
                object.set_c_named_property(c"actual", dimensions_object(env, *actual)?)?;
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
fn io_error(env: &Env, error: io::Error, path: &str) -> Error {
    let build = || -> Result<Error> {
        let code = errno_name(&error);
        let message = match code {
            Some(code) => format!("{code}: {error}, '{path}'"),
            None => format!("{error}, '{path}'"),
        };
        let mut object = env.create_error(Error::from_reason(message))?;
        object.set_c_named_property(c"code", code.unwrap_or("ERR_IO"))?;
        object.set_c_named_property(c"path", path)?;
        Ok(Error::from_unknown_without_coercion(object.to_unknown()))
    };
    build().unwrap_or_else(|error| error)
}

// ---------------------------------------------------------------------------
// Objects from JavaScript
// ---------------------------------------------------------------------------

/// The type of a field of an object from JavaScript.
trait FieldValue: Sized {
    /// Converts `raw`, the value of the field, or `None` when the field is
    /// `undefined`. The checks and the error messages are the same as in
    /// the code that `#[napi(object)]` generates.
    ///
    /// # Safety
    ///
    /// `env` and `raw` must be valid N-API handles.
    unsafe fn from_field(
        env: sys::napi_env,
        raw: Option<sys::napi_value>,
        object: &str,
        field: &str,
    ) -> Result<Self>;

    /// A value for a field after an error. The conversion drops it.
    fn placeholder() -> Self;
}

/// An optional field: `undefined` is `None`.
impl<T: FromNapiValue> FieldValue for Option<T> {
    unsafe fn from_field(
        env: sys::napi_env,
        raw: Option<sys::napi_value>,
        object: &str,
        field: &str,
    ) -> Result<Self> {
        unsafe { from_raw_optional_field(env, raw, object, field) }
    }

    fn placeholder() -> Self {
        None
    }
}

/// Implements [`FieldValue`] for the types of required fields.
macro_rules! required_field {
    ($($ty:ty => $placeholder:expr),* $(,)?) => {$(
        impl FieldValue for $ty {
            unsafe fn from_field(
                env: sys::napi_env,
                raw: Option<sys::napi_value>,
                object: &str,
                field: &str,
            ) -> Result<Self> {
                unsafe { from_raw_required_field(env, raw, object, field) }
            }

            fn placeholder() -> Self {
                $placeholder
            }
        }
    )*};
}

required_field! {
    f64 => 0.0,
    String => String::new(),
    PixelData => Either::A(Uint8Array::new(Vec::new())),
}

/// Reads the field `name` of `object`, an object of the type `type_name`.
/// `name` ends with a NUL byte. After the first error, it reads no more
/// fields: it returns a placeholder and keeps the error in `error`.
///
/// The code that `#[napi(object)]` generates inlines this for each field of
/// each object type, and returns at the first error, so it also has code
/// that drops the fields before the error for each field. This function is
/// compiled once for each field type, and the caller drops all the fields
/// at one place.
///
/// # Safety
///
/// `env` and `object` must be valid N-API handles.
#[inline(never)]
unsafe fn read_field<T: FieldValue>(
    env: sys::napi_env,
    object: sys::napi_value,
    type_name: &str,
    name: &str,
    error: &mut Option<Error>,
) -> T {
    if error.is_none() {
        let field = &name[..name.len() - 1];
        let result = unsafe { get_named_property_raw(env, object, name.as_ptr().cast()) }
            .and_then(|raw| unsafe { T::from_field(env, raw, type_name, field) });
        match result {
            Ok(value) => return value,
            Err(first) => *error = Some(first),
        }
    }
    T::placeholder()
}

/// Implements `FromNapiValue` for an object type that has
/// `#[napi(object, object_from_js = false)]`. List the fields in the order of
/// the struct, each with its JavaScript name. The conversion reads the fields
/// in that order and stops at the first error, as the generated code does,
/// and gives the same errors.
macro_rules! object_from_js {
    ($($name:ident { $($field:ident: $js:literal),* $(,)? })*) => {$(
        impl FromNapiValue for $name {
            unsafe fn from_napi_value(
                env: sys::napi_env,
                value: sys::napi_value,
            ) -> Result<Self> {
                let mut error = None;
                let object = Self {
                    $($field: unsafe {
                        read_field(
                            env,
                            value,
                            stringify!($name),
                            concat!($js, "\0"),
                            &mut error,
                        )
                    },)*
                };
                match error {
                    None => Ok(object),
                    Some(error) => Err(error),
                }
            }
        }

        impl ValidateNapiValue for $name {}
    )*};
}

object_from_js! {
    ReadImageInfoOptions {
        formats: "formats",
    }
    PngDecodeOptionsInput {
        check_crc: "checkCrc",
    }
    DecodeOptions {
        formats: "formats",
        max_pixels: "maxPixels",
        orientation: "orientation",
        pixel_format: "pixelFormat",
        png: "png",
    }
    EncodeOptions {
        format: "format",
        background: "background",
        color_type: "colorType",
        compression: "compression",
        filter: "filter",
        quality: "quality",
        progressive: "progressive",
        chroma_subsampling: "chromaSubsampling",
    }
    RawImageInput {
        width: "width",
        height: "height",
        pixel_format: "pixelFormat",
        data: "data",
    }
    CompareOptions {
        algorithm: "algorithm",
        threshold: "threshold",
        include_aa: "includeAA",
        alpha: "alpha",
        aa_color: "aaColor",
        diff_color: "diffColor",
        diff_color_alt: "diffColorAlt",
        diff_mask: "diffMask",
        checkerboard: "checkerboard",
        window_size: "windowSize",
        ignore_mask: "ignoreMask",
        decode: "decode",
        diff: "diff",
        decoded: "decoded",
    }
    SsimOptions {
        map: "map",
        decode: "decode",
    }
    ResizeOptions {
        width: "width",
        height: "height",
        fit: "fit",
        filter: "filter",
        decode: "decode",
        output: "output",
    }
    CropOptions {
        decode: "decode",
        output: "output",
    }
    RectInput {
        x: "x",
        y: "y",
        width: "width",
        height: "height",
    }
    AlphaBoundsOptions {
        min_alpha: "minAlpha",
        decode: "decode",
    }
    HashSpec {
        algorithm: "algorithm",
        hash_size: "hashSize",
        high_freq_factor: "highFreqFactor",
        image_scale: "imageScale",
        wavelet: "wavelet",
        remove_max_haar_ll: "removeMaxHaarLL",
        bin_bits: "binBits",
    }
    HashImageOptions {
        algorithm: "algorithm",
        hash_size: "hashSize",
        high_freq_factor: "highFreqFactor",
        image_scale: "imageScale",
        wavelet: "wavelet",
        remove_max_haar_ll: "removeMaxHaarLL",
        bin_bits: "binBits",
        hashes: "hashes",
        decode: "decode",
    }
    ImageHashInput {
        hex: "hex",
        rows: "rows",
        columns: "columns",
        algorithm: "algorithm",
    }
}

// ---------------------------------------------------------------------------
// Objects to JavaScript
// ---------------------------------------------------------------------------

/// A JavaScript value that the binding made in the current call. Its
/// conversion returns the value. Unlike a napi-rs `Buffer`, it holds no
/// reference to the value, so it needs no N-API calls to make, convert, or
/// drop. The value is valid only until the current call returns, so return
/// it from the same call.
pub struct MadeValue(sys::napi_value);

impl TypeName for MadeValue {
    fn type_name() -> &'static str {
        "unknown"
    }

    fn value_type() -> ValueType {
        ValueType::Unknown
    }
}

impl ToNapiValue for MadeValue {
    unsafe fn to_napi_value(_env: sys::napi_env, value: Self) -> Result<sys::napi_value> {
        Ok(value.0)
    }
}

/// The largest number of properties that [`create_object`] sets.
const MAX_PROPERTIES: usize = 16;

/// Converts `value` to a JavaScript value. After the first error, it drops
/// `value`, returns a null pointer, and keeps the error in `error`.
///
/// This function is compiled once for each field type, not once for each
/// field of each object type.
///
/// # Safety
///
/// `env` must be a valid N-API handle.
#[inline(never)]
unsafe fn field_value<T: ToNapiValue>(
    env: sys::napi_env,
    value: T,
    error: &mut Option<Error>,
) -> sys::napi_value {
    if error.is_none() {
        match unsafe { T::to_napi_value(env, value) } {
            Ok(value) => return value,
            Err(first) => *error = Some(first),
        }
    }
    ptr::null_mut()
}

/// Converts `value` to a JavaScript value, or to `null` when it is `None`.
///
/// # Safety
///
/// `env` must be a valid N-API handle.
unsafe fn nullable_value<T: ToNapiValue>(
    env: sys::napi_env,
    value: Option<T>,
    error: &mut Option<Error>,
) -> sys::napi_value {
    match value {
        Some(value) => unsafe { field_value(env, value, error) },
        None => unsafe { field_value(env, Null, error) },
    }
}

/// Makes an object with the properties `names` and `values`, as the code
/// that `#[napi(object)]` generates does. Each name ends with a NUL byte.
/// Does nothing after an error.
///
/// # Safety
///
/// `env` and each value must be valid N-API handles.
#[inline(never)]
unsafe fn create_object(
    env: sys::napi_env,
    names: &[&str],
    values: &[sys::napi_value],
    error: &mut Option<Error>,
) -> sys::napi_value {
    if error.is_some() {
        return ptr::null_mut();
    }
    let len = names.len().min(values.len()).min(MAX_PROPERTIES);
    let mut properties =
        [const { MaybeUninit::<sys::napi_property_descriptor>::uninit() }; MAX_PROPERTIES];
    for i in 0..len {
        properties[i].write(sys::napi_property_descriptor {
            utf8name: names[i].as_ptr().cast(),
            name: ptr::null_mut(),
            method: None,
            getter: None,
            setter: None,
            value: values[i],
            attributes: sys::PropertyAttributes::writable
                | sys::PropertyAttributes::enumerable
                | sys::PropertyAttributes::configurable,
            data: ptr::null_mut(),
        });
    }
    // SAFETY: the loop initialized the first `len` descriptors.
    let properties = unsafe { slice::from_raw_parts(properties.as_ptr().cast(), len) };
    match unsafe { create_object_with_properties(env, properties) } {
        Ok(object) => object,
        Err(first) => {
            *error = Some(first);
            ptr::null_mut()
        }
    }
}

/// Sets the property `name` of `object` to `value`. `name` ends with a NUL
/// byte. Does nothing after an error.
///
/// # Safety
///
/// `env`, `object`, and `value` must be valid N-API handles.
#[inline(never)]
unsafe fn set_property(
    env: sys::napi_env,
    object: sys::napi_value,
    name: &str,
    value: sys::napi_value,
    error: &mut Option<Error>,
) {
    if error.is_none()
        && let Err(first) =
            unsafe { set_named_property_raw(env, object, name.as_ptr().cast(), value) }
    {
        *error = Some(first);
    }
}

/// Implements `ToNapiValue` for an object type that has
/// `#[napi(object, object_to_js = false)]`. List the fields in the order of
/// the struct, each with its JavaScript name:
///
/// - the fields that the object always has,
/// - then, after `nullable`, the `Option` fields of a type with
///   `use_nullable = true`, which are `null` when they are `None`,
/// - then, after `optional`, the `Option` fields that the object has only
///   when they are `Some`.
///
/// The conversion converts the fields in that order and stops at the first
/// error, as the generated code does. It defines the properties of the
/// first two groups when it makes the object, and sets the others after.
macro_rules! object_to_js {
    ($(
        $name:ident {
            $($field:ident: $js:literal),* $(,)?
            $(; nullable $($null_field:ident: $null_js:literal),* $(,)?)?
            $(; optional $($opt_field:ident: $opt_js:literal),* $(,)?)?
        }
    )*) => {$(
        impl ToNapiValue for $name {
            unsafe fn to_napi_value(
                env: sys::napi_env,
                value: Self,
            ) -> Result<sys::napi_value> {
                const NAMES: &[&str] = &[
                    $(concat!($js, "\0"),)*
                    $($(concat!($null_js, "\0"),)*)?
                ];
                const { assert!(NAMES.len() <= MAX_PROPERTIES) };
                let Self {
                    $($field,)*
                    $($($null_field,)*)?
                    $($($opt_field,)*)?
                } = value;
                let mut error = None;
                let values = [
                    $(unsafe { field_value(env, $field, &mut error) },)*
                    $($(unsafe { nullable_value(env, $null_field, &mut error) },)*)?
                ];
                let object = unsafe { create_object(env, NAMES, &values, &mut error) };
                $($(
                    if let Some(inner) = $opt_field {
                        let inner = unsafe { field_value(env, inner, &mut error) };
                        unsafe {
                            set_property(env, object, concat!($opt_js, "\0"), inner, &mut error)
                        };
                    }
                )*)?
                match error {
                    None => Ok(object),
                    Some(error) => Err(error),
                }
            }
        }
    )*};
}

object_to_js! {
    DetectedFormat {
        format: "format",
        mime_type: "mimeType",
    }
    RawImage {
        width: "width",
        height: "height",
        pixel_format: "pixelFormat",
        data: "data",
    }
    ImageInfo {
        format: "format",
        mime_type: "mimeType",
        width: "width",
        height: "height",
        has_alpha: "hasAlpha",
        frame_count: "frameCount",
        orientation: "orientation",
        has_icc_profile: "hasIccProfile";
        optional
        bit_depth: "bitDepth",
        color_type: "colorType",
        interlaced: "interlaced",
        gamma: "gamma",
        progressive: "progressive",
        color_space: "colorSpace",
    }
    DecodedImage {
        width: "width",
        height: "height",
        pixel_format: "pixelFormat",
        data: "data",
        info: "info",
    }
    FormatSupport {
        format: "format",
        mime_type: "mimeType",
        read_info: "readInfo",
        decode: "decode",
        encode: "encode",
    }
    Rect {
        x: "x",
        y: "y",
        width: "width",
        height: "height",
    }
    CompareResult {
        width: "width",
        height: "height",
        diff_pixels: "diffPixels",
        antialiased_pixels: "antialiasedPixels";
        nullable
        window_diff_pixels: "windowDiffPixels",
        diff_bounds: "diffBounds",
        diff_image: "diffImage",
        diff_encoded: "diffEncoded",
        decoded_a: "decodedA",
        decoded_b: "decodedB",
    }
    SsimResult {
        ssim: "ssim";
        nullable
        map: "map",
    }
    ImageHash {
        algorithm: "algorithm",
        rows: "rows",
        columns: "columns",
        hex: "hex",
    }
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

fn parse_formats(names: Option<Vec<String>>) -> BindingResult<Option<Vec<ImageFormat>>> {
    names
        .map(|names| names.iter().map(|name| parse_format(name)).collect())
        .transpose()
}

/// Lists the names of the values for an error message, for example
/// `'apply' or 'ignore'`.
fn one_of(len: usize, name: &dyn Fn(usize) -> &'static str) -> String {
    let mut list = String::new();
    for i in 0..len {
        if i > 0 {
            list.push_str(match (i + 1 == len, len) {
                (true, 2) => " or ",
                (true, _) => ", or ",
                (false, _) => ", ",
            });
        }
        list.push('\'');
        list.push_str(name(i));
        list.push('\'');
    }
    list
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
    let max = anyformat_image::MAX_DIMENSION;
    if value.fract() != 0.0 || !(1.0..=f64::from(max)).contains(&value) {
        return Err(BindingError::Image(ImageError::InvalidImage {
            message: integer_message(name, value, 1, max),
        }));
    }
    Ok(value as u32)
}

/// Options of `readImageInfo`.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct ReadImageInfoOptions {
    /// Accept only these formats.
    pub formats: Option<Vec<String>>,
}

impl ReadImageInfoOptions {
    fn to_core(options: Option<Self>) -> BindingResult<anyformat_image::ReadInfoOptions> {
        let mut core = anyformat_image::ReadInfoOptions::default();
        if let Some(options) = options {
            core.formats = parse_formats(options.formats)?;
        }
        Ok(core)
    }
}

/// Decode options for PNG files.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct PngDecodeOptionsInput {
    /// true: reject a bad CRC in IHDR, PLTE, or IDAT, and ignore an ancillary
    /// chunk with a bad CRC. false: use every chunk without a CRC check.
    /// Default: true.
    pub check_crc: Option<bool>,
}

/// Options of `decode`.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct DecodeOptions {
    /// Accept only these formats.
    pub formats: Option<Vec<String>>,
    /// The maximum value of width * height.
    pub max_pixels: Option<f64>,
    /// 'apply' or 'ignore'.
    pub orientation: Option<String>,
    /// The pixel format of the output.
    pub pixel_format: Option<String>,
    /// Options for PNG files.
    pub png: Option<PngDecodeOptionsInput>,
}

impl DecodeOptions {
    fn to_core(options: Option<Self>) -> BindingResult<anyformat_image::DecodeOptions> {
        let mut core = anyformat_image::DecodeOptions::default();
        let Some(options) = options else {
            return Ok(core);
        };
        core.formats = parse_formats(options.formats)?;
        if let Some(max_pixels) = options.max_pixels {
            if max_pixels.fract() != 0.0 || max_pixels < 1.0 {
                return Err(argument(format!(
                    "maxPixels must be a positive integer, not {max_pixels}"
                )));
            }
            core.max_pixels = max_pixels as u64;
        }
        if let Some(orientation) = parse_name(
            "orientation",
            options.orientation,
            Orientation::ALL,
            Orientation::as_str,
        )? {
            core.orientation = orientation;
        }
        if let Some(pixel_format) = parse_name(
            "pixelFormat",
            options.pixel_format,
            PixelFormat::ALL,
            PixelFormat::as_str,
        )? {
            core.pixel_format = pixel_format;
        }
        if let Some(png) = options.png {
            let mut png_options = PngDecodeOptions::default();
            if let Some(check_crc) = png.check_crc {
                png_options.check_crc = check_crc;
            }
            core.png = png_options;
        }
        Ok(core)
    }
}

/// Options of `encode`. `format` selects the output format.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct EncodeOptions {
    /// The output format.
    pub format: String,
    /// The background color for an output without alpha.
    pub background: Option<Vec<f64>>,
    /// PNG and JPEG: the color type.
    pub color_type: Option<String>,
    /// PNG: the compression level.
    pub compression: Option<String>,
    /// PNG: the scanline filter.
    pub filter: Option<String>,
    /// JPEG: the quality from 1 to 100.
    pub quality: Option<f64>,
    /// JPEG: use progressive coding.
    pub progressive: Option<bool>,
    /// JPEG: the chroma subsampling.
    pub chroma_subsampling: Option<String>,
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

impl EncodeOptions {
    fn into_core(self) -> BindingResult<anyformat_image::EncodeOptions> {
        match parse_format(&self.format)? {
            ImageFormat::Png => {
                reject_options(
                    ImageFormat::Png,
                    &[
                        ("quality", self.quality.is_some()),
                        ("progressive", self.progressive.is_some()),
                        ("chromaSubsampling", self.chroma_subsampling.is_some()),
                    ],
                )?;
                let mut png = PngEncodeOptions::default();
                png.background = parse_color("background", self.background)?;
                if let Some(color_type) = parse_name(
                    "colorType",
                    self.color_type,
                    PngEncodeColorType::ALL,
                    PngEncodeColorType::as_str,
                )? {
                    png.color_type = color_type;
                }
                if let Some(compression) = parse_name(
                    "compression",
                    self.compression,
                    PngCompression::ALL,
                    PngCompression::as_str,
                )? {
                    png.compression = compression;
                }
                png.filter = parse_name("filter", self.filter, PngFilter::ALL, PngFilter::as_str)?;
                Ok(anyformat_image::EncodeOptions::Png(png))
            }
            ImageFormat::Jpeg => {
                reject_options(
                    ImageFormat::Jpeg,
                    &[
                        ("compression", self.compression.is_some()),
                        ("filter", self.filter.is_some()),
                    ],
                )?;
                let mut jpeg = JpegEncodeOptions::default();
                jpeg.background = parse_color("background", self.background)?;
                if let Some(quality) = self.quality {
                    jpeg.quality = parse_integer("quality", quality, 1, 100)? as u8;
                }
                if let Some(progressive) = self.progressive {
                    jpeg.progressive = progressive;
                }
                if let Some(chroma_subsampling) = parse_name(
                    "chromaSubsampling",
                    self.chroma_subsampling,
                    JpegChromaSubsampling::ALL,
                    JpegChromaSubsampling::as_str,
                )? {
                    jpeg.chroma_subsampling = chroma_subsampling;
                }
                if let Some(color_type) = parse_name(
                    "colorType",
                    self.color_type,
                    JpegEncodeColorType::ALL,
                    JpegEncodeColorType::as_str,
                )? {
                    jpeg.color_type = color_type;
                }
                Ok(anyformat_image::EncodeOptions::Jpeg(jpeg))
            }
            format => Err(BindingError::Image(ImageError::UnsupportedFormat {
                format: Some(format),
                operation: anyformat_image::Operation::Encode,
            })),
        }
    }
}

// ---------------------------------------------------------------------------
// Images and info
// ---------------------------------------------------------------------------

/// The pixel data of a raw image.
type PixelData = Either<Uint8Array, Uint8ClampedArray>;

/// Bytes from JavaScript. A synchronous call reads the JavaScript buffer.
/// An asynchronous task copies the bytes first, because JavaScript can
/// change or detach the buffer while the task runs on another thread.
enum Bytes {
    Js(PixelData),
    Owned(Vec<u8>),
}

impl Bytes {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Js(Either::A(data)) => data,
            Self::Js(Either::B(data)) => data,
            Self::Owned(data) => data,
        }
    }

    /// Copies the bytes. Call it on the JavaScript thread.
    fn make_owned(&mut self) {
        if let Self::Js(_) = self {
            *self = Self::Owned(self.as_slice().to_vec());
        }
    }
}

/// A raw image from JavaScript: pixels in memory, not an encoded file.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct RawImageInput {
    /// The width in pixels.
    pub width: f64,
    /// The height in pixels.
    pub height: f64,
    /// The pixel format. Default: 'rgba8'.
    pub pixel_format: Option<String>,
    /// The pixel data.
    #[napi(ts_type = "Uint8Array | Uint8ClampedArray")]
    pub data: PixelData,
}

/// A validated raw image that keeps a reference to the JavaScript buffer.
struct RawImageHandle {
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    data: Bytes,
}

impl RawImageHandle {
    fn new(input: RawImageInput) -> BindingResult<Self> {
        let width = parse_dimension("width", input.width)?;
        let height = parse_dimension("height", input.height)?;
        let pixel_format = parse_name(
            "pixelFormat",
            input.pixel_format,
            PixelFormat::ALL,
            PixelFormat::as_str,
        )?
        .unwrap_or_default();
        let handle = Self {
            width,
            height,
            pixel_format,
            data: Bytes::Js(input.data),
        };
        handle.image()?;
        Ok(handle)
    }

    fn make_owned(&mut self) {
        self.data.make_owned();
    }

    fn image(&self) -> BindingResult<anyformat_image::RawImageRef<'_>> {
        Ok(anyformat_image::RawImageRef::new(
            self.width,
            self.height,
            self.pixel_format,
            self.data.as_slice(),
        )?)
    }
}

/// A raw image that a function returns.
#[napi(object, object_from_js = false, object_to_js = false)]
pub struct RawImage {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The pixel format.
    pub pixel_format: &'static str,
    /// The pixel data.
    #[napi(ts_type = "Buffer")]
    pub data: MadeValue,
}

/// Copies bytes into a Buffer that JavaScript owns. A Buffer that wraps the
/// Rust memory (an external buffer) cannot be transferred to a worker, and V8
/// does not count its memory, so a loop of synchronous calls kept the memory
/// until the event loop ran.
fn js_buffer(env: &Env, data: &[u8]) -> Result<MadeValue> {
    Ok(MadeValue(BufferSlice::copy_from(env, data)?.raw()))
}

impl RawImage {
    fn from_core(env: &Env, image: &anyformat_image::RawImage) -> Result<Self> {
        Ok(Self {
            width: image.width(),
            height: image.height(),
            pixel_format: image.pixel_format().as_str(),
            data: js_buffer(env, image.data())?,
        })
    }

    /// Copies `image` when it is `Some`, and then drops it. After the first
    /// error, it copies nothing and keeps the error in `error`, so that a
    /// result with several images has one place that drops its fields.
    #[inline(never)]
    fn from_optional(
        env: &Env,
        image: Option<anyformat_image::RawImage>,
        error: &mut Option<Error>,
    ) -> Option<Self> {
        let image = image.filter(|_| error.is_none())?;
        Self::from_core(env, &image)
            .map_err(|first| *error = Some(first))
            .ok()
    }
}

/// The header and the metadata of an encoded image. The object has only the
/// format-specific fields of its format.
#[napi(object, object_from_js = false, object_to_js = false)]
pub struct ImageInfo {
    /// The format of the file.
    pub format: &'static str,
    /// The MIME type of the format.
    pub mime_type: &'static str,
    /// The width that the file stores.
    pub width: u32,
    /// The height that the file stores.
    pub height: u32,
    /// The image has an alpha channel or a tRNS chunk.
    pub has_alpha: bool,
    /// The number of frames, pages, or sub-images.
    pub frame_count: u32,
    /// The EXIF orientation from 1 to 8.
    pub orientation: u32,
    /// The file contains an ICC profile.
    pub has_icc_profile: bool,
    /// PNG: the bit depth of each sample.
    pub bit_depth: Option<u32>,
    /// PNG: the color type.
    pub color_type: Option<&'static str>,
    /// PNG: the file uses Adam7 interlacing.
    pub interlaced: Option<bool>,
    /// PNG: the value of the gAMA chunk, or null when there is none or its value is 0.
    pub gamma: Option<Either<f64, Null>>,
    /// JPEG: the file uses progressive coding.
    pub progressive: Option<bool>,
    /// JPEG: the color space of the samples.
    pub color_space: Option<&'static str>,
}

impl From<anyformat_image::ImageInfo> for ImageInfo {
    fn from(info: anyformat_image::ImageInfo) -> Self {
        let mut result = Self {
            format: info.format.as_str(),
            mime_type: info.format.mime_type(),
            width: info.width,
            height: info.height,
            has_alpha: info.has_alpha,
            frame_count: info.frame_count,
            orientation: u32::from(info.orientation),
            has_icc_profile: info.has_icc_profile,
            bit_depth: None,
            color_type: None,
            interlaced: None,
            gamma: None,
            progressive: None,
            color_space: None,
        };
        match info.details {
            FormatDetails::Png(png) => {
                result.bit_depth = Some(u32::from(png.bit_depth));
                result.color_type = Some(png.color_type.as_str());
                result.interlaced = Some(png.interlaced);
                result.gamma = Some(png.gamma.map_or(Either::B(Null), Either::A));
            }
            FormatDetails::Jpeg(jpeg) => {
                result.progressive = Some(jpeg.progressive);
                result.color_space = Some(jpeg.color_space.as_str());
            }
            _ => {}
        }
        result
    }
}

/// A decoded image and the metadata of its file.
#[napi(object, object_from_js = false, object_to_js = false)]
pub struct DecodedImage {
    /// The width in pixels, after the orientation is applied.
    pub width: u32,
    /// The height in pixels, after the orientation is applied.
    pub height: u32,
    /// The pixel format.
    pub pixel_format: &'static str,
    /// The pixel data.
    #[napi(ts_type = "Buffer")]
    pub data: MadeValue,
    /// The metadata of the file.
    pub info: ImageInfo,
}

impl DecodedImage {
    fn from_core(env: &Env, decoded: anyformat_image::DecodedImage) -> Result<Self> {
        let image = RawImage::from_core(env, &decoded.image)?;
        Ok(Self {
            width: image.width,
            height: image.height,
            pixel_format: image.pixel_format,
            data: image.data,
            info: decoded.info.into(),
        })
    }
}

/// The operations that are available for a format.
#[napi(object, object_from_js = false, object_to_js = false)]
pub struct FormatSupport {
    /// The format.
    pub format: &'static str,
    /// The MIME type of the format.
    pub mime_type: &'static str,
    /// `readImageInfo` can read files of the format.
    pub read_info: bool,
    /// `decode` can decode files of the format.
    pub decode: bool,
    /// `encode` can encode files of the format.
    pub encode: bool,
}

/// Returns the operations that are available for each format. The public
/// API exposes the result as the `formatSupport` constant.
#[napi(catch_unwind)]
pub fn list_format_support() -> Vec<FormatSupport> {
    ImageFormat::ALL
        .iter()
        .map(|&format| {
            let support = anyformat_image::format_support(format);
            FormatSupport {
                format: format.as_str(),
                mime_type: format.mime_type(),
                read_info: support.read_info,
                decode: support.decode,
                encode: support.encode,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Read info, decode, and encode
// ---------------------------------------------------------------------------

/// Reads the header and the metadata of an encoded image.
#[napi(catch_unwind)]
pub fn read_image_info_sync(
    env: Env,
    data: &[u8],
    options: Option<ReadImageInfoOptions>,
) -> Result<ImageInfo> {
    sync_result(&env, read_image_info_impl(data, options))
}

fn read_image_info_impl(
    data: &[u8],
    options: Option<ReadImageInfoOptions>,
) -> BindingResult<ImageInfo> {
    let options = ReadImageInfoOptions::to_core(options)?;
    Ok(anyformat_image::read_info(data, &options)?.into())
}

/// Reads the header and the metadata of an encoded image on the thread pool.
#[napi(catch_unwind, ts_return_type = "Promise<ImageInfo>")]
pub fn read_image_info(
    env: Env,
    data: Uint8Array,
    options: Option<ReadImageInfoOptions>,
) -> Result<AsyncTask<PanicSafe>> {
    let options = sync_result(&env, ReadImageInfoOptions::to_core(options))?;
    Ok(spawn(Job::ReadInfo {
        data: data.to_vec(),
        options,
    }))
}

/// Reads the header and the metadata of the image in the file at `path`.
/// Reads only the byte ranges that it needs. For PNG, it stops at the first
/// `IDAT` chunk. For JPEG, it stops at the end of the first `SOS` header.
#[napi(catch_unwind)]
pub fn read_image_info_file_sync(
    env: Env,
    path: String,
    options: Option<ReadImageInfoOptions>,
) -> Result<ImageInfo> {
    let options = sync_result(&env, ReadImageInfoOptions::to_core(options))?;
    match anyformat_image::read_info_file(&path, &options) {
        Ok(result) => sync_result(
            &env,
            result.map(ImageInfo::from).map_err(BindingError::from),
        ),
        Err(error) => Err(io_error(&env, error, &path)),
    }
}

/// Reads the header and the metadata of the image in the file at `path` on
/// the thread pool. Reads only the byte ranges that it needs. For PNG, it
/// stops at the first `IDAT` chunk. For JPEG, it stops at the end of the
/// first `SOS` header.
#[napi(catch_unwind, ts_return_type = "Promise<ImageInfo>")]
pub fn read_image_info_file(
    env: Env,
    path: String,
    options: Option<ReadImageInfoOptions>,
) -> Result<AsyncTask<PanicSafe>> {
    let options = sync_result(&env, ReadImageInfoOptions::to_core(options))?;
    Ok(spawn(Job::ReadInfoFile { path, options }))
}

/// Decodes an encoded image.
#[napi(catch_unwind)]
pub fn decode_sync(env: Env, data: &[u8], options: Option<DecodeOptions>) -> Result<DecodedImage> {
    let result = DecodeOptions::to_core(options)
        .and_then(|options| Ok(anyformat_image::decode(data, &options)?));
    DecodedImage::from_core(&env, sync_result(&env, result)?)
}

/// Decodes an encoded image on the thread pool.
#[napi(catch_unwind, ts_return_type = "Promise<DecodedImage>")]
pub fn decode(
    env: Env,
    data: Uint8Array,
    options: Option<DecodeOptions>,
) -> Result<AsyncTask<PanicSafe>> {
    let options = sync_result(&env, DecodeOptions::to_core(options))?;
    Ok(spawn(Job::Decode {
        data: data.to_vec(),
        options,
    }))
}

/// Decodes the image in the file at `path`. Reads the whole file only when
/// the format has a decoder and is in `options.formats`.
#[napi(catch_unwind)]
pub fn decode_file_sync(
    env: Env,
    path: String,
    options: Option<DecodeOptions>,
) -> Result<DecodedImage> {
    let options = sync_result(&env, DecodeOptions::to_core(options))?;
    match anyformat_image::decode_file(&path, &options) {
        Ok(result) => {
            DecodedImage::from_core(&env, sync_result(&env, result.map_err(BindingError::from))?)
        }
        Err(error) => Err(io_error(&env, error, &path)),
    }
}

/// Decodes the image in the file at `path` on the thread pool. Reads the
/// whole file only when the format has a decoder and is in
/// `options.formats`.
#[napi(catch_unwind, ts_return_type = "Promise<DecodedImage>")]
pub fn decode_file(
    env: Env,
    path: String,
    options: Option<DecodeOptions>,
) -> Result<AsyncTask<PanicSafe>> {
    let options = sync_result(&env, DecodeOptions::to_core(options))?;
    Ok(spawn(Job::DecodeFile { path, options }))
}

/// Encodes a raw image in the format that `options.format` selects.
#[napi(catch_unwind, ts_return_type = "Buffer")]
pub fn encode_sync(env: Env, image: RawImageInput, options: EncodeOptions) -> Result<MadeValue> {
    let result = EncodeJob::new(image, options).and_then(|job| job.run());
    js_buffer(&env, &sync_result(&env, result)?)
}

/// A job of `encode`.
struct EncodeJob {
    image: RawImageHandle,
    options: anyformat_image::EncodeOptions,
}

impl EncodeJob {
    fn new(image: RawImageInput, options: EncodeOptions) -> BindingResult<Self> {
        Ok(Self {
            image: RawImageHandle::new(image)?,
            options: options.into_core()?,
        })
    }

    fn run(&self) -> BindingResult<Vec<u8>> {
        Ok(anyformat_image::encode(self.image.image()?, &self.options)?)
    }
}

/// Encodes a raw image on the thread pool.
#[napi(catch_unwind, ts_return_type = "Promise<Buffer>")]
pub fn encode(
    env: Env,
    image: RawImageInput,
    options: EncodeOptions,
) -> Result<AsyncTask<PanicSafe>> {
    start_job(&env, EncodeJob::new(image, options).map(Job::Encode))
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
        options: anyformat_image::ReadInfoOptions,
    },
    ReadInfoFile {
        path: String,
        options: anyformat_image::ReadInfoOptions,
    },
    Decode {
        data: Vec<u8>,
        options: anyformat_image::DecodeOptions,
    },
    DecodeFile {
        path: String,
        options: anyformat_image::DecodeOptions,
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
    ReadInfo(anyformat_image::ImageInfo),
    Decode(anyformat_image::DecodedImage),
    Encode(Vec<u8>),
    Compare(anyformat_image::compare::CompareImagesResult),
    Ssim(anyformat_image::ssim::SsimResult),
    Transform(OutputImage),
    AlphaBounds(Option<anyformat_image::Rect>),
    Hash {
        many: bool,
        hashes: Vec<CoreImageHash>,
    },
}

impl Job {
    /// Copies the JavaScript buffers for an asynchronous task. Changes the
    /// job in place, so that the job is not moved for each variant.
    fn make_owned(&mut self) {
        match self {
            Self::Encode(job) => job.image.make_owned(),
            Self::Compare(job) => job.make_owned(),
            Self::Ssim(job) => {
                job.a.make_owned();
                job.b.make_owned();
            }
            Self::Transform(job) => job.input.make_owned(),
            Self::AlphaBounds(job) => job.input.make_owned(),
            Self::Hash(job) => job.input.make_owned(),
            _ => {}
        }
    }

    /// Runs the job. The outer error is an I/O error on the file of a job
    /// that reads a file.
    fn run(&self) -> io::Result<BindingResult<JobOutput>> {
        Ok(match self {
            Self::Detect(prefix) => Ok(JobOutput::Detect(anyformat::image::detect(prefix))),
            Self::DetectFile(path) => Ok(JobOutput::Detect(anyformat::image::detect_file(path)?)),
            Self::ReadInfo { data, options } => anyformat_image::read_info(data, options)
                .map(JobOutput::ReadInfo)
                .map_err(BindingError::from),
            Self::ReadInfoFile { path, options } => anyformat_image::read_info_file(path, options)?
                .map(JobOutput::ReadInfo)
                .map_err(BindingError::from),
            Self::Decode { data, options } => anyformat_image::decode(data, options)
                .map(JobOutput::Decode)
                .map_err(BindingError::from),
            Self::DecodeFile { path, options } => anyformat_image::decode_file(path, options)?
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

/// The task of every asynchronous function.
struct JobTask {
    job: Job,
}

/// Converts `value` to a JavaScript value. [`JobTask::resolve`] converts
/// each kind of output in its own branch, so the task needs no type with a
/// variant for each kind of output.
fn js_value<T: ToNapiValue>(env: &Env, value: T) -> Result<MadeValue> {
    // SAFETY: `env` is the environment of the current call.
    unsafe { T::to_napi_value(env.raw(), value) }.map(MadeValue)
}

impl Task for JobTask {
    type Output = io::Result<BindingResult<JobOutput>>;
    type JsValue = MadeValue;

    fn compute(&mut self) -> Result<Self::Output> {
        Ok(self.job.run())
    }

    fn resolve(&mut self, env: Env, output: Self::Output) -> Result<Self::JsValue> {
        let output = match output {
            Ok(result) => result.map_err(|error| to_js_error(&env, error))?,
            Err(error) => return Err(io_error(&env, error, self.job.path())),
        };
        match output {
            JobOutput::Detect(format) => js_value(&env, format.map(DetectedFormat::from)),
            JobOutput::ReadInfo(info) => js_value(&env, ImageInfo::from(info)),
            JobOutput::Decode(decoded) => js_value(&env, DecodedImage::from_core(&env, decoded)?),
            JobOutput::Encode(data) => js_value(&env, js_buffer(&env, &data)?),
            JobOutput::Compare(output) => js_value(&env, CompareResult::from_core(&env, output)?),
            JobOutput::Ssim(output) => js_value(&env, SsimResult::from_core(&env, output)?),
            JobOutput::Transform(output) => js_value(&env, image_result(&env, output)?),
            JobOutput::AlphaBounds(rect) => js_value(&env, rect.map(Rect::from)),
            JobOutput::Hash { many, hashes } => js_value(&env, hash_result(many, hashes)),
        }
    }
}

/// Runs `job` on the thread pool.
fn spawn(job: Job) -> AsyncTask<PanicSafe> {
    async_task(JobTask { job })
}

/// Starts `job` on the thread pool, or throws its error.
fn start_job(env: &Env, job: BindingResult<Job>) -> Result<AsyncTask<PanicSafe>> {
    let mut job = sync_result(env, job)?;
    job.make_owned();
    Ok(spawn(job))
}

// ---------------------------------------------------------------------------
// Compare
// ---------------------------------------------------------------------------

/// Options of `compareImages`.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct CompareOptions {
    /// 'pixelmatch8', 'pixelmatch7', or 'pixelmatch6'.
    pub algorithm: Option<String>,
    /// From 0 to 1.
    pub threshold: Option<f64>,
    /// Count anti-aliased pixels as differences.
    #[napi(js_name = "includeAA")]
    pub include_aa: Option<bool>,
    /// The opacity of unchanged pixels in the diff image.
    pub alpha: Option<f64>,
    /// The color of anti-aliased pixels.
    pub aa_color: Option<Vec<f64>>,
    /// The color of different pixels.
    pub diff_color: Option<Vec<f64>>,
    /// The color of different pixels that are darker in the second image.
    #[napi(ts_type = "Array<number> | null")]
    pub diff_color_alt: Option<Vec<f64>>,
    /// Draw the diff on a transparent background.
    pub diff_mask: Option<bool>,
    /// Blend semi-transparent pixels with a checkerboard.
    pub checkerboard: Option<bool>,
    /// Also calculate the largest diff count in any N x N window.
    #[napi(ts_type = "number | null")]
    pub window_size: Option<f64>,
    /// One byte for each pixel. The comparison skips pixels with a non-zero value.
    #[napi(ts_type = "Uint8Array | Uint8ClampedArray | null")]
    pub ignore_mask: Option<PixelData>,
    /// The decode options for inputs that are encoded files.
    pub decode: Option<DecodeOptions>,
    /// 'raw' or encode options.
    #[napi(ts_type = "'raw' | EncodeOptions | null")]
    pub diff: Option<Either<String, EncodeOptions>>,
    /// Return the decoded pixels of the inputs that are encoded files.
    pub decoded: Option<bool>,
}

/// The compare options without the borrowed ignore mask.
struct ParsedCompareOptions {
    compare: anyformat_image::compare::CompareOptions<'static>,
    ignore_mask: Option<Bytes>,
    decode: anyformat_image::DecodeOptions,
    diff: DiffOutput,
    decoded: bool,
}

impl ParsedCompareOptions {
    fn new(options: Option<CompareOptions>) -> BindingResult<Self> {
        let mut compare = anyformat_image::compare::CompareOptions::default();
        let Some(options) = options else {
            return Ok(Self {
                compare,
                ignore_mask: None,
                decode: anyformat_image::DecodeOptions::default(),
                diff: DiffOutput::None,
                decoded: false,
            });
        };
        if let Some(algorithm) = parse_name(
            "algorithm",
            options.algorithm,
            Algorithm::ALL,
            Algorithm::as_str,
        )? {
            compare.algorithm = algorithm;
        }
        if let Some(threshold) = options.threshold {
            compare.threshold = threshold;
        }
        if let Some(include_aa) = options.include_aa {
            compare.include_aa = include_aa;
        }
        if let Some(alpha) = options.alpha {
            compare.alpha = alpha;
        }
        if let Some(color) = parse_color("aaColor", options.aa_color)? {
            compare.aa_color = color;
        }
        if let Some(color) = parse_color("diffColor", options.diff_color)? {
            compare.diff_color = color;
        }
        compare.diff_color_alt = parse_color("diffColorAlt", options.diff_color_alt)?;
        if let Some(diff_mask) = options.diff_mask {
            compare.diff_mask = diff_mask;
        }
        if let Some(checkerboard) = options.checkerboard {
            compare.checkerboard = checkerboard;
        }
        // pixelmatch treats a non-finite windowSize as no window, and uses
        // max(floor(windowSize), 1) otherwise.
        compare.window_size = options
            .window_size
            .filter(|size| size.is_finite())
            .map(|size| size.floor().clamp(1.0, f64::from(u32::MAX)) as u32);
        let diff = match options.diff {
            None => DiffOutput::None,
            Some(Either::A(name)) if name == "raw" => DiffOutput::Raw,
            Some(Either::A(name)) => {
                return Err(argument(format!(
                    "diff must be 'raw', encode options, or null, not \"{name}\""
                )));
            }
            Some(Either::B(options)) => DiffOutput::Encoded(options.into_core()?),
        };
        Ok(Self {
            compare,
            ignore_mask: options.ignore_mask.map(Bytes::Js),
            decode: DecodeOptions::to_core(options.decode)?,
            diff,
            decoded: options.decoded.unwrap_or(false),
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

/// An input of `compareImages`: an encoded file or a raw image.
type ImageInput = Either<Uint8Array, RawImageInput>;

enum InputHandle {
    Encoded(Bytes),
    Raw(RawImageHandle),
}

impl InputHandle {
    fn new(input: ImageInput) -> BindingResult<Self> {
        Ok(match input {
            Either::A(data) => Self::Encoded(Bytes::Js(Either::A(data))),
            Either::B(image) => Self::Raw(RawImageHandle::new(image)?),
        })
    }

    /// Makes the handle of an input of a comparison. An error in a raw image
    /// names its input, as a decode error does.
    fn compared(input: ImageInput, which: CompareInput) -> BindingResult<Self> {
        Self::new(input).map_err(|error| match error {
            BindingError::Image(error) => BindingError::Image(ImageError::Input {
                input: which,
                error: Box::new(error),
            }),
            BindingError::Argument(message) => {
                BindingError::Argument(format!("input {}: {message}", which.as_str()))
            }
        })
    }

    fn make_owned(&mut self) {
        match self {
            Self::Encoded(data) => data.make_owned(),
            Self::Raw(image) => image.make_owned(),
        }
    }

    fn core(&self) -> BindingResult<CoreImageInput<'_>> {
        Ok(match self {
            Self::Encoded(data) => CoreImageInput::Encoded(data.as_slice()),
            Self::Raw(image) => CoreImageInput::Raw(image.image()?),
        })
    }
}

/// A rectangle in pixels.
#[napi(object, object_from_js = false, object_to_js = false)]
pub struct Rect {
    /// The left edge.
    pub x: u32,
    /// The top edge.
    pub y: u32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

/// The result of `compareImages`.
#[napi(
    object,
    use_nullable = true,
    object_from_js = false,
    object_to_js = false
)]
pub struct CompareResult {
    /// The width of the images.
    pub width: u32,
    /// The height of the images.
    pub height: u32,
    /// The number of different pixels.
    pub diff_pixels: f64,
    /// The number of different pixels that the comparison ignored as anti-aliasing.
    pub antialiased_pixels: f64,
    /// The largest number of different pixels in any window.
    pub window_diff_pixels: Option<f64>,
    /// The smallest rectangle that contains all different pixels.
    pub diff_bounds: Option<Rect>,
    /// The diff image when `diff` is 'raw'.
    pub diff_image: Option<RawImage>,
    /// The encoded diff image when `diff` is encode options.
    #[napi(ts_type = "Buffer")]
    pub diff_encoded: Option<MadeValue>,
    /// The decoded pixels of input a when `decoded` is true and input a is an encoded file.
    pub decoded_a: Option<RawImage>,
    /// The decoded pixels of input b when `decoded` is true and input b is an encoded file.
    pub decoded_b: Option<RawImage>,
}

impl CompareResult {
    fn from_core(env: &Env, output: anyformat_image::compare::CompareImagesResult) -> Result<Self> {
        let result = output.result;
        let mut error = None;
        let value = Self {
            width: result.width,
            height: result.height,
            diff_pixels: result.diff_pixels as f64,
            antialiased_pixels: result.antialiased_pixels as f64,
            window_diff_pixels: result.window_diff_pixels.map(|count| count as f64),
            diff_bounds: result.diff_bounds.map(Rect::from),
            diff_image: RawImage::from_optional(env, output.diff_image, &mut error),
            diff_encoded: output
                .diff_encoded
                .filter(|_| error.is_none())
                .and_then(|data| {
                    js_buffer(env, &data)
                        .map_err(|first| error = Some(first))
                        .ok()
                }),
            // Each image is dropped after its copy, so that the peak memory
            // has only one more image.
            decoded_a: RawImage::from_optional(env, output.decoded_a, &mut error),
            decoded_b: RawImage::from_optional(env, output.decoded_b, &mut error),
        };
        error.map_or(Ok(value), Err)
    }
}

struct CompareJob {
    a: InputHandle,
    b: InputHandle,
    options: ParsedCompareOptions,
}

impl CompareJob {
    fn new(a: ImageInput, b: ImageInput, options: Option<CompareOptions>) -> BindingResult<Self> {
        Ok(Self {
            a: InputHandle::compared(a, CompareInput::A)?,
            b: InputHandle::compared(b, CompareInput::B)?,
            options: ParsedCompareOptions::new(options)?,
        })
    }

    /// Copies the JavaScript buffers for an asynchronous task.
    fn make_owned(&mut self) {
        self.a.make_owned();
        self.b.make_owned();
        if let Some(ignore_mask) = &mut self.options.ignore_mask {
            ignore_mask.make_owned();
        }
    }

    fn run(&self) -> BindingResult<anyformat_image::compare::CompareImagesResult> {
        Ok(anyformat_image::compare::compare_images(
            self.a.core()?,
            self.b.core()?,
            &self.options.core(),
        )?)
    }
}

/// Compares two images that are raw images or encoded files.
#[napi(
    catch_unwind,
    ts_args_type = "a: Uint8Array | RawImageInput, b: Uint8Array | RawImageInput, options?: CompareOptions | undefined | null"
)]
pub fn compare_images_sync(
    env: Env,
    a: ImageInput,
    b: ImageInput,
    options: Option<CompareOptions>,
) -> Result<CompareResult> {
    let result = CompareJob::new(a, b, options).and_then(|job| job.run());
    CompareResult::from_core(&env, sync_result(&env, result)?)
}

/// Compares two images on the thread pool.
#[napi(
    catch_unwind,
    ts_args_type = "a: Uint8Array | RawImageInput, b: Uint8Array | RawImageInput, options?: CompareOptions | undefined | null",
    ts_return_type = "Promise<CompareResult>"
)]
pub fn compare_images(
    env: Env,
    a: ImageInput,
    b: ImageInput,
    options: Option<CompareOptions>,
) -> Result<AsyncTask<PanicSafe>> {
    start_job(&env, CompareJob::new(a, b, options).map(Job::Compare))
}

// ---------------------------------------------------------------------------
// SSIM
// ---------------------------------------------------------------------------

/// Options of `ssim`.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct SsimOptions {
    /// Return the SSIM map: a raw 'rgba8' image with gray pixels.
    pub map: Option<bool>,
    /// The decode options for inputs that are encoded files.
    pub decode: Option<DecodeOptions>,
}

/// The result of `ssim`.
#[napi(
    object,
    use_nullable = true,
    object_from_js = false,
    object_to_js = false
)]
pub struct SsimResult {
    /// The mean SSIM, from -1 to 1. Images with identical luma give 1.
    pub ssim: f64,
    /// The SSIM map when `map` is true.
    pub map: Option<RawImage>,
}

impl SsimResult {
    fn from_core(env: &Env, result: anyformat_image::ssim::SsimResult) -> Result<Self> {
        let mut error = None;
        let value = Self {
            ssim: result.ssim,
            map: RawImage::from_optional(env, result.map, &mut error),
        };
        error.map_or(Ok(value), Err)
    }
}

struct SsimJob {
    a: InputHandle,
    b: InputHandle,
    options: anyformat_image::ssim::SsimOptions,
}

impl SsimJob {
    fn new(a: ImageInput, b: ImageInput, options: Option<SsimOptions>) -> BindingResult<Self> {
        let a = InputHandle::compared(a, CompareInput::A)?;
        let b = InputHandle::compared(b, CompareInput::B)?;
        let mut core = anyformat_image::ssim::SsimOptions::default();
        if let Some(options) = options {
            core.map = options.map.unwrap_or(false);
            core.decode = DecodeOptions::to_core(options.decode)?;
        }
        Ok(Self {
            a,
            b,
            options: core,
        })
    }

    fn run(&self) -> BindingResult<anyformat_image::ssim::SsimResult> {
        Ok(anyformat_image::ssim::ssim_images(
            self.a.core()?,
            self.b.core()?,
            &self.options,
        )?)
    }
}

/// Calculates the structural similarity (SSIM) of two images.
///
/// Each input is a raw image or an encoded file. The images must have the
/// same size, and each side must be 11 pixels or more.
#[napi(
    catch_unwind,
    ts_args_type = "a: Uint8Array | RawImageInput, b: Uint8Array | RawImageInput, options?: SsimOptions | undefined | null"
)]
pub fn ssim_sync(
    env: Env,
    a: ImageInput,
    b: ImageInput,
    options: Option<SsimOptions>,
) -> Result<SsimResult> {
    let result = SsimJob::new(a, b, options).and_then(|job| job.run());
    SsimResult::from_core(&env, sync_result(&env, result)?)
}

/// Calculates the SSIM of two images on the thread pool.
#[napi(
    catch_unwind,
    ts_args_type = "a: Uint8Array | RawImageInput, b: Uint8Array | RawImageInput, options?: SsimOptions | undefined | null",
    ts_return_type = "Promise<SsimResult>"
)]
pub fn ssim(
    env: Env,
    a: ImageInput,
    b: ImageInput,
    options: Option<SsimOptions>,
) -> Result<AsyncTask<PanicSafe>> {
    start_job(&env, SsimJob::new(a, b, options).map(Job::Ssim))
}

// ---------------------------------------------------------------------------
// Resize, crop, and alpha bounds
// ---------------------------------------------------------------------------

impl From<anyformat_image::Rect> for Rect {
    fn from(rect: anyformat_image::Rect) -> Self {
        Self {
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }
}

/// Parses `output`: 'raw', encode options, or null for 'raw'.
fn parse_output(value: Option<Either<String, EncodeOptions>>) -> BindingResult<ImageOutput> {
    match value {
        None => Ok(ImageOutput::Raw),
        Some(Either::A(name)) if name == "raw" => Ok(ImageOutput::Raw),
        Some(Either::A(name)) => Err(argument(format!(
            "output must be 'raw', encode options, or null, not \"{name}\""
        ))),
        Some(Either::B(options)) => Ok(ImageOutput::Encoded(options.into_core()?)),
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

/// The message of an integer option that is not an integer from `min` to
/// `max`. Only the error paths format the `f64` value.
#[cold]
#[inline(never)]
fn integer_message(option: &str, value: f64, min: u32, max: u32) -> String {
    format!("{option} must be an integer from {min} to {max}, not {value}")
}

/// An image that `resize` or `crop` returns: a raw image, or an encoded file
/// when `output` is encode options.
type ImageResult = Either<RawImage, MadeValue>;

fn image_result(env: &Env, output: OutputImage) -> Result<ImageResult> {
    Ok(match output {
        OutputImage::Raw(image) => Either::A(RawImage::from_core(env, &image)?),
        OutputImage::Encoded(data) => Either::B(js_buffer(env, &data)?),
    })
}

/// Options of `resize`.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct ResizeOptions {
    /// The target width.
    pub width: Option<f64>,
    /// The target height.
    pub height: Option<f64>,
    /// 'fill', 'inside', or 'outside'.
    pub fit: Option<String>,
    /// 'box' or 'nearest'.
    pub filter: Option<String>,
    /// The decode options for an input that is an encoded file.
    pub decode: Option<DecodeOptions>,
    /// 'raw' or encode options.
    #[napi(ts_type = "'raw' | EncodeOptions | null")]
    pub output: Option<Either<String, EncodeOptions>>,
}

/// Options of `crop`.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct CropOptions {
    /// The decode options for an input that is an encoded file.
    pub decode: Option<DecodeOptions>,
    /// 'raw' or encode options.
    #[napi(ts_type = "'raw' | EncodeOptions | null")]
    pub output: Option<Either<String, EncodeOptions>>,
}

/// A rectangle from JavaScript.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct RectInput {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

impl RectInput {
    fn to_core(&self) -> BindingResult<anyformat_image::Rect> {
        let max = anyformat_image::MAX_DIMENSION;
        Ok(anyformat_image::Rect {
            x: parse_integer("rect.x", self.x, 0, max)?,
            y: parse_integer("rect.y", self.y, 0, max)?,
            width: parse_integer("rect.width", self.width, 1, max)?,
            height: parse_integer("rect.height", self.height, 1, max)?,
        })
    }
}

/// Options of `alphaBounds`.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct AlphaBoundsOptions {
    /// From 0 to 255.
    pub min_alpha: Option<f64>,
    /// The decode options for an input that is an encoded file.
    pub decode: Option<DecodeOptions>,
}

enum Transform {
    Resize(anyformat_image::ResizeOptions),
    Crop(anyformat_image::Rect),
}

/// A job of `resize` or `crop`: one input image and one output image.
struct TransformJob {
    input: InputHandle,
    decode: anyformat_image::DecodeOptions,
    output: ImageOutput,
    transform: Transform,
}

impl TransformJob {
    fn resize(image: ImageInput, options: ResizeOptions) -> BindingResult<Self> {
        let max = anyformat_image::MAX_DIMENSION;
        let mut resize = anyformat_image::ResizeOptions::new(
            options
                .width
                .map(|value| parse_integer("width", value, 1, max))
                .transpose()?,
            options
                .height
                .map(|value| parse_integer("height", value, 1, max))
                .transpose()?,
        );
        if let Some(fit) = parse_name("fit", options.fit, ResizeFit::ALL, ResizeFit::as_str)? {
            resize.fit = fit;
        }
        if let Some(filter) = parse_name(
            "filter",
            options.filter,
            ResizeFilter::ALL,
            ResizeFilter::as_str,
        )? {
            resize.filter = filter;
        }
        Ok(Self {
            input: InputHandle::new(image)?,
            decode: DecodeOptions::to_core(options.decode)?,
            output: parse_output(options.output)?,
            transform: Transform::Resize(resize),
        })
    }

    fn crop(
        image: ImageInput,
        rect: RectInput,
        options: Option<CropOptions>,
    ) -> BindingResult<Self> {
        let rect = rect.to_core()?;
        let (decode, output) = match options {
            Some(options) => (options.decode, options.output),
            None => (None, None),
        };
        Ok(Self {
            input: InputHandle::new(image)?,
            decode: DecodeOptions::to_core(decode)?,
            output: parse_output(output)?,
            transform: Transform::Crop(rect),
        })
    }

    fn run(&self) -> BindingResult<OutputImage> {
        let loaded = self.input.core()?.load(&self.decode)?;
        let image = match &self.transform {
            Transform::Resize(options) => anyformat_image::resize(loaded.image(), options)?,
            Transform::Crop(rect) => anyformat_image::crop(loaded.image(), *rect)?,
        };
        Ok(self.output.write(image)?)
    }
}

fn run_transform_sync(env: &Env, job: BindingResult<TransformJob>) -> Result<ImageResult> {
    let output = sync_result(env, job.and_then(|job| job.run()))?;
    image_result(env, output)
}

/// Resizes an image that is a raw image or an encoded file.
#[napi(
    catch_unwind,
    ts_args_type = "image: Uint8Array | RawImageInput, options: ResizeOptions",
    ts_return_type = "RawImage | Buffer"
)]
pub fn resize_sync(env: Env, image: ImageInput, options: ResizeOptions) -> Result<ImageResult> {
    run_transform_sync(&env, TransformJob::resize(image, options))
}

/// Resizes an image on the thread pool.
#[napi(
    catch_unwind,
    ts_args_type = "image: Uint8Array | RawImageInput, options: ResizeOptions",
    ts_return_type = "Promise<RawImage | Buffer>"
)]
pub fn resize(env: Env, image: ImageInput, options: ResizeOptions) -> Result<AsyncTask<PanicSafe>> {
    start_job(
        &env,
        TransformJob::resize(image, options).map(Job::Transform),
    )
}

/// Copies a rectangle of an image that is a raw image or an encoded file.
#[napi(
    catch_unwind,
    ts_args_type = "image: Uint8Array | RawImageInput, rect: RectInput, options?: CropOptions | undefined | null",
    ts_return_type = "RawImage | Buffer"
)]
pub fn crop_sync(
    env: Env,
    image: ImageInput,
    rect: RectInput,
    options: Option<CropOptions>,
) -> Result<ImageResult> {
    run_transform_sync(&env, TransformJob::crop(image, rect, options))
}

/// Copies a rectangle of an image on the thread pool.
#[napi(
    catch_unwind,
    ts_args_type = "image: Uint8Array | RawImageInput, rect: RectInput, options?: CropOptions | undefined | null",
    ts_return_type = "Promise<RawImage | Buffer>"
)]
pub fn crop(
    env: Env,
    image: ImageInput,
    rect: RectInput,
    options: Option<CropOptions>,
) -> Result<AsyncTask<PanicSafe>> {
    start_job(
        &env,
        TransformJob::crop(image, rect, options).map(Job::Transform),
    )
}

/// A job of `alphaBounds`.
struct AlphaBoundsJob {
    input: InputHandle,
    decode: anyformat_image::DecodeOptions,
    min_alpha: u8,
}

impl AlphaBoundsJob {
    fn new(image: ImageInput, options: Option<AlphaBoundsOptions>) -> BindingResult<Self> {
        let (min_alpha, decode) = match options {
            Some(options) => (options.min_alpha, options.decode),
            None => (None, None),
        };
        let min_alpha = min_alpha
            .map(|value| parse_integer("minAlpha", value, 0, 255))
            .transpose()?
            .unwrap_or(255) as u8;
        Ok(Self {
            input: InputHandle::new(image)?,
            decode: DecodeOptions::to_core(decode)?,
            min_alpha,
        })
    }

    fn run(&self) -> BindingResult<Option<anyformat_image::Rect>> {
        let loaded = self.input.core()?.load(&self.decode)?;
        Ok(anyformat_image::alpha_bounds(
            loaded.image(),
            self.min_alpha,
        ))
    }
}

/// Returns the smallest rectangle that contains every pixel whose alpha is
/// `minAlpha` or more. Returns `null` when there is no such pixel.
#[napi(
    catch_unwind,
    ts_args_type = "image: Uint8Array | RawImageInput, options?: AlphaBoundsOptions | undefined | null"
)]
pub fn alpha_bounds_sync(
    env: Env,
    image: ImageInput,
    options: Option<AlphaBoundsOptions>,
) -> Result<Option<Rect>> {
    let rect = sync_result(
        &env,
        AlphaBoundsJob::new(image, options).and_then(|job| job.run()),
    )?;
    Ok(rect.map(Rect::from))
}

/// Returns the bounds of the pixels with a minimum alpha on the thread pool.
#[napi(
    catch_unwind,
    ts_args_type = "image: Uint8Array | RawImageInput, options?: AlphaBoundsOptions | undefined | null",
    ts_return_type = "Promise<Rect | null>"
)]
pub fn alpha_bounds(
    env: Env,
    image: ImageInput,
    options: Option<AlphaBoundsOptions>,
) -> Result<AsyncTask<PanicSafe>> {
    start_job(
        &env,
        AlphaBoundsJob::new(image, options).map(Job::AlphaBounds),
    )
}

// ---------------------------------------------------------------------------
// Perceptual hashes
// ---------------------------------------------------------------------------

/// The algorithm and the options of one hash of `hashImage`.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct HashSpec {
    /// The name of the imagehash function, for example 'phash'.
    pub algorithm: String,
    /// The number of rows and columns of the hash. Default: 8.
    pub hash_size: Option<f64>,
    /// The factor of the image size of 'phash' and 'phash_simple'. Default: 4.
    pub high_freq_factor: Option<f64>,
    /// The image size of 'whash'.
    pub image_scale: Option<f64>,
    /// The wavelet of 'whash': 'haar' or 'db4'. Default: 'haar'.
    pub wavelet: Option<String>,
    /// Remove the lowest Haar frequency in 'whash'. Default: true.
    #[napi(js_name = "removeMaxHaarLL")]
    pub remove_max_haar_ll: Option<bool>,
    /// The bits of each bin of 'colorhash'. Default: 3.
    pub bin_bits: Option<f64>,
}

impl HashSpec {
    fn into_core(self) -> BindingResult<HashOptions> {
        let algorithm = parse_name(
            "algorithm",
            Some(self.algorithm),
            HashAlgorithm::ALL,
            HashAlgorithm::as_str,
        )?
        .expect("a name");
        let mut options = HashOptions::new(algorithm);
        options.hash_size = self
            .hash_size
            .map(|value| parse_integer("hashSize", value, 2, MAX_HASH_SIZE))
            .transpose()?;
        options.high_freq_factor = self
            .high_freq_factor
            .map(|value| parse_integer("highFreqFactor", value, 1, MAX_HASH_IMAGE_SIZE))
            .transpose()?;
        options.image_scale = self
            .image_scale
            .map(|value| parse_integer("imageScale", value, 1, MAX_HASH_IMAGE_SIZE))
            .transpose()?;
        options.wavelet = parse_name("wavelet", self.wavelet, Wavelet::ALL, Wavelet::as_str)?;
        options.remove_max_haar_ll = self.remove_max_haar_ll;
        options.bin_bits = self
            .bin_bits
            .map(|value| parse_integer("binBits", value, 1, MAX_BIN_BITS))
            .transpose()?;
        Ok(options)
    }
}

/// Options of `hashImage`: one algorithm and its options, or `hashes`.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct HashImageOptions {
    /// The name of the imagehash function, for example 'phash'.
    pub algorithm: Option<String>,
    /// The number of rows and columns of the hash. Default: 8.
    pub hash_size: Option<f64>,
    /// The factor of the image size of 'phash' and 'phash_simple'. Default: 4.
    pub high_freq_factor: Option<f64>,
    /// The image size of 'whash'.
    pub image_scale: Option<f64>,
    /// The wavelet of 'whash': 'haar' or 'db4'. Default: 'haar'.
    pub wavelet: Option<String>,
    /// Remove the lowest Haar frequency in 'whash'. Default: true.
    #[napi(js_name = "removeMaxHaarLL")]
    pub remove_max_haar_ll: Option<bool>,
    /// The bits of each bin of 'colorhash'. Default: 3.
    pub bin_bits: Option<f64>,
    /// Several hashes. The result is an array in the same order.
    pub hashes: Option<Vec<HashSpec>>,
    /// The decode options for an input that is an encoded file.
    pub decode: Option<DecodeOptions>,
}

/// A perceptual hash.
#[napi(object, object_from_js = false, object_to_js = false)]
pub struct ImageHash {
    /// The algorithm that made the hash.
    pub algorithm: &'static str,
    /// The number of rows of the bit matrix.
    pub rows: u32,
    /// The number of columns of the bit matrix.
    pub columns: u32,
    /// The hexadecimal form, the same string as `str()` of an imagehash
    /// `ImageHash`.
    pub hex: String,
}

impl From<CoreImageHash> for ImageHash {
    fn from(hash: CoreImageHash) -> Self {
        Self {
            algorithm: hash
                .algorithm()
                .map(HashAlgorithm::as_str)
                .unwrap_or_default(),
            rows: hash.rows(),
            columns: hash.columns(),
            hex: hash.hex().to_owned(),
        }
    }
}

/// A hash as `hashDistanceSync` takes it: an object with `hex`, `rows`, and
/// `columns`, and optionally `algorithm`.
#[napi(object, object_to_js = false, object_from_js = false)]
pub struct ImageHashInput {
    /// The hexadecimal form.
    pub hex: String,
    /// The number of rows of the bit matrix.
    pub rows: f64,
    /// The number of columns of the bit matrix.
    pub columns: f64,
    /// The algorithm that made the hash, when it is known.
    pub algorithm: Option<String>,
}

impl ImageHashInput {
    fn into_core(self) -> BindingResult<CoreImageHash> {
        let rows = parse_integer("rows", self.rows, 1, u32::MAX)?;
        let columns = parse_integer("columns", self.columns, 1, u32::MAX)?;
        let algorithm = parse_name(
            "algorithm",
            self.algorithm,
            HashAlgorithm::ALL,
            HashAlgorithm::as_str,
        )?;
        Ok(CoreImageHash::from_hex(
            &self.hex,
            Some(rows),
            Some(columns),
            algorithm,
        )?)
    }
}

/// A job of `hashImage`.
struct HashJob {
    input: InputHandle,
    decode: anyformat_image::DecodeOptions,
    options: Vec<HashOptions>,
    many: bool,
}

impl HashJob {
    fn new(image: ImageInput, options: HashImageOptions) -> BindingResult<Self> {
        let HashImageOptions {
            algorithm,
            hash_size,
            high_freq_factor,
            image_scale,
            wavelet,
            remove_max_haar_ll,
            bin_bits,
            hashes,
            decode,
        } = options;
        let single_options = hash_size.is_some()
            || high_freq_factor.is_some()
            || image_scale.is_some()
            || wavelet.is_some()
            || remove_max_haar_ll.is_some()
            || bin_bits.is_some();
        let many = hashes.is_some();
        let options = match (algorithm, hashes) {
            (Some(_), Some(_)) => return Err(argument("give algorithm or hashes, not both")),
            (None, Some(_)) if single_options => {
                return Err(argument(
                    "with hashes, give the options of each hash in its object in hashes",
                ));
            }
            (None, None) => return Err(argument("give algorithm or hashes")),
            (Some(algorithm), None) => vec![
                HashSpec {
                    algorithm,
                    hash_size,
                    high_freq_factor,
                    image_scale,
                    wavelet,
                    remove_max_haar_ll,
                    bin_bits,
                }
                .into_core()?,
            ],
            (None, Some(hashes)) => hashes
                .into_iter()
                .map(HashSpec::into_core)
                .collect::<BindingResult<_>>()?,
        };
        for options in &options {
            options.check()?;
        }
        Ok(Self {
            input: InputHandle::new(image)?,
            decode: DecodeOptions::to_core(decode)?,
            options,
            many,
        })
    }

    fn run(&self) -> BindingResult<Vec<CoreImageHash>> {
        let loaded = self.input.core()?.load(&self.decode)?;
        Ok(anyformat_image::hash::hash_image_many(
            loaded.image(),
            &self.options,
        )?)
    }
}

/// The result of `hashImage`: one hash, or an array with `hashes`.
type HashResult = Either<ImageHash, Vec<ImageHash>>;

fn hash_result(many: bool, hashes: Vec<CoreImageHash>) -> HashResult {
    let mut hashes: Vec<ImageHash> = hashes.into_iter().map(ImageHash::from).collect();
    if many {
        Either::B(hashes)
    } else {
        Either::A(hashes.remove(0))
    }
}

/// Computes the perceptual hash of an image with the algorithm of
/// imagehash, or several hashes with `hashes`. The input is a raw image or
/// an encoded file.
#[napi(
    catch_unwind,
    ts_args_type = "image: Uint8Array | RawImageInput, options: HashImageOptions",
    ts_return_type = "ImageHash | Array<ImageHash>"
)]
pub fn hash_image_sync(
    env: Env,
    image: ImageInput,
    options: HashImageOptions,
) -> Result<HashResult> {
    let job = sync_result(&env, HashJob::new(image, options))?;
    let hashes = sync_result(&env, job.run())?;
    Ok(hash_result(job.many, hashes))
}

/// Computes perceptual hashes on the thread pool.
#[napi(
    catch_unwind,
    ts_args_type = "image: Uint8Array | RawImageInput, options: HashImageOptions",
    ts_return_type = "Promise<ImageHash | Array<ImageHash>>"
)]
pub fn hash_image(
    env: Env,
    image: ImageInput,
    options: HashImageOptions,
) -> Result<AsyncTask<PanicSafe>> {
    start_job(&env, HashJob::new(image, options).map(Job::Hash))
}

/// A hash or a hash in hexadecimal form.
type HashOperand = Either<String, ImageHashInput>;

/// Converts a hash object to a hash, and keeps a hexadecimal form.
fn hash_operand(operand: HashOperand) -> BindingResult<Either<String, CoreImageHash>> {
    Ok(match operand {
        Either::A(hex) => Either::A(hex),
        Either::B(hash) => Either::B(hash.into_core()?),
    })
}

/// Returns the number of bits that differ between two hashes. Each hash is
/// an `ImageHash` or its hexadecimal form.
#[napi(
    catch_unwind,
    ts_args_type = "a: string | ImageHashInput, b: string | ImageHashInput"
)]
pub fn hash_distance_sync(env: Env, a: HashOperand, b: HashOperand) -> Result<u32> {
    let run = || -> BindingResult<u32> {
        // Converts a then b, as each branch did before.
        let a = hash_operand(a)?;
        let b = hash_operand(b)?;
        Ok(match (a, b) {
            (Either::B(a), Either::B(b)) => a.distance(&b)?,
            (Either::A(a), Either::A(b)) => anyformat_image::hash::hex_distance(&a, &b)?,
            (Either::A(a), Either::B(b)) => b.distance_to_hex(&a)?,
            (Either::B(a), Either::A(b)) => a.distance_to_hex(&b)?,
        })
    };
    sync_result(&env, run())
}
