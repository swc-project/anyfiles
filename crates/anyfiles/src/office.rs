//! Detection of office document formats.

mod zip;

pub(crate) use zip::LOCAL_FILE_HEADER_SIGNATURE;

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

/// The number of leading bytes needed for detection from the prefix. The
/// value can grow when more bytes are available. See [`needs_zip_directory`]
/// for ZIP-based Office files that need a central directory check.
///
/// For a ZIP archive, the value is the end of the local file headers and the
/// entries up to the first entry that identifies the format: the main part of
/// a document, or an entry under `word/`, `xl/`, or `ppt/`. The value is at
/// least 64 bytes. The maximum value is 16 MiB.
pub fn detect_prefix_len(data: &[u8]) -> usize {
    let zip_len = if data.starts_with(zip::LOCAL_FILE_HEADER_SIGNATURE) {
        zip::detect_prefix_len(data, |name| entry_format(name).is_some())
    } else {
        0
    };
    zip_len.clamp(DETECT_PREFIX_LEN, MAX_PREFIX_LEN)
}

/// Identifies the office document format of `source`. Reads the leading
/// bytes that [`detect_prefix_len`] asks for. If a ZIP entry stores its
/// size in a data descriptor, also checks the central directory.
pub fn detect_source<S: ByteSource + ?Sized>(source: &mut S) -> io::Result<Option<OfficeFormat>> {
    let data = read_prefix(source, detect_prefix_len)?;
    resolve_local_detection(source, detect_local(&data))
}

/// Returns whether the local header scan of a ZIP archive does not identify
/// the office format. A ZIP data descriptor can stop the scan, or the prefix
/// can end at an entry under `word/`, `xl/`, or `ppt/` before the main part
/// of the document.
pub fn needs_zip_directory(prefix: &[u8]) -> bool {
    matches!(detect_local(prefix), LocalDetection::NeedsDirectory(_))
}

/// Identifies an office document from a ZIP prefix and, if needed, its directory.
pub(crate) fn detect_zip_source<S: ByteSource + ?Sized>(
    source: &mut S,
    prefix: &[u8],
) -> io::Result<Option<OfficeFormat>> {
    resolve_local_detection(source, detect_zip(prefix))
}

fn resolve_local_detection<S: ByteSource + ?Sized>(
    source: &mut S,
    detection: LocalDetection,
) -> io::Result<Option<OfficeFormat>> {
    match detection {
        LocalDetection::Format(format) => Ok(Some(format)),
        LocalDetection::NeedsDirectory(guess) => {
            Ok(zip::directory_format(source)?.format_or(guess))
        }
        LocalDetection::Unknown => Ok(None),
    }
}

/// Identifies the office document format of the file at `path`.
/// See [`detect_source`].
pub fn detect_file(path: impl AsRef<Path>) -> io::Result<Option<OfficeFormat>> {
    detect_source(&mut FileSource::open(path)?)
}

/// Returns the format that the main part of an Office Open XML document has.
fn main_part_format(name: &[u8]) -> Option<OfficeFormat> {
    match name {
        b"word/document.xml" => Some(OfficeFormat::Docx),
        b"xl/workbook.xml" => Some(OfficeFormat::Xlsx),
        b"ppt/presentation.xml" => Some(OfficeFormat::Pptx),
        _ => None,
    }
}

/// Returns the format that the name of a ZIP entry suggests: the entry is in
/// the directory of an Office Open XML document. The entry is the main part
/// of the document only when [`main_part_format`] returns a format. The
/// `mimetype` entry of OpenDocument is not handled here, because its contents
/// identify the format.
fn entry_format(name: &[u8]) -> Option<OfficeFormat> {
    match name.first() {
        Some(b'w') if name.starts_with(b"word/") => Some(OfficeFormat::Docx),
        Some(b'x') if name.starts_with(b"xl/") => Some(OfficeFormat::Xlsx),
        Some(b'p') if name.starts_with(b"ppt/") => Some(OfficeFormat::Pptx),
        _ => None,
    }
}

/// Identifies the office document format of `data` from its leading bytes.
///
/// For ZIP-based formats, `data` must contain the local file headers up to
/// the first entry that identifies the format. Office applications write that
/// entry near the start of the file, so the first few kilobytes are usually
/// enough. For an archive that stores entry sizes in data descriptors,
/// pass the whole file so that the central directory is available.
///
/// An entry under `word/`, `xl/`, or `ppt/` is not the main part of a
/// document. When `data` ends before the main part (`word/document.xml`,
/// `xl/workbook.xml`, or `ppt/presentation.xml`), the central directory
/// decides if `data` has it. Without a central directory, the first of these
/// entries decides.
pub fn detect(data: &[u8]) -> Option<OfficeFormat> {
    match detect_local(data) {
        LocalDetection::Format(format) => Some(format),
        LocalDetection::NeedsDirectory(guess) => detect_directory(data, guess),
        LocalDetection::Unknown => None,
    }
}

#[cold]
fn detect_directory(mut data: &[u8], guess: Option<OfficeFormat>) -> Option<OfficeFormat> {
    // Reading a slice cannot produce an I/O error.
    zip::directory_format(&mut data).map_or(guess, |directory| directory.format_or(guess))
}

enum LocalDetection {
    Format(OfficeFormat),
    /// The local headers do not tell the format. The central directory does,
    /// when it is available. Without it, the format is `guess`: the format
    /// that the first entry under an Office directory suggests.
    NeedsDirectory(Option<OfficeFormat>),
    Unknown,
}

#[inline]
fn detect_local(data: &[u8]) -> LocalDetection {
    if data.starts_with(CFB_MAGIC) {
        return LocalDetection::Format(OfficeFormat::Cfb);
    }
    if data.starts_with(b"{\\rtf") {
        return LocalDetection::Format(OfficeFormat::Rtf);
    }
    if data.starts_with(zip::LOCAL_FILE_HEADER_SIGNATURE) {
        return detect_zip(data);
    }
    LocalDetection::Unknown
}

fn detect_zip(data: &[u8]) -> LocalDetection {
    let mut entries = zip::LocalEntries::new(data);
    let mut guess = None;
    while let Some(entry) = entries.next() {
        // OpenDocument stores its MIME type uncompressed in the first entry.
        if entry.name == zip::MIMETYPE {
            return match entry.stored_data().and_then(mimetype_format) {
                Some(format) => LocalDetection::Format(format),
                _ if entry.size_in_descriptor || entries.any(|entry| entry.size_in_descriptor) => {
                    LocalDetection::NeedsDirectory(None)
                }
                _ => LocalDetection::Unknown,
            };
        }
        if let Some(format) = main_part_format(entry.name) {
            return LocalDetection::Format(format);
        }
        // An entry under `word/`, `xl/`, or `ppt/` is not the main part
        // of the document. A later entry can be.
        guess = guess.or_else(|| entry_format(entry.name));
        if entry.size_in_descriptor {
            return LocalDetection::NeedsDirectory(guess);
        }
    }
    match guess {
        Some(_) => LocalDetection::NeedsDirectory(guess),
        None => LocalDetection::Unknown,
    }
}

fn mimetype_format(data: &[u8]) -> Option<OfficeFormat> {
    Some(
        match data.strip_prefix(b"application/vnd.oasis.opendocument.")? {
            b"text" => OfficeFormat::Odt,
            b"spreadsheet" => OfficeFormat::Ods,
            b"presentation" => OfficeFormat::Odp,
            _ => return None,
        },
    )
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
    fn identifies_a_workbook_before_the_zip_extra_field() {
        let name = b"xl/workbook.xml";
        let mut data = zip_archive(&[(name, b"<workbook/>")]);
        data[28..30].copy_from_slice(&4u16.to_le_bytes());
        data.truncate(30 + name.len());
        assert_eq!(detect(&data), Some(OfficeFormat::Xlsx));
    }

    /// Returns a ZIP archive like [`zip_archive`], with a central directory.
    fn zip_with_directory(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
        let mut out = zip_archive(entries);
        let directory_start = out.len();
        let mut offset = 0u32;
        for (name, content) in entries {
            let size = u32::try_from(content.len()).unwrap().to_le_bytes();
            out.extend_from_slice(b"PK\x01\x02");
            out.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend_from_slice(&size);
            out.extend_from_slice(&size);
            out.extend_from_slice(&u16::try_from(name.len()).unwrap().to_le_bytes());
            out.extend_from_slice(&[0; 12]);
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(name);
            offset += u32::try_from(30 + name.len() + content.len()).unwrap();
        }
        let directory_len = u32::try_from(out.len() - directory_start).unwrap();
        let count = u16::try_from(entries.len()).unwrap().to_le_bytes();
        out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        out.extend_from_slice(&count);
        out.extend_from_slice(&count);
        out.extend_from_slice(&directory_len.to_le_bytes());
        out.extend_from_slice(&u32::try_from(directory_start).unwrap().to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    /// Checks the detection of `data` with every function. `expected` is the
    /// office format.
    fn assert_detects(data: &[u8], expected: Option<OfficeFormat>) {
        let archive = expected
            .is_none()
            .then_some(crate::archive::ArchiveFormat::Zip);
        let any = expected
            .map(crate::Format::Office)
            .or(archive.map(crate::Format::Archive));
        assert_eq!(detect(data), expected);
        assert_eq!(detect_source(&mut &data[..]).unwrap(), expected);
        assert_eq!(crate::archive::detect(data), archive);
        assert_eq!(
            crate::archive::detect_source(&mut &data[..]).unwrap(),
            archive
        );
        assert_eq!(crate::detect(data), any);
        assert_eq!(crate::detect_source(&mut &data[..]).unwrap(), any);

        let path = std::env::temp_dir().join(format!(
            "anyfiles-office-paths-{}-{}.zip",
            std::process::id(),
            data.len(),
        ));
        std::fs::write(&path, data).unwrap();
        let office = detect_file(&path);
        let archive_detected = crate::archive::detect_file(&path);
        let any_detected = crate::detect_file(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(office.unwrap(), expected);
        assert_eq!(archive_detected.unwrap(), archive);
        assert_eq!(any_detected.unwrap(), any);
    }

    #[test]
    fn rejects_entries_under_office_paths_without_a_main_part() {
        for name in [
            &b"word/notes.txt"[..],
            b"xl/notes.txt",
            b"ppt/notes.txt",
            b"word/_rels/document.xml.rels",
            b"xl/worksheets/sheet1.xml",
        ] {
            assert_detects(&zip_with_directory(&[(name, b"notes")]), None);
            assert_detects(
                &zip_with_directory(&[(b"readme.txt", b"hello"), (name, b"notes")]),
                None,
            );
            assert_detects(&zip_with_directory(&[(b"readme.txt", b"hello")]), None);
        }
        // An entry under another Office path is not the main part.
        assert_detects(
            &zip_with_directory(&[(b"word/notes.txt", b"a"), (b"ppt/slides.xml", b"b")]),
            None,
        );
    }

    #[test]
    fn rejects_entries_under_office_paths_with_data_descriptors() {
        use std::io::Write;

        for name in ["word/notes.txt", "xl/notes.txt", "ppt/notes.txt"] {
            let mut archive = rawzip::ZipArchiveWriter::new(Vec::new());
            let (mut entry, config) = archive.new_file(name).start().unwrap();
            let mut writer = config.wrap(&mut entry);
            writer.write_all(b"notes").unwrap();
            let (_, descriptor) = writer.finish().unwrap();
            entry.finish(descriptor).unwrap();
            assert_detects(&archive.finish().unwrap(), None);
        }
    }

    #[test]
    fn finds_the_main_part_after_other_entries_under_office_paths() {
        fn entry(name: &'static str, content: &'static str) -> (&'static [u8], &'static [u8]) {
            (name.as_bytes(), content.as_bytes())
        }
        for (entries, expected) in [
            (
                vec![
                    entry("[Content_Types].xml", "<Types/>"),
                    entry("word/_rels/document.xml.rels", "<Relationships/>"),
                    entry("word/document.xml", "<w:document/>"),
                ],
                OfficeFormat::Docx,
            ),
            (
                vec![
                    entry("xl/theme/theme1.xml", "<a:theme/>"),
                    entry("xl/worksheets/sheet1.xml", "<worksheet/>"),
                    entry("xl/workbook.xml", "<workbook/>"),
                ],
                OfficeFormat::Xlsx,
            ),
            (
                vec![
                    entry("ppt/slides/slide1.xml", "<p:sld/>"),
                    entry("ppt/presentation.xml", "<p:presentation/>"),
                ],
                OfficeFormat::Pptx,
            ),
            // The main part of another format. A prefix that ends at the
            // first entry cannot tell it, only the central directory can.
            (
                vec![
                    entry("word/notes.txt", "notes"),
                    entry("xl/workbook.xml", "<workbook/>"),
                ],
                OfficeFormat::Xlsx,
            ),
        ] {
            assert_detects(&zip_with_directory(&entries), Some(expected));
            if entries[0].0 != b"word/notes.txt" {
                assert_detects(&zip_archive(&entries), Some(expected));
            }
        }
    }

    /// A prefix that ends before the main part has no central directory. The
    /// entry under an Office path decides.
    #[test]
    fn guesses_the_format_without_a_central_directory() {
        let data = zip_archive(&[(b"word/notes.txt", b"notes")]);
        assert_eq!(detect(&data), Some(OfficeFormat::Docx));
        assert_eq!(
            detect_source(&mut &data[..]).unwrap(),
            Some(OfficeFormat::Docx)
        );
        assert!(needs_zip_directory(&data));

        let data = zip_with_directory(&[
            (b"[Content_Types].xml", b"<Types/>"),
            (b"xl/_rels/workbook.xml.rels", &[b'r'; 100]),
            (b"xl/workbook.xml", b"<workbook/>"),
        ]);
        let rels_end = data
            .windows(26)
            .position(|window| window == b"xl/_rels/workbook.xml.rels")
            .unwrap()
            + 26;
        assert_eq!(detect_prefix_len(&data), rels_end);
        assert_eq!(detect(&data[..rels_end]), Some(OfficeFormat::Xlsx));
        assert!(needs_zip_directory(&data[..rels_end]));
        assert_eq!(detect(&data), Some(OfficeFormat::Xlsx));
        assert!(!needs_zip_directory(&data));
    }

    /// The result of `detect_source` on each prefix of an archive with a
    /// central directory is the result of `detect` on that prefix.
    #[test]
    fn source_matches_detect_on_each_prefix_with_a_directory() {
        for archive in [
            zip_with_directory(&[(b"word/notes.txt", b"notes"), (b"other.txt", b"other")]),
            zip_with_directory(&[
                (b"xl/_rels/workbook.xml.rels", &[b'r'; 20]),
                (b"xl/workbook.xml", b"<workbook/>"),
            ]),
        ] {
            for len in 0..=archive.len() {
                let data = &archive[..len];
                assert_eq!(
                    detect_source(&mut &data[..]).unwrap(),
                    detect(data),
                    "{len}"
                );
            }
        }
    }

    /// Returns a local file header and the stored data of an entry with the
    /// sizes in a ZIP64 extra field, as Python writes it for `force_zip64`.
    fn zip64_entry(name: &[u8], content: &[u8]) -> Vec<u8> {
        let mut out = b"PK\x03\x04".to_vec();
        out.extend_from_slice(&[45, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&[0xff; 8]);
        out.extend_from_slice(&u16::try_from(name.len()).unwrap().to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&[1, 0, 16, 0]);
        let size = u64::try_from(content.len()).unwrap().to_le_bytes();
        out.extend_from_slice(&size);
        out.extend_from_slice(&size);
        out.extend_from_slice(content);
        out
    }

    #[test]
    fn detects_a_workbook_after_zip64_entries() {
        let mut data = zip64_entry(b"[Content_Types].xml", &[b'x'; 300]);
        data.extend(zip_archive(&[
            (b"_rels/.rels", &[b'r'; 40]),
            (b"xl/workbook.xml", b"<workbook/>"),
        ]));
        // The same archive with ordinary sizes.
        let control = zip_archive(&[
            (b"[Content_Types].xml", &[b'x'; 300]),
            (b"_rels/.rels", &[b'r'; 40]),
            (b"xl/workbook.xml", b"<workbook/>"),
        ]);
        assert_eq!(detect(&control), Some(OfficeFormat::Xlsx));

        assert_eq!(detect(&data), Some(OfficeFormat::Xlsx));
        assert_eq!(
            crate::detect(&data),
            Some(crate::Format::Office(OfficeFormat::Xlsx))
        );
        assert_eq!(crate::archive::detect(&data), None);
        let name_end = data
            .windows(15)
            .position(|w| w == b"xl/workbook.xml")
            .unwrap()
            + 15;
        assert_eq!(detect_prefix_len(&data), name_end);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(
            detect_source(&mut source).unwrap(),
            Some(OfficeFormat::Xlsx)
        );
        assert_eq!(source.end(), name_end as u64);
        assert_eq!(
            crate::detect_source(&mut data.as_slice()).unwrap(),
            Some(crate::Format::Office(OfficeFormat::Xlsx))
        );

        let path =
            std::env::temp_dir().join(format!("anyfiles-office-zip64-{}.zip", std::process::id()));
        std::fs::write(&path, &data).unwrap();
        let office = detect_file(&path);
        let any = crate::detect_file(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(office.unwrap(), Some(OfficeFormat::Xlsx));
        assert_eq!(
            any.unwrap(),
            Some(crate::Format::Office(OfficeFormat::Xlsx))
        );
    }

    #[test]
    fn keeps_a_zip64_archive_without_office_entries_as_zip() {
        let mut data = zip64_entry(b"readme.txt", b"hello");
        data.extend(zip_archive(&[(b"other.txt", b"world")]));
        assert_eq!(detect(&data), None);
        assert_eq!(
            crate::detect(&data),
            Some(crate::Format::Archive(crate::archive::ArchiveFormat::Zip))
        );
        // A ZIP64 size field without the extra field is not a valid size.
        let mut data = zip64_entry(b"readme.txt", b"hello");
        data[28..30].copy_from_slice(&0u16.to_le_bytes());
        data.drain(30 + 10..30 + 10 + 20);
        data.extend(zip_archive(&[(b"xl/workbook.xml", b"")]));
        assert_eq!(detect(&data), None);
    }

    #[test]
    fn detects_formats() {
        for (data, format) in detect_cases() {
            assert_eq!(detect(&data), Some(format), "{format}");
            assert_eq!(detect_source(&mut &data[..]).unwrap(), Some(format));
        }
    }

    #[test]
    fn detects_office_documents_with_zip_data_descriptors() {
        use std::io::Write;

        for (first_entry, mime, second_entry, expected) in [
            (
                "[Content_Types].xml",
                None,
                "word/document.xml",
                Some(OfficeFormat::Docx),
            ),
            (
                "[Content_Types].xml",
                None,
                "xl/workbook.xml",
                Some(OfficeFormat::Xlsx),
            ),
            (
                "[Content_Types].xml",
                None,
                "ppt/presentation.xml",
                Some(OfficeFormat::Pptx),
            ),
            (
                "mimetype",
                Some(OfficeFormat::Odt.mime_type()),
                "content.xml",
                Some(OfficeFormat::Odt),
            ),
            (
                "mimetype",
                Some(OfficeFormat::Ods.mime_type()),
                "content.xml",
                Some(OfficeFormat::Ods),
            ),
            (
                "mimetype",
                Some(OfficeFormat::Odp.mime_type()),
                "content.xml",
                Some(OfficeFormat::Odp),
            ),
            ("[Content_Types].xml", None, "other.xml", None),
        ] {
            let mut archive = rawzip::ZipArchiveWriter::new(Vec::new());
            let content = vec![b'x'; 256 * 1024];
            for (name, content) in [
                (first_entry, mime.map_or(content.as_slice(), str::as_bytes)),
                (second_entry, content.as_slice()),
            ] {
                let (mut entry, config) = archive.new_file(name).start().unwrap();
                let mut writer = config.wrap(&mut entry);
                writer.write_all(content).unwrap();
                let (_, descriptor) = writer.finish().unwrap();
                entry.finish(descriptor).unwrap();
            }
            let data = archive.finish().unwrap();
            assert_eq!(
                crate::detect(&data),
                expected.map_or(
                    Some(crate::Format::Archive(crate::archive::ArchiveFormat::Zip)),
                    |format| Some(crate::Format::Office(format)),
                )
            );
            assert_eq!(detect(&data), expected);
            let mut source = CountingSource::new(data.as_slice());
            assert_eq!(detect_source(&mut source).unwrap(), expected);
            assert!(source.bytes_read() < data.len() as u64);

            let path = std::env::temp_dir().join(format!(
                "anyfiles-office-descriptors-{}-{}.zip",
                std::process::id(),
                expected.is_some(),
            ));
            std::fs::write(&path, &data).unwrap();
            let office = detect_file(&path);
            let any = crate::detect_file(&path);
            let archive = crate::archive::detect_file(&path);
            std::fs::remove_file(&path).unwrap();
            assert_eq!(office.unwrap(), expected);
            let expected_archive = expected
                .is_none()
                .then_some(crate::archive::ArchiveFormat::Zip);
            assert_eq!(archive.unwrap(), expected_archive);
            let expected_any = expected
                .map(crate::Format::Office)
                .or(expected_archive.map(crate::Format::Archive));
            assert_eq!(any.unwrap(), expected_any);
        }
    }

    #[test]
    fn finds_a_workbook_after_many_directory_entries() {
        use std::io::Write;

        // The first entry has its size in a data descriptor, and does not
        // identify the format. `parts` entries come before the workbook in
        // the central directory.
        for (parts, workbook, expected) in [
            (3, true, Some(OfficeFormat::Xlsx)),
            (63, true, Some(OfficeFormat::Xlsx)),
            (64, true, Some(OfficeFormat::Xlsx)),
            (200, true, Some(OfficeFormat::Xlsx)),
            (200, false, None),
        ] {
            let mut archive = rawzip::ZipArchiveWriter::new(Vec::new());
            let names = std::iter::once("[Content_Types].xml".to_owned())
                .chain((0..parts).map(|index| format!("parts/sheet{index}.xml")))
                .chain(workbook.then(|| "xl/workbook.xml".to_owned()));
            for name in names {
                let (mut entry, config) = archive.new_file(&name).start().unwrap();
                let mut writer = config.wrap(&mut entry);
                writer.write_all(b"<x/>").unwrap();
                let (_, descriptor) = writer.finish().unwrap();
                entry.finish(descriptor).unwrap();
            }
            let data = archive.finish().unwrap();
            let archive_format = expected
                .is_none()
                .then_some(crate::archive::ArchiveFormat::Zip);
            assert_eq!(detect(&data), expected, "{parts} {workbook}");
            assert_eq!(
                detect_source(&mut data.as_slice()).unwrap(),
                expected,
                "{parts} {workbook}"
            );
            assert_eq!(crate::archive::detect(&data), archive_format);
            assert_eq!(
                crate::detect(&data),
                expected
                    .map(crate::Format::Office)
                    .or(archive_format.map(crate::Format::Archive))
            );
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
            [
                zip64_entry(b"[Content_Types].xml", &[b'x'; 100]),
                zip_archive(&[(b"xl/workbook.xml", b"<workbook/>")]),
            ]
            .concat(),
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
