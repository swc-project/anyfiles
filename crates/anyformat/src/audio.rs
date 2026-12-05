//! Detection of audio formats.

use crate::{isobmff::FileType, read_fourcc, riff};

crate::macros::define_formats! {
    /// An audio format that [`detect`] can identify.
    pub enum AudioFormat {
        /// MPEG-1/2 Audio Layer III.
        Mp3 => ("mp3", "audio/mpeg", ["mp3"]),
        /// Advanced Audio Coding in an ADTS stream.
        Aac => ("aac", "audio/aac", ["aac"]),
        /// MPEG-4 audio (`.m4a`, `.m4b`).
        M4a => ("m4a", "audio/mp4", ["m4a", "m4b"]),
        /// Free Lossless Audio Codec.
        Flac => ("flac", "audio/flac", ["flac"]),
        /// Waveform Audio File Format.
        Wav => ("wav", "audio/wav", ["wav"]),
        /// Audio Interchange File Format, including AIFF-C.
        Aiff => ("aiff", "audio/aiff", ["aiff", "aif", "aifc"]),
        /// Opus in an Ogg container.
        Opus => ("opus", "audio/opus", ["opus"]),
        /// Ogg with a codec other than Opus, usually Vorbis.
        Ogg => ("ogg", "audio/ogg", ["ogg", "oga"]),
        /// Standard MIDI File.
        Midi => ("midi", "audio/midi", ["mid", "midi"]),
        /// Adaptive Multi-Rate audio.
        Amr => ("amr", "audio/amr", ["amr"]),
    }
}

const M4A_BRANDS: [[u8; 4]; 4] = [*b"M4A ", *b"M4B ", *b"M4P ", *b"F4A "];

/// Identifies the audio format of `data` from its leading bytes.
///
/// A leading ID3v2 tag is skipped, so `data` must contain the whole tag plus
/// a few bytes of the stream after it.
pub fn detect(data: &[u8]) -> Option<AudioFormat> {
    let data = skip_id3v2(data);

    if data.starts_with(b"fLaC") {
        return Some(AudioFormat::Flac);
    }
    if data.starts_with(b"OggS") {
        return Some(detect_ogg(data));
    }
    if riff::form_type(data) == Some(*b"WAVE") {
        return Some(AudioFormat::Wav);
    }
    if data.starts_with(b"FORM")
        && matches!(read_fourcc(data, 8), Some(t) if &t == b"AIFF" || &t == b"AIFC")
    {
        return Some(AudioFormat::Aiff);
    }
    if data.starts_with(b"MThd") {
        return Some(AudioFormat::Midi);
    }
    if data.starts_with(b"#!AMR") {
        return Some(AudioFormat::Amr);
    }
    if let Some(ftyp) = FileType::parse(data) {
        return M4A_BRANDS
            .contains(&ftyp.major_brand)
            .then_some(AudioFormat::M4a);
    }
    detect_frame_sync(data)
}

/// Returns the bytes after a leading ID3v2 tag, or `data` when there is no
/// tag.
fn skip_id3v2(data: &[u8]) -> &[u8] {
    let Some(header) = data.get(..10) else {
        return data;
    };
    if !header.starts_with(b"ID3") || header[6..10].iter().any(|b| b & 0x80 != 0) {
        return data;
    }
    // The tag size is a 28-bit "synchsafe" integer that excludes the header
    // and the optional footer.
    let size = header[6..10]
        .iter()
        .fold(0usize, |acc, &b| (acc << 7) | usize::from(b));
    let footer = if header[5] & 0x10 != 0 { 10 } else { 0 };
    data.get(10 + size + footer..).unwrap_or(&[])
}

fn detect_ogg(data: &[u8]) -> AudioFormat {
    // The first packet starts after the 27-byte page header and the segment
    // table.
    let packet = data
        .get(26)
        .and_then(|&segments| data.get(27 + usize::from(segments)..));
    match packet {
        Some(packet) if packet.starts_with(b"OpusHead") => AudioFormat::Opus,
        _ => AudioFormat::Ogg,
    }
}

fn detect_frame_sync(data: &[u8]) -> Option<AudioFormat> {
    let &[b0, b1, b2, ..] = data else {
        return None;
    };
    if b0 != 0xff {
        return None;
    }
    // ADTS: 12-bit sync word and a layer field of 0.
    if b1 & 0xf6 == 0xf0 {
        return Some(AudioFormat::Aac);
    }
    // MPEG audio: 11-bit sync word, a valid version, Layer III, and valid
    // bitrate and sample rate indexes.
    let version = (b1 >> 3) & 0b11;
    let layer = (b1 >> 1) & 0b11;
    let bitrate = b2 >> 4;
    let sample_rate = (b2 >> 2) & 0b11;
    if b1 & 0xe0 == 0xe0
        && version != 0b01
        && layer == 0b01
        && bitrate != 0xf
        && sample_rate != 0b11
    {
        return Some(AudioFormat::Mp3);
    }
    None
}

/// Returns the detection samples of the audio family.
#[cfg(test)]
pub(crate) fn detect_cases() -> Vec<(Vec<u8>, AudioFormat)> {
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
        assert_eq!(detect(b"\xff\xd8\xff\xe0"), None);
        assert_eq!(detect(b"ID3\x04\0\0\0\0\x01\0"), None);
        assert_eq!(detect(b"\0\0\0\x18ftypisom\0\0\0\0isomiso2"), None);
    }
}
