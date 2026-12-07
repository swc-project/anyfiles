//! EXIF orientation: parsing and application to RGBA pixels.

use fearless_simd::{Level, Simd, dispatch};

/// The EXIF tag of the orientation.
const ORIENTATION_TAG: u16 = 0x0112;
/// The EXIF type `SHORT`.
const SHORT: u16 = 3;

fn read_u16(data: &[u8], offset: usize, big_endian: bool) -> Option<u16> {
    let bytes: [u8; 2] = data.get(offset..offset.checked_add(2)?)?.try_into().ok()?;
    Some(if big_endian {
        u16::from_be_bytes(bytes)
    } else {
        u16::from_le_bytes(bytes)
    })
}

fn read_u32(data: &[u8], offset: usize, big_endian: bool) -> Option<u32> {
    let bytes: [u8; 4] = data.get(offset..offset.checked_add(4)?)?.try_into().ok()?;
    Some(if big_endian {
        u32::from_be_bytes(bytes)
    } else {
        u32::from_le_bytes(bytes)
    })
}

/// Reads the orientation from EXIF data that starts with a TIFF header.
///
/// Accepts an optional `Exif\0\0` prefix, which some PNG writers add to the
/// `eXIf` chunk. Returns `None` when the data has no valid orientation.
pub(crate) fn parse_exif_orientation(exif: &[u8]) -> Option<u8> {
    let tiff = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let big_endian = match tiff.get(..4)? {
        b"MM\0*" => true,
        b"II*\0" => false,
        _ => return None,
    };
    let ifd = read_u32(tiff, 4, big_endian)? as usize;
    let count = read_u16(tiff, ifd, big_endian)?;
    for index in 0..usize::from(count) {
        let entry = ifd.checked_add(2 + index * 12)?;
        if read_u16(tiff, entry, big_endian)? != ORIENTATION_TAG {
            continue;
        }
        if read_u16(tiff, entry + 2, big_endian)? != SHORT {
            return None;
        }
        let value = read_u16(tiff, entry + 8, big_endian)?;
        return u8::try_from(value).ok().filter(|v| (1..=8).contains(v));
    }
    None
}

/// Returns the dimensions of an image after the orientation is applied.
pub(crate) const fn oriented_dimensions(orientation: u8, width: u32, height: u32) -> (u32, u32) {
    if orientation >= 5 {
        (height, width)
    } else {
        (width, height)
    }
}

/// Rotates and flips RGBA pixels as the EXIF orientation tells. Returns the
/// new pixels and dimensions. Orientation 1 and unknown values return the
/// input unchanged.
pub(crate) fn apply_orientation(
    orientation: u8,
    width: u32,
    height: u32,
    mut data: Vec<u8>,
) -> (u32, u32, Vec<u8>) {
    if !(2..=8).contains(&orientation) {
        return (width, height, data);
    }
    let (w, h) = (width as usize, height as usize);
    match orientation {
        2 => {
            dispatch!(Level::new(), simd => flip_horizontal(simd, data.as_chunks_mut::<4>().0, w));
            (width, height, data)
        }
        3 => {
            dispatch!(Level::new(), simd => reverse_pixels(simd, data.as_chunks_mut::<4>().0));
            (width, height, data)
        }
        4 => {
            flip_vertical(&mut data, w * 4, h);
            (width, height, data)
        }
        _ => {
            let (out_w, out_h) = oriented_dimensions(orientation, width, height);
            let mut out = vec![0u8; data.len()];
            let flip_ox = matches!(orientation, 6 | 7);
            let flip_oy = matches!(orientation, 7 | 8);
            dispatch!(Level::new(), simd => transpose_tiled(
                simd,
                data.as_chunks::<4>().0,
                out.as_chunks_mut::<4>().0,
                w,
                h,
                flip_ox,
                flip_oy,
            ));
            (out_w, out_h, out)
        }
    }
}

/// Flips the rows of `data` vertically in place.
fn flip_vertical(data: &mut [u8], row_bytes: usize, height: usize) {
    let mut top = 0;
    let mut bottom = height.saturating_sub(1);
    while top < bottom {
        let (first, second) = data.split_at_mut(bottom * row_bytes);
        first[top * row_bytes..(top + 1) * row_bytes].swap_with_slice(&mut second[..row_bytes]);
        top += 1;
        bottom -= 1;
    }
}

/// Reverses a slice of RGBA pixels in place in 8-pixel blocks so the compiler
/// vectorizes the swaps.
#[inline(always)]
fn reverse_pixels<S: Simd>(_simd: S, pixels: &mut [[u8; 4]]) {
    const BLOCK: usize = 8;
    let len = pixels.len();
    let pairs = len / (2 * BLOCK);
    for i in 0..pairs {
        let left_start = i * BLOCK;
        let right_start = len - (i + 1) * BLOCK;
        let (head, tail) = pixels.split_at_mut(right_start);
        let left = &mut head[left_start..left_start + BLOCK];
        let right = &mut tail[..BLOCK];
        let mut a = [[0u8; 4]; BLOCK];
        let mut b = [[0u8; 4]; BLOCK];
        for j in 0..BLOCK {
            a[j] = right[BLOCK - 1 - j];
            b[j] = left[BLOCK - 1 - j];
        }
        left.copy_from_slice(&a);
        right.copy_from_slice(&b);
    }
    let mid_start = pairs * BLOCK;
    let mid_end = len - mid_start;
    pixels[mid_start..mid_end].reverse();
}

/// Flips each row of `pixels` horizontally in place.
#[inline(always)]
fn flip_horizontal<S: Simd>(simd: S, pixels: &mut [[u8; 4]], width: usize) {
    for row in pixels.chunks_exact_mut(width) {
        reverse_pixels(simd, row);
    }
}

/// Transposes an 8x8 tile of RGBA pixels.
#[inline(always)]
fn transpose_8x8(src: &[[[u8; 4]; 8]; 8]) -> [[[u8; 4]; 8]; 8] {
    let mut dst = [[[0u8; 4]; 8]; 8];
    for r in 0..8 {
        for c in 0..8 {
            dst[c][r] = src[r][c];
        }
    }
    dst
}

/// Transposes `src` (`w` x `h`) into `dst` (`h` x `w`) in 8x8 tiles, with
/// optional horizontal (`flip_ox`) and vertical (`flip_oy`) flips of the
/// output coordinates.
#[inline(always)]
fn transpose_tiled<S: Simd>(
    _simd: S,
    src: &[[u8; 4]],
    dst: &mut [[u8; 4]],
    w: usize,
    h: usize,
    flip_ox: bool,
    flip_oy: bool,
) {
    const TILE: usize = 8;
    let tiles_x = w / TILE;
    let tiles_y = h / TILE;
    for ty in 0..tiles_y {
        let sy0 = ty * TILE;
        let ox0 = if flip_ox { h - TILE - sy0 } else { sy0 };
        for tx in 0..tiles_x {
            let sx0 = tx * TILE;
            let oy0 = if flip_oy { w - TILE - sx0 } else { sx0 };
            let mut tile = [[[0u8; 4]; TILE]; TILE];
            for (dy, tile_row) in tile.iter_mut().enumerate() {
                let sy = sy0 + if flip_ox { TILE - 1 - dy } else { dy };
                tile_row.copy_from_slice(&src[sy * w + sx0..sy * w + sx0 + TILE]);
            }
            let transposed = transpose_8x8(&tile);
            for r in 0..TILE {
                let src_r = if flip_oy { TILE - 1 - r } else { r };
                let oy = oy0 + r;
                dst[oy * h + ox0..oy * h + ox0 + TILE].copy_from_slice(&transposed[src_r]);
            }
        }
    }

    let rem_x_start = tiles_x * TILE;
    let rem_y_start = tiles_y * TILE;
    if rem_x_start < w || rem_y_start < h {
        transpose_edges(src, dst, w, h, rem_x_start, rem_y_start, flip_ox, flip_oy);
    }
}

/// Handles the trailing columns and rows outside the full 8x8 tiles. Kept
/// `#[inline(never)]` so it is not duplicated across SIMD levels.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn transpose_edges(
    src: &[[u8; 4]],
    dst: &mut [[u8; 4]],
    w: usize,
    h: usize,
    rem_x_start: usize,
    rem_y_start: usize,
    flip_ox: bool,
    flip_oy: bool,
) {
    let mut copy_pixel = |sx: usize, sy: usize| {
        let ox = if flip_ox { h - 1 - sy } else { sy };
        let oy = if flip_oy { w - 1 - sx } else { sx };
        dst[oy * h + ox] = src[sy * w + sx];
    };
    // Right strip for the tiled rows.
    for sy in 0..rem_y_start {
        for sx in rem_x_start..w {
            copy_pixel(sx, sy);
        }
    }
    // Bottom strip across the full width.
    for sy in rem_y_start..h {
        for sx in 0..w {
            copy_pixel(sx, sy);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exif(big_endian: bool, value: u16) -> Vec<u8> {
        let mut data = Vec::new();
        let u16b = |v: u16| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let u32b = |v: u32| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        data.extend_from_slice(if big_endian { b"MM\0*" } else { b"II*\0" });
        data.extend_from_slice(&u32b(8));
        data.extend_from_slice(&u16b(2));
        // An unrelated tag first.
        data.extend_from_slice(&u16b(0x010f));
        data.extend_from_slice(&u16b(2));
        data.extend_from_slice(&u32b(4));
        data.extend_from_slice(b"abc\0");
        data.extend_from_slice(&u16b(ORIENTATION_TAG));
        data.extend_from_slice(&u16b(SHORT));
        data.extend_from_slice(&u32b(1));
        data.extend_from_slice(&u16b(value));
        data.extend_from_slice(&[0, 0]);
        data
    }

    #[test]
    fn parses_orientation() {
        assert_eq!(parse_exif_orientation(&exif(true, 6)), Some(6));
        assert_eq!(parse_exif_orientation(&exif(false, 3)), Some(3));
        let mut prefixed = b"Exif\0\0".to_vec();
        prefixed.extend(exif(false, 8));
        assert_eq!(parse_exif_orientation(&prefixed), Some(8));
        assert_eq!(parse_exif_orientation(&exif(false, 9)), None);
        assert_eq!(parse_exif_orientation(b"II*\0\xff\xff\xff\xff"), None);
        assert_eq!(parse_exif_orientation(b""), None);
    }

    #[test]
    fn applies_orientation() {
        // A 3x2 image. Each pixel holds its index in the first byte.
        let data: Vec<u8> = (0..6u8).flat_map(|i| [i, 0, 0, 255]).collect();
        let first = |d: &[u8]| d.chunks(4).map(|p| p[0]).collect::<Vec<_>>();
        let cases: [(u8, (u32, u32), [u8; 6]); 8] = [
            (1, (3, 2), [0, 1, 2, 3, 4, 5]),
            (2, (3, 2), [2, 1, 0, 5, 4, 3]),
            (3, (3, 2), [5, 4, 3, 2, 1, 0]),
            (4, (3, 2), [3, 4, 5, 0, 1, 2]),
            (5, (2, 3), [0, 3, 1, 4, 2, 5]),
            (6, (2, 3), [3, 0, 4, 1, 5, 2]),
            (7, (2, 3), [5, 2, 4, 1, 3, 0]),
            (8, (2, 3), [2, 5, 1, 4, 0, 3]),
        ];
        for (orientation, dimensions, expected) in cases {
            let (w, h, out) = apply_orientation(orientation, 3, 2, data.clone());
            assert_eq!((w, h), dimensions, "orientation {orientation}");
            assert_eq!(first(&out), expected, "orientation {orientation}");
        }
    }

    fn reference_orientation(
        orientation: u8,
        width: u32,
        height: u32,
        data: &[u8],
    ) -> (u32, u32, Vec<u8>) {
        if !(2..=8).contains(&orientation) {
            return (width, height, data.to_vec());
        }
        let (w, h) = (width as usize, height as usize);
        let (out_w, out_h) = oriented_dimensions(orientation, width, height);
        let mut out = vec![0; data.len()];
        let mut dst = 0;
        for oy in 0..out_h as usize {
            for ox in 0..out_w as usize {
                let (sx, sy) = match orientation {
                    2 => (w - 1 - ox, oy),
                    3 => (w - 1 - ox, h - 1 - oy),
                    4 => (ox, h - 1 - oy),
                    5 => (oy, ox),
                    6 => (oy, h - 1 - ox),
                    7 => (w - 1 - oy, h - 1 - ox),
                    _ => (w - 1 - oy, ox),
                };
                let src = (sy * w + sx) * 4;
                out[dst..dst + 4].copy_from_slice(&data[src..src + 4]);
                dst += 4;
            }
        }
        (out_w, out_h, out)
    }

    #[test]
    fn matches_reference_for_all_sizes_and_orientations() {
        let mut state = 1u32;
        for (width, height) in [
            (1, 1),
            (3, 2),
            (7, 9),
            (8, 8),
            (15, 17),
            (16, 16),
            (33, 25),
            (64, 48),
        ] {
            let data: Vec<u8> = (0..width * height * 4)
                .map(|_| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    (state >> 16) as u8
                })
                .collect();
            for orientation in 1..=8 {
                assert_eq!(
                    apply_orientation(orientation, width, height, data.clone()),
                    reference_orientation(orientation, width, height, &data),
                    "{width}x{height} orientation {orientation}"
                );
            }
        }
    }
}
