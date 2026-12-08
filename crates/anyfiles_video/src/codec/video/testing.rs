//! Helpers for the tests of the video codec parsers.

use crate::codec::{self, CodecConfig, CodecState, Framing, ParsedPacket};
use crate::info::{Stream, StreamKind};

/// The result of [`probe`].
pub(crate) struct Probe {
    /// The stream after the finish step.
    pub(crate) stream: Stream,
    /// The codec state after the finish step.
    pub(crate) state: CodecState,
    /// The result of `inspect_packet` for the last packet.
    pub(crate) done: bool,
    /// The result of `parse_packet` for each packet.
    pub(crate) parsed: Vec<Option<ParsedPacket>>,
}

/// Runs the codec functions in the order of a demuxer: `apply_config`,
/// `inspect_packet` and `parse_packet` for each packet, and `finish`.
pub(crate) fn probe(
    codec: &str,
    config: CodecConfig,
    framing: Framing,
    sample_entry: Option<&[u8; 4]>,
    packets: &[&[u8]],
) -> Probe {
    let mut stream = Stream::new(StreamKind::Video);
    stream.codec = Some(codec.to_owned());
    let mut state = CodecState {
        config,
        framing,
        sample_entry: sample_entry.copied(),
        ..CodecState::default()
    };
    codec::apply_config(&mut stream, &mut state);
    let mut done = false;
    for packet in packets {
        done = codec::inspect_packet(&mut stream, &mut state, packet);
    }
    let parsed = packets
        .iter()
        .map(|packet| codec::parse_packet(&stream, &mut state, packet))
        .collect();
    codec::finish(&mut stream, &state);
    Probe {
        stream,
        state,
        done,
        parsed,
    }
}

/// Packs a string of `0` and `1` into bytes, padded with zero bits.
/// Other characters are ignored.
pub(crate) fn pack(bits: &str) -> Vec<u8> {
    let bits: Vec<bool> = bits
        .chars()
        .filter(|c| matches!(c, '0' | '1'))
        .map(|c| c == '1')
        .collect();
    let mut out = vec![0u8; bits.len().div_ceil(8)];
    for (i, &bit) in bits.iter().enumerate() {
        if bit {
            out[i / 8] |= 0x80 >> (i % 8);
        }
    }
    out
}

/// Converts length-prefixed NAL units with 4-byte lengths to Annex B.
pub(crate) fn to_annex_b(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for unit in super::nal::units(data, Framing::LengthPrefixed(4)) {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(unit);
    }
    out
}

/// Prefixes each NAL unit with a 4-byte length.
pub(crate) fn length_prefixed(units: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for unit in units {
        out.extend_from_slice(&(unit.len() as u32).to_be_bytes());
        out.extend_from_slice(unit);
    }
    out
}

/// Calls the parsers with every prefix of the configuration and of the
/// packet, and with each byte of them changed, to check that they do not
/// panic on malformed input.
pub(crate) fn mangle(
    codec: &str,
    make_config: impl Fn(Vec<u8>) -> CodecConfig,
    config: &[u8],
    packet: &[u8],
) {
    let run = |config: &[u8], packet: &[u8], framing: Framing| {
        probe(
            codec,
            make_config(config.to_vec()),
            framing,
            None,
            &[packet],
        );
    };
    for framing in [Framing::LengthPrefixed(4), Framing::AnnexB] {
        for len in 0..=config.len() {
            run(&config[..len], packet, framing);
        }
        for len in 0..=packet.len() {
            run(config, &packet[..len], framing);
        }
    }
    for i in 0..config.len() {
        for value in [0x00, 0xFF, config[i] ^ 0x5A] {
            let mut changed = config.to_vec();
            changed[i] = value;
            run(&changed, packet, Framing::LengthPrefixed(4));
        }
    }
    for i in 0..packet.len() {
        for value in [0x00, 0xFF, packet[i] ^ 0x5A] {
            let mut changed = packet.to_vec();
            changed[i] = value;
            run(config, &changed, Framing::LengthPrefixed(4));
        }
    }
}
