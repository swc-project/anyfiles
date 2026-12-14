//! Image detection, info, decode, encode, and shared input/option helpers.

use anyfiles::image::ImageFormat;
use anyfiles_image::compare::ImageInput;
use anyfiles_image::jpeg::{
    JpegChromaSubsampling, JpegEncodeColorType, JpegEncodeOptions as CoreJpegEncodeOptions,
};
use anyfiles_image::png::{
    PngCompression, PngDecodeOptions as CorePngDecodeOptions, PngEncodeColorType,
    PngEncodeOptions as CorePngEncodeOptions, PngFilter,
};
use anyfiles_image::{FormatDetails, ImageError, ImageOutput, Orientation, PixelFormat};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyTuple};

use crate::error::{io_error, to_py_err, value_error};
use crate::py::{
    TupleArgs, TupleBuilder, arg, arg_bytes, as_tuple, extract_path, py_bytes, py_u64, take,
};

#[inline(never)]
pub(crate) fn raw_image_to_py(
    py: Python<'_>,
    image: anyfiles_image::RawImage,
) -> PyResult<Py<PyAny>> {
    let mut t = TupleBuilder::with_capacity(py, 3);
    t.push_u32(image.width());
    t.push_u32(image.height());
    t.push_bytes(image.data());
    t.finish()
}

#[inline(never)]
pub(crate) fn opt_raw_image_to_py(
    py: Python<'_>,
    image: Option<anyfiles_image::RawImage>,
) -> PyResult<Py<PyAny>> {
    match image {
        Some(image) => raw_image_to_py(py, image),
        None => Ok(py.None()),
    }
}

#[inline(never)]
pub(crate) fn rect_to_py(py: Python<'_>, rect: anyfiles_image::Rect) -> PyResult<Py<PyAny>> {
    let mut t = TupleBuilder::with_capacity(py, 4);
    t.push_u32(rect.x);
    t.push_u32(rect.y);
    t.push_u32(rect.width);
    t.push_u32(rect.height);
    t.finish()
}

#[inline(never)]
fn detected_to_py(py: Python<'_>, format: Option<ImageFormat>) -> PyResult<Py<PyAny>> {
    match format {
        Some(format) => {
            let mut t = TupleBuilder::with_capacity(py, 2);
            t.push_str(format.as_str());
            t.push_str(format.mime_type());
            t.finish()
        }
        None => Ok(py.None()),
    }
}

#[inline(never)]
fn info_to_py(py: Python<'_>, info: anyfiles_image::ImageInfo) -> PyResult<Py<PyAny>> {
    let details = match info.details {
        FormatDetails::Png(png) => {
            let mut d = TupleBuilder::with_capacity(py, 5);
            d.push_u32(0);
            d.push_u32(u32::from(png.bit_depth));
            d.push_str(png.color_type.as_str());
            d.push_bool(png.interlaced);
            d.push_opt_f64(png.gamma);
            d.finish()?
        }
        FormatDetails::Jpeg(jpeg) => {
            let mut d = TupleBuilder::with_capacity(py, 3);
            d.push_u32(1);
            d.push_bool(jpeg.progressive);
            d.push_str(jpeg.color_space.as_str());
            d.finish()?
        }
        _ => py.None(),
    };
    let mut t = TupleBuilder::with_capacity(py, 9);
    t.push_str(info.format.as_str());
    t.push_str(info.format.mime_type());
    t.push_u32(info.width);
    t.push_u32(info.height);
    t.push_bool(info.has_alpha);
    t.push_u32(info.frame_count);
    t.push_u32(u32::from(info.orientation));
    t.push_bool(info.has_icc_profile);
    t.push(details);
    t.finish()
}

#[inline(never)]
fn decoded_to_py(py: Python<'_>, decoded: anyfiles_image::DecodedImage) -> PyResult<Py<PyAny>> {
    let info = info_to_py(py, decoded.info)?;
    let mut t = TupleBuilder::with_capacity(py, 4);
    t.push_u32(decoded.image.width());
    t.push_u32(decoded.image.height());
    t.push_bytes(decoded.image.data());
    t.push(info);
    t.finish()
}

#[inline(never)]
pub(crate) fn parse_color_tuple(val: Borrowed<'_, '_, PyAny>) -> PyResult<[u8; 3]> {
    let tuple = as_tuple(val)?;
    let mut r = TupleArgs::new(&tuple);
    let rgb = [r.u32(0) as u8, r.u32(1) as u8, r.u32(2) as u8];
    r.finish(rgb)
}

#[inline(never)]
pub(crate) fn parse_opt_color(val: Borrowed<'_, '_, PyAny>) -> PyResult<Option<[u8; 3]>> {
    if val.is_none() {
        return Ok(None);
    }
    Ok(Some(parse_color_tuple(val)?))
}

#[inline(never)]
fn parse_formats(val: Borrowed<'_, '_, PyAny>) -> PyResult<Option<Vec<ImageFormat>>> {
    if val.is_none() {
        return Ok(None);
    }
    let list = as_tuple(val)?;
    let mut r = TupleArgs::new(&list);
    let mut out = Vec::with_capacity(list.len());
    for i in 0..list.len() {
        out.push(r.enum_val(ImageFormat::ALL, i));
    }
    r.finish(Some(out))
}

#[inline(never)]
pub(crate) fn decode_options_from(
    val: Borrowed<'_, '_, PyAny>,
) -> PyResult<anyfiles_image::DecodeOptions> {
    let mut options = anyfiles_image::DecodeOptions::default();
    if val.is_none() {
        return Ok(options);
    }
    let tuple = as_tuple(val)?;
    let mut r = TupleArgs::new(&tuple);
    let formats = r.item(0);
    options.max_pixels = r.u64(1);
    // None, which a palette preset can read as "ignore", is "apply" here.
    if let Some(orientation) = r.opt_enum(Orientation::ALL, 2) {
        options.orientation = orientation;
    }
    let mut png = CorePngDecodeOptions::default();
    png.check_crc = r.bool(3);
    options.png = png;
    r.check()?;
    options.formats = parse_formats(take(formats))?;
    Ok(options)
}

#[inline(never)]
pub(crate) fn encode_options_from(
    val: Borrowed<'_, '_, PyAny>,
) -> PyResult<anyfiles_image::EncodeOptions> {
    let tuple = as_tuple(val)?;
    let mut r = TupleArgs::new(&tuple);
    match r.u32(0) {
        0 => {
            let mut options = CorePngEncodeOptions::default();
            options.color_type = r.opt_enum(PngEncodeColorType::ALL, 1);
            options.compression = r.enum_val(PngCompression::ALL, 2);
            options.filter = r.opt_enum(PngFilter::ALL, 3);
            let bg = r.item(4);
            r.check()?;
            options.background = parse_opt_color(take(bg))?;
            Ok(anyfiles_image::EncodeOptions::Png(options))
        }
        1 => {
            let mut options = CoreJpegEncodeOptions::default();
            options.quality = r.u32(1) as u8;
            options.progressive = r.bool(2);
            options.chroma_subsampling = r.enum_val(JpegChromaSubsampling::ALL, 3);
            options.color_type = r.enum_val(JpegEncodeColorType::ALL, 4);
            let bg = r.item(5);
            r.check()?;
            options.background = parse_opt_color(take(bg))?;
            Ok(anyfiles_image::EncodeOptions::Jpeg(options))
        }
        _ => {
            r.check()?;
            Err(value_error("invalid encode options"))
        }
    }
}

#[inline(never)]
pub(crate) fn image_output_from(val: Borrowed<'_, '_, PyAny>) -> PyResult<ImageOutput> {
    if val.is_none() {
        return Ok(ImageOutput::Raw);
    }
    Ok(ImageOutput::Encoded(encode_options_from(val)?))
}

pub(crate) enum Input<'py> {
    Raw(u32, u32, Bound<'py, PyBytes>),
    Encoded(Bound<'py, PyBytes>),
}

impl<'py> Input<'py> {
    #[inline(never)]
    pub(crate) fn from_py(val: Borrowed<'_, 'py, PyAny>) -> PyResult<Self> {
        if let Ok(bytes) = val.cast::<PyBytes>() {
            return Ok(Self::Encoded(bytes.to_owned()));
        }
        let tuple = as_tuple(val)?;
        let mut r = TupleArgs::new(&tuple);
        let width = r.u32(0);
        let height = r.u32(1);
        let data = r.bytes(2);
        r.check()?;
        Ok(Self::Raw(width, height, take(data).to_owned()))
    }

    pub(crate) fn core(&self) -> ImageInput<'_> {
        match self {
            Self::Raw(width, height, data) => {
                ImageInput::Raw(raw_ref(*width, *height, data.as_bytes()))
            }
            Self::Encoded(data) => ImageInput::Encoded(data.as_bytes()),
        }
    }
}

/// Returns the RGBA image of a `RawImage`, which checked the size of the data.
#[inline(never)]
pub(crate) fn raw_ref(width: u32, height: u32, data: &[u8]) -> anyfiles_image::RawImageRef<'_> {
    match anyfiles_image::RawImageRef::new(width, height, PixelFormat::Rgba8, data) {
        Ok(image) => image,
        Err(_) => unreachable!("checked in RawImage constructor"),
    }
}

#[inline(never)]
pub(crate) fn with_loaded(
    py: Python<'_>,
    image: Borrowed<'_, '_, PyAny>,
    decode: Borrowed<'_, '_, PyAny>,
    f: &mut (dyn FnMut(anyfiles_image::RawImageRef<'_>) -> Result<(), ImageError> + Send),
) -> PyResult<()> {
    let input = Input::from_py(image)?;
    let decode = decode_options_from(decode)?;
    let input = input.core();
    py.detach(|| {
        let loaded = input.load(&decode)?;
        f(loaded.image())
    })
    .map_err(|error| to_py_err(py, error))
}

#[inline(never)]
pub(crate) fn detect_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let data = arg(args, 0)?;
    let prefix = anyfiles_pyo3::prefix_of(&data, anyfiles::image::detect_prefix_len)?;
    detected_to_py(py, anyfiles::image::detect(&prefix))
}

#[inline(never)]
pub(crate) fn detect_prefix_len_op(
    py: Python<'_>,
    args: &Bound<'_, PyTuple>,
) -> PyResult<Py<PyAny>> {
    let data = arg(args, 0)?;
    let prefix = anyfiles_pyo3::prefix_of(&data, anyfiles::image::detect_prefix_len)?;
    Ok(py_u64(
        py,
        anyfiles::image::detect_prefix_len(&prefix) as u64,
    ))
}

#[inline(never)]
pub(crate) fn detect_file_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let path = arg(args, 0)?;
    let file = extract_path(path)?;
    let format = py
        .detach(|| anyfiles::image::detect_file(&file))
        .map_err(|error| io_error(error, &path))?;
    detected_to_py(py, format)
}

#[inline(never)]
pub(crate) fn format_support_op(py: Python<'_>) -> PyResult<Py<PyAny>> {
    let mut outer = TupleBuilder::with_capacity(py, ImageFormat::ALL.len());
    for &format in ImageFormat::ALL {
        let item = anyfiles_image::format_support(format);
        let mut row = TupleBuilder::with_capacity(py, 5);
        row.push_str(format.as_str());
        row.push_str(format.mime_type());
        row.push_bool(item.read_info);
        row.push_bool(item.decode);
        row.push_bool(item.encode);
        outer.push(row.finish()?);
    }
    outer.finish()
}

#[inline(never)]
pub(crate) fn read_image_info_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let data = arg(args, 0)?;
    let mut options = anyfiles_image::ReadInfoOptions::default();
    options.formats = parse_formats(arg(args, 1)?)?;
    let info = if let Ok(data) = data.cast::<PyBytes>() {
        let bytes = data.as_bytes();
        py.detach(|| anyfiles_image::read_info(bytes, &options))
    } else {
        // Read the ranges that the parser needs, not a copy of the whole
        // buffer. This needs the GIL.
        let mut source = anyfiles_pyo3::BufferSource::new(&data)?;
        match anyfiles_image::read_info_source(&mut source, &options) {
            Ok(result) => result,
            Err(error) => {
                return Err(anyfiles_pyo3::py_err_of(error).unwrap_or_else(PyErr::from));
            }
        }
    }
    .map_err(|error| to_py_err(py, error))?;
    info_to_py(py, info)
}

#[inline(never)]
pub(crate) fn read_image_info_file_op(
    py: Python<'_>,
    args: &Bound<'_, PyTuple>,
) -> PyResult<Py<PyAny>> {
    let path = arg(args, 0)?;
    let mut options = anyfiles_image::ReadInfoOptions::default();
    options.formats = parse_formats(arg(args, 1)?)?;
    let file = extract_path(path)?;
    let info = py
        .detach(|| anyfiles_image::read_info_file(&file, &options))
        .map_err(|error| io_error(error, &path))?
        .map_err(|error| to_py_err(py, error))?;
    info_to_py(py, info)
}

#[inline(never)]
pub(crate) fn decode_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let data = arg_bytes(args, 0)?;
    let options = decode_options_from(arg(args, 1)?)?;
    let bytes = data.as_bytes();
    let decoded = py
        .detach(|| anyfiles_image::decode(bytes, &options))
        .map_err(|error| to_py_err(py, error))?;
    decoded_to_py(py, decoded)
}

#[inline(never)]
pub(crate) fn decode_file_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let path = arg(args, 0)?;
    let options = decode_options_from(arg(args, 1)?)?;
    let file = extract_path(path)?;
    let decoded = py
        .detach(|| anyfiles_image::decode_file(&file, &options))
        .map_err(|error| io_error(error, &path))?
        .map_err(|error| to_py_err(py, error))?;
    decoded_to_py(py, decoded)
}

#[inline(never)]
pub(crate) fn encode_op(py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
    let raw_tuple = as_tuple(arg(args, 0)?)?;
    let mut rr = TupleArgs::new(&raw_tuple);
    let width = rr.u32(0);
    let height = rr.u32(1);
    let data = rr.bytes(2);
    rr.check()?;
    let options = encode_options_from(arg(args, 1)?)?;
    let data = take(data);
    let raw = raw_ref(width, height, data.as_bytes());
    let encoded = py
        .detach(|| anyfiles_image::encode(raw, &options))
        .map_err(|error| to_py_err(py, error))?;
    Ok(py_bytes(py, &encoded))
}
