//! Codec bitstream parsers: the codec configuration records that the
//! containers store, and the first packets of each stream.
//!
//! A demuxer makes a [`CodecState`] for each stream, sets its
//! [`CodecConfig`] and [`Framing`], and calls the functions of this module
//! in this order:
//!
//! 1. [`apply_config`] after the demuxer has set the container values of
//!    the stream (codec name, sizes, color boxes, and so on).
//! 2. [`inspect_packet`] for each packet of the first-packet step, until it
//!    returns `true` or the step ends.
//! 3. [`parse_packet`] for each packet of the analysis window, to get what
//!    the FFmpeg parser of the codec reports for the timing rules.
//!
//! The finish step of [`crate::demux`] then calls [`finish`].

pub(crate) mod audio;
pub(crate) mod video;

use crate::info::{Rational, Stream, StreamKind};

/// How the packets of a stream carry the units of the codec.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Framing {
    /// The codec has no units, or the packets have no special framing.
    #[default]
    Raw,
    /// Annex B start codes (MPEG-TS, MPEG-PS, and raw H.264 in AVI).
    AnnexB,
    /// NAL units after a big-endian length of the given number of bytes
    /// (MP4, Matroska, and FLV).
    LengthPrefixed(u8),
}

/// The codec configuration that the container stores.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum CodecConfig {
    /// No configuration.
    #[default]
    None,
    /// An AVCDecoderConfigurationRecord: MP4 `avcC`, the Matroska
    /// `CodecPrivate` of `V_MPEG4/ISO/AVC`, or the FLV AVC sequence header.
    Avc(Vec<u8>),
    /// An HEVCDecoderConfigurationRecord (`hvcC`).
    Hevc(Vec<u8>),
    /// A VvcDecoderConfigurationRecord (`vvcC`), after the version and
    /// flags.
    Vvc(Vec<u8>),
    /// An AV1CodecConfigurationRecord (`av1C`).
    Av1(Vec<u8>),
    /// A VPCodecConfigurationRecord (`vpcC`), after the version and flags.
    Vp(Vec<u8>),
    /// An MPEG-4 AudioSpecificConfig.
    Aac(Vec<u8>),
    /// The DecoderSpecificInfo of MPEG-4 Visual: the VOS and VOL headers.
    Mpeg4Visual(Vec<u8>),
    /// An MP4 `dac3` box body.
    Ac3(Vec<u8>),
    /// An MP4 `dec3` box body.
    Eac3(Vec<u8>),
    /// An MP4 `ddts` box body.
    Dts(Vec<u8>),
    /// FLAC metadata blocks: an MP4 `dfLa` body after the version and
    /// flags, or the Matroska `CodecPrivate` (`fLaC` and the blocks).
    Flac(Vec<u8>),
    /// An Opus identification header (`OpusHead`), or an MP4 `dOps` body.
    Opus(Vec<u8>),
    /// The three Vorbis headers in Xiph lacing (Matroska `CodecPrivate`).
    Vorbis(Vec<u8>),
    /// An ALAC magic cookie.
    Alac(Vec<u8>),
    /// Other bytes whose meaning depends on the codec, for example a
    /// Matroska `CodecPrivate` with an MPEG-2 sequence header.
    Other(Vec<u8>),
}

/// The codec state of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct CodecState {
    /// The codec configuration from the container.
    pub(crate) config: CodecConfig,
    /// The framing of the packets.
    pub(crate) framing: Framing,
    /// The Dolby Vision configuration record (`dvcC`, `dvvC`, `dvwC`, or
    /// the Matroska `BlockAdditionMapping`), when the container has one.
    pub(crate) dolby_vision_config: Option<Vec<u8>>,
    /// The codec frame rate F of the timing rules: from the H.264 or HEVC
    /// VUI timing, or the MPEG-1/2 sequence header.
    pub(crate) frame_rate: Option<Rational>,
    /// The H.264 `fixed_frame_rate_flag` when the SPS has
    /// `timing_info_present_flag` = 1. The codec fallback of the
    /// variable-frame-rate rule uses it.
    pub(crate) fixed_frame_rate: Option<bool>,
    /// The sample-entry type of an ISO BMFF stream, or the original type
    /// from `frma` for an encrypted stream. `None` for other containers.
    pub(crate) sample_entry: Option<[u8; 4]>,
    /// The state of the video codec parsers.
    pub(crate) video: video::VideoState,
    /// The state of the audio codec parsers.
    pub(crate) audio: audio::AudioState,
}

/// What the FFmpeg parser of the codec reports for a packet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ParsedPacket {
    /// `repeat_pict` of the parser.
    pub(crate) repeat_pict: i32,
}

/// Applies the codec configuration to `stream`.
pub(crate) fn apply_config(stream: &mut Stream, state: &mut CodecState) {
    match stream.kind() {
        StreamKind::Video => video::apply_config(stream, state),
        StreamKind::Audio => audio::apply_config(stream, state),
        _ => {}
    }
}

/// Parses one packet of the first-packet step. Returns `true` when the
/// stream needs no more packets.
pub(crate) fn inspect_packet(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> bool {
    match stream.kind() {
        StreamKind::Video => video::inspect_packet(stream, state, data),
        StreamKind::Audio => audio::inspect_packet(stream, state, data),
        _ => true,
    }
}

/// Returns what the FFmpeg parser of the codec reports for a packet, or
/// `None` when FFmpeg has no parser for the codec.
pub(crate) fn parse_packet(
    stream: &Stream,
    state: &mut CodecState,
    data: &[u8],
) -> Option<ParsedPacket> {
    match stream.kind() {
        StreamKind::Video => video::parse_packet(stream, state, data),
        StreamKind::Audio => audio::parse_packet(stream, state, data),
        _ => None,
    }
}

/// Fills the fields that need every other field: the codec string, the
/// HDR formats, and the pixel format.
///
/// A codec with no form in the W3C WebCodecs codec registry gets the
/// RFC 6381 form of ISO BMFF, the sample-entry type, in an ISO BMFF file,
/// and no codec string in other containers.
pub(crate) fn finish(stream: &mut Stream, state: &CodecState) {
    match stream.kind() {
        StreamKind::Video => video::finish(stream, state),
        StreamKind::Audio => audio::finish(stream, state),
        _ => return,
    }
    if stream.codec_string.is_none()
        && let Some(sample_entry) = state.sample_entry
    {
        stream.codec_string = Some(crate::tags::decode_text(&sample_entry));
    }
}
