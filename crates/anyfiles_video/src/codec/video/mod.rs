//! The video codec parsers.
//!
//! Each codec has a module with the same four functions as this module.
//! This module calls the module of the codec of the stream, and fills the
//! fields that every video codec derives the same way.
//!
//! Shared helpers for the codec modules:
//!
//! - [`t35::parse`]: ITU-T T.35 payloads (HDR10+, A/53 captions).
//! - [`color`]: the FFmpeg names of the ISO/IEC 23091-2 color code points
//!   (`color::primaries`, `color::transfer`, `color::matrix`) and the
//!   sample aspect ratios of `aspect_ratio_idc`.
//! - [`sei`]: H.264 and HEVC SEI messages, and the parsers of the
//!   mastering display and content light level payloads
//!   (`sei::mastering_display`, `sei::content_light_level`).
//! - [`nal`]: NAL unit iteration and emulation prevention removal.
//! - [`vui`]: the VUI fields that H.264, HEVC, and VVC share.
//! - [`dovi`]: the Dolby Vision configuration record and codec strings.
//!
//! The finish step of this module runs after the finish step of the codec
//! and fills `dolby_vision`, the Dolby Vision codec string, `hdr_formats`,
//! and `pixel_format` for every video codec.

mod av1;
pub(crate) mod color;
mod dovi;
mod h264;
mod hevc;
mod mpeg12;
mod mpeg12_color;
mod mpeg4;
mod nal;
pub(crate) mod sei;
pub(crate) mod t35;
#[cfg(test)]
mod testing;
mod vpx;
mod vui;
mod vvc;

use super::{CodecState, ParsedPacket};
use crate::info::{ChromaSubsampling, HdrFormat, Stream, VideoDetails};

/// The state of the video codec parsers of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct VideoState {
    /// The first packets have an HDR10+ (SMPTE ST 2094-40) payload, or the
    /// container has HDR10+ data (a Matroska BlockAddition).
    pub(crate) hdr10_plus: bool,
    /// The first packets have a Dolby Vision RPU.
    pub(crate) dolby_vision_rpu: bool,
    /// The first timecode of the bitstream: the H.264 `pic_timing` or the
    /// HEVC `time_code` SEI of the first access unit, as `HH:MM:SS:FF` or
    /// `HH:MM:SS;FF`. The demuxer copies it to `VideoInfo.timecode` when
    /// the container has no timecode.
    pub(crate) timecode: Option<String>,
    /// The transfer characteristics of an
    /// `alternative_transfer_characteristics` SEI message. They replace
    /// the VUI value, as in FFmpeg.
    pub(crate) preferred_transfer: Option<&'static str>,
    /// `parse_packet` saw a B picture. FFmpeg then raises `has_b_frames`
    /// to at least 1 (`compute_pkt_fields`).
    pub(crate) b_pictures: bool,
    /// The state of the H.264 parser.
    pub(crate) h264: Option<Box<h264::Context>>,
    /// The state of the HEVC parser.
    pub(crate) hevc: Option<Box<hevc::Context>>,
    /// The state of the VVC parser.
    pub(crate) vvc: Option<Box<vvc::Context>>,
    /// The state of the AV1 parser.
    pub(crate) av1: av1::Av1State,
    /// The state of the VP8 and VP9 parser.
    pub(crate) vpx: vpx::VpxState,
    /// The state of the MPEG-1/2 video parser.
    pub(crate) mpeg12: mpeg12::Mpeg12State,
    /// The state of the MPEG-4 Part 2 parser.
    pub(crate) mpeg4: mpeg4::Mpeg4State,
}

/// Calls the function `$f` of the module of the codec of `$stream`, or
/// returns `$default` for a codec without a module.
macro_rules! by_codec {
    ($stream:expr, $default:expr, $f:ident($($arg:expr),*)) => {
        match $stream.codec.as_deref().unwrap_or("") {
        "h264" => h264::$f($($arg),*),
        "hevc" => hevc::$f($($arg),*),
        "vvc" => vvc::$f($($arg),*),
        "av1" => av1::$f($($arg),*),
        "vp8" | "vp9" => vpx::$f($($arg),*),
        "mpeg1video" | "mpeg2video" => mpeg12::$f($($arg),*),
        "mpeg4" => mpeg4::$f($($arg),*),
            _ => $default,
        }
    };
}

/// Applies the codec configuration of a video stream.
pub(crate) fn apply_config(stream: &mut Stream, state: &mut CodecState) {
    by_codec!(stream, (), apply_config(stream, state));
}

/// Parses one packet of the first-packet step of a video stream. Returns
/// `true` when the stream needs no more packets.
pub(crate) fn inspect_packet(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> bool {
    by_codec!(stream, true, inspect_packet(stream, state, data))
}

/// Returns what the FFmpeg parser of the codec reports for a packet of a
/// video stream, or `None` when FFmpeg has no parser for the codec.
pub(crate) fn parse_packet(
    stream: &Stream,
    state: &mut CodecState,
    data: &[u8],
) -> Option<ParsedPacket> {
    by_codec!(stream, None, parse_packet(stream, state, data))
}

/// Fills the fields of a video stream that need every other field: the
/// codec string, the pixel format, and the HDR formats.
pub(crate) fn finish(stream: &mut Stream, state: &CodecState) {
    by_codec!(stream, (), finish(stream, state));
    let sample_entry = state.sample_entry;
    let Some(video) = stream.video_mut() else {
        return;
    };
    if video.dolby_vision.is_none() {
        video.dolby_vision = state
            .dolby_vision_config
            .as_deref()
            .and_then(dovi::parse_config);
    }
    if let (Some(entry), Some(config)) = (sample_entry, video.dolby_vision.as_ref())
        && let Some(codec_string) = dovi::codec_string(entry, config)
    {
        stream.codec_string = Some(codec_string);
    }
    let Some(video) = stream.video_mut() else {
        return;
    };
    if let Some(transfer) = state.video.preferred_transfer {
        video.color_transfer = Some(transfer);
    }
    if state.video.b_pictures {
        video.has_b_frames = Some(true);
    }
    video.hdr_formats = hdr_formats(
        video,
        state.dolby_vision_config.is_some() || state.video.dolby_vision_rpu,
        state.video.hdr10_plus,
    );
    if video.pixel_format.is_none() {
        video.pixel_format = pixel_format(video);
    }
}

/// The HDR formats of a stream, with the rule of §5 HDR, in the order
/// dolby-vision, hdr10, hdr10+, hlg. A format that the demuxer has already
/// listed stays.
fn hdr_formats(video: &VideoDetails, dolby_vision: bool, hdr10_plus: bool) -> Vec<HdrFormat> {
    let listed = |format| video.hdr_formats.contains(&format);
    let compatibility = video.dolby_vision.map(|dv| dv.bl_signal_compatibility_id);
    let dolby_vision =
        dolby_vision || video.dolby_vision.is_some() || listed(HdrFormat::DolbyVision);
    let hdr10 = (video.color_transfer == Some("smpte2084")
        && video.color_primaries == Some("bt2020")
        && video.bit_depth.is_some_and(|depth| depth >= 10)
        && video.mastering_display.is_some())
        || matches!(compatibility, Some(1 | 6))
        || listed(HdrFormat::Hdr10);
    let hdr10_plus = hdr10_plus || listed(HdrFormat::Hdr10Plus);
    let hlg = video.color_transfer == Some("arib-std-b67")
        || compatibility == Some(4)
        || listed(HdrFormat::Hlg);
    [
        (dolby_vision, HdrFormat::DolbyVision),
        (hdr10, HdrFormat::Hdr10),
        (hdr10_plus, HdrFormat::Hdr10Plus),
        (hlg, HdrFormat::Hlg),
    ]
    .into_iter()
    .filter_map(|(present, format)| present.then_some(format))
    .collect()
}

/// The FFmpeg pixel format of a stream from its bit depth, chroma
/// subsampling, alpha, and matrix: `yuv420p`, `yuv422p10le`, `gray`,
/// `gray12le`, `yuva420p`, `gbrp10le`, and so on. Never a `yuvj` format: the
/// color range is in `color_range`. `None` when the bit depth or the
/// subsampling is unknown, or FFmpeg has no such format.
pub(crate) fn pixel_format(video: &VideoDetails) -> Option<String> {
    let depth = video.bit_depth?;
    let chroma = video.chroma_subsampling?;
    let alpha = video.has_alpha == Some(true);
    if !matches!(depth, 8 | 9 | 10 | 12 | 14 | 16) {
        return None;
    }
    let base = match chroma {
        ChromaSubsampling::Yuv400 => {
            return Some(match (alpha, depth) {
                (false, 8) => "gray".to_owned(),
                (false, _) => format!("gray{depth}le"),
                (true, 8) => "ya8".to_owned(),
                (true, 16) => "ya16le".to_owned(),
                (true, _) => return None,
            });
        }
        ChromaSubsampling::Yuv444 if video.color_space == Some("gbr") => {
            if alpha && !matches!(depth, 8 | 10 | 12 | 16) {
                return None;
            }
            if alpha { "gbrap" } else { "gbrp" }
        }
        ChromaSubsampling::Yuv420 | ChromaSubsampling::Yuv422 | ChromaSubsampling::Yuv444 => {
            let alpha_depths: &[u8] = match chroma {
                ChromaSubsampling::Yuv420 => &[8, 9, 10, 16],
                _ => &[8, 9, 10, 12, 16],
            };
            if alpha && !alpha_depths.contains(&depth) {
                return None;
            }
            match (chroma, alpha) {
                (ChromaSubsampling::Yuv420, false) => "yuv420p",
                (ChromaSubsampling::Yuv422, false) => "yuv422p",
                (ChromaSubsampling::Yuv444, false) => "yuv444p",
                (ChromaSubsampling::Yuv420, true) => "yuva420p",
                (ChromaSubsampling::Yuv422, true) => "yuva422p",
                _ => "yuva444p",
            }
        }
    };
    Some(if depth == 8 {
        base.to_owned()
    } else {
        format!("{base}{depth}le")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::{DolbyVisionConfig, MasteringDisplay, StreamKind};

    fn video(depth: u8, chroma: ChromaSubsampling) -> VideoDetails {
        VideoDetails {
            bit_depth: Some(depth),
            chroma_subsampling: Some(chroma),
            ..VideoDetails::default()
        }
    }

    #[test]
    fn names_pixel_formats() {
        use ChromaSubsampling::*;
        let name = |v: &VideoDetails| pixel_format(v);
        assert_eq!(name(&video(8, Yuv420)).as_deref(), Some("yuv420p"));
        assert_eq!(name(&video(10, Yuv420)).as_deref(), Some("yuv420p10le"));
        assert_eq!(name(&video(10, Yuv422)).as_deref(), Some("yuv422p10le"));
        assert_eq!(name(&video(12, Yuv444)).as_deref(), Some("yuv444p12le"));
        assert_eq!(name(&video(8, Yuv400)).as_deref(), Some("gray"));
        assert_eq!(name(&video(10, Yuv400)).as_deref(), Some("gray10le"));
        let mut v = video(8, Yuv420);
        v.has_alpha = Some(true);
        v.color_range = Some(crate::info::ColorRange::Pc);
        assert_eq!(name(&v).as_deref(), Some("yuva420p"));
        v.bit_depth = Some(12);
        assert_eq!(name(&v), None);
        let mut v = video(10, Yuv444);
        v.color_space = Some("gbr");
        assert_eq!(name(&v).as_deref(), Some("gbrp10le"));
        assert_eq!(name(&video(11, Yuv420)), None);
        assert_eq!(name(&VideoDetails::default()), None);
    }

    fn mastering() -> MasteringDisplay {
        MasteringDisplay {
            red: (0.68, 0.32),
            green: (0.265, 0.69),
            blue: (0.15, 0.06),
            white_point: (0.3127, 0.329),
            min_luminance: 0.0001,
            max_luminance: 1000.0,
        }
    }

    #[test]
    fn lists_hdr_formats() {
        let mut v = video(10, ChromaSubsampling::Yuv420);
        v.color_transfer = Some("smpte2084");
        v.color_primaries = Some("bt2020");
        // PQ without a mastering display is not HDR10.
        assert!(hdr_formats(&v, false, false).is_empty());
        v.mastering_display = Some(mastering());
        assert_eq!(hdr_formats(&v, false, false), [HdrFormat::Hdr10]);
        assert_eq!(
            hdr_formats(&v, true, true),
            [
                HdrFormat::DolbyVision,
                HdrFormat::Hdr10,
                HdrFormat::Hdr10Plus
            ]
        );
        v.bit_depth = Some(8);
        assert!(hdr_formats(&v, false, false).is_empty());

        let mut v = video(10, ChromaSubsampling::Yuv420);
        v.color_transfer = Some("arib-std-b67");
        assert_eq!(hdr_formats(&v, false, false), [HdrFormat::Hlg]);

        let mut v = video(10, ChromaSubsampling::Yuv420);
        let mut dv = DolbyVisionConfig {
            profile: 8,
            level: 6,
            rpu_present: true,
            el_present: false,
            bl_present: true,
            bl_signal_compatibility_id: 4,
        };
        v.dolby_vision = Some(dv);
        assert_eq!(
            hdr_formats(&v, false, false),
            [HdrFormat::DolbyVision, HdrFormat::Hlg]
        );
        dv.bl_signal_compatibility_id = 0;
        dv.profile = 5;
        v.dolby_vision = Some(dv);
        assert_eq!(hdr_formats(&v, false, false), [HdrFormat::DolbyVision]);
    }

    #[test]
    fn finishes_dolby_vision() {
        let mut stream = Stream::new(StreamKind::Video);
        stream.codec = Some("hevc".into());
        let details = stream.video_mut().unwrap();
        details.bit_depth = Some(10);
        details.chroma_subsampling = Some(ChromaSubsampling::Yuv420);
        let state = CodecState {
            dolby_vision_config: Some(vec![1, 0, 0x10, 0x35, 0x10]),
            sample_entry: Some(*b"dvh1"),
            ..CodecState::default()
        };
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string.as_deref(), Some("dvh1.08.06"));
        let video = stream.video().unwrap();
        assert_eq!(video.dolby_vision.unwrap().profile, 8);
        assert_eq!(
            video.hdr_formats,
            [HdrFormat::DolbyVision, HdrFormat::Hdr10]
        );
        assert_eq!(video.pixel_format.as_deref(), Some("yuv420p10le"));
    }
}
