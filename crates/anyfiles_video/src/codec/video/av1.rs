//! The AV1 parser.
//!
//! The values follow FFmpeg 7.0.2: the AV1 parser (`av1_parser.c` with
//! `cbs_av1.c`) for the sequence header, and the metadata OBUs as the
//! decoders export them.
//!
//! The codec string has the form `av01.P.LLT.DD[.M.CCC.cp.tc.mc.F]` of the
//! AV1 ISOBMFF binding, which the WebCodecs registry uses. The optional
//! fields are left out when they have their default values (4:2:0 with
//! chroma sample position 0, BT.709 or unspecified color, limited range),
//! as mp4box and most packagers write it, for example `av01.0.04M.08`.
//! Otherwise all of them are written with the values of the sequence
//! header, for example `av01.0.04M.10.0.110.09.16.09.0`. A stream that
//! signals no color description writes 2 (unspecified) in the long form.

use super::mpeg12_color as color;
use super::t35;
use crate::codec::{CodecConfig, CodecState, ParsedPacket};
use crate::info::{
    ChromaSubsampling, ColorRange, ContentLightLevel, MasteringDisplay, Rational, Stream, Tier,
};
use crate::input::{BitReader, Reader};

/// The OBU type of a sequence header.
const OBU_SEQUENCE_HEADER: u8 = 1;
/// The OBU type of a metadata OBU.
const OBU_METADATA: u8 = 5;
/// The metadata type of the content light level.
const METADATA_HDR_CLL: u64 = 1;
/// The metadata type of the mastering display color volume.
const METADATA_HDR_MDCV: u64 = 2;
/// The metadata type of an ITU-T T.35 payload.
const METADATA_ITUT_T35: u64 = 4;

/// The values of an AV1 sequence header that the stream fields and the
/// codec string need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sequence {
    /// `seq_profile`.
    profile: u8,
    /// `seq_level_idx[0]`.
    level: u8,
    /// `seq_tier[0]`.
    high_tier: bool,
    /// The bit depth: 8, 10, or 12.
    bit_depth: u8,
    /// `mono_chrome`.
    monochrome: bool,
    /// `subsampling_x`.
    subsampling_x: bool,
    /// `subsampling_y`.
    subsampling_y: bool,
    /// `chroma_sample_position`.
    chroma_sample_position: u8,
    /// The color description: primaries, transfer, and matrix. `None` when
    /// the sequence header has none (or for an `av1C` without a sequence
    /// header).
    color: Option<(u8, u8, u8)>,
    /// `color_range`.
    full_range: bool,
    /// `max_frame_width_minus_1` + 1 and `max_frame_height_minus_1` + 1,
    /// or `None` for an `av1C` without a sequence header.
    size: Option<(u32, u32)>,
    /// The frame rate of the timing info, as `ff_av1_framerate`.
    frame_rate: Option<Rational>,
}

/// The state of the AV1 parser of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct Av1State {
    /// The values of the last sequence header, or of the `av1C` header.
    sequence: Option<Sequence>,
    /// The first packet has been read.
    done: bool,
}

/// Applies the codec configuration of an AV1 stream: the `av1C` record
/// (MP4 `av1C`, Matroska `CodecPrivate`) and the sequence header in its
/// `configOBUs`.
pub(crate) fn apply_config(stream: &mut Stream, state: &mut CodecState) {
    let CodecConfig::Av1(data) = &state.config else {
        return;
    };
    let Some(config) = read_av1c(data) else {
        return;
    };
    let config_obus = data.get(4..).unwrap_or(&[]).to_vec();
    state.video.av1.sequence = Some(config);
    for (obu_type, payload) in obus(&config_obus) {
        if obu_type == OBU_SEQUENCE_HEADER
            && let Some(sequence) = read_sequence_header(payload)
        {
            state.video.av1.sequence = Some(sequence);
        }
    }
    apply_sequence(stream, state);
}

/// Parses one packet of the first-packet step: the sequence header, when
/// the container has no `av1C`, and the metadata OBUs. Returns `true` when
/// the stream needs no more packets.
pub(crate) fn inspect_packet(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> bool {
    if state.video.av1.done {
        return true;
    }
    let Some(video) = stream.video_mut() else {
        return true;
    };
    video.closed_captions.get_or_insert(false);
    let mut new_sequence = false;
    for (obu_type, payload) in obus(data) {
        match obu_type {
            OBU_SEQUENCE_HEADER => {
                if let Some(sequence) = read_sequence_header(payload) {
                    state.video.av1.sequence = Some(sequence);
                    new_sequence = true;
                }
            }
            OBU_METADATA => {
                let Some(video) = stream.video_mut() else {
                    break;
                };
                read_metadata(payload, video, &mut state.video);
            }
            _ => {}
        }
    }
    if new_sequence {
        apply_sequence(stream, state);
    }
    state.video.av1.done = state.video.av1.sequence.is_some();
    state.video.av1.done
}

/// Returns what the FFmpeg AV1 parser reports for a packet: it sets no
/// `repeat_pict`.
pub(crate) fn parse_packet(
    _stream: &Stream,
    _state: &mut CodecState,
    _data: &[u8],
) -> Option<ParsedPacket> {
    Some(ParsedPacket { repeat_pict: 0 })
}

/// Fills the codec string.
pub(crate) fn finish(stream: &mut Stream, state: &CodecState) {
    if let Some(sequence) = state.video.av1.sequence {
        stream.codec_string = Some(codec_string(&sequence));
    }
}

/// Sets the values of the sequence header on the stream.
fn apply_sequence(stream: &mut Stream, state: &mut CodecState) {
    let Some(sequence) = state.video.av1.sequence else {
        return;
    };
    stream.profile = match sequence.profile {
        0 => Some("Main"),
        1 => Some("High"),
        2 => Some("Professional"),
        _ => None,
    }
    .map(str::to_owned);
    stream.level_idc = Some(i32::from(sequence.level));
    stream.level =
        (sequence.level < 24).then(|| format!("{}.{}", 2 + sequence.level / 4, sequence.level % 4));
    if sequence.frame_rate.is_some() {
        state.frame_rate = sequence.frame_rate;
    }
    let Some(video) = stream.video_mut() else {
        return;
    };
    video.tier = Some(if sequence.high_tier {
        Tier::High
    } else {
        Tier::Main
    });
    if let Some((width, height)) = sequence.size {
        video.width = Some(width);
        video.height = Some(height);
    }
    video.bit_depth = Some(sequence.bit_depth);
    video.chroma_subsampling = Some(
        match (
            sequence.monochrome,
            sequence.subsampling_x,
            sequence.subsampling_y,
        ) {
            (true, _, _) => ChromaSubsampling::Yuv400,
            (false, true, true) => ChromaSubsampling::Yuv420,
            (false, true, false) => ChromaSubsampling::Yuv422,
            _ => ChromaSubsampling::Yuv444,
        },
    );
    if sequence.size.is_some() {
        // Only a sequence header signals the range and the color.
        video.color_range = Some(if sequence.full_range {
            ColorRange::Pc
        } else {
            ColorRange::Tv
        });
        if let Some((primaries, transfer, matrix)) = sequence.color {
            video.color_primaries = color::primaries(primaries);
            video.color_transfer = color::transfer(transfer);
            video.color_space = color::matrix(matrix);
        }
    }
    video.has_b_frames = Some(false);
}

/// Returns the codec string of the sequence.
fn codec_string(sequence: &Sequence) -> String {
    let mut text = format!(
        "av01.{}.{:02}{}.{:02}",
        sequence.profile,
        sequence.level,
        if sequence.high_tier { 'H' } else { 'M' },
        sequence.bit_depth
    );
    let (primaries, transfer, matrix) = sequence.color.unwrap_or((2, 2, 2));
    let default_color = matches!((primaries, transfer, matrix), (1, 1, 1) | (2, 2, 2));
    let default_chroma = !sequence.monochrome
        && sequence.subsampling_x
        && sequence.subsampling_y
        && sequence.chroma_sample_position == 0;
    if !(default_color && default_chroma && !sequence.full_range) {
        text.push_str(&format!(
            ".{}.{}{}{}.{:02}.{:02}.{:02}.{}",
            u8::from(sequence.monochrome),
            u8::from(sequence.subsampling_x),
            u8::from(sequence.subsampling_y),
            if sequence.subsampling_x && sequence.subsampling_y {
                sequence.chroma_sample_position
            } else {
                0
            },
            primaries,
            transfer,
            matrix,
            u8::from(sequence.full_range)
        ));
    }
    text
}

/// Reads the fixed fields of an `av1C` record.
fn read_av1c(data: &[u8]) -> Option<Sequence> {
    let mut reader = Reader::new(data);
    let marker_version = reader.u8()?;
    if marker_version & 0x80 == 0 {
        return None;
    }
    let byte1 = reader.u8()?;
    let byte2 = reader.u8()?;
    let profile = byte1 >> 5;
    let high_bitdepth = byte2 & 0x40 != 0;
    let twelve_bit = byte2 & 0x20 != 0;
    Some(Sequence {
        profile,
        level: byte1 & 0x1f,
        high_tier: byte2 & 0x80 != 0,
        bit_depth: match (high_bitdepth, twelve_bit) {
            (false, _) => 8,
            (true, false) => 10,
            (true, true) => 12,
        },
        monochrome: byte2 & 0x10 != 0,
        subsampling_x: byte2 & 0x08 != 0,
        subsampling_y: byte2 & 0x04 != 0,
        chroma_sample_position: byte2 & 0x03,
        color: None,
        full_range: false,
        size: None,
        frame_rate: None,
    })
}

/// Returns the OBUs of `data` (low-overhead bitstream format) with their
/// type and payload. An OBU without `obu_has_size_field` takes the rest of
/// the data.
fn obus(data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut reader = Reader::new(data);
    std::iter::from_fn(move || {
        let header = reader.u8()?;
        if header & 0x80 != 0 {
            return None; // obu_forbidden_bit
        }
        let obu_type = (header >> 3) & 0x0f;
        if header & 0x04 != 0 {
            reader.skip(1)?; // obu_extension_header
        }
        let size = if header & 0x02 != 0 {
            usize::try_from(leb128(&mut reader)?).ok()?
        } else {
            reader.remaining()
        };
        Some((obu_type, reader.bytes(size)?))
    })
}

/// Reads an unsigned LEB128 number of at most 8 bytes.
fn leb128(reader: &mut Reader<'_>) -> Option<u64> {
    let mut value = 0u64;
    for i in 0..8 {
        let byte = reader.u8()?;
        value |= u64::from(byte & 0x7f) << (i * 7);
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Reads `uvlc()` of the AV1 specification.
fn uvlc(bits: &mut BitReader<'_>) -> Option<u64> {
    let mut leading_zeros = 0u32;
    while !bits.flag()? {
        leading_zeros += 1;
        if leading_zeros >= 32 {
            return Some((1u64 << 32) - 1);
        }
    }
    Some(bits.bits(leading_zeros)? + (1u64 << leading_zeros) - 1)
}

/// Reads a sequence header OBU payload (AV1 specification 5.5).
fn read_sequence_header(payload: &[u8]) -> Option<Sequence> {
    let mut bits = BitReader::new(payload);
    let profile = bits.u32(3)? as u8;
    bits.skip(1)?; // still_picture
    let reduced_still_picture_header = bits.flag()?;
    let mut frame_rate = None;
    let mut high_tier = false;
    let level = if reduced_still_picture_header {
        bits.u32(5)? as u8
    } else {
        let timing_info_present = bits.flag()?;
        let mut decoder_model_info_present = false;
        let mut buffer_delay_length = 0;
        if timing_info_present {
            let num_units_in_display_tick = i64::from(bits.u32(32)?);
            let time_scale = i64::from(bits.u32(32)?);
            let ticks_per_picture = if bits.flag()? {
                // equal_picture_interval
                uvlc(&mut bits)?.checked_add(1)?
            } else {
                1
            };
            frame_rate = i64::try_from(ticks_per_picture)
                .ok()
                .and_then(|ticks| ticks.checked_mul(num_units_in_display_tick))
                .filter(|den| *den > 0 && time_scale > 0)
                .and_then(|den| Rational::new(time_scale, den));
            decoder_model_info_present = bits.flag()?;
            if decoder_model_info_present {
                buffer_delay_length = bits.u32(5)? + 1;
                bits.skip(32 + 5 + 5)?;
            }
        }
        let initial_display_delay_present = bits.flag()?;
        let operating_points = bits.u32(5)? + 1;
        let mut first_level = None;
        for _ in 0..operating_points {
            bits.skip(12)?; // operating_point_idc
            let seq_level_idx = bits.u32(5)? as u8;
            let seq_tier = seq_level_idx > 7 && bits.flag()?;
            if first_level.is_none() {
                first_level = Some(seq_level_idx);
                high_tier = seq_tier;
            }
            if decoder_model_info_present && bits.flag()? {
                // operating_parameters_info
                bits.skip(2 * buffer_delay_length as usize + 1)?;
            }
            if initial_display_delay_present && bits.flag()? {
                bits.skip(4)?;
            }
        }
        first_level?
    };
    let width_bits = bits.u32(4)? + 1;
    let height_bits = bits.u32(4)? + 1;
    let width = bits.u32(width_bits)?.checked_add(1)?;
    let height = bits.u32(height_bits)?.checked_add(1)?;
    if !reduced_still_picture_header && bits.flag()? {
        // frame_id_numbers_present_flag
        bits.skip(4 + 3)?;
    }
    bits.skip(3)?; // use_128x128_superblock, enable_filter_intra, enable_intra_edge_filter
    if !reduced_still_picture_header {
        bits.skip(4)?; // interintra, masked, warped motion, dual filter
        let enable_order_hint = bits.flag()?;
        if enable_order_hint {
            bits.skip(2)?; // enable_jnt_comp, enable_ref_frame_mvs
        }
        let seq_force_screen_content_tools = if bits.flag()? { 2 } else { bits.u32(1)? };
        if seq_force_screen_content_tools > 0 && !bits.flag()? {
            bits.skip(1)?; // seq_force_integer_mv
        }
        if enable_order_hint {
            bits.skip(3)?; // order_hint_bits_minus_1
        }
    }
    bits.skip(3)?; // enable_superres, enable_cdef, enable_restoration
    // color_config()
    let high_bitdepth = bits.flag()?;
    let bit_depth = if profile == 2 && high_bitdepth {
        if bits.flag()? { 12 } else { 10 }
    } else if high_bitdepth {
        10
    } else {
        8
    };
    let monochrome = profile != 1 && bits.flag()?;
    let color = if bits.flag()? {
        Some((bits.u32(8)? as u8, bits.u32(8)? as u8, bits.u32(8)? as u8))
    } else {
        None
    };
    let mut sequence = Sequence {
        profile,
        level,
        high_tier,
        bit_depth,
        monochrome,
        subsampling_x: true,
        subsampling_y: true,
        chroma_sample_position: 0,
        color,
        full_range: false,
        size: Some((width, height)),
        frame_rate,
    };
    if monochrome {
        sequence.full_range = bits.flag()?;
    } else if color == Some((1, 13, 0)) {
        // sRGB: full range 4:4:4.
        sequence.full_range = true;
        sequence.subsampling_x = false;
        sequence.subsampling_y = false;
    } else {
        sequence.full_range = bits.flag()?;
        match profile {
            0 => {}
            1 => {
                sequence.subsampling_x = false;
                sequence.subsampling_y = false;
            }
            _ => {
                if bit_depth == 12 {
                    sequence.subsampling_x = bits.flag()?;
                    sequence.subsampling_y = sequence.subsampling_x && bits.flag()?;
                } else {
                    sequence.subsampling_y = false;
                }
            }
        }
        if sequence.subsampling_x && sequence.subsampling_y {
            sequence.chroma_sample_position = bits.u32(2)? as u8;
        }
    }
    Some(sequence)
}

/// Reads a metadata OBU: HDR static metadata, when the container has none,
/// and ITU-T T.35 payloads.
fn read_metadata(
    payload: &[u8],
    video: &mut crate::info::VideoDetails,
    state: &mut super::VideoState,
) {
    let mut reader = Reader::new(payload);
    let Some(metadata_type) = leb128(&mut reader) else {
        return;
    };
    match metadata_type {
        METADATA_HDR_CLL => {
            if video.content_light_level.is_none()
                && let (Some(max_cll), Some(max_fall)) = (reader.u16_be(), reader.u16_be())
            {
                video.content_light_level = Some(ContentLightLevel {
                    max_cll: u32::from(max_cll),
                    max_fall: u32::from(max_fall),
                });
            }
        }
        METADATA_HDR_MDCV => {
            if video.mastering_display.is_none()
                && let Some(mastering) = read_mdcv(&mut reader)
            {
                video.mastering_display = Some(mastering);
            }
        }
        METADATA_ITUT_T35 => {
            // The payload ends before the trailing bits: the last nonzero
            // byte, as `cbs_av1_get_payload_bytes_left`.
            let rest = reader.rest();
            let end = rest.iter().rposition(|&b| b != 0).unwrap_or(0);
            t35::parse(rest.get(..end).unwrap_or(&[]), video, state);
        }
        _ => {}
    }
}

/// Reads the body of an `HDR_MDCV` metadata OBU. The primaries are in the
/// order red, green, blue.
fn read_mdcv(reader: &mut Reader<'_>) -> Option<MasteringDisplay> {
    let mut point = || -> Option<(f64, f64)> {
        let x = f64::from(reader.u16_be()?) / 65536.0;
        let y = f64::from(reader.u16_be()?) / 65536.0;
        Some((x, y))
    };
    let red = point()?;
    let green = point()?;
    let blue = point()?;
    let white_point = point()?;
    let max_luminance = f64::from(reader.u32_be()?) / 256.0;
    let min_luminance = f64::from(reader.u32_be()?) / 16384.0;
    Some(MasteringDisplay {
        red,
        green,
        blue,
        white_point,
        min_luminance,
        max_luminance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::StreamKind;

    /// The `av1C` of `ffmpeg -f lavfi -i testsrc=size=320x240:rate=25
    /// -frames:v 3 -c:v libaom-av1 -cpu-used 8 -pix_fmt yuv420p` in MP4.
    /// ffprobe: Main, level 0, 320x240, yuv420p, tv, no color.
    const AV1C_8BIT: &[u8] = &[
        0x81, 0x00, 0x0c, 0x00, 0x0a, 0x0b, 0x00, 0x00, 0x00, 0x04, 0x3c, 0xff, 0xbc, 0xda, 0xf9,
        0x00, 0x40,
    ];

    /// The Matroska `CodecPrivate` of the same with `-pix_fmt yuv420p10le
    /// -color_primaries bt2020 -color_trc smpte2084 -colorspace bt2020nc
    /// -color_range pc`. ffprobe: Main, level 0, yuv420p10le, pc, bt2020,
    /// smpte2084, bt2020nc.
    const AV1C_10BIT_HDR: &[u8] = &[
        0x81, 0x00, 0x4c, 0x00, 0x0a, 0x0e, 0x00, 0x00, 0x00, 0x04, 0x3c, 0xff, 0xbc, 0xda, 0xf9,
        0x50, 0x91, 0x00, 0x98, 0x40,
    ];

    /// The start of the first block of the same with `-pix_fmt yuv444p` in
    /// WebM, which has no `av1C` sequence header: a sequence header OBU.
    /// ffprobe: High, level 0, yuv444p, tv.
    const SEQUENCE_444: &[u8] = &[
        0x0a, 0x0a, 0x20, 0x00, 0x00, 0x04, 0x3c, 0xff, 0xbc, 0xda, 0xf9, 0x02,
    ];

    /// A temporal unit start of the 10-bit stream in the low-overhead OBU
    /// format, with an `HDR_MDCV` and an `HDR_CLL` metadata OBU added after
    /// the sequence header. ffprobe `-show_frames` (libdav1d) gives
    /// red 46399/65536, 19136/65536; luminance 2/16384 to 256000/256;
    /// MaxCLL 1000, MaxFALL 400.
    const HDR_TEMPORAL_UNIT: &[u8] = &[
        0x12, 0x00, 0x0a, 0x0e, 0x00, 0x00, 0x00, 0x04, 0x3c, 0xff, 0xbc, 0xda, 0xf9, 0x50, 0x91,
        0x00, 0x90, 0x40, 0x2a, 0x1a, 0x02, 0xb5, 0x3f, 0x4a, 0xc0, 0x2b, 0x85, 0xcc, 0x08, 0x21,
        0x89, 0x0b, 0xc6, 0x50, 0x0d, 0x54, 0x39, 0x00, 0x03, 0xe8, 0x00, 0x00, 0x00, 0x00, 0x02,
        0x80, 0x2a, 0x06, 0x01, 0x03, 0xe8, 0x01, 0x90, 0x80,
    ];

    fn av1_stream() -> Stream {
        let mut stream = Stream::new(StreamKind::Video);
        stream.codec = Some("av1".to_owned());
        stream
    }

    #[test]
    fn reads_av1c() {
        let mut stream = av1_stream();
        let mut state = CodecState {
            config: CodecConfig::Av1(AV1C_8BIT.to_vec()),
            ..CodecState::default()
        };
        apply_config(&mut stream, &mut state);
        assert_eq!(stream.profile.as_deref(), Some("Main"));
        assert_eq!(stream.level.as_deref(), Some("2.0"));
        assert_eq!(stream.level_idc, Some(0));
        let video = stream.video().unwrap();
        assert_eq!((video.width, video.height), (Some(320), Some(240)));
        assert_eq!(video.bit_depth, Some(8));
        assert_eq!(video.chroma_subsampling, Some(ChromaSubsampling::Yuv420));
        assert_eq!(video.color_range, Some(ColorRange::Tv));
        assert_eq!(video.color_primaries, None);
        assert_eq!(video.tier, Some(Tier::Main));
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string.as_deref(), Some("av01.0.00M.08"));
    }

    #[test]
    fn reads_hdr_av1c() {
        let mut stream = av1_stream();
        let mut state = CodecState {
            config: CodecConfig::Av1(AV1C_10BIT_HDR.to_vec()),
            ..CodecState::default()
        };
        apply_config(&mut stream, &mut state);
        let video = stream.video().unwrap();
        assert_eq!(video.bit_depth, Some(10));
        assert_eq!(video.color_range, Some(ColorRange::Pc));
        assert_eq!(video.color_primaries, Some("bt2020"));
        assert_eq!(video.color_transfer, Some("smpte2084"));
        assert_eq!(video.color_space, Some("bt2020nc"));
        finish(&mut stream, &state);
        assert_eq!(
            stream.codec_string.as_deref(),
            Some("av01.0.00M.10.0.110.09.16.09.1")
        );
    }

    #[test]
    fn reads_sequence_header_in_packet() {
        let mut stream = av1_stream();
        let mut state = CodecState::default();
        apply_config(&mut stream, &mut state);
        assert!(inspect_packet(&mut stream, &mut state, SEQUENCE_444));
        assert_eq!(stream.profile.as_deref(), Some("High"));
        let video = stream.video().unwrap();
        assert_eq!(video.chroma_subsampling, Some(ChromaSubsampling::Yuv444));
        assert_eq!(video.color_range, Some(ColorRange::Tv));
        assert_eq!(video.closed_captions, Some(false));
        finish(&mut stream, &state);
        assert_eq!(
            stream.codec_string.as_deref(),
            Some("av01.1.00M.08.0.000.02.02.02.0")
        );
        assert_eq!(
            parse_packet(&stream, &mut state, SEQUENCE_444),
            Some(ParsedPacket { repeat_pict: 0 })
        );
    }

    #[test]
    fn reads_monochrome_sequence_header() {
        // The first temporal unit of `-pix_fmt gray` in the OBU format.
        // ffprobe: Main, gray, pc.
        let data = [
            0x12, 0x00, 0x0a, 0x0a, 0x00, 0x00, 0x00, 0x04, 0x3c, 0xff, 0xbc, 0xda, 0xf9, 0x2a,
        ];
        let mut stream = av1_stream();
        let mut state = CodecState::default();
        assert!(inspect_packet(&mut stream, &mut state, &data));
        assert_eq!(stream.profile.as_deref(), Some("Main"));
        let video = stream.video().unwrap();
        assert_eq!(video.chroma_subsampling, Some(ChromaSubsampling::Yuv400));
        assert_eq!(video.color_range, Some(ColorRange::Pc));
        finish(&mut stream, &state);
        assert_eq!(
            stream.codec_string.as_deref(),
            Some("av01.0.00M.08.1.110.02.02.02.1")
        );
    }

    #[test]
    fn reads_hdr_metadata() {
        let mut stream = av1_stream();
        let mut state = CodecState::default();
        assert!(inspect_packet(&mut stream, &mut state, HDR_TEMPORAL_UNIT));
        let video = stream.video().unwrap();
        let mastering = video.mastering_display.unwrap();
        assert_eq!(mastering.red, (46399.0 / 65536.0, 19136.0 / 65536.0));
        assert_eq!(mastering.green, (11141.0 / 65536.0, 52232.0 / 65536.0));
        assert_eq!(
            mastering.white_point,
            (20493.0 / 65536.0, 21561.0 / 65536.0)
        );
        assert_eq!(mastering.max_luminance, 1000.0);
        assert_eq!(mastering.min_luminance, 2.0 / 16384.0);
        assert_eq!(
            video.content_light_level,
            Some(ContentLightLevel {
                max_cll: 1000,
                max_fall: 400
            })
        );
        assert_eq!(video.color_transfer, Some("smpte2084"));

        // The container value wins.
        let mut stream = av1_stream();
        let container = ContentLightLevel {
            max_cll: 4000,
            max_fall: 1000,
        };
        stream.video_mut().unwrap().content_light_level = Some(container);
        let mut state = CodecState::default();
        inspect_packet(&mut stream, &mut state, HDR_TEMPORAL_UNIT);
        assert_eq!(stream.video().unwrap().content_light_level, Some(container));
    }

    #[test]
    fn names_levels() {
        let sequence = Sequence {
            level: 12,
            high_tier: true,
            bit_depth: 10,
            subsampling_x: true,
            subsampling_y: true,
            chroma_sample_position: 2,
            color: Some((9, 16, 9)),
            ..Sequence::default()
        };
        assert_eq!(codec_string(&sequence), "av01.0.12H.10.0.112.09.16.09.0");
        let mut stream = av1_stream();
        let mut state = CodecState::default();
        state.video.av1.sequence = Some(sequence);
        apply_sequence(&mut stream, &mut state);
        assert_eq!(stream.level.as_deref(), Some("5.0"));
        assert_eq!(stream.level_idc, Some(12));
        assert_eq!(stream.video().unwrap().tier, Some(Tier::High));
    }

    #[test]
    fn reads_without_panicking_on_truncated_input() {
        for data in [AV1C_10BIT_HDR, SEQUENCE_444, HDR_TEMPORAL_UNIT] {
            for len in 0..data.len() {
                let mut stream = av1_stream();
                let mut state = CodecState {
                    config: CodecConfig::Av1(data[..len].to_vec()),
                    ..CodecState::default()
                };
                apply_config(&mut stream, &mut state);
                inspect_packet(&mut stream, &mut state, &data[..len]);
                finish(&mut stream, &state);
            }
        }
    }
}
