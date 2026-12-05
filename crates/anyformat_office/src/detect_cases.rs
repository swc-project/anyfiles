// The detection samples of the office family: the leading bytes of a file of
// each format, and the format that `detect` returns for them.
//
// The tests of this crate and the tests of the `anyformat` crate include this
// file with `include!`. The include site must import `OfficeFormat`.

/// Returns the local file headers and the stored data of a ZIP archive with
/// `entries`, without the central directory.
pub(super) fn zip(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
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
pub(super) fn detect_cases() -> Vec<(Vec<u8>, OfficeFormat)> {
    vec![
        (
            zip(&[
                (b"[Content_Types].xml", b"<Types/>"),
                (b"_rels/.rels", b"<Relationships/>"),
                (b"word/document.xml", b"<w:document/>"),
            ]),
            OfficeFormat::Docx,
        ),
        (zip(&[(b"xl/workbook.xml", b"")]), OfficeFormat::Xlsx),
        (zip(&[(b"ppt/presentation.xml", b"")]), OfficeFormat::Pptx),
        (
            zip(&[(b"mimetype", b"application/vnd.oasis.opendocument.text")]),
            OfficeFormat::Odt,
        ),
        (
            zip(&[(
                b"mimetype",
                b"application/vnd.oasis.opendocument.spreadsheet",
            )]),
            OfficeFormat::Ods,
        ),
        (
            zip(&[(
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
