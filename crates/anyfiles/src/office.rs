//! Detection of office document formats.

mod zip;

use std::io;
use std::path::Path;

use crate::source::{ByteSource, FileSource, MAX_PREFIX_LEN, read_prefix};

crate::macros::define_formats! {
    /// An office document format that [`detect`] can identify.
    pub enum OfficeFormat {
        /// Office Open XML word processing document.
        Docx => (
            "docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            ["docx"]
        ),
        /// Office Open XML spreadsheet.
        Xlsx => (
            "xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            ["xlsx"]
        ),
        /// Office Open XML presentation.
        Pptx => (
            "pptx",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            ["pptx"]
        ),
        /// OpenDocument text document.
        Odt => ("odt", "application/vnd.oasis.opendocument.text", ["odt"]),
        /// OpenDocument spreadsheet.
        Ods => ("ods", "application/vnd.oasis.opendocument.spreadsheet", ["ods"]),
        /// OpenDocument presentation.
        Odp => ("odp", "application/vnd.oasis.opendocument.presentation", ["odp"]),
        /// Compound File Binary, the container of legacy `.doc`, `.xls`, and
        /// `.ppt` files.
        Cfb => ("cfb", "application/x-cfb", ["doc", "xls", "ppt"]),
        /// Rich Text Format.
        Rtf => ("rtf", "application/rtf", ["rtf"]),
    }
}

const CFB_MAGIC: &[u8] = b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1";

/// The smallest number of leading bytes that [`detect_prefix_len`] returns.
const DETECT_PREFIX_LEN: usize = 64;

/// The number of leading bytes that [`detect`] needs to give its final result
/// for this input. The value can grow when more bytes are available.
///
/// For a ZIP archive, the value is the end of the local file headers and the
/// entries up to the first entry that identifies the format. The value is at
/// least 64 bytes. The maximum value is 16 MiB.
pub fn detect_prefix_len(data: &[u8]) -> usize {
    let zip_len = if data.starts_with(zip::LOCAL_FILE_HEADER_SIGNATURE) {
        zip::detect_prefix_len(data, |name| entry_format(name).is_some())
    } else {
        0
    };
    zip_len.clamp(DETECT_PREFIX_LEN, MAX_PREFIX_LEN)
}

/// Identifies the office document format of `source`. Reads only the leading
/// bytes that [`detect_prefix_len`] asks for.
pub fn detect_source<S: ByteSource + ?Sized>(source: &mut S) -> io::Result<Option<OfficeFormat>> {
    Ok(detect(&read_prefix(source, detect_prefix_len)?))
}

/// Identifies the office document format of the file at `path`. Reads only
/// the leading bytes that [`detect_prefix_len`] asks for.
pub fn detect_file(path: impl AsRef<Path>) -> io::Result<Option<OfficeFormat>> {
    detect_source(&mut FileSource::open(path)?)
}

/// Returns the format that the name of a ZIP entry identifies. The
/// `mimetype` entry of OpenDocument is not handled here, because its contents
/// identify the format.
fn entry_format(name: &[u8]) -> Option<OfficeFormat> {
    if name.starts_with(b"word/") {
        return Some(OfficeFormat::Docx);
    }
    if name.starts_with(b"xl/") {
        return Some(OfficeFormat::Xlsx);
    }
    if name.starts_with(b"ppt/") {
        return Some(OfficeFormat::Pptx);
    }
    None
}

/// Identifies the office document format of `data` from its leading bytes.
///
/// For ZIP-based formats, `data` must contain the local file headers up to
/// the first entry that identifies the format. Office applications write that
/// entry near the start of the file, so the first few kilobytes are usually
/// enough.
pub fn detect(data: &[u8]) -> Option<OfficeFormat> {
    if data.starts_with(CFB_MAGIC) {
        return Some(OfficeFormat::Cfb);
    }
    if data.starts_with(b"{\\rtf") {
        return Some(OfficeFormat::Rtf);
    }
    if data.starts_with(zip::LOCAL_FILE_HEADER_SIGNATURE) {
        return detect_zip(data);
    }
    None
}

fn detect_zip(data: &[u8]) -> Option<OfficeFormat> {
    for entry in zip::LocalEntries::new(data) {
        // OpenDocument stores its MIME type uncompressed in the first entry.
        if entry.name == zip::MIMETYPE {
            return match entry.stored_data()? {
                b"application/vnd.oasis.opendocument.text" => Some(OfficeFormat::Odt),
                b"application/vnd.oasis.opendocument.spreadsheet" => Some(OfficeFormat::Ods),
                b"application/vnd.oasis.opendocument.presentation" => Some(OfficeFormat::Odp),
                _ => None,
            };
        }
        if let Some(format) = entry_format(entry.name) {
            return Some(format);
        }
    }
    None
}

/// Returns the local file headers and the stored data of a ZIP archive with
/// `entries`, without the central directory.
#[cfg(test)]
pub(crate) fn zip_archive(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, content) in entries {
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let size = u32::try_from(content.len()).unwrap().to_le_bytes();
        out.extend_from_slice(&size);
        out.extend_from_slice(&size);
        out.extend_from_slice(&u16::try_from(name.len()).unwrap().to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(name);
        out.extend_from_slice(content);
    }
    out
}

/// Returns the detection samples of the office family.
#[cfg(test)]
pub(crate) fn detect_cases() -> Vec<(Vec<u8>, OfficeFormat)> {
    vec![
        (
            zip_archive(&[
                (b"[Content_Types].xml", b"<Types/>"),
                (b"_rels/.rels", b"<Relationships/>"),
                (b"word/document.xml", b"<w:document/>"),
            ]),
            OfficeFormat::Docx,
        ),
        (
            zip_archive(&[(b"xl/workbook.xml", b"")]),
            OfficeFormat::Xlsx,
        ),
        (
            zip_archive(&[(b"ppt/presentation.xml", b"")]),
            OfficeFormat::Pptx,
        ),
        (
            zip_archive(&[(b"mimetype", b"application/vnd.oasis.opendocument.text")]),
            OfficeFormat::Odt,
        ),
        (
            zip_archive(&[(
                b"mimetype",
                b"application/vnd.oasis.opendocument.spreadsheet",
            )]),
            OfficeFormat::Ods,
        ),
        (
            zip_archive(&[(
                b"mimetype",
                b"application/vnd.oasis.opendocument.presentation",
            )]),
            OfficeFormat::Odp,
        ),
        (
            b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1".to_vec(),
            OfficeFormat::Cfb,
        ),
        (b"{\\rtf1\\ansi".to_vec(), OfficeFormat::Rtf),
    ]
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
    fn reads_entries_up_to_identifying_entry() {
        let content = vec![b'x'; 10_000];
        let data = zip_archive(&[
            (b"[Content_Types].xml", &content),
            (b"_rels/.rels", b"<Relationships/>"),
            (b"word/document.xml", &content),
            (b"word/styles.xml", &content),
        ]);
        let name_end = data
            .windows(17)
            .position(|window| window == b"word/document.xml")
            .unwrap()
            + 17;
        assert_eq!(detect_prefix_len(&data), name_end);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(
            detect_source(&mut source).unwrap(),
            Some(OfficeFormat::Docx)
        );
        assert_eq!(source.end(), name_end as u64);
    }

    #[test]
    fn reads_mimetype_contents() {
        let data = zip_archive(&[
            (b"mimetype", b"application/vnd.oasis.opendocument.text"),
            (b"content.xml", &[b'x'; 10_000]),
        ]);
        // The header, the name, and the contents of the `mimetype` entry.
        assert_eq!(detect_prefix_len(&data), 30 + 8 + 39);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), Some(OfficeFormat::Odt));
        assert_eq!(source.bytes_read(), 77);
    }

    /// The result of `detect_source` on each prefix of an archive is the
    /// result of `detect` on that prefix.
    #[test]
    fn source_matches_detect_on_each_prefix() {
        let archives = [
            zip_archive(&[
                (b"[Content_Types].xml", b"<Types/>"),
                (b"_rels/.rels", &[b'r'; 100]),
                (b"xl/workbook.xml", b"<workbook/>"),
            ]),
            zip_archive(&[
                (
                    b"mimetype",
                    b"application/vnd.oasis.opendocument.spreadsheet",
                ),
                (b"content.xml", b"<x/>"),
            ]),
            zip_archive(&[(b"readme.txt", b"hello"), (b"other.txt", &[b'o'; 80])]),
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
        assert_eq!(detect(&zip_archive(&[(b"readme.txt", b"hello")])), None);
        assert_eq!(
            detect(&zip_archive(&[(
                b"mimetype",
                b"application/vnd.oasis.opendocument.text-template"
            )])),
            None
        );
        assert_eq!(detect(b"PK\x03\x04\x14\0"), None);
    }
}
