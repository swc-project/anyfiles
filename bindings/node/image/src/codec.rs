//! Codec options, image handles, and info/image JS encoders.

use anyfiles::image::ImageFormat;
use anyfiles_image::compare::ImageInput as CoreImageInput;
use anyfiles_image::jpeg::{JpegChromaSubsampling, JpegEncodeColorType, JpegEncodeOptions};
use anyfiles_image::png::{
    PngCompression, PngDecodeOptions, PngEncodeColorType, PngEncodeOptions, PngFilter,
};
use anyfiles_image::{FormatDetails, ImageOutput, Orientation, PixelFormat};
use napi::bindgen_prelude::*;

use crate::js::{Args, JsArray, arg_opt_array, arg_req_bytes, null_value};

// ---------------------------------------------------------------------------
// Option decoding (from validated JS arrays)
// ---------------------------------------------------------------------------

#[inline(never)]
pub(crate) fn parse_formats(formats: Option<Array<'_>>) -> Result<Option<Vec<ImageFormat>>> {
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
pub(crate) fn read_info_options(
    formats: Option<Array<'_>>,
) -> Result<anyfiles_image::ReadInfoOptions> {
    let mut core = anyfiles_image::ReadInfoOptions::default();
    core.formats = parse_formats(formats)?;
    Ok(core)
}

#[inline(never)]
pub(crate) fn parse_decode_options(
    options: Option<Array<'_>>,
) -> Result<anyfiles_image::DecodeOptions> {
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
pub(crate) fn parse_color_array(color: &Array<'_>) -> Result<[u8; 3]> {
    let mut r = Args::new(color);
    let rgb = [r.req_u32(0) as u8, r.req_u32(1) as u8, r.req_u32(2) as u8];
    r.finish(rgb)
}

#[inline(never)]
pub(crate) fn parse_opt_color(args: &Array<'_>, index: u32) -> Result<Option<[u8; 3]>> {
    match arg_opt_array(args, index)? {
        Some(color) => Ok(Some(parse_color_array(&color)?)),
        None => Ok(None),
    }
}

#[inline(never)]
pub(crate) fn parse_encode_options(options: &Array<'_>) -> Result<anyfiles_image::EncodeOptions> {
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
pub(crate) fn parse_output(options: Option<Array<'_>>) -> Result<ImageOutput> {
    match options {
        None => Ok(ImageOutput::Raw),
        Some(options) => Ok(ImageOutput::Encoded(parse_encode_options(&options)?)),
    }
}

// ---------------------------------------------------------------------------
// Images and info
// ---------------------------------------------------------------------------

pub(crate) enum Bytes<'env> {
    Borrowed(&'env [u8]),
    Owned(Vec<u8>),
}

impl<'env> Bytes<'env> {
    pub(crate) fn as_slice(&self) -> &[u8] {
        match self {
            Self::Borrowed(data) => data,
            Self::Owned(data) => data,
        }
    }

    #[inline(never)]
    pub(crate) fn into_owned(self) -> Bytes<'static> {
        match self {
            Self::Borrowed(data) => Bytes::Owned(data.to_vec()),
            Self::Owned(data) => Bytes::Owned(data),
        }
    }

    #[inline(never)]
    pub(crate) fn into_owned_prefix(self) -> Bytes<'static> {
        match self {
            Self::Borrowed(data) => {
                let len = anyfiles::image::detect_prefix_len(data).min(data.len());
                Bytes::Owned(data[..len].to_vec())
            }
            Self::Owned(data) => Bytes::Owned(data),
        }
    }
}

pub(crate) struct RawImageHandle<'env> {
    width: u32,
    height: u32,
    data: Bytes<'env>,
}

impl<'env> RawImageHandle<'env> {
    #[inline(never)]
    pub(crate) fn new(input: &Array<'env>) -> Result<Self> {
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

    pub(crate) fn into_owned(self) -> RawImageHandle<'static> {
        RawImageHandle {
            width: self.width,
            height: self.height,
            data: self.data.into_owned(),
        }
    }

    pub(crate) fn image(&self) -> anyfiles_image::RawImageRef<'_> {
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

pub(crate) enum InputHandle<'env> {
    Encoded(Bytes<'env>),
    Raw(RawImageHandle<'env>),
}

impl<'env> InputHandle<'env> {
    #[inline(never)]
    pub(crate) fn new(input: &Array<'env>) -> Result<Self> {
        if input.len() == 1 {
            Ok(Self::Encoded(Bytes::Borrowed(arg_req_bytes(input, 0)?)))
        } else {
            Ok(Self::Raw(RawImageHandle::new(input)?))
        }
    }

    #[inline(never)]
    pub(crate) fn into_owned(self) -> InputHandle<'static> {
        match self {
            Self::Encoded(data) => InputHandle::Encoded(data.into_owned()),
            Self::Raw(image) => InputHandle::Raw(image.into_owned()),
        }
    }

    pub(crate) fn core(&self) -> CoreImageInput<'_> {
        match self {
            Self::Encoded(data) => CoreImageInput::Encoded(data.as_slice()),
            Self::Raw(image) => CoreImageInput::Raw(image.image()),
        }
    }
}

#[inline(never)]
pub(crate) fn raw_image_to_js<'env>(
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
pub(crate) fn rect_to_js<'env>(
    env: &'env Env,
    rect: anyfiles_image::Rect,
) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, 4);
    out.push_u32(rect.x);
    out.push_u32(rect.y);
    out.push_u32(rect.width);
    out.push_u32(rect.height);
    out.finish()
}

#[inline(never)]
pub(crate) fn detected_format_to_js<'env>(
    env: &'env Env,
    format: ImageFormat,
) -> Result<Unknown<'env>> {
    let mut out = JsArray::new(env, 2);
    out.push_str(format.as_str());
    out.push_str(format.mime_type());
    out.finish()
}

#[inline(never)]
pub(crate) fn image_info_to_js<'env>(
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
pub(crate) fn decoded_image_to_js<'env>(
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
pub(crate) fn list_format_support() -> String {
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
