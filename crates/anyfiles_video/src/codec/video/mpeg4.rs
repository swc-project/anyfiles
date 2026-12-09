//! The MPEG-4 Part 2 video parser.
//!
//! The values follow the FFmpeg 7.0.2 decoder (`mpeg4videodec.c`): the
//! visual object sequence header for the profile and the level, the
//! visual object header for the color, and the video object layer header
//! for the size, the sample aspect ratio, and the frame rate.
//!
//! The codec string is the RFC 6381 form `mp4v.20.<pl>`, with the decimal
//! `profile_and_level_indication`, and only in an ISO BMFF file: the
//! WebCodecs registry has no MPEG-4 Part 2 form.

use super::color;
use super::mpeg12::start_codes;
use crate::codec::{CodecConfig, CodecState, ParsedPacket};
use crate::info::{ChromaSubsampling, ColorRange, Rational, Stream};
use crate::input::BitReader;

/// The start code of a visual object sequence.
const VOS: u8 = 0xb0;
/// The start code of a visual object.
const VISUAL_OBJECT: u8 = 0xb5;
/// The start code of a video object plane.
const VOP: u8 = 0xb6;
/// The `vop_coding_type` of a B-VOP.
const B_VOP: u8 = 2;

/// The video object type of the Simple profile.
const SIMPLE_VO_TYPE: u32 = 1;
/// The video object type of the Simple Studio profile.
const SIMPLE_STUDIO_VO_TYPE: u32 = 14;
/// The video object type of the Core Studio profile.
const CORE_STUDIO_VO_TYPE: u32 = 15;
/// The video object type of the Advanced Simple profile.
const ADV_SIMPLE_VO_TYPE: u32 = 17;
/// The FFmpeg profile number of the Simple Studio profile.
const PROFILE_SIMPLE_STUDIO: u8 = 14;

/// `ff_h263_pixel_aspect`: the sample aspect ratio of each
/// `aspect_ratio_info`. 0/1 is none, and 15 is the extended form.
const PIXEL_ASPECT: [(i64, i64); 6] = [(0, 1), (1, 1), (12, 11), (10, 11), (16, 11), (40, 33)];

/// The state of the MPEG-4 Part 2 parser of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct Mpeg4State {
    /// `profile_and_level_indication` of the visual object sequence header.
    profile_and_level: Option<u8>,
    /// A video object layer header has been read.
    vol_seen: bool,
    /// The first packet has been read.
    done: bool,
}

/// Applies the codec configuration of a MPEG-4 Part 2 video stream: the
/// headers in the MP4 DecoderSpecificInfo, the Matroska `CodecPrivate`,
/// or the AVI `strf` extra data.
pub(crate) fn apply_config(stream: &mut Stream, state: &mut CodecState) {
    let data = match &state.config {
        CodecConfig::Mpeg4Visual(data) | CodecConfig::Other(data) => data.clone(),
        _ => return,
    };
    read_headers(stream, state, &data);
}

/// Parses one packet of the first-packet step. Returns `true` when the
/// stream needs no more packets.
pub(crate) fn inspect_packet(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> bool {
    if state.video.mpeg4.done {
        return true;
    }
    if let Some(video) = stream.video_mut() {
        video.closed_captions.get_or_insert(false);
    }
    read_headers(stream, state, data);
    state.video.mpeg4.done = state.video.mpeg4.vol_seen;
    state.video.mpeg4.done
}

/// Returns what the FFmpeg MPEG-4 parser reports for a packet: it sets no
/// `repeat_pict`. Records a B picture in `state.video.b_pictures`: the
/// parser gives the `vop_coding_type` of the first VOP of the packet.
pub(crate) fn parse_packet(
    _stream: &Stream,
    state: &mut CodecState,
    data: &[u8],
) -> Option<ParsedPacket> {
    let b_picture = start_codes(data)
        .find(|(code, _)| *code == VOP)
        .and_then(|(_, rest)| rest.first())
        .is_some_and(|byte| byte >> 6 == B_VOP);
    state.video.b_pictures |= b_picture;
    Some(ParsedPacket { repeat_pict: 0 })
}

/// Fills the codec string of an ISO BMFF stream.
pub(crate) fn finish(stream: &mut Stream, state: &CodecState) {
    if state.sample_entry.is_some() {
        stream.codec_string = Some(match state.video.mpeg4.profile_and_level {
            Some(value) => format!("mp4v.20.{value}"),
            None => "mp4v.20".to_owned(),
        });
    }
}

/// Reads the headers before the first video object plane.
fn read_headers(stream: &mut Stream, state: &mut CodecState, data: &[u8]) {
    for (code, rest) in start_codes(data) {
        match code {
            VOS => {
                if let Some(&value) = rest.first() {
                    apply_profile_level(stream, value);
                    state.video.mpeg4.profile_and_level = Some(value);
                }
            }
            VISUAL_OBJECT => read_visual_object(stream, rest),
            0x20..=0x2f => {
                if !state.video.mpeg4.vol_seen && read_vol(stream, state, rest).is_some() {
                    state.video.mpeg4.vol_seen = true;
                }
            }
            VOP => break,
            _ => {}
        }
    }
}

/// Sets the profile and the level of `profile_and_level_indication`, as
/// `mpeg4_decode_profile_level`.
fn apply_profile_level(stream: &mut Stream, value: u8) {
    let profile = value >> 4;
    let mut level = value & 0x0f;
    if profile == 0 && level == 8 {
        level = 0; // Simple profile level 0
    }
    stream.profile = profile_name(profile).map(str::to_owned);
    stream.level_idc = Some(i32::from(level));
    stream.level = Some(if profile == 0 && level == 9 {
        "0b".to_owned()
    } else {
        level.to_string()
    });
}

/// The FFmpeg name of an MPEG-4 Part 2 profile (`ff_mpeg4_video_profiles`).
fn profile_name(profile: u8) -> Option<&'static str> {
    Some(match profile {
        0 => "Simple Profile",
        1 => "Simple Scalable Profile",
        2 => "Core Profile",
        3 => "Main Profile",
        4 => "N-bit Profile",
        5 => "Scalable Texture Profile",
        6 => "Simple Face Animation Profile",
        7 => "Basic Animated Texture Profile",
        8 => "Hybrid Profile",
        9 => "Advanced Real Time Simple Profile",
        10 => "Code Scalable Profile",
        11 => "Advanced Coding Profile",
        12 => "Advanced Core Profile",
        13 => "Advanced Scalable Texture Profile",
        14 => "Simple Studio Profile",
        15 => "Advanced Simple Profile",
        _ => return None,
    })
}

/// Reads a visual object header as `mpeg4_decode_visual_object`: the
/// color of the video signal type.
fn read_visual_object(stream: &mut Stream, data: &[u8]) {
    let mut bits = BitReader::new(data);
    let _ = (|| {
        if bits.flag()? {
            bits.skip(4 + 3)?; // visual_object_verid, visual_object_priority
        }
        let visual_object_type = bits.u32(4)?;
        if visual_object_type != 1 && visual_object_type != 2 {
            return Some(());
        }
        if !bits.flag()? {
            return Some(()); // video_signal_type
        }
        bits.skip(3)?; // video_format
        let full_range = bits.flag()?;
        let color = if bits.flag()? {
            Some((bits.u32(8)? as u8, bits.u32(8)? as u8, bits.u32(8)? as u8))
        } else {
            None
        };
        let video = stream.video_mut()?;
        video.color_range = Some(if full_range {
            ColorRange::Pc
        } else {
            ColorRange::Tv
        });
        if let Some((primaries, transfer, matrix)) = color {
            video.color_primaries = color::primaries(primaries);
            video.color_transfer = color::transfer(transfer);
            video.color_space = color::matrix(matrix);
        }
        Some(())
    })();
}

/// Reads a video object layer header as `decode_vol_header`, up to the
/// `interlaced` flag.
fn read_vol(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> Option<()> {
    let mut bits = BitReader::new(data);
    bits.skip(1)?; // random_accessible_vol
    let vo_type = bits.u32(8)?;
    if vo_type == SIMPLE_STUDIO_VO_TYPE || vo_type == CORE_STUDIO_VO_TYPE {
        // The studio profiles have another header; only the profile is
        // read.
        stream.profile = profile_name(PROFILE_SIMPLE_STUDIO).map(str::to_owned);
        return Some(());
    }
    let vo_ver_id = if bits.flag()? {
        let vo_ver_id = bits.u32(4)?;
        bits.skip(3)?; // video_object_layer_priority
        vo_ver_id
    } else {
        1
    };
    let aspect_ratio_info = bits.u32(4)?;
    let sar = if aspect_ratio_info == 15 {
        let num = i64::from(bits.u32(8)?);
        let den = i64::from(bits.u32(8)?);
        (num, den)
    } else {
        PIXEL_ASPECT
            .get(aspect_ratio_info as usize)
            .copied()
            .unwrap_or((0, 1))
    };
    let low_delay = if bits.flag()? {
        // vol_control_parameters
        bits.skip(2)?; // chroma_format
        let low_delay = bits.flag()?;
        if bits.flag()? {
            bits.skip(79)?; // vbv_parameters
        }
        low_delay
    } else {
        vo_type == SIMPLE_VO_TYPE || vo_type == ADV_SIMPLE_VO_TYPE
    };
    let shape = bits.u32(2)?;
    if shape == 3 && vo_ver_id != 1 {
        bits.skip(4)?; // video_object_layer_shape_extension
    }
    bits.skip(1)?; // marker
    let resolution = bits.u32(16)?;
    if resolution == 0 {
        return None;
    }
    let increment_bits = (32 - (resolution - 1).leading_zeros()).max(1);
    bits.skip(1)?; // marker
    let increment = if bits.flag()? {
        bits.u32(increment_bits)?
    } else {
        1
    };
    // The decoder sets the frame rate to resolution / increment, or to
    // resolution / 1 without fixed_vop_rate.
    state.frame_rate = Rational::new(i64::from(resolution), i64::from(increment));
    let mut size = None;
    let mut interlaced = None;
    if shape != 2 {
        if shape == 0 {
            bits.skip(1)?;
            let width = bits.u32(13)?;
            bits.skip(1)?;
            let height = bits.u32(13)?;
            bits.skip(1)?;
            if width > 0 && height > 0 {
                size = Some((width, height));
            }
        }
        interlaced = Some(bits.flag()?);
    }
    let video = stream.video_mut()?;
    if let Some((width, height)) = size {
        video.width = Some(width);
        video.height = Some(height);
    }
    // A sample aspect ratio of 0 (unknown) keeps the container value.
    if sar.0 > 0
        && sar.1 > 0
        && let Some(sar) = Rational::new(sar.0, sar.1)
    {
        video.sample_aspect_ratio = Some(sar);
        video.display_aspect_ratio = None;
    }
    video.bit_depth = Some(8);
    video.chroma_subsampling = Some(ChromaSubsampling::Yuv420);
    video.has_b_frames = Some(!low_delay);
    if interlaced.is_some() {
        video.interlaced = interlaced;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::Framing;
    use crate::codec::video::testing;
    use crate::info::StreamKind;

    /// The DecoderSpecificInfo of `ffmpeg -f lavfi -i
    /// testsrc=size=320x240:rate=25 -frames:v 5 -c:v mpeg4 -vtag mp4v` in
    /// MP4. ffprobe: Simple Profile, level 1, 320x240, SAR 1:1, no B-frames,
    /// 25/1.
    const DSI_SIMPLE: &[u8] = &[
        0x00, 0x00, 0x01, 0xb0, 0x01, 0x00, 0x00, 0x01, 0xb5, 0x89, 0x13, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x20, 0x00, 0xc4, 0x8d, 0x88, 0x00, 0xcd, 0x0a, 0x04, 0x1e, 0x14, 0x43,
        0x00, 0x00, 0x01, 0xb2, 0x4c, 0x61, 0x76, 0x63,
    ];

    /// The start of the first packet of the same at 30000/1001 with
    /// `-vtag xvid -bf 2 -aspect 16:9` in AVI. ffprobe: Advanced Simple
    /// Profile, level 1, SAR 4:3, B-frames.
    const AVI_ASP: &[u8] = &[
        0x00, 0x00, 0x01, 0xb0, 0xf1, 0x00, 0x00, 0x01, 0xb5, 0xa9, 0x13, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x20, 0x08, 0xd4, 0xf8, 0x20, 0x1d, 0x0b, 0xa9, 0x85, 0x0a, 0x04, 0x1e,
        0x14, 0x10, 0x3f, 0x00, 0x00, 0x01, 0xb3, 0x00, 0x10, 0x07, 0x00, 0x00, 0x01, 0xb6, 0x10,
        0x00,
    ];

    /// The same at 25/1 with `-flags +ildct+ilme -bf 1`. ffprobe: field
    /// order unknown, 25/1.
    const AVI_INTERLACED: &[u8] = &[
        0x00, 0x00, 0x01, 0xb0, 0xf1, 0x00, 0x00, 0x01, 0xb5, 0xa9, 0x13, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x20, 0x08, 0xd4, 0xf8, 0x20, 0x1d, 0x08, 0x00, 0xcd, 0x0a, 0x04, 0x1e,
        0x1c, 0x10, 0x3f, 0x00, 0x00, 0x01, 0xb6, 0x10, 0x60,
    ];

    /// The headers of `-bf 2` at 160x120 and 25/1 in a raw `m4v` stream,
    /// with the VOL rewritten without `vol_control_parameters`. ffprobe of
    /// the stream in MPEG-PS: Advanced Simple Profile, `has_b_frames` 1 (the
    /// parser sees the B-VOPs); the decoder alone assumes low delay.
    const ASP_NO_VOL_CONTROL: &[u8] = &[
        0x00, 0x00, 0x01, 0xb0, 0xf1, 0x00, 0x00, 0x01, 0xb5, 0xa9, 0x13, 0x00, 0x00, 0x01, 0x00,
        0x00, 0x00, 0x01, 0x20, 0x08, 0xd4, 0x88, 0x80, 0x0c, 0xd0, 0x50, 0x40, 0xf1, 0x41, 0x03,
    ];

    fn mpeg4_stream() -> Stream {
        let mut stream = Stream::new(StreamKind::Video);
        stream.codec = Some("mpeg4".to_owned());
        stream
    }

    #[test]
    fn reads_decoder_specific_info() {
        let mut stream = mpeg4_stream();
        let mut state = CodecState {
            config: CodecConfig::Mpeg4Visual(DSI_SIMPLE.to_vec()),
            sample_entry: Some(*b"mp4v"),
            ..CodecState::default()
        };
        apply_config(&mut stream, &mut state);
        assert_eq!(stream.profile.as_deref(), Some("Simple Profile"));
        assert_eq!(stream.level.as_deref(), Some("1"));
        assert_eq!(stream.level_idc, Some(1));
        let video = stream.video().unwrap();
        assert_eq!((video.width, video.height), (Some(320), Some(240)));
        assert_eq!(video.sample_aspect_ratio, Rational::new(1, 1));
        assert_eq!(video.has_b_frames, Some(false));
        assert_eq!(video.color_range, None);
        assert_eq!(state.frame_rate, Rational::new(25, 1));
        assert!(inspect_packet(&mut stream, &mut state, &[0, 0, 1, 0xb6]));
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string.as_deref(), Some("mp4v.20.1"));
    }

    #[test]
    fn reads_first_avi_packet() {
        let mut stream = mpeg4_stream();
        let mut state = CodecState::default();
        apply_config(&mut stream, &mut state);
        assert!(inspect_packet(&mut stream, &mut state, AVI_ASP));
        assert_eq!(stream.profile.as_deref(), Some("Advanced Simple Profile"));
        assert_eq!(stream.level_idc, Some(1));
        let video = stream.video().unwrap();
        assert_eq!((video.width, video.height), (Some(320), Some(240)));
        assert_eq!(video.sample_aspect_ratio, Rational::new(4, 3));
        assert_eq!(video.has_b_frames, Some(true));
        assert_eq!(video.interlaced, Some(false));
        // The FFmpeg encoder writes fixed_vop_rate 0, so the decoder sets
        // the frame rate to vop_time_increment_resolution / 1.
        assert_eq!(state.frame_rate, Rational::new(30000, 1));
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string, None);

        let mut stream = mpeg4_stream();
        let mut state = CodecState::default();
        assert!(inspect_packet(&mut stream, &mut state, AVI_INTERLACED));
        let video = stream.video().unwrap();
        assert_eq!(video.interlaced, Some(true));
        assert_eq!(video.field_order, None);
        assert_eq!(state.frame_rate, Rational::new(25, 1));
    }

    #[test]
    fn records_b_vops() {
        // An I-VOP and a P-VOP: the VOL assumes low delay.
        let i_vop: &[u8] = &[0x00, 0x00, 0x01, 0xb6, 0x10, 0x60];
        let p_vop: &[u8] = &[0x00, 0x00, 0x01, 0xb6, 0x51, 0xf0];
        let b_vop: &[u8] = &[0x00, 0x00, 0x01, 0xb6, 0x90, 0xe0];
        let config = || CodecConfig::Mpeg4Visual(ASP_NO_VOL_CONTROL.to_vec());
        let probe = testing::probe("mpeg4", config(), Framing::Raw, None, &[i_vop, p_vop]);
        assert_eq!(probe.stream.video().unwrap().has_b_frames, Some(false));
        // The parser gives the type of the first VOP of a packet: a B-VOP
        // raises `has_b_frames`.
        let probe = testing::probe(
            "mpeg4",
            config(),
            Framing::Raw,
            None,
            &[i_vop, p_vop, b_vop],
        );
        assert_eq!(probe.stream.video().unwrap().has_b_frames, Some(true));
        assert_eq!(
            probe.parsed.last(),
            Some(&Some(ParsedPacket { repeat_pict: 0 }))
        );
        // A packet of a P-VOP and a B-VOP (packed bitstream) is a P picture.
        let packed = [p_vop, b_vop].concat();
        let probe = testing::probe("mpeg4", config(), Framing::Raw, None, &[i_vop, &packed]);
        assert_eq!(probe.stream.video().unwrap().has_b_frames, Some(false));
    }

    #[test]
    fn maps_simple_profile_level_0() {
        let mut stream = mpeg4_stream();
        apply_profile_level(&mut stream, 0x08);
        assert_eq!(stream.level_idc, Some(0));
        assert_eq!(stream.level.as_deref(), Some("0"));
        apply_profile_level(&mut stream, 0xf5);
        assert_eq!(stream.profile.as_deref(), Some("Advanced Simple Profile"));
        assert_eq!(stream.level_idc, Some(5));
    }

    #[test]
    fn reads_without_panicking_on_truncated_input() {
        for data in [DSI_SIMPLE, AVI_ASP, AVI_INTERLACED] {
            for len in 0..data.len() {
                let mut stream = mpeg4_stream();
                let mut state = CodecState {
                    config: CodecConfig::Mpeg4Visual(data[..len].to_vec()),
                    ..CodecState::default()
                };
                apply_config(&mut stream, &mut state);
                inspect_packet(&mut stream, &mut state, &data[..len]);
                finish(&mut stream, &state);
            }
        }
    }
}
