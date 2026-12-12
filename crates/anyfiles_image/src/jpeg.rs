//! JPEG: options, metadata, and the codec.
//!
//! The decoder is `zune-jpeg`, and the encoder is `jpeg-encoder`.

use std::io;

use crate::simd::dispatch;
use anyfiles::source::{ByteSource, MAX_PREFIX_LEN, read_to};
use fearless_simd::{Level, Simd};
use jpeg_encoder::{
    ChromaSubsamplingMethod, Encoder, ImageBuffer, JpegColorType, SamplingFactor, rgb_to_ycbcr,
};
use zune_jpeg::JpegDecoder;
use zune_jpeg::errors::DecodeErrors;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions as ZuneOptions;

use crate::ImageFormat;
use crate::codec::{DecodeOptions, DecodedImage, FormatDetails, ImageInfo, Orientation};
use crate::color::{WHITE, flatten};
use crate::error::ImageError;
use crate::orientation::{apply_orientation, parse_exif_orientation};
use crate::raw::{PixelFormat, RawImage, RawImageRef};

/// The color space of the samples of a JPEG file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum JpegColorSpace {
    /// Grayscale: one component.
    Gray,
    /// YCbCr: three components. Most JPEG files use it.
    YCbCr,
    /// RGB: three components without a color transform.
    Rgb,
    /// CMYK: four components.
    Cmyk,
    /// YCCK: CMYK with a YCbCr transform of the CMY components.
    Ycck,
}

impl JpegColorSpace {
    /// Returns the stable identifier of the color space, for example
    /// `"ycbcr"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gray => "gray",
            Self::YCbCr => "ycbcr",
            Self::Rgb => "rgb",
            Self::Cmyk => "cmyk",
            Self::Ycck => "ycck",
        }
    }

    fn from_zune(color_space: ColorSpace) -> Option<Self> {
        match color_space {
            ColorSpace::Luma => Some(Self::Gray),
            ColorSpace::YCbCr => Some(Self::YCbCr),
            ColorSpace::RGB => Some(Self::Rgb),
            ColorSpace::CMYK => Some(Self::Cmyk),
            ColorSpace::YCCK => Some(Self::Ycck),
            _ => None,
        }
    }
}

/// The fields of [`ImageInfo`] that only JPEG files have.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct JpegDetails {
    /// The file uses progressive coding.
    pub progressive: bool,
    /// The color space of the samples in the file.
    pub color_space: JpegColorSpace,
}

/// The color type of an encoded JPEG file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum JpegEncodeColorType {
    /// YCbCr. Blends each pixel with the background.
    #[default]
    Rgb,
    /// Grayscale. Blends each pixel with the background, then uses
    /// `trunc((r + g + b) / 3)`.
    Gray,
}

impl JpegEncodeColorType {
    /// Every value.
    pub const ALL: &'static [Self] = &[Self::Rgb, Self::Gray];

    /// Returns the stable identifier of the value, for example `"rgb"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rgb => "rgb",
            Self::Gray => "gray",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }
}

/// The chroma subsampling of an encoded JPEG file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum JpegChromaSubsampling {
    /// 4:4:4. No subsampling.
    Ratio444,
    /// 4:2:2. Half the horizontal chroma resolution.
    Ratio422,
    /// 4:2:0. Half the horizontal and vertical chroma resolution.
    #[default]
    Ratio420,
}

impl JpegChromaSubsampling {
    /// Every value.
    pub const ALL: &'static [Self] = &[Self::Ratio444, Self::Ratio422, Self::Ratio420];

    /// Returns the stable identifier of the value, for example `"4:2:0"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ratio444 => "4:4:4",
            Self::Ratio422 => "4:2:2",
            Self::Ratio420 => "4:2:0",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }

    const fn sampling_factor(self) -> SamplingFactor {
        match self {
            Self::Ratio444 => SamplingFactor::R_4_4_4,
            Self::Ratio422 => SamplingFactor::R_4_2_2,
            Self::Ratio420 => SamplingFactor::R_4_2_0,
        }
    }
}

/// The default value of [`JpegEncodeOptions::quality`].
pub const DEFAULT_JPEG_QUALITY: u8 = 80;

/// Encode options for JPEG files.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct JpegEncodeOptions {
    /// The quality from 1 to 100. Default: 80.
    pub quality: u8,
    /// Use progressive coding. Default: `false`.
    pub progressive: bool,
    /// The chroma subsampling. The encoder ignores it for grayscale.
    /// Default: 4:2:0.
    pub chroma_subsampling: JpegChromaSubsampling,
    /// The color type of the file. Default: `Rgb`.
    pub color_type: JpegEncodeColorType,
    /// The background color that replaces the alpha channel. Default: white.
    pub background: Option<[u8; 3]>,
}

impl Default for JpegEncodeOptions {
    fn default() -> Self {
        Self {
            quality: DEFAULT_JPEG_QUALITY,
            progressive: false,
            chroma_subsampling: JpegChromaSubsampling::default(),
            color_type: JpegEncodeColorType::default(),
            background: None,
        }
    }
}

fn decode_error(message: impl Into<String>) -> ImageError {
    ImageError::Decode {
        format: ImageFormat::Jpeg,
        message: message.into(),
    }
}

fn zune_error(error: DecodeErrors) -> ImageError {
    decode_error(error.to_string())
}

fn encode_error(message: String) -> ImageError {
    ImageError::Encode {
        format: ImageFormat::Jpeg,
        message,
    }
}

fn jpeg_decoder(data: &[u8]) -> JpegDecoder<ZCursor<&[u8]>> {
    jpeg_decoder_with_output(data, ColorSpace::RGB)
}

/// Makes a decoder that writes `output` samples. The decoder selects its
/// color conversion when it reads the headers, so set `output` before.
fn jpeg_decoder_with_output(data: &[u8], output: ColorSpace) -> JpegDecoder<ZCursor<&[u8]>> {
    // The callers check the pixel limit, so allow every size that the
    // format can store.
    //
    // The output is RGB. `decode` changes it to RGBA for YCbCr and
    // grayscale files, and adds the alpha itself for the other color spaces.
    // `zune-jpeg` 0.5.15 converts only YCbCr and grayscale to RGBA
    // correctly: it cannot convert RGB to RGBA, and it writes CMYK and YCCK
    // with 3 bytes for each RGBA pixel.
    //
    // Strict mode makes missing scan data an error, as the PNG decoder does.
    // Without it, the decoder fills the missing blocks with gray.
    let options = ZuneOptions::default()
        .set_max_width(usize::from(u16::MAX))
        .set_max_height(usize::from(u16::MAX))
        .jpeg_set_out_colorspace(output)
        .set_strict_mode(true);
    JpegDecoder::new_with_options(ZCursor::new(data), options)
}

/// Runs a function of the `zune-jpeg` crate and reports a panic as a decode
/// error, so that a bug in the decoder does not abort the process.
fn catch_decoder_panic<T>(
    run: impl FnOnce() -> Result<T, ImageError> + std::panic::UnwindSafe,
) -> Result<T, ImageError> {
    std::panic::catch_unwind(run)
        .unwrap_or_else(|_| Err(decode_error("the JPEG decoder failed on this file")))
}

/// Makes the info of a file whose headers the decoder has read.
fn image_info(decoder: &JpegDecoder<ZCursor<&[u8]>>) -> Result<ImageInfo, ImageError> {
    let info = decoder
        .info()
        .ok_or_else(|| decode_error("the decoder did not read the headers"))?;
    // The Adobe segment gives the color space, but the decoder checks it
    // against the number of components only when it decodes the scan. Make
    // the same correction here.
    let color_space = match (decoder.input_colorspace(), info.components) {
        (Some(ColorSpace::CMYK), 3) => Some(ColorSpace::RGB),
        (Some(ColorSpace::YCCK), 3) => Some(ColorSpace::YCbCr),
        (color_space, _) => color_space,
    };
    let color_space = color_space
        .and_then(JpegColorSpace::from_zune)
        .ok_or_else(|| {
            decode_error(format!(
                "the color space of the {} components is not supported",
                info.components
            ))
        })?;
    Ok(ImageInfo {
        format: ImageFormat::Jpeg,
        width: u32::from(info.width),
        height: u32::from(info.height),
        has_alpha: false,
        frame_count: 1,
        orientation: decoder
            .exif()
            .and_then(|exif| parse_exif_orientation(exif))
            .unwrap_or(1),
        has_icc_profile: decoder.icc_profile().is_some(),
        details: FormatDetails::Jpeg(JpegDetails {
            progressive: !info.sof.is_sequential_dct(),
            color_space,
        }),
    })
}

/// Reads the byte at `offset` of `source`, and at most `len - 1` bytes after
/// it, into `data`. Returns `None` at the end of the input or at
/// [`MAX_PREFIX_LEN`].
fn byte_at<S: ByteSource + ?Sized>(
    source: &mut S,
    data: &mut Vec<u8>,
    offset: usize,
    len: usize,
) -> io::Result<Option<u8>> {
    if offset >= data.len() {
        let end = offset.saturating_add(len).min(MAX_PREFIX_LEN);
        if offset >= end {
            return Ok(None);
        }
        read_to(source, data, end)?;
    }
    Ok(data.get(offset).copied())
}

/// The bytes at the start of a segment: `0xFF`, the marker, and the length.
const SEGMENT_START_LEN: usize = 4;

/// Extends `data`, the leading bytes of `source`, to the end of the header of
/// the first scan (the `SOS` segment), or to the end of the input. These are
/// the bytes that [`read_info`] parses.
///
/// When a byte that is not `0xFF` comes between two segments, or a segment
/// length is less than 2, the function reads the rest of the input. The
/// decoder reports these errors only after it reads more bytes, and the
/// error is then the same as for the whole input.
///
/// `data` does not grow past [`MAX_PREFIX_LEN`] (16 MiB). When the segments
/// before the first scan are longer, [`read_info`] gives a decode error.
pub(crate) fn read_to_scan<S: ByteSource + ?Sized>(
    source: &mut S,
    data: &mut Vec<u8>,
) -> io::Result<()> {
    // The segments start after the 2-byte SOI marker.
    let mut offset = 2usize;
    loop {
        let Some(byte) = byte_at(source, data, offset, SEGMENT_START_LEN)? else {
            return Ok(());
        };
        offset += 1;
        if byte != 0xff {
            return read_rest(source, data);
        }
        // Skip the fill bytes before the marker, as the decoder does. A
        // read of 4 bytes does not go past the end of an `SOS` header, which
        // has at least 8 bytes.
        let marker = loop {
            let Some(byte) = byte_at(source, data, offset, SEGMENT_START_LEN)? else {
                return Ok(());
            };
            offset += 1;
            if byte != 0xff && byte != 0 {
                break byte;
            }
        };
        match marker {
            // Markers without a length: TEM, RST0 to RST7, and SOI.
            0x01 | 0xd0..=0xd8 => continue,
            // EOI before a scan: the file has no image data.
            0xd9 => return Ok(()),
            _ => {}
        }
        let (Some(high), Some(low)) = (
            byte_at(source, data, offset, 2)?,
            byte_at(source, data, offset + 1, 1)?,
        ) else {
            return Ok(());
        };
        // The length includes its own 2 bytes.
        let length = usize::from(u16::from_be_bytes([high, low]));
        if length < 2 {
            return read_rest(source, data);
        }
        let end = offset.saturating_add(length);
        if marker == 0xda {
            if end <= MAX_PREFIX_LEN {
                read_to(source, data, end)?;
            }
            return Ok(());
        }
        offset = end;
    }
}

/// Reads the rest of `source` into `data`, up to [`MAX_PREFIX_LEN`].
fn read_rest<S: ByteSource + ?Sized>(source: &mut S, data: &mut Vec<u8>) -> io::Result<()> {
    read_to(source, data, MAX_PREFIX_LEN)?;
    Ok(())
}

/// Parses the segments before the first scan.
pub(crate) fn read_info(data: &[u8]) -> Result<ImageInfo, ImageError> {
    catch_decoder_panic(|| {
        let mut decoder = jpeg_decoder(data);
        decoder.decode_headers().map_err(zune_error)?;
        image_info(&decoder)
    })
}

/// Reads the header before source decoding. A short prefix can cause a
/// read error even if the source is complete.
pub(crate) fn check_decode_header(
    data: &[u8],
    options: &DecodeOptions,
    more_data: bool,
) -> Result<(), ImageError> {
    catch_decoder_panic(|| {
        let mut decoder = jpeg_decoder(data);
        match decoder.decode_headers() {
            Ok(()) => check_pixel_limit(&image_info(&decoder)?, options),
            Err(DecodeErrors::IoErrors(_) | DecodeErrors::ExhaustedData) if more_data => Ok(()),
            Err(error) => Err(zune_error(error)),
        }
    })
}

fn check_pixel_limit(info: &ImageInfo, options: &DecodeOptions) -> Result<(), ImageError> {
    let pixels = u64::from(info.width) * u64::from(info.height);
    if pixels > options.max_pixels {
        return Err(ImageError::Limit {
            format: ImageFormat::Jpeg,
            dimensions: info.dimensions(),
            max_pixels: options.max_pixels,
        });
    }
    Ok(())
}

/// Decodes a JPEG file.
pub(crate) fn decode(data: &[u8], options: &DecodeOptions) -> Result<DecodedImage, ImageError> {
    catch_decoder_panic(|| decode_unchecked(data, options))
}

fn decode_unchecked(data: &[u8], options: &DecodeOptions) -> Result<DecodedImage, ImageError> {
    let PixelFormat::Rgba8 = options.pixel_format;
    let mut decoder = jpeg_decoder(data);
    decoder.decode_headers().map_err(zune_error)?;
    let info = image_info(&decoder)?;

    check_pixel_limit(&info, options)?;
    // Strict mode does not find a file that ends in the last bytes of the
    // scan data: the decoder fills the missing bits with zeros.
    if !has_eoi(data) {
        return Err(decode_error(
            "the file has no EOI marker after the scan data, so it is incomplete",
        ));
    }
    // For YCbCr and grayscale, a decoder with RGBA output writes the alpha
    // itself. This saves the pass of `add_alpha` over the image. The decoder
    // selects its color conversion when it reads the headers, so make a new
    // decoder and read the headers again. The color space of the decoder is
    // the color space before the correction in `image_info`, so a file that
    // needs the correction keeps the RGB output.
    let direct_rgba = matches!(
        decoder.input_colorspace(),
        Some(ColorSpace::YCbCr | ColorSpace::Luma)
    );
    if direct_rgba {
        decoder = jpeg_decoder_with_output(data, ColorSpace::RGBA);
        decoder.decode_headers().map_err(zune_error)?;
    }
    let mut rgba = crate::raw::alloc_data(info.width, info.height, PixelFormat::Rgba8)?;
    let output_len = decoder
        .output_buffer_size()
        .ok_or_else(|| decode_error("the image is too large"))?;
    rgba.resize(output_len, 0);
    decoder.decode_into(&mut rgba).map_err(zune_error)?;
    if !direct_rgba {
        rgba.resize(output_len / 3 * 4, 0);
        add_alpha(&mut rgba);
    }

    let (width, height, rgba) = match options.orientation {
        Orientation::Apply => apply_orientation(info.orientation, info.width, info.height, rgba),
        Orientation::Ignore => (info.width, info.height, rgba),
    };
    let image = RawImage::new(width, height, PixelFormat::Rgba8, rgba)?;
    Ok(DecodedImage { image, info })
}

/// Returns `true` when `data` has an EOI marker after the start of the first
/// scan. The scan data cannot contain the bytes of the marker, but data after
/// the EOI marker can follow it.
fn has_eoi(data: &[u8]) -> bool {
    let mut headers = Vec::new();
    let mut source = data;
    // A read from a slice does not fail.
    if read_to(&mut source, &mut headers, 2).is_err()
        || read_to_scan(&mut source, &mut headers).is_err()
    {
        return false;
    }
    data.get(headers.len()..)
        .is_some_and(|scan| scan.windows(2).rev().any(|bytes| bytes == [0xff, 0xd9]))
}

/// Converts the RGB samples at the start of `data` to RGBA in place, with an
/// alpha of 255. `data` has the length of the RGBA samples.
fn add_alpha(data: &mut [u8]) {
    // Go from the end, so that each pixel moves to a position that no RGB
    // pixel needs any more.
    for pixel in (0..data.len() / 4).rev() {
        data.copy_within(pixel * 3..pixel * 3 + 3, pixel * 4);
        data[pixel * 4 + 3] = 255;
    }
}

/// The gray or RGB samples of an image, as the input of `jpeg-encoder`.
///
/// `Encoder::encode` compiles a copy of the encoder for each of its input
/// types, with and without AVX2. For gray and RGB samples, the binary gets
/// five copies, and one of them never runs. `Encoder::encode_image` with
/// one input type for both color types gives two copies.
///
/// The conversion from RGB to YCbCr uses `rgb_to_ycbcr` of `jpeg-encoder`,
/// which gives the same values as the AVX2 conversion of `Encoder::encode`.
/// So the output is the same as the output of `Encoder::encode`.
struct Samples<'a> {
    /// One byte for each pixel when `gray` is true, else three.
    data: &'a [u8],
    width: u16,
    height: u16,
    gray: bool,
    level: Level,
}

impl ImageBuffer for Samples<'_> {
    fn get_jpeg_color_type(&self) -> JpegColorType {
        if self.gray {
            JpegColorType::Luma
        } else {
            JpegColorType::Ycbcr
        }
    }

    fn width(&self) -> u16 {
        self.width
    }

    fn height(&self) -> u16 {
        self.height
    }

    fn fill_buffers(&self, y: u16, buffers: &mut [Vec<u8>; 4]) {
        let width = usize::from(self.width);
        let y = usize::from(y);
        if self.gray {
            buffers[0].extend_from_slice(&self.data[y * width..(y + 1) * width]);
            return;
        }
        let line = &self.data[y * width * 3..(y + 1) * width * 3];
        let [y_buffer, cb_buffer, cr_buffer, _] = buffers;
        let y_out = extend(y_buffer, width);
        let cb_out = extend(cb_buffer, width);
        let cr_out = extend(cr_buffer, width);
        dispatch!(self.level, simd => rgb_to_ycbcr_row(simd, line, y_out, cb_out, cr_out));
    }
}

/// Adds `len` zeros to `buffer` and returns them.
#[inline(never)]
fn extend(buffer: &mut Vec<u8>, len: usize) -> &mut [u8] {
    let start = buffer.len();
    buffer.resize(start + len, 0);
    &mut buffer[start..]
}

/// Converts a row of RGB samples to YCbCr. `dispatch!` compiles the loop
/// for each SIMD level of the CPU, and the compiler vectorizes it.
/// `rgb_to_ycbcr` uses integer operations, so each level gives the same
/// result.
#[inline(always)]
fn rgb_to_ycbcr_row<S: Simd>(_simd: S, rgb: &[u8], y: &mut [u8], cb: &mut [u8], cr: &mut [u8]) {
    for (((pixel, y), cb), cr) in rgb.as_chunks::<3>().0.iter().zip(y).zip(cb).zip(cr) {
        (*y, *cb, *cr) = rgb_to_ycbcr(pixel[0], pixel[1], pixel[2]);
    }
}

/// Encodes a raw image as a JPEG file.
pub(crate) fn encode(
    image: RawImageRef<'_>,
    options: &JpegEncodeOptions,
) -> Result<Vec<u8>, ImageError> {
    let PixelFormat::Rgba8 = image.pixel_format();
    if !(1..=100).contains(&options.quality) {
        return Err(ImageError::invalid_argument(format!(
            "quality must be an integer from 1 to 100, not {}",
            options.quality
        )));
    }
    let (Ok(width), Ok(height)) = (u16::try_from(image.width()), u16::try_from(image.height()))
    else {
        return Err(encode_error(format!(
            "the image is {}, but JPEG supports at most 65535x65535 pixels",
            image.dimensions()
        )));
    };
    let background = options.background.unwrap_or(WHITE);
    let gray = options.color_type == JpegEncodeColorType::Gray;
    let samples = flatten(image.data(), background, gray);
    let samples = Samples {
        data: &samples,
        width,
        height,
        gray,
        level: Level::new(),
    };

    let mut out = Vec::new();
    let mut encoder = Encoder::new(&mut out, options.quality);
    encoder.set_progressive(options.progressive);
    // Keep the standard Huffman tables. With optimized tables, the encoder
    // writes a baseline file with one scan for each component, and
    // `zune-jpeg` 0.5.15 decodes such a file with 4:2:0 subsampling
    // incorrectly.
    encoder.set_sampling_factor(options.chroma_subsampling.sampling_factor());
    // Average each block as libjpeg does. The default uses one pixel of the
    // block.
    encoder.set_chroma_subsampling_method(ChromaSubsamplingMethod::Average);
    encoder
        .encode_image(samples)
        .map_err(|error| encode_error(error.to_string()))?;
    Ok(out)
}

impl ImageInfo {
    /// The JPEG fields, when the file is a JPEG file.
    pub fn jpeg(&self) -> Option<&JpegDetails> {
        match &self.details {
            FormatDetails::Jpeg(details) => Some(details),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
