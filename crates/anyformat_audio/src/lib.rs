//! High-performance audio format processing.
//!
//! The crate reads the properties of the audio stream and the tags of audio
//! files: MP3, M4A, FLAC, WAV, AIFF, Ogg Vorbis, Opus, and Ogg FLAC. The
//! `anyformat` crate detects audio formats (`anyformat::audio`) and defines
//! [`AudioFormat`].
//!
//! The tag model has three views. [`AudioInfo::tags`] maps each normalized
//! [`TagKey`] to its values. [`AudioInfo::common`] gives the first value of
//! each key. [`AudioInfo::tag_blocks`] has the native entries of each tag
//! block in the file. The tag map has the same form as the input of a future
//! function that writes tags.

#![deny(unsafe_code)]

mod aiff;
mod ape;
mod error;
mod flac;
mod id3v1;
mod id3v2;
mod info;
mod input;
mod mp3;
mod mp4;
mod ogg;
mod tags;
mod text;
mod vorbis;
mod wav;

pub use anyformat::audio::AudioFormat;

pub use error::AudioError;
pub use info::{
    AudioInfo, ChannelMode, Codec, DEFAULT_MAX_TAG_BYTES, DurationMode, FlacDetails, FormatDetails,
    FormatSupport, Mp3Details, MpegVersion, PictureMode, ReadInfoOptions, VbrHeader,
    format_support, read_info, read_info_file, read_info_source,
};
pub use tags::{
    CommonTags, Picture, PictureType, TagBlock, TagBlockKind, TagEntry, TagKey, TagMap,
};

#[cfg(test)]
mod tests {
    use anyformat::source::CountingSource;

    use super::*;

    #[test]
    fn rejects_unsupported_formats() {
        let options = ReadInfoOptions::default();
        let error = read_info(b"not audio", &options).unwrap_err();
        assert_eq!(error, AudioError::UnsupportedFormat { format: None });
        assert_eq!(error.code(), "ERR_UNSUPPORTED_FORMAT");
        let error = read_info(b"MThd\0\0\0\x06", &options).unwrap_err();
        assert_eq!(error.format(), Some(AudioFormat::Midi));

        let only_mp3 = ReadInfoOptions {
            formats: Some(vec![AudioFormat::Mp3]),
            ..ReadInfoOptions::default()
        };
        let error = read_info(b"fLaC\0\0\0\x22", &only_mp3).unwrap_err();
        assert_eq!(error.format(), Some(AudioFormat::Flac));
        assert_eq!(error.code(), "ERR_UNSUPPORTED_FORMAT");
    }

    #[test]
    fn lists_format_support() {
        for &format in AudioFormat::ALL {
            let support = format_support(format);
            assert!(!support.write_tags);
            let readable = !matches!(
                format,
                AudioFormat::Aac | AudioFormat::Midi | AudioFormat::Amr
            );
            assert_eq!(support.read_info, readable, "{format}");
        }
    }

    #[test]
    fn reads_only_the_ranges_it_needs() {
        // An MP3 file of 10 MB with an Info header.
        let mut data = vec![0xff, 0xfb, 0x90, 0x44];
        data.resize(36, 0);
        data.extend(b"Info\0\0\0\x01");
        data.extend(24_000u32.to_be_bytes());
        data.resize(417, 0);
        let mut frame = vec![0xff, 0xfb, 0x90, 0x44];
        frame.resize(417, 0);
        data.extend(frame.repeat(24_000));
        let mut source = CountingSource::new(data.as_slice());
        let info = read_info_source(&mut source, &ReadInfoOptions::default())
            .unwrap()
            .unwrap();
        assert_eq!(info.sample_frames, Some(24_000 * 1152));
        assert!(source.bytes_read() < 1024 * 1024, "{}", source.bytes_read());
    }

    #[test]
    fn reads_files() {
        let path = std::env::temp_dir().join(format!("anyformat-audio-{}.wav", std::process::id()));
        let mut data =
            b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data"
                .to_vec();
        data.extend(8000u32.to_le_bytes());
        data.resize(data.len() + 8000, 0x80);
        std::fs::write(&path, &data).unwrap();
        let info = read_info_file(&path, &ReadInfoOptions::default())
            .unwrap()
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(info.duration, Some(1.0));
        assert!(read_info_file(&path, &ReadInfoOptions::default()).is_err());
    }
}
