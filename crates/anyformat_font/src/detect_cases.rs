// The detection samples of the font family: the leading bytes of a file of
// each format, and the format that `detect` returns for them.
//
// The tests of this crate and the tests of the `anyformat` crate include this
// file with `include!`. The include site must import `FontFormat`.

/// Returns the detection samples of the font family.
pub(super) fn detect_cases() -> Vec<(Vec<u8>, FontFormat)> {
    let mut eot = [0u8; 36];
    eot[8..12].copy_from_slice(&0x0002_0001u32.to_le_bytes());
    eot[34..36].copy_from_slice(b"LP");

    let cases: &[(&[u8], FontFormat)] = &[
        (b"\0\x01\0\0\0\x0f\0\x80", FontFormat::Ttf),
        (b"true\0\x0f\0\x80", FontFormat::Ttf),
        (b"OTTO\0\x0b\0\x80", FontFormat::Otf),
        (b"ttcf\0\x01\0\0", FontFormat::Ttc),
        (b"wOFF\0\x01\0\0", FontFormat::Woff),
        (b"wOF2OTTO", FontFormat::Woff2),
        (&eot, FontFormat::Eot),
    ];
    cases
        .iter()
        .map(|(data, format)| (data.to_vec(), *format))
        .collect()
}
