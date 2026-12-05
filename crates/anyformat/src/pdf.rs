//! Detection of PDF files and of the version in their header.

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

crate::macros::define_formats! {
    /// A PDF format that [`detect`] can identify.
    pub enum PdfFormat {
        /// Portable Document Format.
        Pdf => ("pdf", "application/pdf", ["pdf"]),
    }
}

/// Identifies a PDF file from its leading bytes.
///
/// Returns `None` when the first 1024 bytes of `data` do not contain a PDF
/// header. Use [`detect_version`] to read the version in the header.
pub fn detect(data: &[u8]) -> Option<PdfFormat> {
    detect_version(data).map(|_| PdfFormat::Pdf)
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

/// Returns the detection samples of the PDF family.
#[cfg(test)]
pub(crate) fn detect_cases() -> Vec<(Vec<u8>, PdfVersion)> {
    // A header can follow other bytes in the first 1024 bytes.
    let mut late_header = vec![b' '; 1000];
    late_header.extend_from_slice(b"%PDF-1.4\n");

    vec![
        (
            b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec(),
            PdfVersion { major: 1, minor: 7 },
        ),
        (b"%PDF-2.0\n".to_vec(), PdfVersion { major: 2, minor: 0 }),
        (late_header, PdfVersion { major: 1, minor: 4 }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_version() {
        for (data, version) in detect_cases() {
            assert_eq!(detect_version(&data), Some(version), "{version}");
            assert_eq!(detect(&data), Some(PdfFormat::Pdf));
        }
        assert_eq!(PdfVersion { major: 1, minor: 7 }.to_string(), "1.7");
    }

    #[test]
    fn rejects_header_after_limit() {
        let mut data = Vec::from([b' '; HEADER_SEARCH_LIMIT]);
        data.extend_from_slice(b"%PDF-1.4\n");
        assert_eq!(detect(&data), None);
    }

    #[test]
    fn rejects_unknown_data() {
        assert_eq!(detect_version(b""), None);
        assert_eq!(detect_version(b"%PDF-"), None);
        assert_eq!(detect_version(b"%PDF-x.y"), None);
        assert_eq!(detect_version(b"\x89PNG\r\n\x1a\n"), None);
    }
}
