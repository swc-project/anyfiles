//! Detection of font formats.

use std::io;
use std::path::Path;

use crate::read_u32_le;
use crate::source::{ByteSource, FileSource, read_prefix};

crate::macros::define_formats! {
    /// A font format that [`detect`] can identify.
    pub enum FontFormat {
        /// OpenType or TrueType font with TrueType outlines.
        Ttf => ("ttf", "font/ttf", ["ttf"]),
        /// OpenType font with CFF outlines.
        Otf => ("otf", "font/otf", ["otf"]),
        /// TrueType or OpenType font collection.
        Ttc => ("ttc", "font/collection", ["ttc"]),
        /// Web Open Font Format 1.0.
        Woff => ("woff", "font/woff", ["woff"]),
        /// Web Open Font Format 2.0.
        Woff2 => ("woff2", "font/woff2", ["woff2"]),
        /// Embedded OpenType.
        Eot => ("eot", "application/vnd.ms-fontobject", ["eot"]),
    }
}

const EOT_VERSIONS: [u32; 3] = [0x0001_0000, 0x0002_0001, 0x0002_0002];

/// The number of leading bytes that [`detect`] needs.
const DETECT_PREFIX_LEN: usize = 64;

/// The number of leading bytes that [`detect`] needs to give its final result
/// for this input. The value is always 64 bytes. The other families have a
/// function with the same name whose value can grow when more bytes are
/// available.
pub fn detect_prefix_len(_data: &[u8]) -> usize {
    DETECT_PREFIX_LEN
}

/// Identifies the font format of `source`. Reads only the leading bytes that
/// [`detect_prefix_len`] asks for.
pub fn detect_source<S: ByteSource + ?Sized>(source: &mut S) -> io::Result<Option<FontFormat>> {
    Ok(detect(&read_prefix(source, detect_prefix_len)?))
}

/// Identifies the font format of the file at `path`. Reads only the leading
/// bytes that [`detect_prefix_len`] asks for.
pub fn detect_file(path: impl AsRef<Path>) -> io::Result<Option<FontFormat>> {
    detect_source(&mut FileSource::open(path)?)
}

/// Identifies the font format of `data` from its leading bytes.
///
/// The first 64 bytes of a file are enough for every supported format.
pub fn detect(data: &[u8]) -> Option<FontFormat> {
    if data.starts_with(b"\0\x01\0\0") || has_legacy_truetype_header(data) {
        return Some(FontFormat::Ttf);
    }
    if data.starts_with(b"OTTO") {
        return Some(FontFormat::Otf);
    }
    if data.starts_with(b"ttcf") {
        return Some(FontFormat::Ttc);
    }
    if data.starts_with(b"wOFF") {
        return Some(FontFormat::Woff);
    }
    if data.starts_with(b"wOF2") {
        return Some(FontFormat::Woff2);
    }
    // EOT has no magic number at offset 0. Check the version field and the
    // "LP" magic number at offset 34.
    if data.get(34..36) == Some(b"LP")
        && read_u32_le(data, 8).is_some_and(|version| EOT_VERSIONS.contains(&version))
    {
        return Some(FontFormat::Eot);
    }
    None
}

// The legacy signature is also a text word. Check the sfnt directory
// header before identifying it as a font.
fn has_legacy_truetype_header(data: &[u8]) -> bool {
    let Some(&[b't', b'r', b'u', b'e', a, b, c, d, e, f, g, h]) = data.get(..12) else {
        return false;
    };
    let tables = u32::from(u16::from_be_bytes([a, b]));
    let Some(selector) = tables.checked_ilog2() else {
        return false;
    };
    let search_range = 16 << selector;
    u32::from(u16::from_be_bytes([c, d])) == search_range
        && u32::from(u16::from_be_bytes([e, f])) == selector
        && u32::from(u16::from_be_bytes([g, h])) == 16 * tables - search_range
}

/// Returns the detection samples of the font family.
#[cfg(test)]
pub(crate) fn detect_cases() -> Vec<(Vec<u8>, FontFormat)> {
    let mut eot = [0u8; 36];
    eot[8..12].copy_from_slice(&0x0002_0001u32.to_le_bytes());
    eot[34..36].copy_from_slice(b"LP");

    let cases: &[(&[u8], FontFormat)] = &[
        (b"\0\x01\0\0\0\x0f\0\x80", FontFormat::Ttf),
        (b"true\0\x0f\0\x80\0\x03\0\x70", FontFormat::Ttf),
        (b"OTTO\0\x0b\0\x80", FontFormat::Otf),
        (b"ttcf\0\x01\0\0", FontFormat::Ttc),
        (b"wOFF\0\x01\0\0", FontFormat::Woff),
        (b"wOF2OTTO", FontFormat::Woff2),
        (&eot, FontFormat::Eot),
    ];
    cases
        .iter()
        .map(|(data, format)| (data.to_vec(), *format))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::CountingSource;

    #[test]
    fn detects_formats() {
        for (data, format) in detect_cases() {
            assert_eq!(detect(&data), Some(format), "{format}");
            assert_eq!(detect_source(&mut &data[..]).unwrap(), Some(format));
        }
    }

    #[test]
    fn distinguishes_a_legacy_font_from_json_true() {
        for text in [b"true".as_slice(), b"true\n", b"true           "] {
            assert_eq!(detect(text), None);
            assert_eq!(crate::detect(text), None);
        }

        let mut font = include_bytes!("../../anyfiles_font/tests/fixtures/web.ttf").to_vec();
        for signature in [b"\0\x01\0\0", b"true"] {
            font[..4].copy_from_slice(signature);
            assert_eq!(detect(&font), Some(FontFormat::Ttf));
            assert_eq!(
                crate::detect(&font),
                Some(crate::Format::Font(FontFormat::Ttf))
            );
        }
    }

    #[test]
    fn reads_only_the_prefix() {
        let mut data = b"wOF2OTTO".to_vec();
        data.resize(100_000, 0);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), Some(FontFormat::Woff2));
        assert_eq!(source.bytes_read(), 64);
    }

    #[test]
    fn rejects_unknown_data() {
        assert_eq!(detect(b""), None);
        assert_eq!(detect(&[0u8; 36]), None);
        assert_eq!(detect(b"\x89PNG\r\n\x1a\n"), None);
    }
}
