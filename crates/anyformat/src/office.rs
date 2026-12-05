//! Detection of office document formats.

mod zip;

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
        if entry.name == b"mimetype" {
            return match entry.stored_data()? {
                b"application/vnd.oasis.opendocument.text" => Some(OfficeFormat::Odt),
                b"application/vnd.oasis.opendocument.spreadsheet" => Some(OfficeFormat::Ods),
                b"application/vnd.oasis.opendocument.presentation" => Some(OfficeFormat::Odp),
                _ => None,
            };
        }
        if entry.name.starts_with(b"word/") {
            return Some(OfficeFormat::Docx);
        }
        if entry.name.starts_with(b"xl/") {
            return Some(OfficeFormat::Xlsx);
        }
        if entry.name.starts_with(b"ppt/") {
            return Some(OfficeFormat::Pptx);
        }
    }
    None
}

/// Returns the local file headers and the stored data of a ZIP archive with
/// `entries`, without the central directory.
#[cfg(test)]
fn zip_archive(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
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

    #[test]
    fn detects_formats() {
        for (data, format) in detect_cases() {
            assert_eq!(detect(&data), Some(format), "{format}");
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
