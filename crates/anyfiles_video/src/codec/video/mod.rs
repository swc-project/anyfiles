//! The video codec parsers.
//!
//! Each codec has a module with the same four functions as this module.
//! This module calls the module of the codec of the stream, and fills the
//! fields that every video codec derives the same way.

mod av1;
mod h264;
mod hevc;
mod mpeg12;
mod mpeg4;
mod t35;
mod vpx;
mod vvc;

use super::{CodecState, ParsedPacket};
use crate::info::Stream;

/// The state of the video codec parsers of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct VideoState {}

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
}
