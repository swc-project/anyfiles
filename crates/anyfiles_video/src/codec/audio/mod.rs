//! The audio codec parsers.
//!
//! The values follow what ffprobe prints after `avformat_find_stream_info`:
//! FFmpeg opens the decoder of each audio stream and decodes the first
//! packet, so the decoder sets the profile, the sample rate, and the
//! channel layout. Each codec module emulates the part of the decoder and
//! of the parser that sets these values.

mod aac;
mod aac_tables;
mod ac3;
mod alac;
mod dts;
mod flac;
mod layout;
mod mlp;
mod mpa;
mod pcm;
mod xiph;

use self::layout::Layout;
use super::{CodecConfig, CodecState, ParsedPacket};
use crate::info::Stream;

/// The audio object type of the MPEG-4 AudioSpecificConfig `config` that
/// the MOV demuxer of FFmpeg maps to a codec (`mp4_audio_types`): after
/// explicit SBR or PS signalling, the type of the underlying codec.
pub(crate) fn mp4_audio_object_type(config: &[u8]) -> Option<u32> {
    aac::underlying_object_type(config)
}

/// The state of the audio codec parsers of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct AudioState {
    /// The `objectTypeIndication` of the `DecoderConfigDescriptor` in the
    /// MP4 `esds` box, for example `0x40` for MPEG-4 audio or `0x6B` for
    /// MP3. The MP4 demuxer sets it before [`super::apply_config`]. The
    /// codec string of an `mp4a` sample entry uses it: `mp4a.40.<aot>` for
    /// `0x40`, else `mp4a.<OTI>` in uppercase hex, for example `mp4a.6B`.
    pub(crate) object_type_indication: Option<u8>,
    /// The state of the AAC parser.
    aac: aac::AacState,
    /// The state of the AC-3 and E-AC-3 parser.
    ac3: ac3::Ac3State,
    /// The stream needs no more packets.
    done: bool,
    /// The bit rate of the frame headers, when every frame header gives
    /// the same rate.
    header_bitrate: Option<u64>,
    /// The frame headers give different bit rates.
    variable_bitrate: bool,
}

impl AudioState {
    /// Records the bit rate of a frame header. A rate of 0 means that the
    /// header gives none.
    fn note_bitrate(&mut self, bitrate: u64) {
        if bitrate == 0 {
            return;
        }
        match self.header_bitrate {
            None => self.header_bitrate = Some(bitrate),
            Some(rate) if rate != bitrate => self.variable_bitrate = true,
            Some(_) => {}
        }
    }
}

/// The values that a codec header gives. `None` keeps the value of the
/// stream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Values {
    sample_rate: Option<u32>,
    layout: Option<Layout>,
    bits_per_sample: Option<u32>,
    profile: Option<Option<&'static str>>,
    bitrate: Option<u64>,
}

impl Values {
    /// Sets the values on `stream`.
    fn apply(self, stream: &mut Stream, state: &mut AudioState) {
        if let Some(profile) = self.profile {
            stream.profile = profile.map(str::to_owned);
        }
        if let Some(bitrate) = self.bitrate {
            state.note_bitrate(bitrate);
        }
        let Some(audio) = stream.audio_mut() else {
            return;
        };
        if let Some(rate) = self.sample_rate.filter(|rate| *rate > 0) {
            audio.sample_rate = Some(rate);
        }
        if let Some(layout) = self.layout.filter(|layout| layout.channels() > 0) {
            audio.channels = Some(layout.channels());
            audio.channel_layout = layout.name();
        }
        if let Some(bits) = self.bits_per_sample.filter(|bits| *bits > 0) {
            audio.bits_per_sample = Some(bits);
        }
    }
}

/// The FFmpeg name of the native channel layout `mask`, for example
/// `"stereo"`, or `None` for an empty mask. The MP4 demuxer uses it for
/// the `chan` box.
pub(crate) fn channel_layout_name(mask: u64) -> Option<String> {
    Layout::Mask(mask).name()
}

/// The FFmpeg name of the default layout of `channels` channels
/// (`av_channel_layout_default`), or `None` when FFmpeg has none.
pub(crate) fn default_channel_layout(channels: u32) -> Option<String> {
    layout::default_layout(channels).name()
}

/// Changes the codec of `stream`, as an FFmpeg parser that finds another
/// codec in the bitstream does (AC-3 to E-AC-3, or another MPEG audio
/// layer).
fn set_codec(stream: &mut Stream, codec: &str) {
    if stream.codec.as_deref() != Some(codec) {
        stream.codec = Some(codec.to_owned());
        stream.codec_long_name = None;
    }
}

/// Applies the codec configuration of a audio stream.
pub(crate) fn apply_config(stream: &mut Stream, state: &mut CodecState) {
    let codec = stream.codec.clone().unwrap_or_default();
    let audio = &mut state.audio;
    let values = match (codec.as_str(), &state.config) {
        ("aac", CodecConfig::Aac(config)) => audio.aac.apply_config(config).map(|info| Values {
            sample_rate: info.sample_rate,
            layout: info.layout,
            profile: Some(info.profile),
            ..Values::default()
        }),
        ("ac3", CodecConfig::Ac3(config)) => ac3::read_dac3(config),
        ("eac3", CodecConfig::Eac3(config)) => ac3::read_dec3(config),
        ("dts", CodecConfig::Dts(config)) => dts::read_ddts(config),
        ("flac", CodecConfig::Flac(config)) => {
            let values = flac::read_config(config);
            audio.done = values.is_some();
            values
        }
        ("opus", CodecConfig::Opus(config)) => xiph::read_opus_config(config),
        ("vorbis", CodecConfig::Vorbis(config)) => xiph::read_vorbis_config(config),
        ("alac", CodecConfig::Alac(config)) => alac::read_config(config),
        (codec, _) => pcm::bits_per_sample(codec).map(|bits| Values {
            bits_per_sample: Some(bits),
            ..Values::default()
        }),
    };
    if let Some(values) = values {
        values.apply(stream, audio);
    }
}

/// Parses one packet of the first-packet step of a audio stream. Returns
/// `true` when the stream needs no more packets.
pub(crate) fn inspect_packet(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> bool {
    let audio = &mut state.audio;
    if audio.done {
        return true;
    }
    let codec = stream.codec.clone().unwrap_or_default();
    let values = match codec.as_str() {
        "aac" => audio.aac.inspect_packet(data).map(|info| Values {
            sample_rate: info.sample_rate,
            layout: info.layout,
            profile: Some(info.profile),
            ..Values::default()
        }),
        "ac3" | "eac3" => audio.ac3.inspect_packet(data).map(|(eac3, values)| {
            set_codec(stream, if eac3 { "eac3" } else { "ac3" });
            values
        }),
        "dts" => dts::inspect_packet(data),
        "truehd" | "mlp" => mlp::inspect_packet(data),
        "mp1" | "mp2" | "mp3" => mpa::inspect_packet(data).map(|(layer, values)| {
            set_codec(stream, mpa::codec_name(layer));
            values
        }),
        "flac" => flac::inspect_packet(data),
        "pcm_bluray" => pcm::read_bluray_header(data),
        "pcm_dvd" => pcm::read_dvd_header(data),
        // The other codecs have nothing to read in the first packet.
        _ => {
            audio.done = true;
            return true;
        }
    };
    match values {
        Some(values) => {
            values.apply(stream, audio);
            audio.done = true;
            true
        }
        None if codec == "aac" && !audio.aac.needs_packets() => {
            audio.done = true;
            true
        }
        None => false,
    }
}

/// The codecs that have an FFmpeg parser.
const PARSED_CODECS: [&str; 31] = [
    "aac",
    "aac_latm",
    "ac3",
    "acelp.kelvin",
    "adpcm_adx",
    "amr_nb",
    "amr_wb",
    "cook",
    "dolby_e",
    "dts",
    "dvaudio",
    "eac3",
    "flac",
    "ftr",
    "g723_1",
    "g729",
    "gsm",
    "gsm_ms",
    "misc4",
    "mlp",
    "mp1",
    "mp2",
    "mp3",
    "mp3adu",
    "opus",
    "sbc",
    "sipr",
    "tak",
    "truehd",
    "vorbis",
    "xma2",
];

/// Returns what the FFmpeg parser of the codec reports for a packet of a
/// audio stream, or `None` when FFmpeg has no parser for the codec.
///
/// The parsers of AC-3 and MPEG audio also give the bit rate of each frame
/// header; [`finish`] uses it when every header gives the same rate.
pub(crate) fn parse_packet(
    stream: &Stream,
    state: &mut CodecState,
    data: &[u8],
) -> Option<ParsedPacket> {
    let codec = stream.codec.as_deref()?;
    if !PARSED_CODECS.contains(&codec) {
        return None;
    }
    let audio = &mut state.audio;
    match codec {
        "ac3" => {
            for bitrate in ac3::frame_bitrates(data) {
                audio.note_bitrate(bitrate);
            }
        }
        "mp1" | "mp2" | "mp3" => {
            for bitrate in mpa::frame_bitrates(data) {
                audio.note_bitrate(bitrate);
            }
        }
        _ => {}
    }
    Some(ParsedPacket::default())
}

/// Fills the fields of a audio stream that need every other field: the
/// codec string and the bit rate of the codec headers.
pub(crate) fn finish(stream: &mut Stream, state: &CodecState) {
    let audio = &state.audio;
    if stream.bitrate.is_none() && !audio.variable_bitrate {
        stream.bitrate = audio.header_bitrate;
    }
    if let Some(codec_string) = codec_string(stream, state) {
        stream.codec_string = Some(codec_string);
    }
}

/// The codec string of the WebCodecs codec registry, or the
/// `mp4a.<OTI>` form of an MP4 `mp4a` sample entry.
fn codec_string(stream: &Stream, state: &CodecState) -> Option<String> {
    let audio = &state.audio;
    let mp4a_oti = if state.sample_entry == Some(*b"mp4a") {
        audio.object_type_indication
    } else {
        None
    };
    let mp4a = |oti: u8| format!("mp4a.{oti:02X}");
    match stream.codec.as_deref()? {
        "aac" => match mp4a_oti {
            Some(oti @ 0x66..=0x68) => Some(mp4a(oti)),
            _ => audio.aac.codec_aot.map(|aot| format!("mp4a.40.{aot}")),
        },
        "ac3" => Some("ac-3".to_owned()),
        "eac3" => Some("ec-3".to_owned()),
        "opus" => Some("opus".to_owned()),
        "flac" => Some("flac".to_owned()),
        "vorbis" => Some("vorbis".to_owned()),
        "mp3" if mp4a_oti.is_none() => Some("mp3".to_owned()),
        _ => mp4a_oti.map(mp4a),
    }
}

/// Packs bit fields, most significant bit first, into bytes. The last
/// byte is padded with zeros.
#[cfg(test)]
pub(super) fn pack(fields: &[(u64, u32)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut used = 0;
    for &(value, bits) in fields {
        for bit in (0..bits).rev() {
            if used % 8 == 0 {
                bytes.push(0);
            }
            if (value >> bit) & 1 == 1 {
                *bytes.last_mut().unwrap() |= 0x80 >> (used % 8);
            }
            used += 1;
        }
    }
    bytes
}

/// Decodes a hex string.
#[cfg(test)]
pub(super) fn unhex(hex: &str) -> Vec<u8> {
    let hex: Vec<u8> = hex.bytes().filter(u8::is_ascii_hexdigit).collect();
    hex.chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::StreamKind;

    /// Makes an audio stream of `codec` with `config`, and applies it.
    fn make(codec: &str, config: CodecConfig) -> (Stream, CodecState) {
        let mut stream = Stream::new(StreamKind::Audio);
        stream.codec = Some(codec.to_owned());
        let mut state = CodecState {
            config,
            ..CodecState::default()
        };
        apply_config(&mut stream, &mut state);
        (stream, state)
    }

    #[test]
    fn makes_codec_strings() {
        let (mut stream, mut state) = make("aac", CodecConfig::Aac(vec![0x11, 0x90]));
        state.sample_entry = Some(*b"mp4a");
        state.audio.object_type_indication = Some(0x40);
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string.as_deref(), Some("mp4a.40.2"));

        state.audio.object_type_indication = Some(0x67);
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string.as_deref(), Some("mp4a.67"));

        let (mut stream, mut state) = make("mp3", CodecConfig::None);
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string.as_deref(), Some("mp3"));
        state.sample_entry = Some(*b"mp4a");
        state.audio.object_type_indication = Some(0x6b);
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string.as_deref(), Some("mp4a.6B"));

        let (mut stream, state) = make("mp2", CodecConfig::None);
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string, None);

        for (codec, string) in [
            ("ac3", "ac-3"),
            ("eac3", "ec-3"),
            ("opus", "opus"),
            ("flac", "flac"),
            ("vorbis", "vorbis"),
        ] {
            let (mut stream, state) = make(codec, CodecConfig::None);
            finish(&mut stream, &state);
            assert_eq!(stream.codec_string.as_deref(), Some(string));
        }

        let (mut stream, mut state) = make("dts", CodecConfig::None);
        state.sample_entry = Some(*b"mp4a");
        state.audio.object_type_indication = Some(0xa9);
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string.as_deref(), Some("mp4a.A9"));
    }

    #[test]
    fn sets_pcm_bits() {
        for (codec, bits) in [
            ("pcm_s16le", Some(16)),
            ("pcm_s24le", Some(24)),
            ("pcm_s16be", Some(16)),
            ("pcm_f32le", Some(32)),
            ("pcm_alaw", Some(8)),
            ("pcm_mulaw", Some(8)),
            ("aac", None),
        ] {
            let (stream, _) = make(codec, CodecConfig::None);
            assert_eq!(stream.audio().unwrap().bits_per_sample, bits, "{codec}");
        }
    }

    #[test]
    fn reports_parsers() {
        let (stream, mut state) = make("opus", CodecConfig::None);
        assert_eq!(
            parse_packet(&stream, &mut state, &[]),
            Some(ParsedPacket::default())
        );
        let (stream, mut state) = make("pcm_s16le", CodecConfig::None);
        assert_eq!(parse_packet(&stream, &mut state, &[]), None);
    }

    #[test]
    fn inspects_first_packets() {
        // An E-AC-3 frame in a stream that the container calls AC-3: the
        // FFmpeg parser switches the codec.
        let (mut stream, mut state) = make("ac3", CodecConfig::None);
        stream.codec_long_name = Some("ATSC A/52A (AC-3)");
        assert!(!inspect_packet(&mut stream, &mut state, &[0; 16]));
        let frame = unhex("0b77037f3f87c00020f820000200400004001fcc7e0107e1");
        assert!(inspect_packet(&mut stream, &mut state, &frame));
        assert_eq!(stream.codec.as_deref(), Some("eac3"));
        assert_eq!(stream.codec_long_name, None);
        let audio = stream.audio().unwrap();
        assert_eq!(audio.channel_layout.as_deref(), Some("5.1(side)"));
        assert_eq!(audio.channels, Some(6));
        assert_eq!(audio.sample_rate, Some(48000));
        assert!(inspect_packet(&mut stream, &mut state, &[0; 16]));
        finish(&mut stream, &state);
        assert_eq!(stream.bitrate, Some(448000));
        assert_eq!(stream.codec_string.as_deref(), Some("ec-3"));

        // An MPEG audio stream that the container calls MP3, with layer II
        // frames.
        let (mut stream, mut state) = make("mp3", CodecConfig::None);
        assert!(inspect_packet(
            &mut stream,
            &mut state,
            &0xfffd_e4c4u32.to_be_bytes()
        ));
        assert_eq!(stream.codec.as_deref(), Some("mp2"));
        assert_eq!(
            stream.audio().unwrap().channel_layout.as_deref(),
            Some("mono")
        );

        // Codecs with nothing to read need no packets.
        let (mut stream, mut state) = make("opus", CodecConfig::None);
        assert!(inspect_packet(&mut stream, &mut state, &[]));
    }

    #[test]
    fn keeps_constant_header_bit_rates() {
        let header = |rate_index: u32| (0xfffb_0464 | (rate_index << 12)).to_be_bytes();
        let (mut stream, mut state) = make("mp3", CodecConfig::None);
        assert!(inspect_packet(&mut stream, &mut state, &header(9)));
        parse_packet(&stream, &mut state, &header(9)).unwrap();
        finish(&mut stream, &state);
        assert_eq!(stream.bitrate, Some(128_000));
        // A variable bit rate gives no bit rate.
        parse_packet(&stream, &mut state, &header(8)).unwrap();
        stream.bitrate = None;
        finish(&mut stream, &state);
        assert_eq!(stream.bitrate, None);
        // The bit rate of the container is kept.
        let (mut stream, mut state) = make("mp3", CodecConfig::None);
        stream.bitrate = Some(1000);
        inspect_packet(&mut stream, &mut state, &header(9));
        finish(&mut stream, &state);
        assert_eq!(stream.bitrate, Some(1000));
    }

    #[test]
    fn applies_configs() {
        let (stream, mut state) = make("aac", CodecConfig::Aac(unhex("118856e500")));
        assert_eq!(stream.profile.as_deref(), Some("LC"));
        assert_eq!(
            stream.audio().unwrap().channel_layout.as_deref(),
            Some("mono")
        );
        let mut stream = stream;
        // The first packet is read once; an AAC packet without syntax
        // elements gives the same values.
        assert!(inspect_packet(&mut stream, &mut state, &[0xe0]));
        assert!(inspect_packet(&mut stream, &mut state, &[0xe0]));

        let (stream, _) = make("ac3", CodecConfig::Ac3(unhex("103de0")));
        let audio = stream.audio().unwrap();
        assert_eq!(audio.channel_layout.as_deref(), Some("5.1(side)"));
        assert_eq!(audio.sample_rate, Some(48000));
        assert_eq!(audio.bits_per_sample, None);

        let alac =
            unhex("00000024616c616300000000000010000010280a0e02000000004004001770000000bb80");
        let (stream, _) = make("alac", CodecConfig::Alac(alac));
        let audio = stream.audio().unwrap();
        assert_eq!(audio.bits_per_sample, Some(16));
        assert_eq!(audio.channel_layout.as_deref(), Some("stereo"));

        let (stream, _) = make("opus", CodecConfig::Opus(unhex("000201380000bb80000000")));
        let audio = stream.audio().unwrap();
        assert_eq!(audio.sample_rate, Some(48000));
        assert_eq!(audio.channels, Some(2));

        // A configuration that does not match the codec is ignored.
        let (stream, _) = make("aac", CodecConfig::Ac3(unhex("103de0")));
        assert_eq!(stream.audio().unwrap().channels, None);
    }

    #[test]
    fn survives_random_data() {
        let mut seed = 0x9e37_79b9u32;
        let mut random = |len: usize| -> Vec<u8> {
            (0..len)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    seed as u8
                })
                .collect()
        };
        let codecs = [
            "aac",
            "ac3",
            "eac3",
            "dts",
            "truehd",
            "mlp",
            "mp1",
            "mp2",
            "mp3",
            "flac",
            "opus",
            "vorbis",
            "alac",
            "pcm_bluray",
            "pcm_dvd",
            "pcm_s16le",
        ];
        for round in 0..300 {
            let len = round % 97 + round / 3;
            for codec in codecs {
                let bytes = random(len);
                let config = match round % 9 {
                    0 => CodecConfig::Aac(bytes),
                    1 => CodecConfig::Ac3(bytes),
                    2 => CodecConfig::Eac3(bytes),
                    3 => CodecConfig::Dts(bytes),
                    4 => CodecConfig::Flac(bytes),
                    5 => CodecConfig::Opus(bytes),
                    6 => CodecConfig::Vorbis(bytes),
                    7 => CodecConfig::Alac(bytes),
                    _ => CodecConfig::None,
                };
                let (mut stream, mut state) = make(codec, config);
                let mut packet = random(len * 4);
                // Sync words make the parsers look further.
                if let Some(start) = packet.get_mut(..4) {
                    start.copy_from_slice(match round % 5 {
                        0 => &[0x0b, 0x77, 0x03, 0x7f],
                        1 => &[0x7f, 0xfe, 0x80, 0x01],
                        2 => &[0x64, 0x58, 0x20, 0x25],
                        3 => &[0xff, 0xf1, 0x50, 0x80],
                        _ => &[0xff, 0xfb, 0x94, 0x64],
                    });
                }
                inspect_packet(&mut stream, &mut state, &packet);
                parse_packet(&stream, &mut state, &packet);
                finish(&mut stream, &state);
            }
        }
    }
}
