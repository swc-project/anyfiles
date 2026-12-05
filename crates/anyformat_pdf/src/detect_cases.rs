// The detection samples of the pdf family: the leading bytes of a file of
// each format, and the version that `detect_version` returns for them.
//
// The tests of this crate and the tests of the `anyformat` crate include this
// file with `include!`. The include site must import `PdfVersion`.

/// Returns the detection samples of the PDF family.
pub(super) fn detect_cases() -> Vec<(Vec<u8>, PdfVersion)> {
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
