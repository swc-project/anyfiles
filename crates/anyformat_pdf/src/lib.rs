//! High-performance PDF processing.

#![deny(unsafe_code)]

use std::fmt;
use std::io;
use std::path::Path;

use anyformat_core::source::{ByteSource, FileSource, read_prefix};

/// The PDF specification lets a header start anywhere in the first 1024 bytes.
const HEADER_SEARCH_LIMIT: usize = 1024;
const HEADER_MAGIC: &[u8] = b"%PDF-";
/// The length of a header with its version, for example `%PDF-1.7`.
const HEADER_LEN: usize = HEADER_MAGIC.len() + 3;

/// The number of leading bytes that [`is_pdf`] and [`detect_version`] read:
/// 1031 bytes. A header that starts at byte 1023 ends at byte 1030.
pub const HEADER_PREFIX_LEN: usize = HEADER_SEARCH_LIMIT - 1 + HEADER_LEN;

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

/// Returns `true` when `source` starts with a PDF file header. Reads only the
/// first [`HEADER_PREFIX_LEN`] bytes.
pub fn is_pdf_source<S: ByteSource + ?Sized>(source: &mut S) -> io::Result<bool> {
    Ok(detect_version_source(source)?.is_some())
}

/// Returns `true` when the file at `path` starts with a PDF file header.
/// Reads only the first [`HEADER_PREFIX_LEN`] bytes.
pub fn is_pdf_file(path: impl AsRef<Path>) -> io::Result<bool> {
    is_pdf_source(&mut FileSource::open(path)?)
}

/// Reads the version from the `%PDF-M.m` header of `source`. Reads only the
/// first [`HEADER_PREFIX_LEN`] bytes.
pub fn detect_version_source<S: ByteSource + ?Sized>(
    source: &mut S,
) -> io::Result<Option<PdfVersion>> {
    Ok(detect_version(&read_prefix(source, |_| HEADER_PREFIX_LEN)?))
}

/// Reads the version from the `%PDF-M.m` header of the file at `path`. Reads
/// only the first [`HEADER_PREFIX_LEN`] bytes.
pub fn detect_version_file(path: impl AsRef<Path>) -> io::Result<Option<PdfVersion>> {
    detect_version_source(&mut FileSource::open(path)?)
}

/// Returns `true` when `data` starts with a PDF file header.
pub fn is_pdf(data: &[u8]) -> bool {
    detect_version(data).is_some()
}

/// Reads the version from the `%PDF-M.m` header of `data`.
///
/// Returns `None` when the first 1024 bytes of `data` do not contain a PDF
/// header.
pub fn detect_version(data: &[u8]) -> Option<PdfVersion> {
    let window = &data[..data.len().min(HEADER_PREFIX_LEN)];
    window
        .windows(HEADER_LEN)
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
    use anyformat_core::source::CountingSource;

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
    fn reads_only_the_header_prefix() {
        let mut data = Vec::from([b' '; HEADER_SEARCH_LIMIT - 1]);
        data.extend_from_slice(b"%PDF-1.4\n");
        data.resize(100_000, b' ');
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(
            detect_version_source(&mut source).unwrap(),
            Some(PdfVersion { major: 1, minor: 4 })
        );
        assert_eq!(source.bytes_read(), HEADER_PREFIX_LEN as u64);
        assert_eq!(HEADER_PREFIX_LEN, 1031);
        assert!(is_pdf_source(&mut data.as_slice()).unwrap());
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
