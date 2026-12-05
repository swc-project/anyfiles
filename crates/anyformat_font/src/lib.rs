//! High-performance font format processing.

#![deny(unsafe_code)]

use anyformat_core::read_u32_le;

anyformat_core::define_formats! {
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

/// Identifies the font format of `data` from its leading bytes.
pub fn detect(data: &[u8]) -> Option<FontFormat> {
    if data.starts_with(b"\0\x01\0\0") || data.starts_with(b"true") {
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

#[cfg(test)]
mod tests {
    use super::*;

    include!("detect_cases.rs");

    #[test]
    fn detects_formats() {
        for (data, format) in detect_cases() {
            assert_eq!(detect(&data), Some(format), "{format}");
        }
    }

    #[test]
    fn rejects_unknown_data() {
        assert_eq!(detect(b""), None);
        assert_eq!(detect(&[0u8; 36]), None);
        assert_eq!(detect(b"\x89PNG\r\n\x1a\n"), None);
    }
}
