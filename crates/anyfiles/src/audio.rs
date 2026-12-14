//! Detection of audio formats.

use std::io;
use std::path::Path;

use crate::source::{ByteSource, FileSource, MAX_PREFIX_LEN, read_prefix};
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
    detect_after_id3v2(skip_id3v2(data))
}

/// Identifies the audio format of `data`, the bytes after a leading ID3v2
/// tag. Unlike [`detect`], it does not skip a tag at the start of `data`.
///
/// A caller that cannot hold the whole tag can read the bytes at the end
/// offset of the tag, which [`id3v2_tag_len`] gives. [`DETECT_PREFIX_LEN`]
/// bytes are enough.
pub fn detect_after_id3v2(data: &[u8]) -> Option<AudioFormat> {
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

/// The number of bytes after a leading ID3v2 tag that [`detect`] needs.
pub const DETECT_PREFIX_LEN: usize = 4096;

/// The number of leading bytes that [`detect`] needs to give its final result
/// for this input. The value can grow when more bytes are available.
///
/// The value is 4096 bytes, plus the size of the ID3v2 tag when `data` starts
/// with an ID3v2 header. The maximum value is 16 MiB. [`detect`] cannot see
/// the stream after a larger tag in a prefix. [`detect_source`] and
/// [`detect_file`] read the bytes after such a tag at their offset, so they
/// give the same result as [`detect`] on the whole input.
pub fn detect_prefix_len(data: &[u8]) -> usize {
    id3v2_tag_len(data)
        .unwrap_or(0)
        .saturating_add(DETECT_PREFIX_LEN)
        .min(MAX_PREFIX_LEN)
}

/// Identifies the audio format of `source`. Reads only the leading bytes that
/// [`detect_prefix_len`] asks for.
pub fn detect_source<S: ByteSource + ?Sized>(source: &mut S) -> io::Result<Option<AudioFormat>> {
    let data = read_prefix(source, detect_prefix_len)?;
    match id3v2_tag_len(&data) {
        // The prefix ends inside a tag that is larger than the prefix limit.
        // The stream is after the tag.
        Some(tag_len) if data.len() < tag_len => {
            let mut rest = Vec::new();
            read_at_to(source, tag_len as u64, &mut rest, DETECT_PREFIX_LEN)?;
            Ok(detect_after_id3v2(&rest))
        }
        _ => Ok(detect(&data)),
    }
}

/// Reads up to `len` bytes of `source` from `offset` into `data`.
fn read_at_to<S: ByteSource + ?Sized>(
    source: &mut S,
    offset: u64,
    data: &mut Vec<u8>,
    len: usize,
) -> io::Result<()> {
    let available = usize::try_from(source.len().saturating_sub(offset)).unwrap_or(usize::MAX);
    data.resize(len.min(available), 0);
    let mut filled = 0;
    while let Some(buf) = data.get_mut(filled..).filter(|buf| !buf.is_empty()) {
        match source.read_at(offset + filled as u64, buf) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    data.truncate(filled);
    Ok(())
}

/// Identifies the audio format of the file at `path`. Reads only the leading
/// bytes that [`detect_prefix_len`] asks for.
pub fn detect_file(path: impl AsRef<Path>) -> io::Result<Option<AudioFormat>> {
    detect_source(&mut FileSource::open(path)?)
}

/// Returns the size of a leading ID3v2 tag, including its header and footer,
/// or `None` when `data` does not start with an ID3v2 header. The stream
/// starts at this offset.
pub fn id3v2_tag_len(data: &[u8]) -> Option<usize> {
    let &[b'I', b'D', b'3', _, _, flags, ref size @ ..] = data.first_chunk::<10>()? else {
        return None;
    };
    if size.iter().any(|b| b & 0x80 != 0) {
        return None;
    }
    // The tag size is a 28-bit "synchsafe" integer that excludes the header
    // and the optional footer.
    let size = size
        .iter()
        .fold(0usize, |acc, &b| (acc << 7) | usize::from(b));
    let footer = if flags & 0x10 != 0 { 10 } else { 0 };
    Some(10 + size + footer)
}

/// Returns the bytes after a leading ID3v2 tag, or `data` when there is no
/// tag.
fn skip_id3v2(data: &[u8]) -> &[u8] {
    match id3v2_tag_len(data) {
        Some(len) => data.get(len..).unwrap_or(&[]),
        None => data,
    }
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
    use crate::source::CountingSource;

    #[test]
    fn detects_formats() {
        for (data, format) in detect_cases() {
            assert_eq!(detect(&data), Some(format), "{format}");
            assert_eq!(detect_source(&mut &data[..]).unwrap(), Some(format));
        }
    }

    /// An MP3 file with a 200 KiB ID3v2 tag.
    fn mp3_with_tag() -> Vec<u8> {
        let size = 200 * 1024;
        let mut data = b"ID3\x04\0\0".to_vec();
        data.extend((0..4).rev().map(|i| ((size >> (7 * i)) & 0x7f) as u8));
        data.resize(10 + size, 0);
        data.extend_from_slice(b"\xff\xfb\x90\x64");
        data.resize(data.len() + 100_000, 0);
        data
    }

    #[test]
    fn reads_whole_id3v2_tag() {
        let data = mp3_with_tag();
        let tag_len = 10 + 200 * 1024;
        assert_eq!(detect_prefix_len(&data[..9]), 4096);
        assert_eq!(detect_prefix_len(&data[..10]), tag_len + 4096);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), Some(AudioFormat::Mp3));
        assert_eq!(source.end(), (tag_len + 4096) as u64);
        assert_eq!(detect(&data[..4096]), None);

        // The largest tag size.
        assert_eq!(
            detect_prefix_len(b"ID3\x04\0\0\x7f\x7f\x7f\x7f"),
            MAX_PREFIX_LEN
        );
    }

    /// An MP3 file with an ID3v2 tag of `size` bytes, larger than the prefix
    /// limit, and `frame` after the tag.
    fn mp3_with_large_tag(size: usize, frame: &[u8]) -> Vec<u8> {
        let mut data = b"ID3\x04\0\0".to_vec();
        data.extend((0..4).rev().map(|i| ((size >> (7 * i)) & 0x7f) as u8));
        data.resize(10 + size, 0x55);
        data.extend_from_slice(frame);
        data.resize(data.len() + 4096, 0);
        data
    }

    #[test]
    fn detects_files_with_tags_larger_than_the_prefix_limit() {
        let data = mp3_with_large_tag(MAX_PREFIX_LEN + 1000, b"\xff\xfb\x90\x64");
        assert_eq!(detect_prefix_len(&data[..10]), MAX_PREFIX_LEN);
        assert_eq!(detect(&data), Some(AudioFormat::Mp3));
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), Some(AudioFormat::Mp3));
        assert!(source.bytes_read() <= (MAX_PREFIX_LEN + 4096) as u64);
        assert_eq!(
            crate::detect_source(&mut data.as_slice()).unwrap(),
            Some(crate::Format::Audio(AudioFormat::Mp3))
        );
        assert_eq!(
            crate::detect_source_in(&mut data.as_slice(), &[crate::Family::Audio]).unwrap(),
            Some(crate::Format::Audio(AudioFormat::Mp3))
        );
        assert_eq!(
            crate::detect_source_in(&mut data.as_slice(), &[crate::Family::Image]).unwrap(),
            None
        );

        let path = std::env::temp_dir().join(format!("anyfiles-id3-{}.mp3", std::process::id()));
        std::fs::write(&path, &data).unwrap();
        let file = detect_file(&path);
        let any = crate::detect_file(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(file.unwrap(), Some(AudioFormat::Mp3));
        assert_eq!(any.unwrap(), Some(crate::Format::Audio(AudioFormat::Mp3)));

        // Another stream after the large tag.
        let data = mp3_with_large_tag(MAX_PREFIX_LEN + 1000, b"fLaC\0\0\0\x22");
        assert_eq!(
            detect_source(&mut data.as_slice()).unwrap(),
            Some(AudioFormat::Flac)
        );
        // Bytes that are no stream.
        let data = mp3_with_large_tag(MAX_PREFIX_LEN + 1000, b"\xff\xd8\xff\xe0");
        assert_eq!(detect_source(&mut data.as_slice()).unwrap(), None);
        assert_eq!(crate::detect_source(&mut data.as_slice()).unwrap(), None);
    }

    #[test]
    fn rejects_incomplete_large_tags() {
        // The header declares a tag of 20 MiB, but the file ends in it.
        let mut data = b"ID3\x04\0\0".to_vec();
        data.extend([0x0a, 0, 0, 0]);
        data.resize(1 << 20, 0);
        data.extend_from_slice(b"\xff\xfb\x90\x64");
        assert_eq!(detect(&data), None);
        assert_eq!(detect_source(&mut data.as_slice()).unwrap(), None);
        assert_eq!(crate::detect_source(&mut data.as_slice()).unwrap(), None);
    }

    #[test]
    fn reads_only_the_prefix() {
        let mut data = b"fLaC\0\0\0\x22".to_vec();
        data.resize(100_000, 0);
        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source(&mut source).unwrap(), Some(AudioFormat::Flac));
        assert_eq!(source.bytes_read(), 4096);
    }

    #[test]
    fn rejects_unknown_data() {
        assert_eq!(detect(b""), None);
        assert_eq!(detect(b"\xff\xd8\xff\xe0"), None);
        assert_eq!(detect(b"ID3\x04\0\0\0\0\x01\0"), None);
        assert_eq!(detect(b"\0\0\0\x18ftypisom\0\0\0\0isomiso2"), None);
    }
}
