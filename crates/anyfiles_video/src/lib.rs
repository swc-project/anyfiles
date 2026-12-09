//! High-performance video format processing.
//!
//! The crate reads the container metadata and the stream metadata of video
//! files without decoding media data. The `anyfiles` crate detects video
//! formats (`anyfiles::video`) and defines [`VideoFormat`].
//!
//! The read functions read the headers and, by default, the first packets of
//! each stream. The values follow FFmpeg (ffprobe) where FFmpeg has them,
//! and MediaInfo for the variable-frame-rate rule.

#![deny(unsafe_code)]

mod avi;
mod codec;
mod codecs;
mod demux;
mod error;
mod flv;
mod info;
mod input;
mod lang;
mod matroska;
mod mp4;
mod mpeg;
mod riff_tags;
mod source;
mod tags;
mod timing;

use std::io;
use std::path::Path;

use anyfiles::source::FileSource;
pub use anyfiles::video::VideoFormat;

pub use error::VideoError;
pub use info::{
    Attachment, AudioDetails, Chapter, ChromaSubsampling, ColorRange, ContainerDetails,
    ContentLightLevel, DEFAULT_MAX_HEADER_BYTES, DEFAULT_PROBE_SIZE, Disposition,
    DolbyVisionConfig, FieldOrder, FormatSupport, HdrFormat, Interrupt, Location, MasteringDisplay,
    MatroskaDetails, Mp4Details, Rational, ReadVideoInfoOptions, Spherical, Stereo3d, Stream,
    StreamDetails, StreamKind, Tier, VideoDetails, VideoInfo,
};
pub use source::{DEFAULT_BLOCK_SIZE, ForwardSource, LocalSource, SourceKind, VideoSource};
pub use tags::Tags;

use input::{Failure, Input};

/// The number of leading bytes that the read functions give to
/// `anyfiles::detect` for the `detected` field of an error.
const DETECT_PREFIX_MAX: usize = 1 << 20;

/// Returns what the read functions can do with `format`.
pub const fn format_support(format: VideoFormat) -> FormatSupport {
    let long_name = match format {
        VideoFormat::Mp4 | VideoFormat::Mov | VideoFormat::ThreeGp => "QuickTime / MOV",
        VideoFormat::Webm | VideoFormat::Matroska => "Matroska / WebM",
        VideoFormat::Avi => "AVI (Audio Video Interleaved)",
        VideoFormat::Flv => "FLV (Flash Video)",
        VideoFormat::MpegTs => "MPEG-TS (MPEG-2 Transport Stream)",
        VideoFormat::MpegPs => "MPEG-PS (MPEG-2 Program Stream)",
        _ => "",
    };
    FormatSupport {
        format,
        mime_type: format.mime_type(),
        long_name,
        read_info: readable(format),
    }
}

/// Returns `true` when the read functions can read files of `format`.
const fn readable(format: VideoFormat) -> bool {
    matches!(
        format,
        VideoFormat::Mp4
            | VideoFormat::Mov
            | VideoFormat::ThreeGp
            | VideoFormat::Webm
            | VideoFormat::Matroska
            | VideoFormat::Avi
            | VideoFormat::Flv
            | VideoFormat::MpegTs
            | VideoFormat::MpegPs
    )
}

/// Reads the info of the video file in `data`.
///
/// The outer error is the error of an interrupted read (see
/// [`ReadVideoInfoOptions::interrupt`]). The inner error tells why the data
/// is not a video file that the function can read.
pub fn read_video_info(
    data: &[u8],
    options: &ReadVideoInfoOptions,
) -> io::Result<Result<VideoInfo, VideoError>> {
    let mut source = data;
    read_video_info_source(&mut source, options)
}

/// Reads the info of the video file at `path`. Reads only the ranges that
/// it needs.
pub fn read_video_info_file(
    path: impl AsRef<Path>,
    options: &ReadVideoInfoOptions,
) -> io::Result<Result<VideoInfo, VideoError>> {
    let mut source = LocalSource(FileSource::open(path)?);
    read_video_info_source(&mut source, options)
}

/// Reads the info of the video file of `source`. Reads only the ranges that
/// it needs.
///
/// An error of `source` passes through unchanged.
pub fn read_video_info_source(
    source: &mut dyn VideoSource,
    options: &ReadVideoInfoOptions,
) -> io::Result<Result<VideoInfo, VideoError>> {
    let mut input = Input::new(source, options.interrupt.clone());
    match read(&mut input, options) {
        Ok(info) => Ok(Ok(info)),
        Err(Failure::Video(error)) => Ok(Err(error)),
        Err(Failure::Io(error)) => Err(error),
    }
}

fn read(input: &mut Input<'_>, options: &ReadVideoInfoOptions) -> input::Result<VideoInfo> {
    let prefix = input.peek(0, 4096)?.to_vec();
    let format = sniff(&prefix);
    let allowed = format.is_some_and(|format| {
        options
            .formats
            .as_ref()
            .is_none_or(|formats| formats.contains(&format))
    });
    let demuxed = match format {
        Some(format) if allowed && readable(format) => demux(input, format, options)?,
        _ => {
            return Err(VideoError::UnsupportedFormat {
                format,
                detected: detect_other(input, format)?,
            }
            .into());
        }
    };
    Ok(demux::finish(demuxed, options))
}

/// Calls the demuxer of `format`.
fn demux(
    input: &mut Input<'_>,
    format: VideoFormat,
    options: &ReadVideoInfoOptions,
) -> input::Result<demux::Demuxed> {
    match format {
        VideoFormat::Mp4 | VideoFormat::Mov | VideoFormat::ThreeGp => {
            mp4::demux(input, format, options)
        }
        VideoFormat::Webm | VideoFormat::Matroska => matroska::demux(input, format, options),
        VideoFormat::Avi => avi::demux(input, options),
        VideoFormat::Flv => flv::demux(input, options),
        VideoFormat::MpegTs => mpeg::read_ts(input, options),
        VideoFormat::MpegPs => mpeg::read_ps(input, options),
        _ => Err(VideoError::UnsupportedFormat {
            format: Some(format),
            detected: None,
        }
        .into()),
    }
}

/// Identifies the container of a file from its leading bytes. An ISO BMFF
/// file with any brand is an MP4 candidate: M4A files, which the detector
/// of the audio family claims, and camera files. The MP4 demuxer rejects a
/// file without a `moov` box, for example a HEIF image.
fn sniff(prefix: &[u8]) -> Option<VideoFormat> {
    if let Some(format) = anyfiles::video::detect(prefix) {
        return Some(format);
    }
    // MPEG-TS with 204-byte packets (16 Reed-Solomon bytes after each
    // packet), which the detector does not know.
    if [0, 204, 408].iter().all(|&i| prefix.get(i) == Some(&0x47)) {
        return Some(VideoFormat::MpegTs);
    }
    (prefix.get(4..8) == Some(b"ftyp")).then_some(VideoFormat::Mp4)
}

/// Returns what `anyfiles::detect` finds for a file that is not a video
/// file that the function can read. Returns `None` for a video file.
fn detect_other(
    input: &mut Input<'_>,
    format: Option<VideoFormat>,
) -> io::Result<Option<anyfiles::Format>> {
    let mut len = 4096;
    loop {
        let prefix = input.peek(0, len)?;
        let available = prefix.len();
        let needed = anyfiles::detect_prefix_len(prefix).min(DETECT_PREFIX_MAX);
        if needed <= available || available < len {
            let detected = anyfiles::detect(prefix);
            return Ok(match (format, detected) {
                (Some(_), Some(anyfiles::Format::Video(_))) => None,
                (_, detected) => detected,
            });
        }
        len = needed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_other_files() {
        let options = ReadVideoInfoOptions::default();
        let error = read_video_info(b"not a video", &options)
            .unwrap()
            .unwrap_err();
        assert_eq!(error.code(), "ERR_UNSUPPORTED_FORMAT");
        assert_eq!(error.format(), None);
        assert_eq!(error.detected(), None);

        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        let error = read_video_info(png, &options).unwrap().unwrap_err();
        assert_eq!(
            error.detected(),
            Some(anyfiles::Format::Image(anyfiles::ImageFormat::Png))
        );
        assert!(error.to_string().contains("png"), "{error}");
    }

    /// A remote source in memory that returns at most 4 bytes for each read,
    /// against the contract of `VideoSource::read_at`.
    struct ShortReads<'a> {
        data: &'a [u8],
        size: Option<u64>,
    }

    impl VideoSource for ShortReads<'_> {
        fn size(&self) -> Option<u64> {
            self.size
        }

        fn kind(&self) -> SourceKind {
            SourceKind::Remote
        }

        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let len = buf.len().min(4);
            let mut slice = self.data;
            anyfiles::source::ByteSource::read_at(&mut slice, offset, &mut buf[..len])
        }
    }

    /// With a known size, short reads before the end give the same result.
    #[test]
    fn reads_sources_with_short_reads() {
        let movie = std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mp4/moov-at-end-tmcd.mov"),
        )
        .unwrap();
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".as_slice();
        let options = ReadVideoInfoOptions::default();
        for data in [movie.as_slice(), png] {
            let expected = read_video_info(data, &options).unwrap();
            let mut source = ShortReads {
                data,
                size: Some(data.len() as u64),
            };
            let info = read_video_info_source(&mut source, &options).unwrap();
            assert_eq!(info, expected);
        }
    }

    #[test]
    fn lists_format_support() {
        for &format in VideoFormat::ALL {
            let support = format_support(format);
            assert!(!support.long_name.is_empty(), "{format}");
            assert_eq!(support.mime_type, format.mime_type());
        }
        assert_eq!(
            format_support(VideoFormat::Mov).long_name,
            "QuickTime / MOV"
        );
    }

    #[test]
    fn sniffs_isobmff_files() {
        assert_eq!(
            sniff(b"\0\0\0\x18ftypM4A \0\0\0\0M4A mp42"),
            Some(VideoFormat::Mp4)
        );
        assert_eq!(
            sniff(b"\0\0\0\x14ftypqt  \0\0\x02\0qt  "),
            Some(VideoFormat::Mov)
        );
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVEfmt "), None);
    }
}
