//! PNG pixel packing and encoding.

use std::borrow::Cow;

use ::png::{BitDepth, ColorType};
use fearless_simd::{Level, Simd};

use crate::ImageFormat;
use crate::color::{WHITE, flatten, gray};
use crate::error::ImageError;
use crate::palette::IndexedImage;
use crate::raw::{PixelFormat, RawImageRef};
use crate::simd::dispatch;

use super::filter::{FilterMode, RowFilter, filter_image};
use super::{PngEncodeColorType, PngEncodeOptions, PngFilter};

fn encode_error(message: String) -> ImageError {
    ImageError::Encode {
        format: ImageFormat::Png,
        message,
    }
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
pub(super) fn pack_indices(indices: &[u8], width: usize, bits: u8) -> Vec<u8> {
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
pub(super) fn scan_rgba_properties(rgba: &[u8]) -> (bool, bool) {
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
pub(super) enum PackTarget {
    /// First channel only (input is already grayscale).
    GrayCopy,
    /// First and alpha channels (input is already grayscale).
    GrayAlphaCopy,
    /// `trunc((r + g + b) / 3)` and alpha.
    GrayAlphaAvg,
    /// RGB channels without alpha.
    Rgb,
}

pub(super) fn pack_rgba(rgba: &[u8], target: PackTarget) -> Vec<u8> {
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
pub(super) fn palette_of(rgba: &[u8]) -> Option<(Vec<[u8; 4]>, Vec<u8>)> {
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

/// The number of bytes of a row without the filter type byte. A row of a
/// valid image fits in `usize`, but the number of its bits does not on a
/// 32-bit target, so the product is in 64 bits.
pub(super) fn row_stride(width: u32, bits_per_pixel: usize) -> usize {
    let bits = u64::from(width) * bits_per_pixel as u64;
    usize::try_from(bits.div_ceil(8)).expect("a row of the image fits in memory")
}

/// Filters, compresses, and writes the packed pixels as a PNG file.
fn write_png(
    width: u32,
    height: u32,
    packed: &Packed<'_>,
    options: &PngEncodeOptions,
) -> Result<Vec<u8>, ImageError> {
    let bits_per_pixel = packed.color_type.samples() * packed.bit_depth as usize;
    let stride = row_stride(width, bits_per_pixel);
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
pub(super) fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let len = u32::try_from(data.len()).expect("chunks are at most IDAT_BYTES long");
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = crc32fast::Hasher::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.finalize().to_be_bytes());
}
