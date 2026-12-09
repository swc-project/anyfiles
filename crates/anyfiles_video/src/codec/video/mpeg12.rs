//! The MPEG-1 and MPEG-2 video parser.
//!
//! The values follow FFmpeg 7.0.2: the decoder (`mpeg12dec.c`) for the
//! sequence values, the sample aspect ratio, and the closed captions, and
//! the parser (`mpegvideo_parser.c`) for the field order and `repeat_pict`.

use super::color;
use crate::codec::{CodecConfig, CodecState, ParsedPacket};
use crate::codecs;
use crate::info::{ChromaSubsampling, ColorRange, FieldOrder, Rational, Stream};
use crate::input::BitReader;

/// The start code of a picture.
const PICTURE: u8 = 0x00;
/// The last start code of a slice.
const SLICE_MAX: u8 = 0xaf;
/// The start code of user data.
const USER_DATA: u8 = 0xb2;
/// The start code of a sequence header.
const SEQUENCE: u8 = 0xb3;
/// The start code of an extension.
const EXTENSION: u8 = 0xb5;
/// The start code of a group of pictures.
const GOP: u8 = 0xb8;

/// `ff_mpeg12_frame_rate_tab`: the frame rate of each `frame_rate_code`,
/// with the codes 9 to 13 of Xing and libmpeg3.
const FRAME_RATES: [(i64, i64); 16] = [
    (0, 0),
    (24000, 1001),
    (24, 1),
    (25, 1),
    (30000, 1001),
    (30, 1),
    (50, 1),
    (60000, 1001),
    (60, 1),
    (15, 1),
    (5, 1),
    (10, 1),
    (12, 1),
    (15, 1),
    (0, 0),
    (0, 0),
];

/// The MPEG-1 sample aspect ratio of each `aspect_ratio_information`: the
/// inverse of `av_d2q(ff_mpeg1_aspect[i], 255)`, as FFmpeg computes it.
/// The values were checked with ffprobe 7.0.2. Codes 0 and 15 give none.
const MPEG1_SAR: [(i64, i64); 16] = [
    (0, 1),
    (1, 1),
    (49, 33),
    (64, 45),
    (239, 182),
    (36, 29),
    (32, 27),
    (169, 151),
    (178, 163),
    (54, 53),
    (196, 201),
    (187, 200),
    (200, 219),
    (127, 147),
    (134, 161),
    (0, 1),
];

/// `ff_mpeg2_aspect`: the MPEG-2 display aspect ratio of each
/// `aspect_ratio_information` (1 is a square sample aspect ratio).
const MPEG2_ASPECT: [(i64, i64); 16] = [
    (0, 1),
    (1, 1),
    (4, 3),
    (16, 9),
    (221, 100),
    (0, 1),
    (0, 1),
    (0, 1),
    (0, 1),
    (0, 1),
    (0, 1),
    (0, 1),
    (0, 1),
    (0, 1),
    (0, 1),
    (0, 1),
];

/// The most closed caption bytes of a frame that FFmpeg keeps
/// (`3 * A53_MAX_CC_COUNT`).
const MAX_CC_BYTES: usize = 3 * 2000;

/// The closed caption format of the first user data with captions, as
/// `Mpeg2ClosedCaptionsFormat`. FFmpeg reads only that format after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CcFormat {
    /// No captions seen yet.
    #[default]
    Auto,
    /// ATSC A/53 Part 4 (`GA94`).
    A53,
    /// SCTE-20.
    Scte20,
    /// DVD (`CC\x01\xf8`).
    Dvd,
    /// Dish Network.
    Dish,
}

/// The sequence values of the decoder.
#[derive(Clone, Copy, Debug, Default)]
struct Sequence {
    /// `horizontal_size`, with the extension bits.
    width: u32,
    /// `vertical_size`, with the extension bits.
    height: u32,
    /// `aspect_ratio_information`.
    aspect_ratio_info: u8,
    /// `frame_rate_code`, 1 for an invalid code (as the decoder).
    frame_rate_index: u8,
    /// The sequence extension follows the sequence header: MPEG-2.
    mpeg2: bool,
    /// `profile_and_level_indication` of the sequence extension.
    profile_and_level: u8,
    /// `progressive_sequence`.
    progressive_sequence: bool,
    /// `chroma_format`: 1 (4:2:0), 2 (4:2:2), or 3 (4:4:4).
    chroma_format: u8,
    /// `low_delay`.
    low_delay: bool,
    /// `frame_rate_extension_n` + 1 and `frame_rate_extension_d` + 1.
    frame_rate_ext: (i64, i64),
    /// The pan-scan size of the sequence display extension: 16 times the
    /// display size, as FFmpeg stores it.
    pan_scan: (i64, i64),
    /// The color description of the sequence display extension.
    color: Option<(u8, u8, u8)>,
}

/// The state of the MPEG-1/2 video parser of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct Mpeg12State {
    /// The time code of the first GOP header, `HH:MM:SS:FF`, or
    /// `HH:MM:SS;FF` for drop frame, as `av_timecode_make_mpeg_tc_string`.
    /// The demuxer uses it for `VideoInfo::timecode`. The parser also sets
    /// the `timecode` tag of the stream.
    pub(crate) timecode: Option<String>,
    /// The sequence values of the decoder.
    sequence: Option<Sequence>,
    /// The first picture has been read.
    done: bool,
    /// The closed caption format of the decoder.
    cc_format: CcFormat,
    /// The parser state: `codec_id` is MPEG-2. `None` before the first
    /// packet, when the codec name of the stream decides.
    parser_mpeg2: Option<bool>,
    /// The parser state: `progressive_sequence`.
    parser_progressive_sequence: bool,
    /// The parser state: the last `repeat_pict`, which the parser keeps
    /// for a packet without a picture coding extension.
    parser_repeat_pict: i32,
}

/// Returns each start code of `data` with the bytes after it, up to the
/// end of `data`, as `avpriv_find_start_code`.
pub(super) fn start_codes(data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut pos = 0usize;
    std::iter::from_fn(move || {
        let rest = data.get(pos..)?;
        let offset = rest
            .windows(4)
            .position(|w| w[0] == 0 && w[1] == 0 && w[2] == 1)?;
        let code_pos = pos + offset + 3;
        let code = *data.get(code_pos)?;
        pos = code_pos + 1;
        Some((code, data.get(pos..).unwrap_or(&[])))
    })
}

/// Applies the codec configuration of a MPEG-1 and MPEG-2 video stream: the
/// sequence header in the Matroska `CodecPrivate` or the MP4
/// DecoderSpecificInfo.
pub(crate) fn apply_config(stream: &mut Stream, state: &mut CodecState) {
    let data = match &state.config {
        CodecConfig::Other(data) | CodecConfig::Mpeg4Visual(data) => data.clone(),
        _ => return,
    };
    let mpeg = &mut state.video.mpeg12;
    for (code, rest) in start_codes(&data) {
        match code {
            SEQUENCE => read_sequence(mpeg, rest),
            EXTENSION => read_extension(mpeg, rest, None),
            _ => {}
        }
    }
    apply_sequence(stream, state);
}

/// Parses one packet of the first-packet step. Returns `true` when the
/// stream needs no more packets.
pub(crate) fn inspect_packet(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> bool {
    if state.video.mpeg12.done {
        return true;
    }
    if let Some(video) = stream.video_mut() {
        video.closed_captions.get_or_insert(false);
    }
    let mut picture_seen = false;
    // The picture coding extension of the first picture of the packet.
    let mut picture_ext: Option<PictureExt> = None;
    let mut picture_exts = 0;
    for (code, rest) in start_codes(data) {
        let mpeg = &mut state.video.mpeg12;
        match code {
            SEQUENCE => read_sequence(mpeg, rest),
            EXTENSION => {
                let mut ext = None;
                read_extension(mpeg, rest, Some(&mut ext));
                if let Some(ext) = ext
                    && picture_seen
                {
                    picture_exts += 1;
                    picture_ext.get_or_insert(ext);
                }
            }
            GOP => {
                if mpeg.timecode.is_none()
                    && let Some(timecode) = gop_timecode(rest)
                {
                    stream.tags.insert("timecode", timecode.clone());
                    mpeg.timecode = Some(timecode);
                }
            }
            PICTURE => {
                if mpeg.sequence.is_some() && !picture_seen {
                    picture_seen = true;
                    apply_sequence(stream, state);
                }
            }
            USER_DATA => {
                if user_data_has_captions(&mut state.video.mpeg12.cc_format, rest)
                    && let Some(video) = stream.video_mut()
                {
                    video.closed_captions = Some(true);
                }
            }
            1..=SLICE_MAX => break,
            _ => {}
        }
    }
    if !picture_seen {
        return false;
    }
    let mpeg2 = state.video.mpeg12.sequence.is_some_and(|s| s.mpeg2);
    let progressive_sequence = state
        .video
        .mpeg12
        .sequence
        .is_none_or(|s| s.progressive_sequence);
    // The field order of the parser for the first packet.
    let field_order = if !mpeg2 {
        Some(FieldOrder::Progressive)
    } else if picture_exts > 1 {
        picture_ext.and_then(|ext| match ext.picture_structure {
            1 => Some(FieldOrder::Tt),
            2 => Some(FieldOrder::Bb),
            _ => None,
        })
    } else {
        picture_ext.map(|ext| {
            if !progressive_sequence && !ext.progressive_frame {
                if ext.top_field_first {
                    FieldOrder::Tt
                } else {
                    FieldOrder::Bb
                }
            } else {
                FieldOrder::Progressive
            }
        })
    };
    // As the FFmpeg parser, which fills the field order only when the
    // container has none.
    if let Some(video) = stream.video_mut()
        && let Some(field_order) = field_order
    {
        video.field_order.get_or_insert(field_order);
        video
            .interlaced
            .get_or_insert(matches!(field_order, FieldOrder::Tt | FieldOrder::Bb));
    }
    state.video.mpeg12.done = true;
    true
}

/// Returns what the FFmpeg parser reports for a packet: `repeat_pict` from
/// the picture coding extension, as `mpegvideo_extract_headers`.
pub(crate) fn parse_packet(
    stream: &Stream,
    state: &mut CodecState,
    data: &[u8],
) -> Option<ParsedPacket> {
    let mpeg = &mut state.video.mpeg12;
    let mut mpeg2 = mpeg
        .parser_mpeg2
        .unwrap_or(stream.codec.as_deref() == Some("mpeg2video"));
    let mut repeat_pict = mpeg.parser_repeat_pict;
    let mut picture_exts = 0;
    for (code, rest) in start_codes(data) {
        match code {
            SEQUENCE if rest.len() >= 7 => mpeg2 = false,
            EXTENSION => match rest.first().map(|b| b >> 4) {
                Some(1) if rest.len() >= 6 => {
                    mpeg.parser_progressive_sequence = rest.get(1).is_some_and(|b| b & 0x08 != 0);
                    mpeg2 = true;
                }
                Some(8) if rest.len() >= 5 => {
                    let top_field_first = rest.get(3).is_some_and(|b| b & 0x80 != 0);
                    let repeat_first_field = rest.get(3).is_some_and(|b| b & 0x02 != 0);
                    let progressive_frame = rest.get(4).is_some_and(|b| b & 0x80 != 0);
                    repeat_pict = 1;
                    if repeat_first_field {
                        if mpeg.parser_progressive_sequence {
                            repeat_pict = if top_field_first { 5 } else { 3 };
                        } else if progressive_frame {
                            repeat_pict = 2;
                        }
                    }
                    picture_exts += 1;
                }
                _ => {}
            },
            1..=SLICE_MAX => break,
            _ => {}
        }
    }
    if !mpeg2 || picture_exts > 1 {
        repeat_pict = 1;
    }
    mpeg.parser_mpeg2 = Some(mpeg2);
    mpeg.parser_repeat_pict = repeat_pict;
    Some(ParsedPacket { repeat_pict })
}

/// MPEG-1 and MPEG-2 video have no codec string in the WebCodecs registry.
/// The ISO BMFF form (the sample-entry type) comes from the shared step.
pub(crate) fn finish(_stream: &mut Stream, _state: &CodecState) {}

/// The values of a picture coding extension that the field order needs.
#[derive(Clone, Copy, Debug)]
struct PictureExt {
    /// `picture_structure`: 1 top field, 2 bottom field, 3 frame.
    picture_structure: u8,
    /// `top_field_first`.
    top_field_first: bool,
    /// `progressive_frame`.
    progressive_frame: bool,
}

/// Reads a sequence header as `mpeg1_decode_sequence`.
fn read_sequence(state: &mut Mpeg12State, data: &[u8]) {
    let mut bits = BitReader::new(data);
    let Some(sequence) = (|| {
        let width = bits.u32(12)?;
        let height = bits.u32(12)?;
        let aspect_ratio_info = bits.u32(4)? as u8;
        let mut frame_rate_index = bits.u32(4)? as u8;
        if frame_rate_index == 0 || frame_rate_index > 13 {
            frame_rate_index = 1;
        }
        bits.skip(18)?; // bit_rate_value
        if !bits.flag()? {
            return None; // marker_bit
        }
        bits.skip(10 + 1)?; // vbv_buffer_size_value, constrained_parameters_flag
        if bits.flag()? {
            bits.skip(64 * 8)?; // intra_quantiser_matrix
        }
        if bits.flag()? {
            bits.skip(64 * 8)?; // non_intra_quantiser_matrix
        }
        // FFmpeg rejects a header that is not followed by zero bits (the
        // next start code prefix).
        let left = bits.bits_left().min(23) as u32;
        if bits.bits(left)? != 0 {
            return None;
        }
        let previous = state.sequence.unwrap_or_default();
        Some(Sequence {
            width,
            height,
            aspect_ratio_info,
            frame_rate_index,
            mpeg2: false,
            profile_and_level: 0,
            progressive_sequence: true,
            chroma_format: 1,
            low_delay: previous.low_delay,
            frame_rate_ext: if previous.frame_rate_ext.0 == 0 {
                (1, 1)
            } else {
                previous.frame_rate_ext
            },
            pan_scan: previous.pan_scan,
            color: previous.color,
        })
    })() else {
        return;
    };
    state.sequence = Some(sequence);
}

/// Reads an extension as the decoder. Stores the values of a picture
/// coding extension in `picture`.
fn read_extension(state: &mut Mpeg12State, data: &[u8], picture: Option<&mut Option<PictureExt>>) {
    let mut bits = BitReader::new(data);
    let Some(id) = bits.u32(4) else {
        return;
    };
    match id {
        1 => {
            let Some(sequence) = state.sequence.as_mut() else {
                return;
            };
            let _ = (|| {
                let profile_and_level = bits.u32(8)? as u8;
                let progressive_sequence = bits.flag()?;
                let chroma_format = bits.u32(2)? as u8;
                let horizontal_ext = bits.u32(2)?;
                let vertical_ext = bits.u32(2)?;
                bits.skip(12 + 1 + 8)?; // bit_rate_extension, marker, vbv
                let low_delay = bits.flag()?;
                let ext_n = i64::from(bits.u32(2)?) + 1;
                let ext_d = i64::from(bits.u32(5)?) + 1;
                sequence.profile_and_level = profile_and_level;
                sequence.progressive_sequence = progressive_sequence;
                sequence.chroma_format = if chroma_format == 0 { 1 } else { chroma_format };
                sequence.width = (sequence.width & 0xfff) | (horizontal_ext << 12);
                sequence.height = (sequence.height & 0xfff) | (vertical_ext << 12);
                sequence.low_delay = low_delay;
                sequence.frame_rate_ext = (ext_n, ext_d);
                sequence.mpeg2 = true;
                Some(())
            })();
        }
        2 => {
            let Some(sequence) = state.sequence.as_mut() else {
                return;
            };
            let _ = (|| {
                bits.skip(3)?; // video_format
                let color = if bits.flag()? {
                    Some((bits.u32(8)? as u8, bits.u32(8)? as u8, bits.u32(8)? as u8))
                } else {
                    None
                };
                let width = i64::from(bits.u32(14)?);
                bits.skip(1)?;
                let height = i64::from(bits.u32(14)?);
                if color.is_some() {
                    sequence.color = color;
                }
                sequence.pan_scan = (16 * width, 16 * height);
                Some(())
            })();
        }
        8 => {
            let Some(picture) = picture else {
                return;
            };
            let _ = (|| {
                bits.skip(16 + 2)?; // f_code, intra_dc_precision
                let picture_structure = bits.u32(2)? as u8;
                let top_field_first = bits.flag()?;
                // frame_pred_frame_dct, concealment_motion_vectors,
                // q_scale_type, intra_vlc_format, alternate_scan.
                bits.skip(5)?;
                let _repeat_first_field = bits.flag()?;
                bits.skip(1)?; // chroma_420_type
                let progressive_frame = bits.flag()?;
                *picture = Some(PictureExt {
                    picture_structure,
                    top_field_first,
                    progressive_frame,
                });
                Some(())
            })();
        }
        _ => {}
    }
}

/// Sets the sequence values of the decoder on the stream, as
/// `mpeg_decode_postinit` and the decoder after `avformat_find_stream_info`.
fn apply_sequence(stream: &mut Stream, state: &mut CodecState) {
    let Some(sequence) = state.video.mpeg12.sequence else {
        return;
    };
    let codec = if sequence.mpeg2 {
        "mpeg2video"
    } else {
        "mpeg1video"
    };
    if stream.codec.as_deref() != Some(codec) {
        stream.codec = Some(codec.to_owned());
        stream.codec_long_name = codecs::long_name(codec);
    }
    let rate = FRAME_RATES
        .get(usize::from(sequence.frame_rate_index))
        .copied()
        .unwrap_or((0, 0));
    state.frame_rate = if sequence.mpeg2 {
        Rational::new(
            rate.0 * sequence.frame_rate_ext.0,
            rate.1 * sequence.frame_rate_ext.1,
        )
    } else {
        Rational::new(rate.0, rate.1)
    }
    .filter(|r| r.numerator > 0);
    if sequence.mpeg2 {
        let (profile, level) = profile_level(sequence.profile_and_level);
        stream.profile = profile.map(str::to_owned);
        stream.level = level.map(str::to_owned);
        stream.level_idc = Some(i32::from(sequence.profile_and_level & 0x0f));
    } else {
        stream.profile = None;
        stream.level = None;
        stream.level_idc = None;
    }
    let sar = sample_aspect_ratio(&sequence);
    let Some(video) = stream.video_mut() else {
        return;
    };
    if sequence.width > 0 && sequence.height > 0 {
        video.width = Some(sequence.width);
        video.height = Some(sequence.height);
    }
    // A sample aspect ratio that FFmpeg rejects keeps the container value.
    if sar.is_some() {
        video.sample_aspect_ratio = sar;
        video.display_aspect_ratio = None;
    }
    video.bit_depth = Some(8);
    video.chroma_subsampling = Some(match sequence.chroma_format {
        2 => ChromaSubsampling::Yuv422,
        3 => ChromaSubsampling::Yuv444,
        _ => ChromaSubsampling::Yuv420,
    });
    video.color_range = Some(ColorRange::Tv);
    if let Some((primaries, transfer, matrix)) = sequence.color {
        video.color_primaries = color::primaries(primaries);
        video.color_transfer = color::transfer(transfer);
        video.color_space = color::matrix(matrix);
    }
    video.has_b_frames = Some(!sequence.low_delay);
}

/// The FFmpeg profile name and the level text of a
/// `profile_and_level_indication`.
fn profile_level(value: u8) -> (Option<&'static str>, Option<&'static str>) {
    // FFmpeg skips the escape bit and reads 3 bits of profile.
    let profile = match (value >> 4) & 7 {
        0 => Some("4:2:2"),
        1 => Some("High"),
        2 => Some("Spatially Scalable"),
        3 => Some("SNR Scalable"),
        4 => Some("Main"),
        5 => Some("Simple"),
        _ => None,
    };
    let level = if value & 0x80 != 0 {
        // The escape codes of ISO/IEC 13818-2 Table 8-3: 4:2:2 and
        // multi-view profiles.
        match value & 0x0f {
            2 | 10 => Some("High"),
            5 | 13 => Some("Main"),
            11 => Some("High 1440"),
            14 => Some("Low"),
            _ => None,
        }
    } else {
        match value & 0x0f {
            4 => Some("High"),
            6 => Some("High 1440"),
            8 => Some("Main"),
            10 => Some("Low"),
            _ => None,
        }
    };
    (profile, level)
}

/// The sample aspect ratio of the decoder (`mpeg_decode_postinit`), or
/// `None` when FFmpeg gives none.
fn sample_aspect_ratio(sequence: &Sequence) -> Option<Rational> {
    let info = usize::from(sequence.aspect_ratio_info);
    let width = i64::from(sequence.width);
    let height = i64::from(sequence.height);
    let sar = if !sequence.mpeg2 {
        let (num, den) = *MPEG1_SAR.get(info)?;
        Rational::new(num, den)?
    } else if info > 1 {
        let (aspect_num, aspect_den) = *MPEG2_ASPECT.get(info)?;
        let (pan_width, pan_height) = sequence.pan_scan;
        let use_size = pan_width == 0 || pan_height == 0 || {
            // dar = aspect / (pan_width / pan_height) * (width / height)
            let dar = Rational::new(
                aspect_num * pan_height * width,
                aspect_den * pan_width * height,
            );
            dar != Rational::new(4, 3) && dar != Rational::new(16, 9)
        };
        if use_size {
            Rational::new(aspect_num * height, aspect_den * width)?
        } else {
            Rational::new(aspect_num * pan_height, aspect_den * pan_width)?
        }
    } else {
        let (num, den) = *MPEG2_ASPECT.get(info)?;
        Rational::new(num, den)?
    };
    // av_image_check_sar
    if sar.numerator <= 0 || sar.denominator <= 0 {
        return None;
    }
    if sar.numerator != sar.denominator {
        let scaled = if sar.numerator < sar.denominator {
            width * sar.numerator / sar.denominator
        } else {
            height * sar.denominator / sar.numerator
        };
        if scaled <= 0 {
            return None;
        }
    }
    Some(sar)
}

/// Reads the time code of a GOP header as
/// `av_timecode_make_mpeg_tc_string`.
fn gop_timecode(data: &[u8]) -> Option<String> {
    let mut bits = BitReader::new(data);
    let tc = bits.u32(25)?;
    Some(format!(
        "{:02}:{:02}:{:02}{}{:02}",
        (tc >> 19) & 0x1f,
        (tc >> 13) & 0x3f,
        (tc >> 6) & 0x3f,
        if tc & (1 << 24) != 0 { ';' } else { ':' },
        tc & 0x3f
    ))
}

/// Returns `true` when the user data `p` has closed captions that FFmpeg
/// exports as A/53 side data, as `mpeg_decode_a53_cc` (with the Dish
/// format of FFmpeg 7.1). `format` is the format of the first captions,
/// after which FFmpeg reads only that format.
fn user_data_has_captions(format: &mut CcFormat, p: &[u8]) -> bool {
    let accepts = |f: CcFormat| *format == CcFormat::Auto || *format == f;
    let byte = |i: usize| p.get(i).copied().unwrap_or(0);
    let found = if accepts(CcFormat::A53)
        && p.len() >= 6
        && p.starts_with(b"GA94")
        && byte(4) == 3
        && byte(5) & 0x40 != 0
    {
        let cc_count = usize::from(byte(5) & 0x1f);
        (cc_count > 0 && p.len() >= 7 + cc_count * 3).then_some(CcFormat::A53)
    } else if accepts(CcFormat::Scte20) && p.len() >= 2 && byte(0) == 0x03 && byte(1) & 0x7f == 1 {
        let cc_count = byte(2) >> 3;
        (cc_count > 0 && usize::from(cc_count) * 3 <= MAX_CC_BYTES).then_some(CcFormat::Scte20)
    } else if accepts(CcFormat::Dvd) && p.len() >= 11 && p.starts_with(b"CC\x01\xf8") {
        let cc_count = p
            .get(5..)
            .unwrap_or(&[])
            .as_chunks::<6>()
            .0
            .iter()
            .take_while(|chunk| chunk[0] & 0xfe == 0xfe)
            .count();
        (cc_count > 0 && cc_count * 6 <= MAX_CC_BYTES).then_some(CcFormat::Dvd)
    } else if accepts(CcFormat::Dish) && p.len() >= 12 && byte(0) == 0x05 && byte(1) == 0x02 {
        dish_has_captions(p).then_some(CcFormat::Dish)
    } else {
        None
    };
    match found {
        Some(found) => {
            if *format == CcFormat::Auto {
                *format = found;
            }
            true
        }
        None => false,
    }
}

/// Returns `true` when Dish Network user data has a caption, as FFmpeg 7.1.
fn dish_has_captions(p: &[u8]) -> bool {
    let mut cc_type = p.get(7).copied().unwrap_or(0);
    let mut rest = p.get(8..).unwrap_or(&[]);
    if cc_type == 0x05 && rest.len() >= 7 {
        cc_type = rest.get(6).copied().unwrap_or(0);
        rest = rest.get(7..).unwrap_or(&[]);
    }
    (cc_type == 0x02 && rest.len() >= 4) || (cc_type == 0x04 && rest.len() >= 5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::StreamKind;

    /// The headers of the first frame of `ffmpeg -f lavfi -i
    /// testsrc=size=720x576:rate=25 -vf setfield=tff -c:v mpeg2video -flags
    /// +ilme+ildct -aspect 16:9 -color_primaries bt709 -color_trc bt709
    /// -colorspace bt709 -timecode 01:02:03:04 -f vob`, up to the first
    /// slice. ffprobe: Main, level 8, 720x576, SAR 64:45, DAR 16:9, bt709,
    /// field order tt, 25/1.
    const INTERLACED: &[u8] = &[
        0x00, 0x00, 0x01, 0xb3, 0x2d, 0x02, 0x40, 0x33, 0xff, 0xff, 0xe0, 0x18, //
        0x00, 0x00, 0x01, 0xb5, 0x14, 0x82, 0x00, 0x01, 0x00, 0x00, //
        0x00, 0x00, 0x01, 0xb5, 0x2b, 0x01, 0x01, 0x01, 0x0b, 0x42, 0x12, 0x00, //
        0x00, 0x00, 0x01, 0xb8, 0x04, 0x28, 0x62, 0x40, //
        0x00, 0x00, 0x01, 0x00, 0x00, 0x0f, 0xff, 0xf8, //
        0x00, 0x00, 0x01, 0xb5, 0x8f, 0xff, 0xf3, 0x80, 0x00, //
        0x00, 0x00, 0x01, 0x01, 0x33, 0x7c,
    ];

    /// The same for `testsrc=size=720x480:rate=30000/1001 -vf setfield=bff
    /// -pix_fmt yuv422p -aspect 4:3`. ffprobe: 4:2:2, level 5, SAR 8:9,
    /// yuv422p, field order bb, 30000/1001.
    const BFF_422: &[u8] = &[
        0x00, 0x00, 0x01, 0xb3, 0x2d, 0x01, 0xe0, 0x24, 0xff, 0xff, 0xe0, 0x18, //
        0x00, 0x00, 0x01, 0xb5, 0x18, 0x54, 0x00, 0x01, 0x00, 0x00, //
        0x00, 0x00, 0x01, 0xb8, 0x00, 0x08, 0x00, 0x40, //
        0x00, 0x00, 0x01, 0x00, 0x00, 0x0f, 0xff, 0xf8, //
        0x00, 0x00, 0x01, 0xb5, 0x8f, 0xff, 0xf3, 0x00, 0x00, //
        0x00, 0x00, 0x01, 0x01, 0x33, 0x7c,
    ];

    /// The same for `testsrc=size=352x288:rate=25 -c:v mpeg2video -f vob`.
    /// ffprobe: Main, level 8, SAR 1:1, progressive, 25/1.
    const PROGRESSIVE: &[u8] = &[
        0x00, 0x00, 0x01, 0xb3, 0x16, 0x01, 0x20, 0x13, 0xff, 0xff, 0xe0, 0x18, //
        0x00, 0x00, 0x01, 0xb5, 0x14, 0x8a, 0x00, 0x01, 0x00, 0x00, //
        0x00, 0x00, 0x01, 0xb8, 0x00, 0x08, 0x00, 0x40, //
        0x00, 0x00, 0x01, 0x00, 0x00, 0x0f, 0xff, 0xf8, //
        0x00, 0x00, 0x01, 0xb5, 0x8f, 0xff, 0xf3, 0x41, 0x80, //
        0x00, 0x00, 0x01, 0x01, 0x2b, 0xf8,
    ];

    /// The same for `-c:v mpeg1video -f mpeg`. ffprobe: mpeg1video, no
    /// profile, SAR 1:1, progressive, 25/1.
    const MPEG1: &[u8] = &[
        0x00, 0x00, 0x01, 0xb3, 0x16, 0x01, 0x20, 0x13, 0xff, 0xff, 0xe0, 0x18, //
        0x00, 0x00, 0x01, 0xb8, 0x00, 0x08, 0x00, 0x40, //
        0x00, 0x00, 0x01, 0x00, 0x00, 0x0f, 0xff, 0xf8, //
        0x00, 0x00, 0x01, 0x01, 0x2b, 0xf8,
    ];

    /// The sequence header and the picture coding extensions of a soft
    /// telecine stream: a 24000/1001 `mpeg2video` stream (`-bf 0`) with
    /// `frame_rate_code` 4, `progressive_sequence` 0, and the 3:2 pattern
    /// of `top_field_first`/`repeat_first_field` patched in. ffprobe gives
    /// packet durations of 3, 2, 3, 2 fields.
    const SOFT_TELECINE_SEQUENCE: &[u8] = &[
        0x00, 0x00, 0x01, 0xb3, 0x16, 0x00, 0xf0, 0x14, 0xff, 0xff, 0xe0, 0x18, //
        0x00, 0x00, 0x01, 0xb5, 0x14, 0x82, 0x00, 0x01, 0x00, 0x00, //
        0x00, 0x00, 0x01, 0xb8, 0x00, 0x08, 0x00, 0x40, //
        0x00, 0x00, 0x01, 0x00, 0x00, 0x0f, 0xff, 0xf8, //
        0x00, 0x00, 0x01, 0xb5, 0x8f, 0xff, 0xf3, 0xc3, 0x80, //
        0x00, 0x00, 0x01, 0x01, 0x2b, 0xf8,
    ];

    fn video_stream(codec: &str) -> Stream {
        let mut stream = Stream::new(StreamKind::Video);
        stream.codec = Some(codec.to_owned());
        stream
    }

    #[test]
    fn reads_interlaced_mpeg2() {
        let mut stream = video_stream("mpeg2video");
        let mut state = CodecState::default();
        assert!(inspect_packet(&mut stream, &mut state, INTERLACED));
        assert_eq!(stream.profile.as_deref(), Some("Main"));
        assert_eq!(stream.level.as_deref(), Some("Main"));
        assert_eq!(stream.level_idc, Some(8));
        let video = stream.video().unwrap();
        assert_eq!((video.width, video.height), (Some(720), Some(576)));
        assert_eq!(video.sample_aspect_ratio, Rational::new(64, 45));
        assert_eq!(video.color_primaries, Some("bt709"));
        assert_eq!(video.color_transfer, Some("bt709"));
        assert_eq!(video.color_space, Some("bt709"));
        assert_eq!(video.color_range, Some(ColorRange::Tv));
        assert_eq!(video.chroma_subsampling, Some(ChromaSubsampling::Yuv420));
        assert_eq!(video.field_order, Some(FieldOrder::Tt));
        assert_eq!(video.interlaced, Some(true));
        assert_eq!(video.closed_captions, Some(false));
        assert_eq!(state.frame_rate, Rational::new(25, 1));
        assert_eq!(state.video.mpeg12.timecode.as_deref(), Some("01:02:03:04"));
        assert_eq!(stream.tags.get("timecode"), Some("01:02:03:04"));
        let parsed = parse_packet(&stream, &mut state, INTERLACED).unwrap();
        assert_eq!(parsed.repeat_pict, 1);
    }

    #[test]
    fn reads_422_bottom_field_first() {
        let mut stream = video_stream("mpeg2video");
        let mut state = CodecState::default();
        assert!(inspect_packet(&mut stream, &mut state, BFF_422));
        assert_eq!(stream.profile.as_deref(), Some("4:2:2"));
        assert_eq!(stream.level.as_deref(), Some("Main"));
        assert_eq!(stream.level_idc, Some(5));
        let video = stream.video().unwrap();
        assert_eq!((video.width, video.height), (Some(720), Some(480)));
        assert_eq!(video.sample_aspect_ratio, Rational::new(8, 9));
        assert_eq!(video.chroma_subsampling, Some(ChromaSubsampling::Yuv422));
        assert_eq!(video.color_primaries, None);
        assert_eq!(video.field_order, Some(FieldOrder::Bb));
        assert_eq!(state.frame_rate, Rational::new(30000, 1001));
        assert_eq!(state.video.mpeg12.timecode.as_deref(), Some("00:00:00:00"));
    }

    #[test]
    fn reads_progressive_mpeg2() {
        let mut stream = video_stream("mpeg2video");
        let mut state = CodecState::default();
        assert!(inspect_packet(&mut stream, &mut state, PROGRESSIVE));
        let video = stream.video().unwrap();
        assert_eq!((video.width, video.height), (Some(352), Some(288)));
        assert_eq!(video.sample_aspect_ratio, Rational::new(1, 1));
        assert_eq!(video.field_order, Some(FieldOrder::Progressive));
        assert_eq!(video.interlaced, Some(false));
        assert_eq!(video.has_b_frames, Some(true));
        assert_eq!(
            parse_packet(&stream, &mut state, PROGRESSIVE)
                .unwrap()
                .repeat_pict,
            1
        );
    }

    #[test]
    fn reads_soft_telecine_field_order() {
        // progressive_sequence 0 and progressive_frame 1: ffprobe gives
        // field_order progressive, as the FFmpeg parser.
        let mut stream = video_stream("mpeg2video");
        let mut state = CodecState::default();
        assert!(inspect_packet(
            &mut stream,
            &mut state,
            SOFT_TELECINE_SEQUENCE
        ));
        let video = stream.video().unwrap();
        assert_eq!(video.field_order, Some(FieldOrder::Progressive));
        assert_eq!(video.interlaced, Some(false));
    }

    #[test]
    fn reads_mpeg1() {
        // MPEG-PS gives every video stream the codec mpeg2video; the
        // sequence header without an extension makes it mpeg1video.
        let mut stream = video_stream("mpeg2video");
        let mut state = CodecState::default();
        assert!(inspect_packet(&mut stream, &mut state, MPEG1));
        assert_eq!(stream.codec.as_deref(), Some("mpeg1video"));
        assert_eq!(stream.codec_long_name, Some("MPEG-1 video"));
        assert_eq!(stream.profile, None);
        assert_eq!(stream.level_idc, None);
        let video = stream.video().unwrap();
        assert_eq!(video.sample_aspect_ratio, Rational::new(1, 1));
        assert_eq!(video.field_order, Some(FieldOrder::Progressive));
        assert_eq!(state.frame_rate, Rational::new(25, 1));
        assert_eq!(
            parse_packet(&stream, &mut state, MPEG1)
                .unwrap()
                .repeat_pict,
            1
        );
    }

    #[test]
    fn maps_mpeg1_aspect_ratios() {
        // ffprobe 7.0.2 with each aspect_ratio_information patched into an
        // MPEG-1 stream of 352x288.
        let mut sequence = Sequence {
            width: 352,
            height: 288,
            ..Sequence::default()
        };
        for (info, expected) in [
            (0, None),
            (2, Some((49, 33))),
            (12, Some((200, 219))),
            (15, None),
        ] {
            sequence.aspect_ratio_info = info;
            assert_eq!(
                sample_aspect_ratio(&sequence),
                expected.and_then(|(n, d)| Rational::new(n, d))
            );
        }
    }

    #[test]
    fn counts_soft_telecine_fields() {
        let stream = video_stream("mpeg2video");
        let mut state = CodecState::default();
        let first = parse_packet(&stream, &mut state, SOFT_TELECINE_SEQUENCE).unwrap();
        assert_eq!(first.repeat_pict, 2);
        let picture = |flags: u8| {
            vec![
                0x00, 0x00, 0x01, 0x00, 0x00, 0x51, 0xff, 0xf8, //
                0x00, 0x00, 0x01, 0xb5, 0x81, 0x1f, 0xf3, flags, 0x80, //
                0x00, 0x00, 0x01, 0x01, 0x2b,
            ]
        };
        let repeats: Vec<i32> = [0x41, 0x43, 0xc1, 0xc3]
            .into_iter()
            .map(|flags| {
                parse_packet(&stream, &mut state, &picture(flags))
                    .unwrap()
                    .repeat_pict
            })
            .collect();
        assert_eq!(repeats, [1, 2, 1, 2]);
        // A packet without a picture coding extension keeps the last value.
        assert_eq!(
            parse_packet(&stream, &mut state, &[0, 0, 1, 0xb2])
                .unwrap()
                .repeat_pict,
            2
        );
        // With progressive_sequence 1, repeat_first_field repeats frames.
        let mut state = CodecState::default();
        parse_packet(&stream, &mut state, PROGRESSIVE);
        assert_eq!(
            parse_packet(&stream, &mut state, &picture(0xc3))
                .unwrap()
                .repeat_pict,
            5
        );
        assert_eq!(
            parse_packet(&stream, &mut state, &picture(0x43))
                .unwrap()
                .repeat_pict,
            3
        );
    }

    #[test]
    fn finds_closed_captions() {
        // User data that ffprobe 7.0.2 reports as closed_captions=1 when it
        // is put before the first slice of each picture, and the Dish
        // format of FFmpeg 7.1.
        let cases: [&[u8]; 4] = [
            b"GA94\x03\x43\xff\xfc\x94\x20\xfc\x94\x2c\xff",
            b"\x03\x01\x10\xaa\xaa\xaa\xaa",
            b"CC\x01\xf8\x9e\xff\x80\x80\xfe\x80\x80\xff\x80\x80\xfe\x80\x80",
            b"\x05\x02\x00\x00\x00\x00\x00\x02\x00\x41\x42\x04\x00\x00",
        ];
        for user_data in cases {
            let mut data = PROGRESSIVE[..PROGRESSIVE.len() - 6].to_vec();
            data.extend_from_slice(&[0, 0, 1, USER_DATA]);
            data.extend_from_slice(user_data);
            data.extend_from_slice(&[0, 0, 1, 1, 0x2b]);
            let mut stream = video_stream("mpeg2video");
            let mut state = CodecState::default();
            inspect_packet(&mut stream, &mut state, &data);
            assert_eq!(stream.video().unwrap().closed_captions, Some(true));
        }
        // A/53 with cc_count 0, and other user data.
        let mut format = CcFormat::Auto;
        assert!(!user_data_has_captions(&mut format, b"GA94\x03\x40\xff"));
        assert!(!user_data_has_captions(&mut format, b"DTG1\x41\x08"));
        // After the first format, FFmpeg reads only that format.
        assert!(user_data_has_captions(&mut format, b"\x03\x01\x10"));
        assert!(!user_data_has_captions(
            &mut format,
            b"GA94\x03\x41\xff\xfc\x94\x20"
        ));
    }

    #[test]
    fn reads_without_panicking_on_truncated_input() {
        for data in [INTERLACED, BFF_422, MPEG1, SOFT_TELECINE_SEQUENCE] {
            for len in 0..data.len() {
                let mut stream = video_stream("mpeg2video");
                let mut state = CodecState::default();
                inspect_packet(&mut stream, &mut state, &data[..len]);
                parse_packet(&stream, &mut state, &data[..len]);
                state.config = CodecConfig::Other(data[..len].to_vec());
                apply_config(&mut stream, &mut state);
            }
        }
    }
}
