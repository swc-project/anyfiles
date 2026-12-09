//! The VP8 and VP9 parser.
//!
//! The values follow FFmpeg 7.0.2: `mov_read_vpcc` for the `vpcC` record,
//! the VP9 decoder (`vp9.c`) for the uncompressed header of the first key
//! frame, and the VP8 parser for the VP8 frame header.
//!
//! The VP9 codec string has the form `vp09.PP.LL.DD[.CC.cp.tc.mc.FF]` of
//! the VP codec ISO media file format binding, which the WebCodecs
//! registry uses. The optional fields are left out when they have their
//! default values (4:2:0 with chroma colocated with luma, BT.709 or
//! unspecified color, limited range), as mp4box and FFmpeg write it, for
//! example `vp09.00.20.08`. Otherwise all of them are written, for example
//! `vp09.02.20.10.01.09.18.09.00`. Chroma 0 (4:2:0 vertical) is not the
//! default, so it gives the long form. When
//! the container has no level (WebM), the level comes from the picture
//! size as `ff_isom_get_vpcc_features` computes it without a frame rate,
//! which is also the level that FFmpeg writes in `vpcC`.

use super::color;
use crate::codec::{CodecConfig, CodecState, ParsedPacket};
use crate::info::{ChromaSubsampling, ColorRange, Stream};
use crate::input::{BitReader, Reader};

/// The VP9 frame sync code.
const VP9_SYNC_CODE: u32 = 0x49_83_42;

/// The values of a VP9 stream that the stream fields and the codec string
/// need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Vp9Config {
    /// The profile, 0 to 3.
    profile: Option<u8>,
    /// The level, for example 41.
    level: Option<u8>,
    /// The bit depth.
    bit_depth: Option<u8>,
    /// The `chromaSubsampling` of `vpcC`: 0 and 1 (4:2:0), 2 (4:2:2), or
    /// 3 (4:4:4).
    chroma: Option<u8>,
}

/// The state of the VP8 and VP9 parser of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct VpxState {
    /// The VP9 values of the container and the first key frame.
    vp9: Vp9Config,
    /// The first key frame has been read.
    done: bool,
}

/// Applies the codec configuration of a VP9 stream: the `vpcC` record, or
/// the Matroska `CodecPrivate` with its feature list.
pub(crate) fn apply_config(stream: &mut Stream, state: &mut CodecState) {
    if stream.codec.as_deref() != Some("vp9") {
        return;
    }
    match &state.config {
        CodecConfig::Vp(data) => {
            let mut reader = Reader::new(data);
            let (Some(profile), Some(level), Some(packed)) =
                (reader.u8(), reader.u8(), reader.u8())
            else {
                return;
            };
            let vp9 = &mut state.video.vpx.vp9;
            vp9.profile = Some(profile);
            vp9.level = Some(level);
            vp9.bit_depth = Some(packed >> 4);
            vp9.chroma = Some((packed >> 1) & 7);
            let codes = (reader.u8(), reader.u8(), reader.u8());
            if let Some(video) = stream.video_mut() {
                video.color_range = Some(if packed & 1 != 0 {
                    ColorRange::Pc
                } else {
                    ColorRange::Tv
                });
                if let (Some(primaries), Some(transfer), Some(matrix)) = codes {
                    if let Some(name) = color::primaries(primaries) {
                        video.color_primaries = Some(name);
                    }
                    if let Some(name) = color::transfer(transfer) {
                        video.color_transfer = Some(name);
                    }
                    if let Some(name) = color::matrix(matrix) {
                        video.color_space = Some(name);
                    }
                }
            }
        }
        CodecConfig::Other(data) => {
            // The WebM codec feature list: ID, length, and value.
            let mut reader = Reader::new(data);
            let vp9 = &mut state.video.vpx.vp9;
            while let (Some(id), Some(len)) = (reader.u8(), reader.u8()) {
                let Some(value) = reader.bytes(usize::from(len)) else {
                    break;
                };
                let Some(&value) = value.first().filter(|_| len == 1) else {
                    continue;
                };
                match id {
                    1 => vp9.profile = Some(value),
                    2 => vp9.level = Some(value),
                    3 => vp9.bit_depth = Some(value),
                    4 => vp9.chroma = Some(value),
                    _ => {}
                }
            }
        }
        _ => return,
    }
    apply_vp9(stream, &state.video.vpx.vp9);
}

/// Parses one packet of the first-packet step: the frame header of the
/// first key frame. Returns `true` when the stream needs no more packets.
pub(crate) fn inspect_packet(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> bool {
    if state.video.vpx.done {
        return true;
    }
    let Some(video) = stream.video_mut() else {
        return true;
    };
    video.closed_captions.get_or_insert(false);
    let done = match stream.codec.as_deref() {
        Some("vp8") => inspect_vp8(stream, data),
        Some("vp9") => superframe(data).any(|frame| inspect_vp9(stream, state, frame)),
        _ => true,
    };
    state.video.vpx.done = done;
    done
}

/// Returns what the FFmpeg VP8 and VP9 parsers report for a packet: they
/// set no `repeat_pict`. A VP9 superframe is one packet.
pub(crate) fn parse_packet(
    _stream: &Stream,
    _state: &mut CodecState,
    _data: &[u8],
) -> Option<ParsedPacket> {
    Some(ParsedPacket { repeat_pict: 0 })
}

/// Fills the codec string.
pub(crate) fn finish(stream: &mut Stream, state: &CodecState) {
    match stream.codec.as_deref() {
        Some("vp8") => stream.codec_string = Some("vp8".to_owned()),
        Some("vp9") => stream.codec_string = vp9_codec_string(stream, &state.video.vpx.vp9),
        _ => {}
    }
}

/// Sets the VP9 values of the container on the stream.
fn apply_vp9(stream: &mut Stream, vp9: &Vp9Config) {
    if let Some(profile) = vp9.profile {
        stream.profile = vp9_profile(profile);
    }
    if let Some(level) = vp9.level.filter(|level| *level > 0) {
        stream.level = Some(format!("{}.{}", level / 10, level % 10));
        stream.level_idc = Some(i32::from(level));
    }
    let Some(video) = stream.video_mut() else {
        return;
    };
    if let Some(bit_depth) = vp9.bit_depth.filter(|depth| *depth > 0) {
        video.bit_depth = Some(bit_depth);
    }
    if let Some(chroma) = vp9.chroma {
        video.chroma_subsampling = match chroma {
            0 | 1 => Some(ChromaSubsampling::Yuv420),
            2 => Some(ChromaSubsampling::Yuv422),
            3 => Some(ChromaSubsampling::Yuv444),
            _ => video.chroma_subsampling,
        };
    }
}

/// The FFmpeg name of a VP9 profile.
fn vp9_profile(profile: u8) -> Option<String> {
    (profile <= 3).then(|| format!("Profile {profile}"))
}

/// Reads a VP8 frame header as the FFmpeg VP8 parser. Returns `true` for a
/// key frame.
fn inspect_vp8(stream: &mut Stream, data: &[u8]) -> bool {
    let Some(&tag) = data.first() else {
        return false;
    };
    if data.len() < 3 || tag & 1 != 0 {
        return false; // not a key frame
    }
    let profile = (tag >> 1) & 7;
    if profile > 3 {
        return false;
    }
    let mut reader = Reader::new(data.get(3..).unwrap_or(&[]));
    if reader.array::<3>() != Some([0x9d, 0x01, 0x2a]) {
        return false;
    }
    let (Some(width), Some(height)) = (reader.u16_le(), reader.u16_le()) else {
        return false;
    };
    stream.profile = Some(profile.to_string());
    if let Some(video) = stream.video_mut() {
        video.width = Some(u32::from(width & 0x3fff));
        video.height = Some(u32::from(height & 0x3fff));
        video.bit_depth = Some(8);
        video.chroma_subsampling = Some(ChromaSubsampling::Yuv420);
        video.has_b_frames = Some(false);
    }
    true
}

/// Returns the frames of a VP9 packet: the frames of a superframe, or the
/// packet.
fn superframe(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut frames: Vec<&[u8]> = Vec::new();
    if let Some(&marker) = data.last()
        && marker & 0xe0 == 0xc0
    {
        let count = usize::from(marker & 7) + 1;
        let size_bytes = usize::from((marker >> 3) & 3) + 1;
        let index_size = 2 + size_bytes * count;
        if let Some(index_start) = data.len().checked_sub(index_size)
            && data.get(index_start) == Some(&marker)
        {
            let index = data.get(index_start + 1..data.len() - 1).unwrap_or(&[]);
            let mut offset = 0usize;
            for size in index.chunks_exact(size_bytes) {
                let size = size
                    .iter()
                    .rev()
                    .fold(0usize, |value, &byte| (value << 8) | usize::from(byte));
                let Some(frame) = offset
                    .checked_add(size)
                    .filter(|end| *end <= index_start)
                    .and_then(|end| data.get(offset..end))
                else {
                    break;
                };
                frames.push(frame);
                offset += size;
            }
        }
    }
    if frames.is_empty() {
        frames.push(data);
    }
    frames.into_iter()
}

/// Reads the uncompressed header of a VP9 frame as `decode_frame_header`.
/// Returns `true` for a key frame.
fn inspect_vp9(stream: &mut Stream, state: &mut CodecState, frame: &[u8]) -> bool {
    let Some(header) = read_vp9_key_frame(frame) else {
        return false;
    };
    let vp9 = &mut state.video.vpx.vp9;
    vp9.profile = Some(header.profile);
    vp9.bit_depth = Some(header.bit_depth);
    stream.profile = vp9_profile(header.profile);
    let Some(video) = stream.video_mut() else {
        return true;
    };
    video.width = Some(header.width);
    video.height = Some(header.height);
    video.bit_depth = Some(header.bit_depth);
    video.chroma_subsampling = header.chroma;
    vp9.chroma = match header.chroma {
        Some(ChromaSubsampling::Yuv420) if vp9.chroma.is_some_and(|c| c <= 1) => vp9.chroma,
        Some(ChromaSubsampling::Yuv420) => Some(1),
        Some(ChromaSubsampling::Yuv422) => Some(2),
        Some(ChromaSubsampling::Yuv444) => Some(3),
        _ => vp9.chroma,
    };
    video.color_range = Some(header.range);
    // Color space 0 (CS_UNKNOWN) keeps the container value.
    if let Some(matrix) = header.matrix {
        video.color_space = Some(matrix);
    }
    video.has_b_frames = Some(false);
    true
}

/// The values of a VP9 key frame header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Vp9KeyFrame {
    /// The profile.
    profile: u8,
    /// The bit depth.
    bit_depth: u8,
    /// The FFmpeg name of the color space, or `None` for unknown.
    matrix: Option<&'static str>,
    /// The color range.
    range: ColorRange,
    /// The chroma subsampling, or `None` for 4:4:0.
    chroma: Option<ChromaSubsampling>,
    /// The frame width.
    width: u32,
    /// The frame height.
    height: u32,
}

/// Reads the uncompressed header of a VP9 key frame, or returns `None` for
/// another frame.
fn read_vp9_key_frame(frame: &[u8]) -> Option<Vp9KeyFrame> {
    let mut bits = BitReader::new(frame);
    if bits.u32(2)? != 2 {
        return None; // frame_marker
    }
    let mut profile = bits.u32(1)? as u8;
    profile |= (bits.u32(1)? as u8) << 1;
    if profile == 3 {
        profile += bits.u32(1)? as u8;
    }
    if profile > 3 || bits.flag()? {
        return None; // unsupported profile, or show_existing_frame
    }
    if bits.flag()? {
        return None; // not a key frame
    }
    bits.skip(2)?; // show_frame, error_resilient_mode
    if bits.u32(24)? != VP9_SYNC_CODE {
        return None;
    }
    let bit_depth = if profile <= 1 {
        8
    } else if bits.flag()? {
        12
    } else {
        10
    };
    let color_space = bits.u32(3)?;
    let matrix = match color_space {
        1 => Some("bt470bg"),
        2 => Some("bt709"),
        3 => Some("smpte170m"),
        4 => Some("smpte240m"),
        5 => Some("bt2020nc"),
        6 => Some("reserved"),
        7 => Some("gbr"),
        _ => None,
    };
    let (range, chroma) = if color_space == 7 {
        if profile & 1 == 0 || bits.flag()? {
            return None; // RGB needs profile 1 or 3; reserved bit
        }
        (ColorRange::Pc, Some(ChromaSubsampling::Yuv444))
    } else {
        let range = if bits.flag()? {
            ColorRange::Pc
        } else {
            ColorRange::Tv
        };
        let chroma = if profile & 1 != 0 {
            let horizontal = bits.flag()?;
            let vertical = bits.flag()?;
            if bits.flag()? {
                return None; // reserved bit
            }
            match (horizontal, vertical) {
                (true, true) => return None, // 4:2:0 is not allowed here
                (true, false) => Some(ChromaSubsampling::Yuv422),
                (false, false) => Some(ChromaSubsampling::Yuv444),
                (false, true) => None, // 4:4:0
            }
        } else {
            Some(ChromaSubsampling::Yuv420)
        };
        (range, chroma)
    };
    let width = bits.u32(16)? + 1;
    let height = bits.u32(16)? + 1;
    Some(Vp9KeyFrame {
        profile,
        bit_depth,
        matrix,
        range,
        chroma,
        width,
        height,
    })
}

/// Returns the ISO/IEC 23091-2 code of an FFmpeg color name, or 2
/// (unspecified) for none.
fn code_of(name: Option<&str>, names: fn(u8) -> Option<&'static str>) -> u8 {
    name.and_then(|name| (0..=255).find(|&code| names(code) == Some(name)))
        .unwrap_or(2)
}

/// The VP9 level of `get_vp9_level` of FFmpeg without a frame rate: from
/// the picture size only.
fn level_from_size(width: u32, height: u32) -> u8 {
    /// The largest picture size of each level.
    const LEVELS: [(u64, u8); 9] = [
        (36_864, 10),
        (73_728, 11),
        (122_880, 20),
        (245_760, 21),
        (552_960, 30),
        (983_040, 31),
        (2_228_224, 40),
        (8_912_896, 50),
        (35_651_584, 60),
    ];
    let size = u64::from(width) * u64::from(height);
    if size == 0 {
        return 0;
    }
    LEVELS
        .iter()
        .find(|(max, _)| size <= *max)
        .map_or(0, |(_, level)| *level)
}

/// Returns the VP9 codec string, or `None` when the profile or the bit
/// depth is unknown.
fn vp9_codec_string(stream: &Stream, vp9: &Vp9Config) -> Option<String> {
    let video = stream.video()?;
    let profile = vp9.profile?;
    let bit_depth = vp9.bit_depth.filter(|depth| *depth > 0)?;
    let level = vp9
        .level
        .filter(|level| *level > 0)
        .unwrap_or_else(|| level_from_size(video.width.unwrap_or(0), video.height.unwrap_or(0)));
    let mut text = format!("vp09.{profile:02}.{level:02}.{bit_depth:02}");
    // A stream without `vpcC` or `CodecPrivate` signals no chroma siting:
    // it has the default value 1.
    let chroma = vp9.chroma.unwrap_or(1);
    let primaries = code_of(video.color_primaries, color::primaries);
    let transfer = code_of(video.color_transfer, color::transfer);
    let matrix = code_of(video.color_space, color::matrix);
    let full_range = video.color_range == Some(ColorRange::Pc);
    let default_color = matches!((primaries, transfer, matrix), (1, 1, 1) | (2, 2, 2));
    if !(chroma == 1 && default_color && !full_range) {
        text.push_str(&format!(
            ".{chroma:02}.{primaries:02}.{transfer:02}.{matrix:02}.{:02}",
            u8::from(full_range)
        ));
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::StreamKind;

    /// The `vpcC` bodies (after the version and flags) of `ffmpeg -f lavfi
    /// -i testsrc=size=320x240:rate=25 -frames:v 3 -c:v libvpx-vp9
    /// -deadline realtime` in MP4, with `-pix_fmt yuv420p10le
    /// -color_primaries bt2020 -color_trc arib-std-b67 -colorspace bt2020nc`
    /// (ffprobe: Profile 2, yuv420p10le, tv, bt2020, arib-std-b67,
    /// bt2020nc) and with `-pix_fmt yuv444p -color_range pc` (ffprobe:
    /// Profile 1, yuv444p, pc).
    const VPCC_PROFILE_2: &[u8] = &[0x02, 0x14, 0xa2, 0x09, 0x12, 0x09, 0x00, 0x00];
    const VPCC_PROFILE_1: &[u8] = &[0x01, 0x14, 0x87, 0x02, 0x02, 0x02, 0x00, 0x00];

    /// The start of the first WebM block of the same with `-pix_fmt
    /// yuv420p` (Profile 0) and Profile 2. ffprobe: 320x240, tv, Profile 2
    /// has color space bt2020nc.
    const KEY_FRAME_PROFILE_0: &[u8] = &[
        0x82, 0x49, 0x83, 0x42, 0x00, 0x13, 0xf0, 0x0e, 0xf6, 0x08, 0x38, 0x24, 0x1c, 0x18, 0x4a,
        0x00,
    ];
    const KEY_FRAME_PROFILE_2: &[u8] = &[
        0x92, 0x49, 0x83, 0x42, 0x50, 0x09, 0xf8, 0x07, 0x7b, 0x04, 0x1c, 0x12, 0x0e, 0x0c, 0x2c,
        0x00,
    ];
    const KEY_FRAME_PROFILE_1: &[u8] = &[
        0xa2, 0x49, 0x83, 0x42, 0x10, 0x02, 0x7e, 0x01, 0xde, 0xc1, 0x07, 0x04, 0x83, 0x83, 0x09,
        0x40,
    ];

    /// The start of the first block of `-c:v libvpx` (VP8) in WebM.
    /// ffprobe: profile 0, 320x240.
    const VP8_KEY_FRAME: &[u8] = &[
        0xd0, 0x5f, 0x00, 0x9d, 0x01, 0x2a, 0x40, 0x01, 0xf0, 0x00, 0x00, 0x47, 0x08, 0x85, 0x85,
        0x88,
    ];

    fn new_stream(codec: &str) -> Stream {
        let mut stream = Stream::new(StreamKind::Video);
        stream.codec = Some(codec.to_owned());
        stream
    }

    #[test]
    fn reads_vpcc() {
        let mut stream = new_stream("vp9");
        let mut state = CodecState {
            config: CodecConfig::Vp(VPCC_PROFILE_2.to_vec()),
            ..CodecState::default()
        };
        apply_config(&mut stream, &mut state);
        assert_eq!(stream.profile.as_deref(), Some("Profile 2"));
        assert_eq!(stream.level.as_deref(), Some("2.0"));
        assert_eq!(stream.level_idc, Some(20));
        let video = stream.video().unwrap();
        assert_eq!(video.bit_depth, Some(10));
        assert_eq!(video.chroma_subsampling, Some(ChromaSubsampling::Yuv420));
        assert_eq!(video.color_primaries, Some("bt2020"));
        assert_eq!(video.color_transfer, Some("arib-std-b67"));
        assert_eq!(video.color_space, Some("bt2020nc"));
        assert_eq!(video.color_range, Some(ColorRange::Tv));
        assert!(inspect_packet(&mut stream, &mut state, KEY_FRAME_PROFILE_2));
        finish(&mut stream, &state);
        assert_eq!(
            stream.codec_string.as_deref(),
            Some("vp09.02.20.10.01.09.18.09.00")
        );

        let mut stream = new_stream("vp9");
        let mut state = CodecState {
            config: CodecConfig::Vp(VPCC_PROFILE_1.to_vec()),
            ..CodecState::default()
        };
        apply_config(&mut stream, &mut state);
        let video = stream.video().unwrap();
        assert_eq!(video.chroma_subsampling, Some(ChromaSubsampling::Yuv444));
        assert_eq!(video.color_range, Some(ColorRange::Pc));
        assert_eq!(video.color_primaries, None);
        assert!(inspect_packet(&mut stream, &mut state, KEY_FRAME_PROFILE_1));
        finish(&mut stream, &state);
        assert_eq!(
            stream.codec_string.as_deref(),
            Some("vp09.01.20.08.03.02.02.02.01")
        );
    }

    #[test]
    fn writes_nondefault_chroma_siting() {
        // 4:2:0 with chroma 0 (vertical) is not the default 1 (colocated):
        // the long form keeps it.
        let codec_string = |vpcc: &[u8]| {
            let mut stream = new_stream("vp9");
            let mut state = CodecState {
                config: CodecConfig::Vp(vpcc.to_vec()),
                ..CodecState::default()
            };
            apply_config(&mut stream, &mut state);
            finish(&mut stream, &state);
            stream.codec_string
        };
        assert_eq!(
            codec_string(&[0x00, 0x14, 0x80, 0x01, 0x01, 0x01, 0x00, 0x00]).as_deref(),
            Some("vp09.00.20.08.00.01.01.01.00")
        );
        assert_eq!(
            codec_string(&[0x00, 0x14, 0x82, 0x01, 0x01, 0x01, 0x00, 0x00]).as_deref(),
            Some("vp09.00.20.08")
        );
    }

    #[test]
    fn reads_key_frames_without_vpcc() {
        let mut stream = new_stream("vp9");
        let mut state = CodecState::default();
        apply_config(&mut stream, &mut state);
        assert!(inspect_packet(&mut stream, &mut state, KEY_FRAME_PROFILE_0));
        assert_eq!(stream.profile.as_deref(), Some("Profile 0"));
        assert_eq!(stream.level, None);
        let video = stream.video().unwrap();
        assert_eq!((video.width, video.height), (Some(320), Some(240)));
        assert_eq!(video.bit_depth, Some(8));
        assert_eq!(video.color_range, Some(ColorRange::Tv));
        assert_eq!(video.color_space, None);
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string.as_deref(), Some("vp09.00.20.08"));

        let mut stream = new_stream("vp9");
        let mut state = CodecState::default();
        assert!(inspect_packet(&mut stream, &mut state, KEY_FRAME_PROFILE_2));
        let video = stream.video().unwrap();
        assert_eq!(video.bit_depth, Some(10));
        assert_eq!(video.color_space, Some("bt2020nc"));

        let mut stream = new_stream("vp9");
        let mut state = CodecState::default();
        assert!(inspect_packet(&mut stream, &mut state, KEY_FRAME_PROFILE_1));
        let video = stream.video().unwrap();
        assert_eq!(stream.profile.as_deref(), Some("Profile 1"));
        assert_eq!(video.chroma_subsampling, Some(ChromaSubsampling::Yuv444));
        assert_eq!(video.color_range, Some(ColorRange::Pc));
    }

    #[test]
    fn reads_superframes() {
        // A hidden frame (not a key frame) and the key frame, with a
        // superframe index of two 1-byte sizes.
        let mut data = vec![0x86, 0x00];
        data.extend_from_slice(KEY_FRAME_PROFILE_0);
        data.extend_from_slice(&[0xc1, 2, KEY_FRAME_PROFILE_0.len() as u8, 0xc1]);
        let frames: Vec<&[u8]> = superframe(&data).collect();
        assert_eq!(frames, [&data[..2], KEY_FRAME_PROFILE_0]);
        let mut stream = new_stream("vp9");
        let mut state = CodecState::default();
        assert!(inspect_packet(&mut stream, &mut state, &data));
        assert_eq!(
            parse_packet(&stream, &mut state, &data),
            Some(ParsedPacket { repeat_pict: 0 })
        );
    }

    #[test]
    fn reads_webm_codec_private() {
        let mut stream = new_stream("vp9");
        let mut state = CodecState {
            config: CodecConfig::Other(vec![1, 1, 2, 2, 1, 41, 3, 1, 10, 4, 1, 1]),
            ..CodecState::default()
        };
        apply_config(&mut stream, &mut state);
        assert_eq!(stream.profile.as_deref(), Some("Profile 2"));
        assert_eq!(stream.level.as_deref(), Some("4.1"));
        assert_eq!(stream.level_idc, Some(41));
        assert_eq!(stream.video().unwrap().bit_depth, Some(10));
    }

    #[test]
    fn reads_vp8() {
        let mut stream = new_stream("vp8");
        let mut state = CodecState::default();
        assert!(!inspect_packet(
            &mut stream,
            &mut state,
            &[0x01, 0x00, 0x00]
        ));
        assert!(inspect_packet(&mut stream, &mut state, VP8_KEY_FRAME));
        assert_eq!(stream.profile.as_deref(), Some("0"));
        let video = stream.video().unwrap();
        assert_eq!((video.width, video.height), (Some(320), Some(240)));
        finish(&mut stream, &state);
        assert_eq!(stream.codec_string.as_deref(), Some("vp8"));
    }

    #[test]
    fn computes_levels_from_size() {
        assert_eq!(level_from_size(320, 240), 20);
        assert_eq!(level_from_size(1920, 1080), 40);
        assert_eq!(level_from_size(3840, 2160), 50);
        assert_eq!(level_from_size(0, 0), 0);
    }

    #[test]
    fn reads_without_panicking_on_truncated_input() {
        for (codec, data) in [
            ("vp9", KEY_FRAME_PROFILE_1),
            ("vp9", VPCC_PROFILE_2),
            ("vp8", VP8_KEY_FRAME),
            ("vp9", &[0xc9, 0xc9][..]),
            ("vp9", &[0xff, 0xff, 0xff, 0xff, 0xdb, 0xdb][..]),
        ] {
            for len in 0..data.len() {
                let mut stream = new_stream(codec);
                let mut state = CodecState {
                    config: CodecConfig::Vp(data[..len].to_vec()),
                    ..CodecState::default()
                };
                apply_config(&mut stream, &mut state);
                inspect_packet(&mut stream, &mut state, &data[..len]);
                finish(&mut stream, &state);
            }
        }
    }
}
