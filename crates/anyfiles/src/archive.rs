//! Detection of archive and compression formats.

use std::io;
use std::path::Path;

use crate::office::{self, LOCAL_FILE_HEADER_SIGNATURE};
use crate::source::{ByteSource, FileSource, MAX_PREFIX_LEN, read_prefix};

crate::macros::define_formats! {
    /// An archive or compression format that [`detect`] can identify.
    pub enum ArchiveFormat {
        /// ZIP archive. A ZIP archive that the office family identifies, for
        /// example a DOCX file, is not a ZIP archive of this family.
        Zip => ("zip", "application/zip", ["zip"]),
        /// POSIX (ustar) or GNU tar archive.
        Tar => ("tar", "application/x-tar", ["tar"]),
        /// gzip stream.
        Gzip => ("gzip", "application/gzip", ["gz", "tgz"]),
        /// bzip2 stream.
        Bzip2 => ("bzip2", "application/x-bzip2", ["bz2", "tbz2"]),
        /// XZ stream.
        Xz => ("xz", "application/x-xz", ["xz", "txz"]),
        /// Zstandard frame.
        Zstd => ("zstd", "application/zstd", ["zst", "tzst"]),
        /// LZ4 frame.
        Lz4 => ("lz4", "application/x-lz4", ["lz4"]),
        /// 7z archive.
        SevenZ => ("7z", "application/x-7z-compressed", ["7z"]),
        /// RAR archive, version 4 or 5.
        Rar => ("rar", "application/vnd.rar", ["rar"]),
    }
}

/// The end of central directory record. An empty ZIP archive starts with it.
const ZIP_END_OF_CENTRAL_DIRECTORY: &[u8] = b"PK\x05\x06";
const GZIP_MAGIC: &[u8] = b"\x1f\x8b\x08";
const XZ_MAGIC: &[u8] = b"\xfd7zXZ\0";
const ZSTD_MAGIC: &[u8] = b"\x28\xb5\x2f\xfd";
const LZ4_MAGIC: &[u8] = b"\x04\x22\x4d\x18";
const SEVEN_Z_MAGIC: &[u8] = b"7z\xbc\xaf\x27\x1c";
const RAR4_MAGIC: &[u8] = b"Rar!\x1a\x07\0";
const RAR5_MAGIC: &[u8] = b"Rar!\x1a\x07\x01\0";
/// The magic number of the first block of a bzip2 stream (the digits of pi).
const BZIP2_BLOCK_MAGIC: &[u8] = b"\x31\x41\x59\x26\x53\x59";
/// The magic number of the end of a bzip2 stream (the square root of pi). An
/// empty stream has no block.
const BZIP2_END_MAGIC: &[u8] = b"\x17\x72\x45\x38\x50\x90";
/// The offset of the `magic` field in the header of a tar entry.
const TAR_MAGIC_OFFSET: usize = 257;
/// The `magic` field of a POSIX tar header, also the start of the GNU one.
const TAR_MAGIC: &[u8] = b"ustar";

/// The number of leading bytes that [`detect`] needs for the formats other
/// than ZIP: the end of the `magic` field of a tar header.
const DETECT_PREFIX_LEN: usize = TAR_MAGIC_OFFSET + TAR_MAGIC.len();

/// The number of leading bytes that [`detect`] needs to give its final result
/// for this input. The value can grow when more bytes are available.
///
/// The value is at least 262 bytes. For a ZIP archive, it is the value of
/// [`office::detect_prefix_len`], because [`detect`] uses the office family
/// to reject office documents. The maximum value is 16 MiB.
pub fn detect_prefix_len(data: &[u8]) -> usize {
    let zip_len = if data.starts_with(LOCAL_FILE_HEADER_SIGNATURE) {
        office::detect_prefix_len(data)
    } else {
        0
    };
    zip_len.clamp(DETECT_PREFIX_LEN, MAX_PREFIX_LEN)
}

/// Identifies the archive or compression format of `source`. Reads the
/// leading bytes that [`detect_prefix_len`] asks for, and may check the ZIP
/// central directory to rule out Office documents.
pub fn detect_source<S: ByteSource + ?Sized>(source: &mut S) -> io::Result<Option<ArchiveFormat>> {
    let data = read_prefix(source, detect_prefix_len)?;
    if data.starts_with(LOCAL_FILE_HEADER_SIGNATURE) {
        let office_format = office::detect_zip_source(source, &data)?;
        return Ok(office_format.is_none().then_some(ArchiveFormat::Zip));
    }
    Ok(detect_non_local_zip(&data))
}

/// Identifies the archive or compression format of the file at `path`.
/// See [`detect_source`].
pub fn detect_file(path: impl AsRef<Path>) -> io::Result<Option<ArchiveFormat>> {
    detect_source(&mut FileSource::open(path)?)
}

/// Identifies the archive or compression format of `data` from its leading
/// bytes.
///
/// The first 262 bytes of a file are enough for every supported format,
/// except ZIP. For a ZIP archive, `data` must contain the bytes that
/// [`office::detect`] needs: this function returns `None` for an archive
/// that the office family identifies, for example a DOCX file.
pub fn detect(data: &[u8]) -> Option<ArchiveFormat> {
    if data.starts_with(LOCAL_FILE_HEADER_SIGNATURE) {
        return office::detect(data).is_none().then_some(ArchiveFormat::Zip);
    }
    detect_non_local_zip(data)
}

fn detect_non_local_zip(data: &[u8]) -> Option<ArchiveFormat> {
    if data.starts_with(ZIP_END_OF_CENTRAL_DIRECTORY) {
        return Some(ArchiveFormat::Zip);
    }
    if data.starts_with(GZIP_MAGIC) {
        return Some(ArchiveFormat::Gzip);
    }
    if is_bzip2(data) {
        return Some(ArchiveFormat::Bzip2);
    }
    if data.starts_with(XZ_MAGIC) {
        return Some(ArchiveFormat::Xz);
    }
    if data.starts_with(ZSTD_MAGIC) {
        return Some(ArchiveFormat::Zstd);
    }
    if data.starts_with(LZ4_MAGIC) {
        return Some(ArchiveFormat::Lz4);
    }
    if data.starts_with(SEVEN_Z_MAGIC) {
        return Some(ArchiveFormat::SevenZ);
    }
    if data.starts_with(RAR4_MAGIC) || data.starts_with(RAR5_MAGIC) {
        return Some(ArchiveFormat::Rar);
    }
    // A tar archive has no magic number at offset 0. The first 100 bytes
    // are the name of the first entry.
    if data.get(TAR_MAGIC_OFFSET..DETECT_PREFIX_LEN) == Some(TAR_MAGIC) {
        return Some(ArchiveFormat::Tar);
    }
    None
}

/// Checks the `BZh` signature, the block size digit, and the magic number of
/// the first block or of the end of the stream.
fn is_bzip2(data: &[u8]) -> bool {
    data.starts_with(b"BZh")
        && data
            .get(3)
            .is_some_and(|level| (b'1'..=b'9').contains(level))
        && matches!(data.get(4..10), Some(magic) if magic == BZIP2_BLOCK_MAGIC || magic == BZIP2_END_MAGIC)
}

/// Returns the detection samples of the archive family.
#[cfg(test)]
pub(crate) fn detect_cases() -> Vec<(Vec<u8>, ArchiveFormat)> {
    let mut tar = vec![0u8; 512];
    tar[..9].copy_from_slice(b"hello.txt");
    tar[257..265].copy_from_slice(b"ustar\x0000");
    let mut gnu_tar = vec![0u8; 512];
    gnu_tar[..9].copy_from_slice(b"hello.txt");
    gnu_tar[257..265].copy_from_slice(b"ustar  \0");

    let cases: &[(&[u8], ArchiveFormat)] = &[
        (
            &office::zip_archive(&[(b"readme.txt", b"hello")]),
            ArchiveFormat::Zip,
        ),
        (b"PK\x05\x06\0\0\0\0\0\0\0\0", ArchiveFormat::Zip),
        (&tar, ArchiveFormat::Tar),
        (&gnu_tar, ArchiveFormat::Tar),
        (b"\x1f\x8b\x08\0\0\0\0\0\0\x03", ArchiveFormat::Gzip),
        (b"BZh91AY&SY", ArchiveFormat::Bzip2),
        (b"BZh9\x17\x72\x45\x38\x50\x90", ArchiveFormat::Bzip2),
        (b"\xfd7zXZ\0\0\x04", ArchiveFormat::Xz),
        (b"\x28\xb5\x2f\xfd\x24\x05", ArchiveFormat::Zstd),
        (b"\x04\x22\x4d\x18\x64\x40", ArchiveFormat::Lz4),
        (b"7z\xbc\xaf\x27\x1c\0\x04", ArchiveFormat::SevenZ),
        (b"Rar!\x1a\x07\0\xcf", ArchiveFormat::Rar),
        (b"Rar!\x1a\x07\x01\0\x33", ArchiveFormat::Rar),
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
    fn rejects_office_documents() {
        for (data, format) in office::detect_cases() {
            assert_eq!(detect(&data), None, "{format}");
        }
    }

    #[test]
    fn reads_only_the_prefix() {
        let mut data = b"\x1f\x8b\x08\0".to_vec();
        data.resize(100_000, 0);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(
            detect_source(&mut source).unwrap(),
            Some(ArchiveFormat::Gzip)
        );
        assert_eq!(source.bytes_read(), 262);
    }

    #[test]
    fn reads_zip_entries_like_the_office_family() {
        let content = vec![b'x'; 10_000];
        let data = office::zip_archive(&[
            (b"[Content_Types].xml", &content),
            (b"word/document.xml", &content),
        ]);
        assert_eq!(detect_prefix_len(&data), office::detect_prefix_len(&data));
        assert!(detect_prefix_len(&data) > 10_000);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), None);
    }

    /// The result of `detect_source` on each prefix of an archive is the
    /// result of `detect` on that prefix.
    #[test]
    fn source_matches_detect_on_each_prefix() {
        let archives = [
            office::zip_archive(&[(b"readme.txt", b"hello"), (b"other.txt", &[b'o'; 80])]),
            office::zip_archive(&[(b"a.txt", &[b'a'; 300]), (b"word/document.xml", b"<w/>")]),
        ];
        for archive in &archives {
            for len in 0..=archive.len() {
                let data = &archive[..len];
                let mut source = CountingSource::new(data);
                assert_eq!(detect_source(&mut source).unwrap(), detect(data), "{len}");
                assert!(source.end() as usize <= detect_prefix_len(data).min(len));
            }
        }
    }

    #[test]
    fn rejects_unknown_data() {
        assert_eq!(detect(b""), None);
        assert_eq!(detect(&[0u8; 512]), None);
        assert_eq!(detect(b"\x89PNG\r\n\x1a\n"), None);
        // A gzip header with a archive method other than deflate.
        assert_eq!(detect(b"\x1f\x8b\x07\0"), None);
        // A bzip2 signature with no block size digit or no block magic.
        assert_eq!(detect(b"BZh0\x31\x41\x59\x26\x53\x59"), None);
        assert_eq!(detect(b"BZh9plain text"), None);
        assert_eq!(detect(b"Rar!\x1a\x07\x02\0"), None);
        // The `ustar` magic number at a different offset.
        let mut tar = vec![0u8; 512];
        tar[256..261].copy_from_slice(b"ustar");
        assert_eq!(detect(&tar), None);
    }
}
