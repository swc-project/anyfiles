//! PNG: options, metadata, and the codec.
//!
//! The decoder converts pixels to RGBA8 with the rules of `PNG.sync.read` of
//! the npm package pngjs, so that the two give byte-identical pixels.

mod filter;

use std::borrow::Cow;
use std::io::{self, Cursor};

use crate::simd::dispatch;
use ::png::{BitDepth, ColorType, Transformations};
use anyfiles::source::{ByteSource, MAX_PREFIX_LEN, read_to};
use fearless_simd::{Level, Simd};

use self::filter::{FilterMode, RowFilter, filter_image};

use crate::ImageFormat;
use crate::codec::{DecodeOptions, DecodedImage, FormatDetails, ImageInfo, Orientation};
use crate::color::{WHITE, flatten, gray};
use crate::error::ImageError;
use crate::orientation::{apply_orientation, parse_exif_orientation};
use crate::palette::IndexedImage;
use crate::raw::{PixelFormat, RawImage, RawImageRef};

/// The color type of a PNG file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PngColorType {
    /// Grayscale.
    Gray,
    /// Grayscale with alpha.
    GrayAlpha,
    /// Truecolor.
    Rgb,
    /// Truecolor with alpha.
    Rgba,
    /// Indexed color with a palette.
    Indexed,
}

impl PngColorType {
    /// Returns the stable identifier of the color type, for example
    /// `"gray-alpha"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gray => "gray",
            Self::GrayAlpha => "gray-alpha",
            Self::Rgb => "rgb",
            Self::Rgba => "rgba",
            Self::Indexed => "indexed",
        }
    }

    const fn from_png(color_type: ColorType) -> Self {
        match color_type {
            ColorType::Grayscale => Self::Gray,
            ColorType::GrayscaleAlpha => Self::GrayAlpha,
            ColorType::Rgb => Self::Rgb,
            ColorType::Rgba => Self::Rgba,
            ColorType::Indexed => Self::Indexed,
        }
    }
}

/// The fields of [`ImageInfo`] that only PNG files have.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct PngDetails {
    /// The bit depth of each sample: 1, 2, 4, 8, or 16.
    pub bit_depth: u8,
    /// The color type of the file.
    pub color_type: PngColorType,
    /// The file uses Adam7 interlacing.
    pub interlaced: bool,
    /// The value of the `gAMA` chunk, or `None` when the file has no `gAMA`
    /// chunk.
    pub gamma: Option<f64>,
}

/// Decode options for PNG files.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PngDecodeOptions {
    /// Verify the CRC of each chunk. Default: `true`.
    pub check_crc: bool,
}

impl Default for PngDecodeOptions {
    fn default() -> Self {
        Self { check_crc: true }
    }
}

/// The color type of an encoded PNG file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PngEncodeColorType {
    /// Truecolor with alpha. Keeps every pixel.
    Rgba,
    /// Truecolor. Blends each pixel with the background.
    Rgb,
    /// Grayscale. Blends each pixel with the background, then uses
    /// `trunc((r + g + b) / 3)`.
    Gray,
    /// Grayscale with alpha. Uses `trunc((r + g + b) / 3)`.
    GrayAlpha,
    /// The first of gray, indexed, gray with alpha, RGB, and RGBA that keeps
    /// every pixel. The file is not always smaller than with RGBA.
    Auto,
    /// Indexed color: a `PLTE` chunk, and a `tRNS` chunk when a palette color
    /// has an alpha below 255. The `tRNS` chunk ends at the last palette
    /// color with an alpha below 255. Each pixel has 1, 2, 4, or 8 bits, by
    /// the palette size (2, 4, 16, or 256 colors at most). An indexed image
    /// keeps its palette in its order. For a raw image, the palette has the
    /// colors in the order of their first pixel, and an image with more than
    /// 256 colors fails with [`ImageError::Encode`].
    Indexed,
}

impl PngEncodeColorType {
    /// Every value.
    pub const ALL: &'static [Self] = &[
        Self::Rgba,
        Self::Rgb,
        Self::Gray,
        Self::GrayAlpha,
        Self::Auto,
        Self::Indexed,
    ];

    /// Returns the stable identifier of the value, for example `"rgba"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rgba => "rgba",
            Self::Rgb => "rgb",
            Self::Gray => "gray",
            Self::GrayAlpha => "gray-alpha",
            Self::Auto => "auto",
            Self::Indexed => "indexed",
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

/// The compression level of an encoded PNG file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PngCompression {
    /// No compression, and no filter by default.
    None,
    /// zlib level 1, and the `Up` filter by default.
    Fastest,
    /// zlib level 3.
    Fast,
    /// zlib level 6.
    #[default]
    Balanced,
    /// zlib level 9.
    High,
}

impl PngCompression {
    /// Every value.
    pub const ALL: &'static [Self] = &[
        Self::None,
        Self::Fastest,
        Self::Fast,
        Self::Balanced,
        Self::High,
    ];

    /// Returns the stable identifier of the value, for example `"balanced"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Fastest => "fastest",
            Self::Fast => "fast",
            Self::Balanced => "balanced",
            Self::High => "high",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }

    /// The zlib compression level.
    const fn zlib_level(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Fastest => 1,
            Self::Fast => 3,
            Self::Balanced => 6,
            Self::High => 9,
        }
    }

    /// The filter mode when the options do not select a filter.
    const fn default_filter(self) -> FilterMode {
        match self {
            // Filters do not make stored data smaller.
            Self::None => FilterMode::Fixed(RowFilter::None),
            Self::Fastest => FilterMode::Fixed(RowFilter::Up),
            Self::Fast | Self::Balanced | Self::High => FilterMode::Adaptive,
        }
    }
}

/// The scanline filter of an encoded PNG file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PngFilter {
    /// Select a filter for each row.
    Adaptive,
    /// No filter.
    None,
    /// The `Sub` filter.
    Sub,
    /// The `Up` filter.
    Up,
    /// The `Average` filter.
    Average,
    /// The `Paeth` filter.
    Paeth,
}

impl PngFilter {
    /// Every value.
    pub const ALL: &'static [Self] = &[
        Self::Adaptive,
        Self::None,
        Self::Sub,
        Self::Up,
        Self::Average,
        Self::Paeth,
    ];

    /// Returns the stable identifier of the value, for example `"paeth"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Adaptive => "adaptive",
            Self::None => "none",
            Self::Sub => "sub",
            Self::Up => "up",
            Self::Average => "average",
            Self::Paeth => "paeth",
        }
    }

    /// Returns the value with the identifier `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|value| value.as_str() == name)
    }

    const fn mode(self) -> FilterMode {
        match self {
            Self::Adaptive => FilterMode::Adaptive,
            Self::None => FilterMode::Fixed(RowFilter::None),
            Self::Sub => FilterMode::Fixed(RowFilter::Sub),
            Self::Up => FilterMode::Fixed(RowFilter::Up),
            Self::Average => FilterMode::Fixed(RowFilter::Average),
            Self::Paeth => FilterMode::Fixed(RowFilter::Paeth),
        }
    }
}

/// Encode options for PNG files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PngEncodeOptions {
    /// The color type of the file. `None` (the default) selects
    /// [`PngEncodeColorType::Indexed`] for an [`IndexedImage`] and
    /// [`PngEncodeColorType::Rgba`] for a raw image.
    pub color_type: Option<PngEncodeColorType>,
    /// The compression level. Default: `Balanced`.
    pub compression: PngCompression,
    /// The scanline filter. `None` selects the filter that suits the
    /// compression level.
    pub filter: Option<PngFilter>,
    /// The background color for a color type without alpha. Default: white.
    pub background: Option<[u8; 3]>,
}

/// The `png` crate writes a chunk type in its debug form, for example
/// `ChunkType { type: IDAT, critical: true, ... }`. Keeps only the name.
fn without_chunk_type_debug(message: &str) -> String {
    const START: &str = "ChunkType { type: ";
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(start) = rest.find(START) {
        out.push_str(&rest[..start]);
        let after = &rest[start + START.len()..];
        // The name can hold escapes such as `\u{1}`, so look for the fields
        // that follow it.
        let name_end = after.find(", critical: ").unwrap_or(after.len());
        out.push_str(&after[..name_end]);
        let fields = &after[name_end..];
        let end = fields
            .find("safecopy: ")
            .and_then(|field| fields[field..].find('}').map(|end| field + end + 1))
            .or_else(|| fields.find('}').map(|end| end + 1));
        rest = end.map_or("", |end| &fields[end..]);
    }
    out.push_str(rest);
    out
}

fn decode_error(error: ::png::DecodingError) -> ImageError {
    let message = match error {
        ::png::DecodingError::IoError(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
            "unexpected end of file".to_owned()
        }
        error => without_chunk_type_debug(&error.to_string()),
    };
    ImageError::Decode {
        format: ImageFormat::Png,
        message,
    }
}

fn encode_error(message: String) -> ImageError {
    ImageError::Encode {
        format: ImageFormat::Png,
        message,
    }
}

/// Tells if the file has an `iCCP` chunk before the image data. The decoder
/// skips the chunk, because a small chunk can expand to a large profile.
fn has_iccp_chunk(data: &[u8]) -> bool {
    let mut offset = 8;
    while let Some(header) = data.get(offset..offset + 8) {
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        match &header[4..8] {
            b"iCCP" => return true,
            b"IDAT" | b"IEND" => return false,
            _ => {}
        }
        offset = offset.saturating_add(length).saturating_add(12);
    }
    false
}

fn image_info(info: &::png::Info<'_>, data: &[u8]) -> ImageInfo {
    let has_alpha =
        info.color_type.samples() == 2 || info.color_type.samples() == 4 || info.trns.is_some();
    ImageInfo {
        format: ImageFormat::Png,
        width: info.width,
        height: info.height,
        has_alpha,
        frame_count: info
            .animation_control
            .map_or(1, |control| control.num_frames.max(1)),
        orientation: info
            .exif_metadata
            .as_deref()
            .and_then(parse_exif_orientation)
            .unwrap_or(1),
        has_icc_profile: has_iccp_chunk(data),
        details: FormatDetails::Png(PngDetails {
            bit_depth: info.bit_depth as u8,
            color_type: PngColorType::from_png(info.color_type),
            interlaced: info.interlaced,
            gamma: info
                .gama_chunk
                .map(|gamma| f64::from(gamma.into_scaled()) / 100_000.0),
        }),
    }
}

fn png_decoder(data: &[u8], check_crc: bool) -> ::png::Decoder<Cursor<&[u8]>> {
    let mut options = ::png::DecodeOptions::default();
    options.set_ignore_crc(!check_crc);
    options.set_ignore_text_chunk(true);
    options.set_ignore_iccp_chunk(true);
    ::png::Decoder::new_with_options(Cursor::new(data), options)
}

/// Runs a function of the `png` crate and reports a panic as a decode
/// error, so that a bug in the decoder does not abort the process.
fn catch_decoder_panic<T>(
    run: impl FnOnce() -> Result<T, ImageError> + std::panic::UnwindSafe,
) -> Result<T, ImageError> {
    std::panic::catch_unwind(run).unwrap_or_else(|_| {
        Err(ImageError::Decode {
            format: ImageFormat::Png,
            message: "the PNG decoder failed on this file".to_owned(),
        })
    })
}

/// Rejects a `PLTE` chunk that the `png` crate accepts but cannot expand.
fn check_palette(info: &::png::Info<'_>) -> Result<(), ImageError> {
    if let Some(palette) = &info.palette
        && (palette.is_empty() || palette.len() % 3 != 0 || palette.len() > 256 * 3)
    {
        return Err(ImageError::Decode {
            format: ImageFormat::Png,
            message: format!(
                "the PLTE chunk has {} bytes, but it must have 3 to 768 bytes, a multiple of 3",
                palette.len()
            ),
        });
    }
    Ok(())
}

/// Extends `data`, the leading bytes of `source`, to the end of the header of
/// the first `IDAT` or `IEND` chunk, or to the end of the input. These are the
/// bytes that [`read_info`] parses.
///
/// `data` does not grow past [`MAX_PREFIX_LEN`] (16 MiB). The length of a
/// chunk comes from the input, so the limit stops a large or bad length from
/// filling the memory. When the next chunk header is after the limit, `data`
/// ends before that header, and [`read_info`] gives a decode error.
pub(crate) fn read_to_image_data<S: ByteSource + ?Sized>(
    source: &mut S,
    data: &mut Vec<u8>,
) -> io::Result<()> {
    // The chunks start after the 8-byte signature.
    let mut offset = 8usize;
    loop {
        // The length and the type of the chunk.
        let header_end = offset.saturating_add(8);
        if header_end > MAX_PREFIX_LEN || !read_to(source, data, header_end)? {
            return Ok(());
        }
        let header = &data[offset..offset + 8];
        let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let chunk_type = &header[4..];
        // The decoder stops at an invalid chunk type, so the bytes after it
        // are not needed.
        if matches!(chunk_type, b"IDAT" | b"IEND")
            || !chunk_type.iter().all(u8::is_ascii_alphabetic)
        {
            return Ok(());
        }
        // The data and the CRC of the chunk.
        offset = offset.saturating_add(length).saturating_add(12);
    }
}

/// Parses the chunks before the first `IDAT` chunk.
pub(crate) fn read_info(data: &[u8]) -> Result<ImageInfo, ImageError> {
    read_header(data, true)
}

pub(crate) fn read_header(data: &[u8], check_crc: bool) -> Result<ImageInfo, ImageError> {
    catch_decoder_panic(|| {
        let mut decoder = png_decoder(data, check_crc);
        decoder.set_transformations(Transformations::EXPAND);
        let reader = decoder.read_info().map_err(decode_error)?;
        check_palette(reader.info())?;
        Ok(image_info(reader.info(), data))
    })
}

/// Scales a 16-bit sample to 8 bits as pngjs does:
/// `floor(v * 255 / 65535 + 0.5)`, which equals `(v * 255 + 32895) >> 16`
/// for every `u16` value.
#[inline(always)]
const fn scale_16(high: u8, low: u8) -> u8 {
    let value = ((high as u32) << 8) | (low as u32);
    ((value * 255 + 32895) >> 16) as u8
}

/// Converts the output of the `png` crate with the `EXPAND` transformation to
/// RGBA8.
fn to_rgba8(
    mut data: Vec<u8>,
    color_type: ColorType,
    bit_depth: BitDepth,
    pixels: usize,
) -> Result<Vec<u8>, ImageError> {
    let samples = color_type.samples();
    if color_type == ColorType::Rgba && bit_depth == BitDepth::Eight {
        return Ok(data);
    }
    let bytes_per_sample = match bit_depth {
        BitDepth::Eight => 1,
        BitDepth::Sixteen => 2,
        _ => {
            return Err(ImageError::Decode {
                format: ImageFormat::Png,
                message: format!("unexpected decoder output: {} bits", bit_depth as u8),
            });
        }
    };
    let pixel_bytes = samples * bytes_per_sample;
    if data.len() / pixel_bytes != pixels {
        return Err(ImageError::Decode {
            format: ImageFormat::Png,
            message: "the decoder returned a wrong number of pixels".to_owned(),
        });
    }
    if bit_depth == BitDepth::Sixteen {
        let count = pixels * samples;
        scale_16_in_place(&mut data[..count * 2]);
        data.truncate(count);
        if color_type == ColorType::Rgba {
            return Ok(data);
        }
    }
    let src = &data[..pixels * samples];
    let mut out = vec![0u8; pixels * 4];
    dispatch!(Level::new(), simd => to_rgba8_with(simd, src, samples, &mut out));
    Ok(out)
}

/// Scales big-endian 16-bit samples in `data` to 8-bit samples in the first
/// half of `data`, using a stack buffer so the compiler vectorizes each chunk.
fn scale_16_in_place(data: &mut [u8]) {
    const CHUNK: usize = 256;
    let count = data.len() / 2;
    let mut offset = 0;
    while offset < count {
        let len = (count - offset).min(CHUNK);
        let mut buf = [0u8; CHUNK];
        for (dst, &[hi, lo]) in buf[..len]
            .iter_mut()
            .zip(data[offset * 2..(offset + len) * 2].as_chunks::<2>().0)
        {
            *dst = scale_16(hi, lo);
        }
        data[offset..offset + len].copy_from_slice(&buf[..len]);
        offset += len;
    }
}

/// The 8-bit conversion loops of [`to_rgba8`]. `dispatch!` compiles them for
/// each SIMD level of the CPU. All operations are on integers, so each level
/// gives the same bytes.
#[inline(always)]
fn to_rgba8_with<S: Simd>(_simd: S, src: &[u8], samples: usize, out: &mut [u8]) {
    let out_pixels = out.as_chunks_mut::<4>().0;
    match samples {
        1 => {
            for (dst, &g) in out_pixels.iter_mut().zip(src) {
                *dst = [g, g, g, 255];
            }
        }
        2 => {
            for (dst, &[g, a]) in out_pixels.iter_mut().zip(src.as_chunks::<2>().0) {
                *dst = [g, g, g, a];
            }
        }
        _ => {
            for (dst, &[r, g, b]) in out_pixels.iter_mut().zip(src.as_chunks::<3>().0) {
                *dst = [r, g, b, 255];
            }
        }
    }
}

/// Sets the pixels that the `tRNS` chunk makes transparent to `0, 0, 0, 0`, as
/// pngjs does for grayscale and truecolor images. Only these pixels have an
/// alpha of 0 in an image without an alpha channel.
fn clear_transparent(rgba: &mut [u8]) {
    // Work on whole 32-bit pixels, so that the compiler loads full vectors
    // and needs no shuffles. A pixel with an alpha of 0 becomes 0. The loop
    // stays at the baseline SIMD level: with AVX2, the compiler writes the
    // pixels with masked stores, which are slower on some CPUs than this
    // loop with SSE2.
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let value = u32::from_le_bytes(*pixel);
        let mask = 0u32.wrapping_sub(u32::from(value >> 24 != 0));
        *pixel = (value & mask).to_le_bytes();
    }
}

/// Decodes the default image of a PNG file.
pub(crate) fn decode(data: &[u8], options: &DecodeOptions) -> Result<DecodedImage, ImageError> {
    catch_decoder_panic(|| decode_unchecked(data, options))
}

fn decode_unchecked(data: &[u8], options: &DecodeOptions) -> Result<DecodedImage, ImageError> {
    let PixelFormat::Rgba8 = options.pixel_format;
    let mut decoder = png_decoder(data, options.png.check_crc);
    decoder.set_transformations(Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(decode_error)?;
    check_palette(reader.info())?;
    let info = image_info(reader.info(), data);

    let pixels = u64::from(info.width) * u64::from(info.height);
    if pixels > options.max_pixels {
        return Err(ImageError::Limit {
            format: ImageFormat::Png,
            dimensions: info.dimensions(),
            max_pixels: options.max_pixels,
        });
    }
    let pixels = usize::try_from(pixels)
        .ok()
        .filter(|pixels| pixels.checked_mul(4).is_some())
        .ok_or_else(|| ImageError::Limit {
            format: ImageFormat::Png,
            dimensions: info.dimensions(),
            max_pixels: options.max_pixels,
        })?;

    let size = reader
        .output_buffer_size()
        .ok_or_else(|| ImageError::Decode {
            format: ImageFormat::Png,
            message: "the image is too large".to_owned(),
        })?;
    let mut buffer = vec![0; size];
    let output = reader.next_frame(&mut buffer).map_err(decode_error)?;
    buffer.truncate(output.buffer_size());
    let mut rgba = to_rgba8(buffer, output.color_type, output.bit_depth, pixels)?;
    let details = info.png().expect("PNG info");
    if details.color_type != PngColorType::Indexed && reader.info().trns.is_some() {
        clear_transparent(&mut rgba);
    }

    let (width, height, rgba) = match options.orientation {
        Orientation::Apply => apply_orientation(info.orientation, info.width, info.height, rgba),
        Orientation::Ignore => (info.width, info.height, rgba),
    };
    let image = RawImage::new(width, height, PixelFormat::Rgba8, rgba)?;
    Ok(DecodedImage { image, info })
}

/// The pixels and the PNG settings of an image to encode.
struct Packed<'a> {
    color_type: ColorType,
    bit_depth: BitDepth,
    /// The rows of samples. Each row starts on a new byte.
    data: Cow<'a, [u8]>,
    palette: Option<Vec<u8>>,
    trns: Option<Vec<u8>>,
}

impl<'a> Packed<'a> {
    fn simple(color_type: ColorType, data: impl Into<Cow<'a, [u8]>>) -> Self {
        Self {
            color_type,
            bit_depth: BitDepth::Eight,
            data: data.into(),
            palette: None,
            trns: None,
        }
    }
}

/// Packs indexed pixels with `bits` bits for each pixel. Each row starts on
/// a new byte.
fn pack_indices(indices: &[u8], width: usize, bits: u8) -> Vec<u8> {
    let pack: fn(&[u8], &mut [u8]) = match bits {
        1 => |row, out| {
            pack_index_row(row, out, |group| {
                // Pack adjacent indices into pairs, then into groups of four.
                let word = u64::from_le_bytes(group);
                let pairs = ((word << 1) | (word >> 8)) & 0x0003_0003_0003_0003;
                let quads = ((pairs << 2) | (pairs >> 16)) & 0x0000_000f_0000_000f;
                ((quads << 4) | (quads >> 32)) as u8
            });
        },
        2 => |row, out| {
            pack_index_row(row, out, |group| {
                let word = u32::from_le_bytes(group);
                let pairs = ((word << 2) | (word >> 8)) & 0x000f_000f;
                ((pairs << 4) | (pairs >> 16)) as u8
            });
        },
        4 => |row, out| {
            pack_index_row(row, out, |group| {
                let word = u16::from_le_bytes(group);
                ((word << 4) | (word >> 8)) as u8
            });
        },
        8 => return indices.to_vec(),
        _ => unreachable!(),
    };
    let row_bytes = width.div_ceil(usize::from(8 / bits));
    let mut out = vec![0; row_bytes * (indices.len() / width)];
    for (row, packed) in indices
        .chunks_exact(width)
        .zip(out.chunks_exact_mut(row_bytes))
    {
        pack(row, packed);
    }
    out
}

/// Packs complete groups with a fixed width so the compiler can vectorize
/// the loop. The last group of each row has zero padding when needed.
#[inline(always)]
fn pack_index_row<const N: usize>(row: &[u8], out: &mut [u8], pack: impl Fn([u8; N]) -> u8) {
    let (groups, tail) = row.as_chunks::<N>();
    let (whole, remainder) = out.split_at_mut(groups.len());
    for (target, &group) in whole.iter_mut().zip(groups) {
        *target = pack(group);
    }
    if let Some(last) = remainder.first_mut() {
        let mut group = [0; N];
        group[..tail.len()].copy_from_slice(tail);
        *last = pack(group);
    }
}

/// Returns `(opaque, grayscale)` for `rgba` in one block-wise pass.
fn scan_rgba_properties(rgba: &[u8]) -> (bool, bool) {
    let pixels = rgba.as_chunks::<4>().0;
    let (blocks, rest) = pixels.as_chunks::<64>();
    let (mut opaque, mut grayscale) =
        dispatch!(Level::new(), simd => scan_rgba_blocks(simd, blocks));
    for &[r, g, b, a] in rest {
        opaque &= a == 255;
        grayscale &= r == g && g == b;
    }
    (opaque, grayscale)
}

/// The block loop of [`scan_rgba_properties`]. `dispatch!` compiles it for
/// each SIMD level of the CPU.
#[inline(always)]
fn scan_rgba_blocks<S: Simd>(_simd: S, blocks: &[[[u8; 4]; 64]]) -> (bool, bool) {
    let mut opaque = true;
    let mut grayscale = true;
    for block in blocks {
        let mut alpha_and = 255u8;
        let mut chroma_or = 0u8;
        for &[r, g, b, a] in block {
            alpha_and &= a;
            chroma_or |= (r ^ g) | (g ^ b);
        }
        opaque &= alpha_and == 255;
        grayscale &= chroma_or == 0;
        if !opaque && !grayscale {
            return (false, false);
        }
    }
    (opaque, grayscale)
}

/// Target format for packing RGBA8 pixels without alpha blending.
#[derive(Clone, Copy)]
enum PackTarget {
    /// First channel only (input is already grayscale).
    GrayCopy,
    /// First and alpha channels (input is already grayscale).
    GrayAlphaCopy,
    /// `trunc((r + g + b) / 3)` and alpha.
    GrayAlphaAvg,
    /// RGB channels without alpha.
    Rgb,
}

fn pack_rgba(rgba: &[u8], target: PackTarget) -> Vec<u8> {
    let samples = match target {
        PackTarget::GrayCopy => 1,
        PackTarget::GrayAlphaCopy | PackTarget::GrayAlphaAvg => 2,
        PackTarget::Rgb => 3,
    };
    let mut out = vec![0u8; rgba.len() / 4 * samples];
    dispatch!(Level::new(), simd => pack_rgba_with(simd, rgba, target, &mut out));
    out
}

/// The loops of [`pack_rgba`]. `dispatch!` compiles them for each SIMD level
/// of the CPU. All operations are on integers, so each level gives the same
/// bytes.
#[inline(always)]
fn pack_rgba_with<S: Simd>(_simd: S, rgba: &[u8], target: PackTarget, out: &mut [u8]) {
    let pixels = rgba.as_chunks::<4>().0;
    match target {
        PackTarget::GrayCopy => {
            for (dst, &[r, _, _, _]) in out.iter_mut().zip(pixels) {
                *dst = r;
            }
        }
        PackTarget::GrayAlphaCopy => {
            for (dst, &[r, _, _, a]) in out.as_chunks_mut::<2>().0.iter_mut().zip(pixels) {
                *dst = [r, a];
            }
        }
        PackTarget::GrayAlphaAvg => {
            for (dst, &[r, g, b, a]) in out.as_chunks_mut::<2>().0.iter_mut().zip(pixels) {
                *dst = [gray(r, g, b), a];
            }
        }
        PackTarget::Rgb => {
            for (dst, &[r, g, b, _]) in out.as_chunks_mut::<3>().0.iter_mut().zip(pixels) {
                *dst = [r, g, b];
            }
        }
    }
}

/// Returns the colors of `rgba` in the order of their first pixel and the
/// palette index of each pixel, or `None` when the image has more than 256
/// colors.
fn palette_of(rgba: &[u8]) -> Option<(Vec<[u8; 4]>, Vec<u8>)> {
    // A fixed 512-slot open-addressing table on the stack (at most 50% full).
    const EMPTY: u16 = u16::MAX;
    const SLOTS: usize = 512;
    let mut colors: Vec<u32> = Vec::new();
    let mut slots = [EMPTY; SLOTS];
    let mut indices = Vec::with_capacity(rgba.len() / 4);
    for pixel in rgba.as_chunks::<4>().0.iter() {
        let key = u32::from_be_bytes(*pixel);
        let mut slot = (key.wrapping_mul(0x9e37_79b1) >> 23) as usize;
        let index = loop {
            let entry = slots[slot];
            if entry == EMPTY {
                if colors.len() == 256 {
                    return None;
                }
                let index = colors.len() as u8;
                colors.push(key);
                slots[slot] = u16::from(index);
                break index;
            }
            if colors[usize::from(entry)] == key {
                break entry as u8;
            }
            slot = (slot + 1) & (SLOTS - 1);
        };
        indices.push(index);
    }
    Some((colors.into_iter().map(u32::to_be_bytes).collect(), indices))
}

/// Packs indexed pixels with their palette: a `PLTE` chunk, a `tRNS` chunk
/// that ends at the last color with an alpha below 255, and the smallest bit
/// depth for the palette size.
fn pack_palette(colors: &[[u8; 4]], indices: &[u8], width: usize) -> Packed<'static> {
    let palette = colors.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
    let trns_len = colors
        .iter()
        .rposition(|c| c[3] != 255)
        .map_or(0, |i| i + 1);
    let trns: Vec<u8> = colors[..trns_len].iter().map(|c| c[3]).collect();
    let (bits, bit_depth) = match colors.len() {
        0..=2 => (1, BitDepth::One),
        3..=4 => (2, BitDepth::Two),
        5..=16 => (4, BitDepth::Four),
        _ => (8, BitDepth::Eight),
    };
    Packed {
        color_type: ColorType::Indexed,
        bit_depth,
        data: pack_indices(indices, width, bits).into(),
        palette: Some(palette),
        trns: (!trns.is_empty()).then_some(trns),
    }
}

/// Selects the first lossless color type of gray, indexed, gray with alpha,
/// RGB, and RGBA, and packs the pixels.
fn pack_auto(rgba: &[u8], width: usize) -> Packed<'_> {
    let (opaque, grayscale) = scan_rgba_properties(rgba);
    if grayscale && opaque {
        return Packed::simple(ColorType::Grayscale, pack_rgba(rgba, PackTarget::GrayCopy));
    }

    // Try a palette of 256 colors or fewer.
    if let Some((colors, mut indices)) = palette_of(rgba) {
        // Put the transparent colors first, so that the tRNS chunk is short.
        // Each group keeps the order of the first pixel of each color.
        let is_opaque = |i: &usize| colors[*i][3] == 0xff;
        let order: Vec<usize> = (0..colors.len())
            .filter(|i| !is_opaque(i))
            .chain((0..colors.len()).filter(is_opaque))
            .collect();
        let mut remap = vec![0u8; colors.len()];
        for (new, &old) in order.iter().enumerate() {
            remap[old] = new as u8;
        }
        let sorted: Vec<[u8; 4]> = order.iter().map(|&old| colors[old]).collect();
        for index in &mut indices {
            *index = remap[usize::from(*index)];
        }
        return pack_palette(&sorted, &indices, width);
    }

    if grayscale {
        return Packed::simple(
            ColorType::GrayscaleAlpha,
            pack_rgba(rgba, PackTarget::GrayAlphaCopy),
        );
    }
    if opaque {
        return Packed::simple(ColorType::Rgb, pack_rgba(rgba, PackTarget::Rgb));
    }
    Packed::simple(ColorType::Rgba, rgba)
}

/// Encodes a raw image as a PNG file.
pub(crate) fn encode(
    image: RawImageRef<'_>,
    options: &PngEncodeOptions,
) -> Result<Vec<u8>, ImageError> {
    let PixelFormat::Rgba8 = image.pixel_format();
    let rgba = image.data();
    let background = options.background.unwrap_or(WHITE);
    let width = image.width() as usize;
    let packed = match options.color_type.unwrap_or(PngEncodeColorType::Rgba) {
        PngEncodeColorType::Rgba => Packed::simple(ColorType::Rgba, rgba),
        PngEncodeColorType::Rgb => Packed::simple(ColorType::Rgb, flatten(rgba, background, false)),
        PngEncodeColorType::Gray => {
            Packed::simple(ColorType::Grayscale, flatten(rgba, background, true))
        }
        PngEncodeColorType::GrayAlpha => Packed::simple(
            ColorType::GrayscaleAlpha,
            pack_rgba(rgba, PackTarget::GrayAlphaAvg),
        ),
        PngEncodeColorType::Auto => pack_auto(rgba, width),
        PngEncodeColorType::Indexed => {
            let (colors, indices) = palette_of(rgba).ok_or_else(|| {
                encode_error(
                    "the image has more than 256 colors, so it cannot be indexed".to_owned(),
                )
            })?;
            pack_palette(&colors, &indices, width)
        }
    };
    write_png(image.width(), image.height(), &packed, options)
}

/// Encodes an indexed image as a PNG file. With the color type
/// [`PngEncodeColorType::Indexed`] (the default), the file keeps the palette
/// and its order. Another color type encodes the RGBA pixels.
pub(crate) fn encode_indexed(
    image: &IndexedImage,
    options: &PngEncodeOptions,
) -> Result<Vec<u8>, ImageError> {
    match options.color_type.unwrap_or(PngEncodeColorType::Indexed) {
        PngEncodeColorType::Indexed => {
            let colors: Vec<[u8; 4]> = image
                .palette()
                .iter()
                .map(|color| color.color.to_rgba())
                .collect();
            let packed = pack_palette(&colors, image.data(), image.width() as usize);
            write_png(image.width(), image.height(), &packed, options)
        }
        _ => encode(image.to_raw()?.as_ref(), options),
    }
}

/// Filters, compresses, and writes the packed pixels as a PNG file.
fn write_png(
    width: u32,
    height: u32,
    packed: &Packed<'_>,
    options: &PngEncodeOptions,
) -> Result<Vec<u8>, ImageError> {
    let bits_per_pixel = packed.color_type.samples() * packed.bit_depth as usize;
    let stride = (width as usize * bits_per_pixel).div_ceil(8);
    // Like libpng, do not filter indexed data or samples of fewer than 8
    // bits by default: the filters seldom make such data smaller.
    let default_filter = if packed.color_type == ColorType::Indexed || (packed.bit_depth as u8) < 8
    {
        FilterMode::Fixed(RowFilter::None)
    } else {
        options.compression.default_filter()
    };
    let mode = options.filter.map_or(default_filter, PngFilter::mode);
    let filtered = filter_image(&packed.data, stride, (bits_per_pixel / 8).max(1), mode);
    let compressed =
        crate::zlib::compress(&filtered, options.compression.zlib_level()).map_err(encode_error)?;
    drop(filtered);

    let mut header = [0; 13];
    header[..4].copy_from_slice(&width.to_be_bytes());
    header[4..8].copy_from_slice(&height.to_be_bytes());
    // Compression method 0, filter method 0, and no interlacing.
    header[8] = packed.bit_depth as u8;
    header[9] = packed.color_type as u8;

    let mut out = Vec::with_capacity(compressed.len() + 1024);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    write_chunk(&mut out, b"IHDR", &header);
    if let Some(palette) = &packed.palette {
        write_chunk(&mut out, b"PLTE", palette);
    }
    if let Some(trns) = &packed.trns {
        write_chunk(&mut out, b"tRNS", trns);
    }
    for data in compressed.chunks(IDAT_BYTES) {
        write_chunk(&mut out, b"IDAT", data);
    }
    write_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

/// The largest data of one IDAT chunk.
const IDAT_BYTES: usize = 1 << 20;

/// Appends a chunk: the length, the type, the data, and the CRC.
fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let len = u32::try_from(data.len()).expect("chunks are at most IDAT_BYTES long");
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = crc32fast::Hasher::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.finalize().to_be_bytes());
}

impl ImageInfo {
    /// The PNG fields, when the file is a PNG file.
    pub fn png(&self) -> Option<&PngDetails> {
        match &self.details {
            FormatDetails::Png(details) => Some(details),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{
        EncodeOptions, ReadInfoOptions, decode as decode_any, encode as encode_any,
    };
    use crate::error::Dimensions;

    fn rgba_image(width: u32, height: u32, seed: u32) -> RawImage {
        let mut state = seed;
        let data = (0..width * height * 4)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (state >> 16) as u8
            })
            .collect();
        RawImage::new(width, height, PixelFormat::Rgba8, data).unwrap()
    }

    fn encode_png(image: &RawImage, options: PngEncodeOptions) -> Vec<u8> {
        encode_any(image.as_ref(), &EncodeOptions::Png(options)).unwrap()
    }

    fn decode_png(data: &[u8]) -> DecodedImage {
        decode_any(data, &DecodeOptions::default()).unwrap()
    }

    #[test]
    fn round_trips_rgba() {
        // The large image has several zlib chunks and filter bands.
        for image in [rgba_image(13, 7, 1), rgba_image(700, 300, 2)] {
            for compression in PngCompression::ALL {
                let data = encode_png(
                    &image,
                    PngEncodeOptions {
                        compression: *compression,
                        ..PngEncodeOptions::default()
                    },
                );
                let decoded = decode_png(&data);
                assert_eq!(decoded.image, image, "{compression:?}");
                let details = decoded.info.png().unwrap();
                assert_eq!(details.color_type, PngColorType::Rgba);
                assert_eq!(details.bit_depth, 8);
                assert!(decoded.info.has_alpha);
            }
        }
    }

    #[test]
    fn round_trips_every_filter() {
        let image = rgba_image(31, 9, 3);
        for filter in PngFilter::ALL {
            for color_type in [PngEncodeColorType::Rgba, PngEncodeColorType::GrayAlpha] {
                let options = PngEncodeOptions {
                    color_type: Some(color_type),
                    filter: Some(*filter),
                    ..PngEncodeOptions::default()
                };
                let decoded = decode_png(&encode_png(&image, options.clone()));
                let expected = decode_png(&encode_png(
                    &image,
                    PngEncodeOptions {
                        filter: Some(PngFilter::None),
                        ..options
                    },
                ));
                assert_eq!(decoded.image, expected.image, "{filter:?} {color_type:?}");
            }
        }
    }

    #[test]
    fn auto_color_type_is_lossless() {
        let opaque_gray = RawImage::new(
            3,
            1,
            PixelFormat::Rgba8,
            vec![1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3, 255],
        )
        .unwrap();
        let few_colors = RawImage::new(
            5,
            2,
            PixelFormat::Rgba8,
            [[255, 0, 0, 255], [0, 0, 255, 128], [0, 255, 0, 255]]
                .iter()
                .cycle()
                .take(10)
                .flatten()
                .copied()
                .collect(),
        )
        .unwrap();
        let many_colors = rgba_image(40, 40, 2);
        let gray_alpha = RawImage::new(
            20,
            20,
            PixelFormat::Rgba8,
            (0..400usize)
                .flat_map(|i| {
                    let g = (i % 256) as u8;
                    let a = ((i * 7) % 255) as u8;
                    [g, g, g, a]
                })
                .collect(),
        )
        .unwrap();
        let opaque_rgb = RawImage::new(
            20,
            20,
            PixelFormat::Rgba8,
            (0..400usize)
                .flat_map(|i| [(i % 256) as u8, ((i * 3) % 256) as u8, (i / 2) as u8, 255])
                .collect(),
        )
        .unwrap();
        let cases = [
            (&opaque_gray, PngColorType::Gray),
            (&few_colors, PngColorType::Indexed),
            (&gray_alpha, PngColorType::GrayAlpha),
            (&opaque_rgb, PngColorType::Rgb),
            (&many_colors, PngColorType::Rgba),
        ];
        for (image, color_type) in cases {
            let data = encode_png(
                image,
                PngEncodeOptions {
                    color_type: Some(PngEncodeColorType::Auto),
                    ..PngEncodeOptions::default()
                },
            );
            let decoded = decode_png(&data);
            assert_eq!(&decoded.image, image);
            assert_eq!(decoded.info.png().unwrap().color_type, color_type);
        }
    }

    /// The data of the first chunk of type `kind` in a PNG file.
    fn find_chunk<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
        let mut rest = &data[8..];
        while rest.len() >= 12 {
            let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            if &rest[4..8] == kind {
                return Some(&rest[8..8 + len]);
            }
            rest = &rest[12 + len..];
        }
        None
    }

    #[test]
    fn puts_the_transparent_colors_first_in_the_palette() {
        let pixels: [[u8; 4]; 6] = [
            [10, 20, 30, 255],
            [40, 50, 60, 0],
            [70, 80, 90, 255],
            [1, 2, 3, 128],
            [10, 20, 30, 255],
            [4, 5, 6, 7],
        ];
        let image =
            RawImage::new(3, 2, PixelFormat::Rgba8, pixels.as_flattened().to_vec()).unwrap();
        let options = PngEncodeOptions {
            color_type: Some(PngEncodeColorType::Auto),
            ..PngEncodeOptions::default()
        };
        let data = encode_png(&image, options);
        // The transparent colors, then the opaque colors, each in the order
        // of their first pixel.
        assert_eq!(
            find_chunk(&data, b"PLTE"),
            Some(&[40, 50, 60, 1, 2, 3, 4, 5, 6, 10, 20, 30, 70, 80, 90][..])
        );
        assert_eq!(find_chunk(&data, b"tRNS"), Some(&[0, 128, 7][..]));
        assert_eq!(decode_png(&data).image, image);
    }

    #[test]
    fn flattens_alpha_like_pngjs() {
        let image = RawImage::new(1, 1, PixelFormat::Rgba8, vec![200, 100, 0, 128]).unwrap();
        let data = encode_png(
            &image,
            PngEncodeOptions {
                color_type: Some(PngEncodeColorType::Rgb),
                background: Some([0, 0, 255]),
                ..PngEncodeOptions::default()
            },
        );
        // round((1 - 128/255) * bg + 128/255 * c)
        assert_eq!(decode_png(&data).image.data(), &[100, 50, 127, 255]);

        let data = encode_png(
            &image,
            PngEncodeOptions {
                color_type: Some(PngEncodeColorType::GrayAlpha),
                ..PngEncodeOptions::default()
            },
        );
        assert_eq!(decode_png(&data).image.data(), &[100, 100, 100, 128]);
    }

    #[test]
    fn scales_16_bit_samples_with_rounding() {
        assert_eq!(scale_16(0, 0), 0);
        assert_eq!(scale_16(0xff, 0xff), 255);
        assert_eq!(scale_16(0x00, 0x80), 0);
        assert_eq!(scale_16(0x00, 0x81), 1);
        assert_eq!(scale_16(0x12, 0xff), 0x13);
        for value in 0..=u16::MAX {
            let expected = (f64::from(value) * 255.0 / 65535.0 + 0.5).floor() as u8;
            let [high, low] = value.to_be_bytes();
            assert_eq!(scale_16(high, low), expected, "{value}");
        }
    }

    #[test]
    fn clears_the_color_of_transparent_pixels() {
        // Every alpha, with colors that are not 0.
        let rgba: Vec<u8> = (0..=255u8)
            .flat_map(|alpha| [alpha ^ 0x5a, 255 - alpha, alpha | 1, alpha])
            .collect();
        let mut cleared = rgba.clone();
        clear_transparent(&mut cleared);
        for (pixel, cleared) in rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(cleared.as_chunks::<4>().0)
        {
            let expected = if pixel[3] == 0 { [0; 4] } else { *pixel };
            assert_eq!(*cleared, expected, "{pixel:?}");
        }
    }

    #[test]
    fn reads_info_without_decoding() {
        let data = encode_png(&rgba_image(9, 4, 3), PngEncodeOptions::default());
        let info = crate::codec::read_info(&data[..60], &ReadInfoOptions::default());
        // The IDAT chunk is incomplete, but the header is complete.
        let info = info.unwrap();
        assert_eq!((info.width, info.height), (9, 4));
        assert_eq!(info.frame_count, 1);
        assert_eq!(info.orientation, 1);
        assert_eq!(info.png().unwrap().gamma, None);
    }

    #[test]
    fn reports_decode_errors() {
        let data = encode_png(&rgba_image(9, 4, 4), PngEncodeOptions::default());
        let truncated = decode_any(&data[..data.len() - 20], &DecodeOptions::default());
        assert!(
            matches!(truncated, Err(ImageError::Decode { .. })),
            "{truncated:?}"
        );

        let mut corrupted = data.clone();
        corrupted[20] ^= 0xff;
        let result = decode_any(&corrupted, &DecodeOptions::default());
        assert!(
            matches!(result, Err(ImageError::Decode { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn enforces_the_pixel_limit() {
        let data = encode_png(&rgba_image(9, 4, 5), PngEncodeOptions::default());
        let options = DecodeOptions {
            max_pixels: 35,
            ..DecodeOptions::default()
        };
        assert!(matches!(
            decode_any(&data, &options),
            Err(ImageError::Limit { max_pixels: 35, .. })
        ));
    }

    #[test]
    fn finds_an_iccp_chunk_without_decoding_it() {
        let image = RawImage::new(1, 1, PixelFormat::Rgba8, vec![1, 2, 3, 255]).unwrap();
        let png = encode_png(&image, PngEncodeOptions::default());
        // An iCCP chunk with a name and data that is not valid zlib.
        let body = b"iCCPname\0\0not zlib".to_vec();
        let mut chunk = ((body.len() - 4) as u32).to_be_bytes().to_vec();
        chunk.extend_from_slice(&body);
        chunk.extend_from_slice(&crc32(&body).to_be_bytes());
        let mut data = png[..33].to_vec();
        data.extend_from_slice(&chunk);
        data.extend_from_slice(&png[33..]);

        assert!(read_info(&data).unwrap().has_icc_profile);
        assert!(!read_info(&png).unwrap().has_icc_profile);
        assert_eq!(decode_png(&data).image.data(), &[1, 2, 3, 255]);
    }

    #[test]
    fn writes_chunk_types_by_name() {
        assert_eq!(
            without_chunk_type_debug(
                "CRC error while decoding ChunkType { type: IDAT, critical: true, private: false } chunk."
            ),
            "CRC error while decoding IDAT chunk."
        );
        assert_eq!(without_chunk_type_debug("no chunk"), "no chunk");
        assert_eq!(
            without_chunk_type_debug(
                "Unrecognized critical chunk: ChunkType { type: A\\u{1}CD, critical: true, private: false, reserved: false, safecopy: false }"
            ),
            "Unrecognized critical chunk: A\\u{1}CD"
        );
    }

    #[test]
    fn rejects_a_palette_that_is_not_a_multiple_of_3() {
        let chunk = |kind: &[u8], payload: &[u8]| {
            let mut body = kind.to_vec();
            body.extend_from_slice(payload);
            let mut chunk = (payload.len() as u32).to_be_bytes().to_vec();
            chunk.extend_from_slice(&body);
            chunk.extend_from_slice(&crc32(&body).to_be_bytes());
            chunk
        };
        // A 4x1 indexed image with a PLTE chunk of 4 bytes.
        let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
        data.extend(chunk(b"IHDR", &[0, 0, 0, 4, 0, 0, 0, 1, 8, 3, 0, 0, 0]));
        data.extend(chunk(b"PLTE", &[1, 2, 3, 4]));
        data.extend(chunk(
            b"IDAT",
            &crate::zlib::compress(&[0, 1, 1, 1, 1], 6).unwrap(),
        ));
        data.extend(chunk(b"IEND", &[]));
        for error in [
            read_info(&data).unwrap_err(),
            decode(&data, &DecodeOptions::default()).unwrap_err(),
        ] {
            assert_eq!(error.code(), "ERR_IMAGE_DECODE", "{error}");
        }
    }

    #[test]
    fn applies_exif_orientation() {
        // A 2x1 image with an eXIf chunk that holds orientation 6.
        let image =
            RawImage::new(2, 1, PixelFormat::Rgba8, vec![1, 0, 0, 255, 2, 0, 0, 255]).unwrap();
        let png = encode_png(&image, PngEncodeOptions::default());
        let exif = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let mut chunk = Vec::new();
        chunk.extend_from_slice(&(exif.len() as u32).to_be_bytes());
        let mut body = b"eXIf".to_vec();
        body.extend_from_slice(exif);
        chunk.extend_from_slice(&body);
        chunk.extend_from_slice(&crc32(&body).to_be_bytes());
        // Insert the chunk after IHDR (8 + 25 bytes).
        let mut data = png[..33].to_vec();
        data.extend_from_slice(&chunk);
        data.extend_from_slice(&png[33..]);

        let decoded = decode_png(&data);
        assert_eq!(decoded.info.orientation, 6);
        assert_eq!(
            decoded.image.dimensions(),
            Dimensions {
                width: 1,
                height: 2
            }
        );
        assert_eq!(decoded.image.data(), &[1, 0, 0, 255, 2, 0, 0, 255]);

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

    /// Returns the chunks of a PNG file: the type and the data.
    fn chunks(data: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
        let mut chunks = Vec::new();
        let mut rest = &data[8..];
        while rest.len() >= 12 {
            let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
            chunks.push((rest[4..8].try_into().unwrap(), rest[8..8 + len].to_vec()));
            rest = &rest[12 + len..];
        }
        chunks
    }

    fn chunk(data: &[u8], kind: &[u8; 4]) -> Option<Vec<u8>> {
        chunks(data)
            .into_iter()
            .find(|(k, _)| k == kind)
            .map(|(_, data)| data)
    }

    fn indexed_image(
        colors: usize,
        width: u32,
        height: u32,
        transparent: &[usize],
    ) -> IndexedImage {
        let palette = (0..colors)
            .map(|i| {
                let a = if transparent.contains(&i) {
                    (i * 7 % 255) as u8
                } else {
                    255
                };
                crate::palette::Color::new((i * 3) as u8, (i * 5 % 256) as u8, (255 - i) as u8, a)
            })
            .collect();
        let data = (0..width * height)
            .map(|i| ((i as usize * 13 + i as usize / 7) % colors) as u8)
            .collect();
        IndexedImage::new(width, height, palette, data).unwrap()
    }

    fn encode_indexed_png(image: &IndexedImage, color_type: Option<PngEncodeColorType>) -> Vec<u8> {
        crate::codec::encode_indexed(
            image,
            &EncodeOptions::Png(PngEncodeOptions {
                color_type,
                ..PngEncodeOptions::default()
            }),
        )
        .unwrap()
    }

    #[test]
    fn encodes_indexed_images_in_palette_order() {
        // (colors, bit depth, transparent colors, tRNS length)
        let cases: [(usize, u8, &[usize], usize); 9] = [
            (1, 1, &[], 0),
            (2, 1, &[0], 1),
            (3, 2, &[2], 3),
            (4, 2, &[], 0),
            (5, 4, &[1, 3], 4),
            (16, 4, &[15], 16),
            (17, 8, &[], 0),
            (200, 8, &[0, 100], 101),
            (256, 8, &[255], 256),
        ];
        for (colors, bit_depth, transparent, trns_len) in cases {
            for (width, height) in [(1, 1), (7, 3), (33, 9), (128, 3), (129, 3)] {
                let image = indexed_image(colors, width, height, transparent);
                for color_type in [None, Some(PngEncodeColorType::Indexed)] {
                    let data = encode_indexed_png(&image, color_type);
                    let decoded = decode_png(&data);
                    assert_eq!(
                        decoded.image,
                        image.to_raw().unwrap(),
                        "{colors} {width}x{height}"
                    );
                    let details = decoded.info.png().unwrap();
                    assert_eq!(details.color_type, PngColorType::Indexed);
                    assert_eq!(details.bit_depth, bit_depth, "{colors}");
                    let plte = chunk(&data, b"PLTE").unwrap();
                    let expected: Vec<u8> = image
                        .palette()
                        .iter()
                        .flat_map(|c| [c.color.r, c.color.g, c.color.b])
                        .collect();
                    assert_eq!(plte, expected);
                    let trns = chunk(&data, b"tRNS").unwrap_or_default();
                    assert_eq!(trns.len(), trns_len, "{colors}");
                    let alphas: Vec<u8> = image.palette().iter().map(|c| c.color.a).collect();
                    assert_eq!(trns, alphas[..trns_len]);
                }
            }
        }
    }

    #[test]
    fn encodes_indexed_images_with_other_color_types() {
        let image = indexed_image(40, 9, 5, &[3]);
        let raw = image.to_raw().unwrap();
        for color_type in [PngEncodeColorType::Rgba, PngEncodeColorType::Auto] {
            let data = encode_indexed_png(&image, Some(color_type));
            assert_eq!(decode_png(&data).image, raw);
            assert_eq!(
                data,
                encode_png(
                    &raw,
                    PngEncodeOptions {
                        color_type: Some(color_type),
                        ..PngEncodeOptions::default()
                    }
                )
            );
        }
        // Other formats encode the RGBA pixels too.
        let jpeg = EncodeOptions::Jpeg(crate::jpeg::JpegEncodeOptions::default());
        assert_eq!(
            crate::codec::encode_indexed(&image, &jpeg).unwrap(),
            encode_any(raw.as_ref(), &jpeg).unwrap()
        );
    }

    #[test]
    fn indexes_raw_images_in_the_order_of_first_appearance() {
        let pixels: [[u8; 4]; 6] = [
            [9, 9, 9, 255],
            [1, 2, 3, 128],
            [9, 9, 9, 255],
            [0, 0, 0, 0],
            [5, 5, 5, 255],
            [1, 2, 3, 128],
        ];
        let image = RawImage::new(3, 2, PixelFormat::Rgba8, pixels.concat()).unwrap();
        let options = PngEncodeOptions {
            color_type: Some(PngEncodeColorType::Indexed),
            ..PngEncodeOptions::default()
        };
        let data = encode_png(&image, options.clone());
        assert_eq!(decode_png(&data).image, image);
        assert_eq!(
            chunk(&data, b"PLTE").unwrap(),
            [9, 9, 9, 1, 2, 3, 0, 0, 0, 5, 5, 5]
        );
        assert_eq!(chunk(&data, b"tRNS").unwrap(), [255, 128, 0]);
        assert_eq!(decode_png(&data).info.png().unwrap().bit_depth, 2);

        // 256 colors fit, 257 do not.
        let mut data: Vec<u8> = (0..=255u8).flat_map(|i| [i, 0, 0, 255]).collect();
        let fits = RawImage::new(16, 16, PixelFormat::Rgba8, data.clone()).unwrap();
        assert_eq!(decode_png(&encode_png(&fits, options.clone())).image, fits);
        data.extend_from_slice(&[0, 1, 0, 255]);
        let too_many = RawImage::new(257, 1, PixelFormat::Rgba8, data).unwrap();
        let result = encode_any(too_many.as_ref(), &EncodeOptions::Png(options));
        assert!(
            matches!(result, Err(ImageError::Encode { .. })),
            "{result:?}"
        );
    }

    /// Writes indexed PNG files and their expected palettes and indices to
    /// the directory `ANYFILES_INDEXED_PNG_DIR`, for
    /// `tests/palette-reference/indexed_png_pillow.py`.
    #[test]
    #[ignore = "writes files for the Pillow check"]
    fn writes_indexed_png_files_for_pillow() {
        let dir = std::path::PathBuf::from(std::env::var("ANYFILES_INDEXED_PNG_DIR").unwrap());
        let cases: [(usize, &[usize]); 6] = [
            (1, &[]),
            (2, &[0]),
            (3, &[2]),
            (5, &[1, 3]),
            (17, &[]),
            (256, &[100, 255]),
        ];
        // A raw image with few colors, indexed in the order of first
        // appearance.
        let few: Vec<u8> = crate::palette::test_support::test_pixels(
            3,
            40,
            20,
            crate::palette::test_support::Kind::FewColors,
        )
        .iter()
        .enumerate()
        .flat_map(|(i, c)| [c.r, c.g, c.b, if i % 3 == 0 { 0 } else { 255 }])
        .collect();
        let raw = RawImage::new(40, 20, PixelFormat::Rgba8, few).unwrap();
        let options = PngEncodeOptions {
            color_type: Some(PngEncodeColorType::Indexed),
            ..PngEncodeOptions::default()
        };
        let (colors, indices) = palette_of(raw.data()).unwrap();
        let raw_case = IndexedImage::new(
            40,
            20,
            colors
                .iter()
                .map(|c| crate::palette::Color::from_rgba(*c))
                .collect(),
            indices,
        )
        .unwrap();
        let files = cases
            .iter()
            .map(|&(colors, transparent)| {
                let image = indexed_image(colors, 33, 9, transparent);
                let data = encode_indexed_png(&image, None);
                (format!("indexed-{colors}"), image, data)
            })
            .chain([(
                "raw-few-colors".to_owned(),
                raw_case,
                encode_png(&raw, options),
            )]);
        for (name, image, data) in files {
            std::fs::write(dir.join(format!("{name}.png")), data).unwrap();
            let palette: Vec<String> = image
                .palette()
                .iter()
                .map(|c| {
                    format!(
                        "[{}, {}, {}, {}]",
                        c.color.r, c.color.g, c.color.b, c.color.a
                    )
                })
                .collect();
            let indices: Vec<String> = image.data().iter().map(u8::to_string).collect();
            let json = format!(
                "{{\"palette\": [{}], \"indices\": [{}]}}",
                palette.join(", "),
                indices.join(", ")
            );
            std::fs::write(dir.join(format!("{name}.json")), json).unwrap();
        }
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
}
