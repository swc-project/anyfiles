//! ISO base media file format (ISO/IEC 14496-12) helpers.

use crate::{FourCc, read_fourcc, read_u32_be};

/// The contents of a leading `ftyp` box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileType<'a> {
    /// The major brand, for example `isom`, `avif`, or `M4A `.
    pub major_brand: FourCc,
    /// The minor version of the major brand.
    pub minor_version: u32,
    compatible_brands: &'a [u8],
}

impl<'a> FileType<'a> {
    /// Parses the `ftyp` box at the start of `data`.
    ///
    /// Returns `None` when `data` does not start with a valid `ftyp` box. A
    /// box that is cut off by the end of `data` is accepted, and only the
    /// compatible brands that are present are returned.
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        if read_fourcc(data, 4)? != *b"ftyp" {
            return None;
        }

        let size = usize::try_from(read_u32_be(data, 0)?).ok()?;
        // A size of 0 ("to end of file") or 1 (64-bit size) is not valid for
        // an `ftyp` box, and the header plus the brand fields take 16 bytes.
        if size < 16 {
            return None;
        }

        let major_brand = read_fourcc(data, 8)?;
        let minor_version = read_u32_be(data, 12)?;
        let end = size.min(data.len());
        let compatible_brands = data.get(16..end)?;

        Some(Self {
            major_brand,
            minor_version,
            compatible_brands,
        })
    }

    /// Returns the compatible brands listed in the box.
    pub fn compatible_brands(&self) -> impl Iterator<Item = FourCc> + 'a {
        self.compatible_brands.as_chunks::<4>().0.iter().copied()
    }

    /// Returns the major brand followed by the compatible brands.
    pub fn brands(&self) -> impl Iterator<Item = FourCc> + 'a {
        std::iter::once(self.major_brand).chain(self.compatible_brands())
    }

    /// Returns `true` when the major brand or a compatible brand is `brand`.
    pub fn has_brand(&self, brand: &FourCc) -> bool {
        self.brands().any(|b| b == *brand)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ftyp() {
        let data = b"\x00\x00\x00\x1cftypavif\x00\x00\x00\x00avifmif1miaf";
        let ftyp = FileType::parse(data).unwrap();
        assert_eq!(&ftyp.major_brand, b"avif");
        assert_eq!(ftyp.minor_version, 0);
        assert!(ftyp.compatible_brands().eq([*b"avif", *b"mif1", *b"miaf"]));
        assert!(ftyp.has_brand(b"miaf"));
        assert!(!ftyp.has_brand(b"heic"));
    }

    #[test]
    fn accepts_truncated_box() {
        let data = b"\x00\x00\x00\x20ftypisom\x00\x00\x02\x00isomis";
        let ftyp = FileType::parse(data).unwrap();
        assert!(ftyp.compatible_brands().eq([*b"isom"]));
    }

    #[test]
    fn rejects_other_boxes() {
        assert!(FileType::parse(b"\x00\x00\x00\x10moovisom\x00\x00\x00\x00").is_none());
        assert!(FileType::parse(b"\x00\x00\x00\x08ftypisom\x00\x00\x00\x00").is_none());
        assert!(FileType::parse(b"").is_none());
    }
}
