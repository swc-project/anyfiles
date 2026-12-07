//! EXIF orientation: parsing and application to RGBA pixels.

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
    data: Vec<u8>,
) -> (u32, u32, Vec<u8>) {
    if !(2..=8).contains(&orientation) {
        return (width, height, data);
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
}
