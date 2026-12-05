// The detection samples of the audio family: the leading bytes of a file of
// each format, and the format that `detect` returns for them.
//
// The tests of this crate and the tests of the `anyformat` crate include this
// file with `include!`. The include site must import `AudioFormat`.

/// Returns the detection samples of the audio family.
pub(super) fn detect_cases() -> Vec<(Vec<u8>, AudioFormat)> {
    let mut ogg_opus = [0u8; 36];
    ogg_opus[..4].copy_from_slice(b"OggS");
    ogg_opus[26] = 1;
    ogg_opus[28..36].copy_from_slice(b"OpusHead");

    let cases: &[(&[u8], AudioFormat)] = &[
        (b"\xff\xfb\x90\x64", AudioFormat::Mp3),
        (
            b"ID3\x04\0\0\0\0\0\x02\0\0\xff\xfb\x90\x64",
            AudioFormat::Mp3,
        ),
        (b"ID3\x04\0\0\0\0\0\x00fLaC\0\0\0\x22", AudioFormat::Flac),
        (b"\xff\xf1\x50\x80", AudioFormat::Aac),
        (b"\0\0\0\x18ftypM4A \0\0\0\0M4A mp42", AudioFormat::M4a),
        (b"fLaC\0\0\0\x22", AudioFormat::Flac),
        (b"RIFF\x24\0\0\0WAVEfmt ", AudioFormat::Wav),
        (b"FORM\0\0\0\x2eAIFFCOMM", AudioFormat::Aiff),
        (&ogg_opus, AudioFormat::Opus),
        (
            b"OggS\0\x02\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\x1e\x01vorbis",
            AudioFormat::Ogg,
        ),
        (b"MThd\0\0\0\x06", AudioFormat::Midi),
        (b"#!AMR\n", AudioFormat::Amr),
    ];
    cases
        .iter()
        .map(|(data, format)| (data.to_vec(), *format))
        .collect()
}
