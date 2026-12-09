//! The audio codec parsers.

use super::{CodecState, ParsedPacket};
use crate::info::Stream;

/// The state of the audio codec parsers of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct AudioState {}

/// Applies the codec configuration of a audio stream.
pub(crate) fn apply_config(_stream: &mut Stream, _state: &mut CodecState) {}

/// Parses one packet of the first-packet step of a audio stream. Returns
/// `true` when the stream needs no more packets.
pub(crate) fn inspect_packet(_stream: &mut Stream, _state: &mut CodecState, _data: &[u8]) -> bool {
    true
}

/// Returns what the FFmpeg parser of the codec reports for a packet of a
/// audio stream, or `None` when FFmpeg has no parser for the codec.
pub(crate) fn parse_packet(
    _stream: &Stream,
    _state: &mut CodecState,
    _data: &[u8],
) -> Option<ParsedPacket> {
    None
}

/// Fills the fields of a audio stream that need every other field.
pub(crate) fn finish(_stream: &mut Stream, _state: &CodecState) {}
