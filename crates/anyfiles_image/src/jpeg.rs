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
mod tests {
    use anyfiles::source::CountingSource;

    use super::*;
    use crate::codec::{
        EncodeOptions, ReadInfoOptions, decode as decode_any, encode as encode_any,
        read_info_source,
    };
    use crate::error::Dimensions;
    use jpeg_encoder::ColorType;

    /// An opaque image with smooth gradients, which JPEG keeps well.
    fn gradient(width: u32, height: u32) -> RawImage {
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                data.extend_from_slice(&[
                    (x * 255 / width) as u8,
                    (y * 255 / height) as u8,
                    128,
                    255,
                ]);
            }
        }
        RawImage::new(width, height, PixelFormat::Rgba8, data).unwrap()
    }

    fn encode_jpeg(image: &RawImage, options: JpegEncodeOptions) -> Vec<u8> {
        encode_any(image.as_ref(), &EncodeOptions::Jpeg(options)).unwrap()
    }

    fn decode_jpeg(data: &[u8]) -> DecodedImage {
        decode_any(data, &DecodeOptions::default()).unwrap()
    }

    /// The largest difference of a sample of two images.
    fn max_difference(a: &RawImage, b: &RawImage) -> u8 {
        assert_eq!(a.dimensions(), b.dimensions());
        a.data()
            .iter()
            .zip(b.data())
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap()
    }

    /// Inserts a segment after the SOI marker.
    fn with_segment(jpeg: &[u8], marker: u8, payload: &[u8]) -> Vec<u8> {
        let mut data = jpeg[..2].to_vec();
        data.extend_from_slice(&[0xff, marker]);
        data.extend_from_slice(&(payload.len() as u16 + 2).to_be_bytes());
        data.extend_from_slice(payload);
        data.extend_from_slice(&jpeg[2..]);
        data
    }

    #[test]
    fn round_trips_rgb() {
        let image = gradient(37, 21);
        for chroma_subsampling in JpegChromaSubsampling::ALL {
            for progressive in [false, true] {
                let options = JpegEncodeOptions {
                    quality: 95,
                    progressive,
                    chroma_subsampling: *chroma_subsampling,
                    ..JpegEncodeOptions::default()
                };
                let decoded = decode_jpeg(&encode_jpeg(&image, options));
                let difference = max_difference(&decoded.image, &image);
                assert!(
                    difference <= 8,
                    "{chroma_subsampling:?} {progressive}: {difference}"
                );
                assert_eq!(decoded.info.format, ImageFormat::Jpeg);
                assert!(!decoded.info.has_alpha);
                assert_eq!(decoded.info.frame_count, 1);
                assert_eq!(
                    decoded.info.jpeg(),
                    Some(&JpegDetails {
                        progressive,
                        color_space: JpegColorSpace::YCbCr,
                    })
                );
                assert_eq!(decoded.info.png(), None);
            }
        }
    }

    #[test]
    fn encodes_every_quality() {
        let image = gradient(16, 16);
        let mut sizes = Vec::new();
        for quality in [1, 50, 100] {
            let options = JpegEncodeOptions {
                quality,
                ..JpegEncodeOptions::default()
            };
            let data = encode_jpeg(&image, options);
            let decoded = decode_jpeg(&data);
            assert_eq!(decoded.image.dimensions(), image.dimensions());
            sizes.push(data.len());
        }
        assert!(sizes.is_sorted(), "{sizes:?}");
    }

    #[test]
    fn encodes_gray() {
        let image = gradient(9, 5);
        let options = JpegEncodeOptions {
            color_type: JpegEncodeColorType::Gray,
            quality: 100,
            ..JpegEncodeOptions::default()
        };
        let decoded = decode_jpeg(&encode_jpeg(&image, options));
        assert_eq!(
            decoded.info.jpeg().unwrap().color_space,
            JpegColorSpace::Gray
        );
        for (pixel, source) in decoded
            .image
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(image.data().as_chunks::<4>().0)
        {
            assert_eq!(pixel[0], pixel[1]);
            assert_eq!(pixel[1], pixel[2]);
            assert_eq!(pixel[3], 255);
            let expected = crate::color::gray(source[0], source[1], source[2]);
            assert!(pixel[0].abs_diff(expected) <= 2, "{pixel:?} {expected}");
        }
    }

    #[test]
    fn flattens_alpha_like_the_png_encoder() {
        let image = RawImage::new(1, 1, PixelFormat::Rgba8, vec![200, 100, 0, 128]).unwrap();
        let options = JpegEncodeOptions {
            quality: 100,
            chroma_subsampling: JpegChromaSubsampling::Ratio444,
            background: Some([0, 0, 255]),
            ..JpegEncodeOptions::default()
        };
        let decoded = decode_jpeg(&encode_jpeg(&image, options));
        // round((1 - 128/255) * bg + 128/255 * c) is [100, 50, 127].
        for (actual, expected) in decoded.image.data().iter().zip([100, 50, 127, 255]) {
            assert!(actual.abs_diff(expected) <= 2, "{:?}", decoded.image.data());
        }
    }

    #[test]
    fn rejects_bad_options_and_sizes() {
        let image = gradient(2, 2);
        for quality in [0, 101] {
            let options = JpegEncodeOptions {
                quality,
                ..JpegEncodeOptions::default()
            };
            let error = encode_any(image.as_ref(), &EncodeOptions::Jpeg(options)).unwrap_err();
            assert_eq!(error.code(), "ERR_INVALID_ARG_VALUE", "{error}");
        }

        let wide = RawImage::new(70_000, 1, PixelFormat::Rgba8, vec![0; 280_000]).unwrap();
        let error = encode_any(
            wide.as_ref(),
            &EncodeOptions::Jpeg(JpegEncodeOptions::default()),
        )
        .unwrap_err();
        assert_eq!(error.code(), "ERR_IMAGE_ENCODE", "{error}");
    }

    /// Encodes `image` as [`encode`] does, but with `Encoder::encode` of
    /// `jpeg-encoder` and its own input types.
    fn encode_with_jpeg_encoder(image: &RawImage, options: &JpegEncodeOptions) -> Vec<u8> {
        let gray = options.color_type == JpegEncodeColorType::Gray;
        let samples = flatten(image.data(), options.background.unwrap_or(WHITE), gray);
        let color_type = if gray {
            ColorType::Luma
        } else {
            ColorType::Rgb
        };
        let mut data = Vec::new();
        let mut encoder = Encoder::new(&mut data, options.quality);
        encoder.set_progressive(options.progressive);
        encoder.set_sampling_factor(options.chroma_subsampling.sampling_factor());
        encoder.set_chroma_subsampling_method(ChromaSubsamplingMethod::Average);
        let width = u16::try_from(image.width()).unwrap();
        let height = u16::try_from(image.height()).unwrap();
        encoder.encode(&samples, width, height, color_type).unwrap();
        data
    }

    #[test]
    fn matches_the_input_types_of_jpeg_encoder() {
        // Widths and heights below, at, and above the multiples of 8 and
        // 16 of the blocks and of the conversion chunks.
        let sizes = [
            (1, 1),
            (7, 5),
            (8, 8),
            (16, 16),
            (17, 9),
            (33, 31),
            (48, 2),
            (70, 23),
        ];
        let mut state = 0x1234_5678_u32;
        for (width, height) in sizes {
            let data = (0..width * height * 4)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    state as u8
                })
                .collect();
            let image = RawImage::new(width, height, PixelFormat::Rgba8, data).unwrap();
            for &color_type in JpegEncodeColorType::ALL {
                for &chroma_subsampling in JpegChromaSubsampling::ALL {
                    for progressive in [false, true] {
                        for quality in [1, 75, 100] {
                            let options = JpegEncodeOptions {
                                quality,
                                progressive,
                                chroma_subsampling,
                                color_type,
                                background: Some([10, 200, 90]),
                            };
                            assert!(
                                encode_jpeg(&image, options.clone())
                                    == encode_with_jpeg_encoder(&image, &options),
                                "{width}x{height} {options:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// Encodes 8x8 samples of `color_type` with `jpeg-encoder`, which can
    /// write the color spaces that [`encode`] does not.
    fn encode_samples(samples: &[u8], color_type: ColorType) -> Vec<u8> {
        let mut data = Vec::new();
        let mut encoder = Encoder::new(&mut data, 100);
        encoder.set_sampling_factor(SamplingFactor::R_4_4_4);
        encoder.encode(samples, 8, 8, color_type).unwrap();
        data
    }

    #[test]
    fn decodes_every_color_space() {
        // Red and white pixels in turn, so that a wrong pixel size or row
        // length moves the colors.
        let red = [255, 0, 0];
        let white = [255, 255, 255];
        let expected = |index: usize| if index.is_multiple_of(2) { red } else { white };
        let cmyk = [[0u8, 255, 255, 0], [0, 0, 0, 0]].repeat(32).concat();
        let rgb = [red, white].repeat(32).concat();
        // An Adobe segment with transform 0 makes the decoder use the three
        // samples as RGB.
        let adobe_rgb = with_segment(
            &encode_samples(&rgb, ColorType::Ycbcr),
            0xee,
            b"Adobe\0\x64\0\0\0\0\0",
        );
        let files = [
            ("cmyk", encode_samples(&cmyk, ColorType::Cmyk)),
            ("ycck", encode_samples(&cmyk, ColorType::CmykAsYcck)),
            ("rgb", adobe_rgb),
        ];
        for (name, data) in files {
            let decoded = decode_jpeg(&data);
            let color_space = decoded.info.jpeg().unwrap().color_space;
            assert_eq!(color_space.as_str(), name);
            assert_eq!(read_info(&data).unwrap(), decoded.info, "{name}");
            let pixels = decoded.image.data().as_chunks::<4>().0;
            assert_eq!(pixels.len(), 64, "{name}");
            for (index, pixel) in pixels.iter().enumerate() {
                let close = pixel[..3]
                    .iter()
                    .zip(expected(index))
                    .all(|(actual, expected)| actual.abs_diff(expected) <= 8);
                assert!(close && pixel[3] == 255, "{name} {index}: {pixel:?}");
            }
        }
    }

    /// Checks that the RGBA output of the decoder for YCbCr and grayscale
    /// files has the samples of its RGB output.
    #[test]
    fn decodes_rgba_as_rgb() {
        let mut files = Vec::new();
        for (width, height) in [(1, 1), (7, 5), (17, 9), (33, 31), (64, 48)] {
            let image = gradient(width, height);
            for &chroma_subsampling in JpegChromaSubsampling::ALL {
                for progressive in [false, true] {
                    for color_type in [JpegEncodeColorType::Rgb, JpegEncodeColorType::Gray] {
                        let options = JpegEncodeOptions {
                            quality: 90,
                            progressive,
                            chroma_subsampling,
                            color_type,
                            ..JpegEncodeOptions::default()
                        };
                        files.push(encode_jpeg(&image, options));
                    }
                }
            }
        }
        for data in files {
            let mut decoder = jpeg_decoder(&data);
            decoder.decode_headers().unwrap();
            let mut expected = vec![0; decoder.output_buffer_size().unwrap() / 3 * 4];
            decoder.decode_into(&mut expected).unwrap();
            add_alpha(&mut expected);
            assert_eq!(decode_jpeg(&data).image.data(), expected);
        }
    }

    #[test]
    fn applies_exif_orientation() {
        let image = RawImage::new(
            2,
            1,
            PixelFormat::Rgba8,
            vec![0, 0, 0, 255, 255, 255, 255, 255],
        )
        .unwrap();
        let options = JpegEncodeOptions {
            quality: 100,
            chroma_subsampling: JpegChromaSubsampling::Ratio444,
            ..JpegEncodeOptions::default()
        };
        let jpeg = encode_jpeg(&image, options);
        let exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let data = with_segment(&jpeg, 0xe1, exif);

        let decoded = decode_jpeg(&data);
        assert_eq!(decoded.info.orientation, 6);
        assert_eq!(
            decoded.image.dimensions(),
            Dimensions {
                width: 1,
                height: 2
            }
        );
        // Orientation 6 rotates clockwise, so the left pixel goes to the top.
        let samples = decoded.image.data();
        assert!(samples[0] < 30 && samples[4] > 225, "{samples:?}");

        let options = DecodeOptions {
            orientation: Orientation::Ignore,
            ..DecodeOptions::default()
        };
        let decoded = decode_any(&data, &options).unwrap();
        assert_eq!(
            decoded.image.dimensions(),
            Dimensions {
                width: 2,
                height: 1
            }
        );
    }

    #[test]
    fn finds_an_icc_profile() {
        let jpeg = encode_jpeg(&gradient(8, 8), JpegEncodeOptions::default());
        assert!(!read_info(&jpeg).unwrap().has_icc_profile);
        let data = with_segment(&jpeg, 0xe2, b"ICC_PROFILE\0\x01\x01profile");
        assert!(read_info(&data).unwrap().has_icc_profile);
    }

    #[test]
    fn source_decode_stops_after_an_unsupported_jpeg_header() {
        let mut jpeg = encode_jpeg(&gradient(300, 200), JpegEncodeOptions::default());
        let options = DecodeOptions::default();
        let actual = crate::codec::decode_source(&mut jpeg.as_slice(), &options).unwrap();
        assert_eq!(actual, decode_any(&jpeg, &options));

        let sof = jpeg
            .windows(2)
            .position(|bytes| bytes == [0xff, 0xc0])
            .unwrap();
        jpeg[sof + 1] = 0xc3;
        let expected = decode_any(&jpeg, &options).unwrap_err();
        let mut source = CountingSource::new(jpeg.as_slice());
        let actual = crate::codec::decode_source(&mut source, &options).unwrap();
        assert_eq!(actual, Err(expected));
        assert!(source.end() < jpeg.len() as u64);
    }

    #[test]
    fn reads_info_from_the_headers_only() {
        let jpeg = encode_jpeg(&gradient(300, 200), JpegEncodeOptions::default());
        let sos = jpeg
            .windows(2)
            .position(|bytes| bytes == [0xff, 0xda])
            .unwrap();
        let sos_end = sos + 2 + usize::from(u16::from_be_bytes([jpeg[sos + 2], jpeg[sos + 3]]));
        let info = read_info(&jpeg[..sos_end]).unwrap();
        assert_eq!((info.width, info.height), (300, 200));

        let mut source = CountingSource::new(jpeg.as_slice());
        let actual = read_info_source(&mut source, &ReadInfoOptions::default()).unwrap();
        assert_eq!(actual, Ok(info));
        assert_eq!(source.end(), sos_end as u64);

        // A format that the options exclude needs only the leading bytes.
        let mut source = CountingSource::new(jpeg.as_slice());
        let options = ReadInfoOptions {
            formats: Some(vec![ImageFormat::Png]),
        };
        let result = read_info_source(&mut source, &options).unwrap();
        assert!(
            matches!(result, Err(ImageError::UnsupportedFormat { .. })),
            "{result:?}"
        );
        assert!(source.end() < sos_end as u64, "{}", source.end());
    }

    /// Runs [`read_info_source`] on `data`, checks that the result is the
    /// result of [`read_info`], and returns the number of bytes it read.
    fn source_read_len(data: &[u8]) -> u64 {
        let mut source = CountingSource::new(data);
        let actual = read_info_source(&mut source, &ReadInfoOptions::default()).unwrap();
        assert_eq!(
            actual,
            crate::codec::read_info(data, &ReadInfoOptions::default())
        );
        source.end()
    }

    #[test]
    fn read_to_scan_handles_unusual_bytes_between_segments() {
        let jpeg = encode_jpeg(&gradient(8, 8), JpegEncodeOptions::default());
        let sos = jpeg
            .windows(2)
            .position(|bytes| bytes == [0xff, 0xda])
            .unwrap();
        let sos_end = sos + 2 + usize::from(u16::from_be_bytes([jpeg[sos + 2], jpeg[sos + 3]]));
        let with = |at: usize, bytes: &[u8]| {
            let mut data = jpeg[..at].to_vec();
            data.extend_from_slice(bytes);
            data.extend_from_slice(&jpeg[at..]);
            data
        };

        // Fill bytes before a marker are valid, so the reads still stop at
        // the end of the SOS header.
        assert_eq!(
            source_read_len(&with(sos, b"\xff\xff\xff\xff")),
            sos_end as u64 + 4
        );
        assert_eq!(source_read_len(&with(2, b"\xff\xff")), sos_end as u64 + 2);

        // Other bytes between segments, and a segment length of 0 or 1. The
        // decoder rejects them with the same error as for the whole input.
        let stray = with(sos, b"ab");
        assert_eq!(source_read_len(&stray), stray.len() as u64);
        for length in [0u8, 1] {
            let mut data = jpeg.clone();
            data[sos + 2..sos + 4].copy_from_slice(&[0, length]);
            assert_eq!(source_read_len(&data), data.len() as u64);
        }

        // EOI before a scan.
        source_read_len(b"\xff\xd8\xff\xd9rest");
    }

    #[test]
    fn reports_decode_errors() {
        let jpeg = encode_jpeg(&gradient(9, 4), JpegEncodeOptions::default());
        for data in [&jpeg[..20], b"\xff\xd8\xff\xc0\0\x02garbage".as_slice()] {
            let result = decode_any(data, &DecodeOptions::default());
            assert!(
                matches!(result, Err(ImageError::Decode { .. })),
                "{result:?}"
            );
        }
    }

    #[test]
    fn rejects_truncated_files() {
        for progressive in [false, true] {
            let options = JpegEncodeOptions {
                progressive,
                ..JpegEncodeOptions::default()
            };
            let jpeg = encode_jpeg(&gradient(64, 64), options);
            let sos = jpeg
                .windows(2)
                .position(|bytes| bytes == [0xff, 0xda])
                .unwrap();
            let sos_end = sos + 2 + usize::from(u16::from_be_bytes([jpeg[sos + 2], jpeg[sos + 3]]));
            for data in [
                &jpeg[..sos_end],
                &jpeg[..jpeg.len() / 2],
                &jpeg[..jpeg.len() - 8],
                &jpeg[..jpeg.len() - 2],
            ] {
                let result = decode_any(data, &DecodeOptions::default());
                assert!(
                    matches!(result, Err(ImageError::Decode { .. })),
                    "{progressive} {}: {result:?}",
                    data.len()
                );
            }
        }
    }

    #[test]
    fn accepts_data_after_the_eoi_marker() {
        let jpeg = encode_jpeg(&gradient(16, 16), JpegEncodeOptions::default());
        let mut data = jpeg.clone();
        data.extend_from_slice(b"trailer");
        assert_eq!(decode_jpeg(&data).image, decode_jpeg(&jpeg).image);
    }

    #[test]
    fn enforces_the_pixel_limit() {
        let data = encode_jpeg(&gradient(9, 4), JpegEncodeOptions::default());
        let options = DecodeOptions {
            max_pixels: 35,
            ..DecodeOptions::default()
        };
        assert!(matches!(
            decode_any(&data, &options),
            Err(ImageError::Limit { max_pixels: 35, .. })
        ));
    }
}
