//! Detection of PDF files and of the version in their header.

use std::fmt;
use std::io;
use std::path::Path;

use crate::source::{ByteSource, FileSource, read_prefix};

/// The PDF specification lets a header start anywhere in the first 1024 bytes.
const HEADER_SEARCH_LIMIT: usize = 1024;
const HEADER_MAGIC: &[u8] = b"%PDF-";
/// The length of a header with its version, for example `%PDF-1.7`.
const HEADER_LEN: usize = HEADER_MAGIC.len() + 3;

/// The number of leading bytes that [`detect`] and [`detect_version`] read:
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

crate::macros::define_formats! {
    /// A PDF format that [`detect`] can identify.
    pub enum PdfFormat {
        /// Portable Document Format.
        Pdf => ("pdf", "application/pdf", ["pdf"]),
    }
}

/// The number of leading bytes that [`detect`] needs to give its final result
/// for this input. The value is always [`HEADER_PREFIX_LEN`] (1031 bytes).
/// The other families have a function with the same name whose value can
/// grow when more bytes are available.
pub fn detect_prefix_len(_data: &[u8]) -> usize {
    HEADER_PREFIX_LEN
}

/// Identifies a PDF file from the leading bytes of `source`. Reads only the
/// first [`HEADER_PREFIX_LEN`] bytes.
pub fn detect_source<S: ByteSource + ?Sized>(source: &mut S) -> io::Result<Option<PdfFormat>> {
    Ok(detect_version_source(source)?.map(|_| PdfFormat::Pdf))
}

/// Identifies a PDF file from the leading bytes of the file at `path`. Reads
/// only the first [`HEADER_PREFIX_LEN`] bytes.
pub fn detect_file(path: impl AsRef<Path>) -> io::Result<Option<PdfFormat>> {
    detect_source(&mut FileSource::open(path)?)
}

/// Reads the version from the `%PDF-M.m` header of `source`. Reads only the
/// first [`HEADER_PREFIX_LEN`] bytes.
pub fn detect_version_source<S: ByteSource + ?Sized>(
    source: &mut S,
) -> io::Result<Option<PdfVersion>> {
    Ok(detect_version(&read_prefix(source, detect_prefix_len)?))
}

/// Reads the version from the `%PDF-M.m` header of the file at `path`. Reads
/// only the first [`HEADER_PREFIX_LEN`] bytes.
pub fn detect_version_file(path: impl AsRef<Path>) -> io::Result<Option<PdfVersion>> {
    detect_version_source(&mut FileSource::open(path)?)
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
    let window = data.get(..HEADER_PREFIX_LEN).unwrap_or(data);
    // The positions where a whole header can start.
    let starts = window
        .len()
        .saturating_sub(HEADER_LEN - 1)
        .min(HEADER_SEARCH_LIMIT);
    // Most data has no `%`, so look for it in blocks first. The check of a
    // block has no branches, so the compiler vectorizes it.
    const BLOCK: usize = 32;
    let searched = window.get(..starts).unwrap_or_default();
    for (block_index, block) in searched.chunks(BLOCK).enumerate() {
        if !block
            .iter()
            .fold(false, |found, &byte| found | (byte == b'%'))
        {
            continue;
        }
        for (offset, _) in block.iter().enumerate().filter(|(_, byte)| **byte == b'%') {
            let start = block_index * BLOCK + offset;
            if let Some(version) = window.get(start..start + HEADER_LEN).and_then(parse_header) {
                return Some(version);
            }
        }
    }
    None
}

/// Reads the version of a header of [`HEADER_LEN`] bytes.
fn parse_header(candidate: &[u8]) -> Option<PdfVersion> {
    match *candidate {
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
    }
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

    /// The search of each position, without the block check.
    fn reference_version(data: &[u8]) -> Option<PdfVersion> {
        let window = &data[..data.len().min(HEADER_PREFIX_LEN)];
        window
            .windows(HEADER_LEN)
            .take(HEADER_SEARCH_LIMIT)
            .find_map(parse_header)
    }

    #[test]
    fn block_search_matches_the_reference() {
        let mut state = 0x1234_5678_u32;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let bytes = b"%PDF-1.7x9 ";
        for _ in 0..3000 {
            let len = (next() % 1100) as usize;
            let mut data: Vec<u8> = (0..len)
                .map(|_| bytes[(next() % bytes.len() as u32) as usize])
                .collect();
            if len >= HEADER_LEN && next() % 2 == 0 {
                let start = (next() as usize) % (len - HEADER_LEN + 1);
                data[start..start + HEADER_LEN].copy_from_slice(b"%PDF-2.0");
            }
            assert_eq!(detect_version(&data), reference_version(&data), "{data:?}");
        }
        for start in 1000..1030 {
            let mut data = vec![b'%'; start];
            data.extend_from_slice(b"%PDF-1.4");
            for len in start..=data.len() {
                assert_eq!(
                    detect_version(&data[..len]),
                    reference_version(&data[..len])
                );
            }
        }
    }
    use crate::source::CountingSource;

    #[test]
    fn reads_version() {
        for (data, version) in detect_cases() {
            assert_eq!(detect_version(&data), Some(version), "{version}");
            assert_eq!(detect(&data), Some(PdfFormat::Pdf));
        }
        assert_eq!(PdfVersion { major: 1, minor: 7 }.to_string(), "1.7");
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
        assert_eq!(
            detect_source(&mut data.as_slice()).unwrap(),
            Some(PdfFormat::Pdf)
        );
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
