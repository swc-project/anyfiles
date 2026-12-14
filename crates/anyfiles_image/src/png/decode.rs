//! PNG header inspection and RGBA8 decoding.

use std::io::{self, Cursor};

use ::png::{BitDepth, ColorType, Transformations};
use anyfiles::source::{ByteSource, MAX_PREFIX_LEN, read_to};
use fearless_simd::{Level, Simd};

use crate::ImageFormat;
use crate::codec::{DecodeOptions, DecodedImage, FormatDetails, ImageInfo, Orientation};
use crate::error::ImageError;
use crate::orientation::{apply_orientation, parse_exif_orientation};
use crate::raw::{PixelFormat, RawImage};
use crate::simd::dispatch;

use super::{PngColorType, PngDetails};

/// The `png` crate writes a chunk type in its debug form, for example
/// `ChunkType { type: IDAT, critical: true, ... }`. Keeps only the name.
pub(super) fn without_chunk_type_debug(message: &str) -> String {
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

/// Tells if the file has an `iCCP` chunk before the image data. The decoder
/// skips the chunk, because a small chunk can expand to a large profile.
pub(super) fn has_iccp_chunk(data: &[u8]) -> bool {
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

/// Makes a zeroed buffer. Returns an error, and does not abort, when the
/// memory is not available.
fn zeroed_buffer(len: usize) -> Result<Vec<u8>, ImageError> {
    // Check that the memory is available before the zeroed allocation, which
    // aborts when it fails. The allocator maps a large zeroed allocation
    // lazily, so the buffer does not need to be filled with zeros. A
    // reservation that is dropped without use does not touch its pages.
    Vec::<u8>::new().try_reserve_exact(len).map_err(|_| {
        ImageError::invalid_image(format!("cannot allocate {len} bytes for a PNG image"))
    })?;
    Ok(vec![0; len])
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
pub(super) const fn scale_16(high: u8, low: u8) -> u8 {
    let value = ((high as u32) << 8) | (low as u32);
    ((value * 255 + 32895) >> 16) as u8
}

/// Converts the output of the `png` crate with the `EXPAND` transformation to
/// RGBA8.
pub(super) fn to_rgba8(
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
    let mut out = zeroed_buffer(pixels * 4)?;
    dispatch!(Level::new(), simd => to_rgba8_with(simd, src, samples, &mut out));
    Ok(out)
}

/// Scales big-endian 16-bit samples in `data` to 8-bit samples in the first
/// half of `data`, using a stack buffer so the compiler vectorizes each chunk.
pub(super) fn scale_16_in_place(data: &mut [u8]) {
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
pub(super) fn clear_transparent(rgba: &mut [u8]) {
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
    let mut buffer = zeroed_buffer(size)?;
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
