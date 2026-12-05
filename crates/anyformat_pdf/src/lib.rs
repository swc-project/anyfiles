//! High-performance PDF processing.

#![deny(unsafe_code)]

use std::fmt;

/// The PDF specification lets a header start anywhere in the first 1024 bytes.
const HEADER_SEARCH_LIMIT: usize = 1024;
const HEADER_MAGIC: &[u8] = b"%PDF-";

/// The version in a PDF file header, for example `1.7` or `2.0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PdfVersion {
    /// The major version.
    pub major: u8,
    /// The minor version.
    pub minor: u8,
}

impl fmt::Display for PdfVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// The MIME type of PDF files.
pub const MIME_TYPE: &str = "application/pdf";

/// The usual file extensions of PDF files, without a dot.
pub const EXTENSIONS: &[&str] = &["pdf"];

/// Returns `true` when `data` starts with a PDF file header.
pub fn is_pdf(data: &[u8]) -> bool {
    detect_version(data).is_some()
}

/// Reads the version from the `%PDF-M.m` header of `data`.
///
/// Returns `None` when the first 1024 bytes of `data` do not contain a PDF
/// header.
pub fn detect_version(data: &[u8]) -> Option<PdfVersion> {
    let window = &data[..data.len().min(HEADER_SEARCH_LIMIT + HEADER_MAGIC.len() + 3)];
    window
        .windows(HEADER_MAGIC.len() + 3)
        .take(HEADER_SEARCH_LIMIT)
        .find_map(|candidate| match candidate {
            [
                b'%',
                b'P',
                b'D',
                b'F',
                b'-',
                major @ b'0'..=b'9',
                b'.',
                minor @ b'0'..=b'9',
            ] => Some(PdfVersion {
                major: major - b'0',
                minor: minor - b'0',
            }),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_version() {
        let version = detect_version(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n").unwrap();
        assert_eq!(version, PdfVersion { major: 1, minor: 7 });
        assert_eq!(version.to_string(), "1.7");
        assert_eq!(
            detect_version(b"%PDF-2.0\n"),
            Some(PdfVersion { major: 2, minor: 0 })
        );
    }

    #[test]
    fn finds_header_after_leading_bytes() {
        let mut data = Vec::from([b' '; 1000]);
        data.extend_from_slice(b"%PDF-1.4\n");
        assert!(is_pdf(&data));
    }

    #[test]
    fn rejects_header_after_limit() {
        let mut data = Vec::from([b' '; HEADER_SEARCH_LIMIT]);
        data.extend_from_slice(b"%PDF-1.4\n");
        assert!(!is_pdf(&data));
    }

    #[test]
    fn rejects_unknown_data() {
        assert_eq!(detect_version(b""), None);
        assert_eq!(detect_version(b"%PDF-"), None);
        assert_eq!(detect_version(b"%PDF-x.y"), None);
        assert_eq!(detect_version(b"\x89PNG\r\n\x1a\n"), None);
    }
}
