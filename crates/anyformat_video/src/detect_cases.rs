// The detection samples of the video family: the leading bytes of a file of
// each format, and the format that `detect` returns for them.
//
// The tests of this crate and the tests of the `anyformat` crate include this
// file with `include!`. The include site must import `VideoFormat`.

/// Returns the detection samples of the video family.
pub(super) fn detect_cases() -> Vec<(Vec<u8>, VideoFormat)> {
    // Two MPEG transport stream packets of 188 bytes and the first byte of a
    // third packet. Only the sync bytes are set.
    let mut ts = [0u8; 188 * 2 + 1];
    ts[0] = 0x47;
    ts[188] = 0x47;
    ts[188 * 2] = 0x47;

    let cases: &[(&[u8], VideoFormat)] = &[
        (b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2", VideoFormat::Mp4),
        (b"\0\0\0\x14ftypmp42\0\0\0\0mp42", VideoFormat::Mp4),
        (b"\0\0\0\x14ftypqt  \0\0\x02\0qt  ", VideoFormat::Mov),
        (b"\0\0\0\x14ftyp3gp5\0\0\0\0", VideoFormat::ThreeGp),
        (
            b"\x1a\x45\xdf\xa3\x9f\x42\x86\x81\x01\x42\xf7\x81\x01\x42\x82\x84webm",
            VideoFormat::Webm,
        ),
        (
            b"\x1a\x45\xdf\xa3\xa3\x42\x86\x81\x01\x42\x82\x88matroska",
            VideoFormat::Matroska,
        ),
        (b"RIFF\0\0\0\0AVI LIST", VideoFormat::Avi),
        (b"FLV\x01\x05\0\0\0\x09", VideoFormat::Flv),
        (b"\0\0\x01\xba\x44\0\x04", VideoFormat::MpegPs),
        (&ts, VideoFormat::MpegTs),
    ];
    cases
        .iter()
        .map(|(data, format)| (data.to_vec(), *format))
        .collect()
}
