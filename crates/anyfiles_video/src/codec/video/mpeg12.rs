//! The MPEG-1 and MPEG-2 video parser.

use crate::codec::{CodecState, ParsedPacket};
use crate::info::Stream;

/// Applies the codec configuration of a MPEG-1 and MPEG-2 video stream.
pub(crate) fn apply_config(_stream: &mut Stream, _state: &mut CodecState) {}

/// Parses one packet of the first-packet step. Returns `true` when the
/// stream needs no more packets.
pub(crate) fn inspect_packet(_stream: &mut Stream, _state: &mut CodecState, _data: &[u8]) -> bool {
    true
}

/// Returns what the FFmpeg parser reports for a packet, or `None` when
/// FFmpeg has no parser for the codec.
pub(crate) fn parse_packet(
    _stream: &Stream,
    _state: &mut CodecState,
    _data: &[u8],
) -> Option<ParsedPacket> {
    None
}

/// Fills the fields that need every other field, for example the codec
/// string.
pub(crate) fn finish(_stream: &mut Stream, _state: &CodecState) {}
