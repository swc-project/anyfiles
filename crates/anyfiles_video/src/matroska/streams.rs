//! The streams of the tracks and attachments, with the rules of FFmpeg
//! `matroska_parse_tracks` and `matroska_read_header`: the codec names
//! (`ff_mkv_codec_tags` and the RIFF and QuickTime tables), the codec
//! configuration, the disposition, the video values (sizes, aspect ratio,
//! field order, stereo 3D, color, HDR, projection), and the audio values.

use super::blocks::{FrameEncoding, decode_private, frame_encoding};
use super::header::{AudioTrack, Colour, Projection, Track, VideoTrack};
use super::metadata::Dict;
use super::riff;
use crate::codec::video::color;
use crate::codec::{CodecConfig, Framing};
use crate::demux::StreamState;
use crate::info::{
    Attachment, ColorRange, ContentLightLevel, FieldOrder, MasteringDisplay, Rational, Spherical,
    Stereo3d, StreamKind,
};

/// `ff_mkv_codec_tags` of `libavformat/matroska.c`: a CodecID that starts
/// with the first string has the codec of the second. The first match in
/// this order wins.
#[rustfmt::skip]
const CODEC_TAGS: &[(&str, &str)] = &[
    ("A_AAC", "aac"), ("A_AC3", "ac3"), ("A_ALAC", "alac"), ("A_ATRAC/AT1", "atrac1"),
    ("A_DTS", "dts"), ("A_EAC3", "eac3"), ("A_FLAC", "flac"), ("A_MLP", "mlp"),
    ("A_MPEG/L2", "mp2"), ("A_MPEG/L1", "mp1"), ("A_MPEG/L3", "mp3"), ("A_OPUS", "opus"),
    ("A_OPUS/EXPERIMENTAL", "opus"), ("A_PCM/FLOAT/IEEE", "pcm_f32le"),
    ("A_PCM/INT/BIG", "pcm_s16be"), ("A_PCM/INT/LIT", "pcm_s16le"),
    ("A_QUICKTIME/QDMC", "qdmc"), ("A_QUICKTIME/QDM2", "qdm2"), ("A_REAL/14_4", "ra_144"),
    ("A_REAL/28_8", "ra_288"), ("A_REAL/ATRC", "atrac3"), ("A_REAL/COOK", "cook"),
    ("A_REAL/SIPR", "sipr"), ("A_TRUEHD", "truehd"), ("A_TTA1", "tta"),
    ("A_VORBIS", "vorbis"), ("A_WAVPACK4", "wavpack"),
    ("D_WEBVTT/SUBTITLES", "webvtt"), ("D_WEBVTT/CAPTIONS", "webvtt"),
    ("D_WEBVTT/DESCRIPTIONS", "webvtt"), ("D_WEBVTT/METADATA", "webvtt"),
    ("S_TEXT/UTF8", "subrip"), ("S_TEXT/ASCII", "text"), ("S_TEXT/ASS", "ass"),
    ("S_TEXT/SSA", "ass"), ("S_ASS", "ass"), ("S_SSA", "ass"), ("S_VOBSUB", "dvd_subtitle"),
    ("S_DVBSUB", "dvb_subtitle"), ("S_HDMV/PGS", "hdmv_pgs_subtitle"),
    ("S_HDMV/TEXTST", "hdmv_text_subtitle"), ("S_ARIBSUB", "arib_caption"),
    ("V_AV1", "av1"), ("V_AVS2", "avs2"), ("V_AVS3", "avs3"), ("V_DIRAC", "dirac"),
    ("V_FFV1", "ffv1"), ("V_MJPEG", "mjpeg"), ("V_MPEG1", "mpeg1video"),
    ("V_MPEG2", "mpeg2video"), ("V_MPEG4/ISO/ASP", "mpeg4"), ("V_MPEG4/ISO/AP", "mpeg4"),
    ("V_MPEG4/ISO/SP", "mpeg4"), ("V_MPEG4/ISO/AVC", "h264"), ("V_MPEGH/ISO/HEVC", "hevc"),
    ("V_MPEG4/MS/V3", "msmpeg4v3"), ("V_PRORES", "prores"), ("V_REAL/RV10", "rv10"),
    ("V_REAL/RV20", "rv20"), ("V_REAL/RV30", "rv30"), ("V_REAL/RV40", "rv40"),
    ("V_SNOW", "snow"), ("V_THEORA", "theora"), ("V_UNCOMPRESSED", "rawvideo"),
    ("V_VP8", "vp8"), ("V_VP9", "vp9"),
];

/// The stereo mode names of `ff_matroska_video_stereo_mode`.
const STEREO_MODE_NAMES: [&str; 15] = [
    "mono",
    "left_right",
    "bottom_top",
    "top_bottom",
    "checkerboard_rl",
    "checkerboard_lr",
    "row_interleaved_rl",
    "row_interleaved_lr",
    "col_interleaved_rl",
    "col_interleaved_lr",
    "anaglyph_cyan_red",
    "right_left",
    "anaglyph_green_magenta",
    "block_lr",
    "block_rl",
];

/// The video track type.
const TRACK_VIDEO: u64 = 1;
/// The audio track type.
const TRACK_AUDIO: u64 = 2;
/// The subtitle track type.
const TRACK_SUBTITLE: u64 = 0x11;
/// The metadata track type.
const TRACK_METADATA: u64 = 0x21;

/// `INT_MAX`.
const INT_MAX: i128 = i32::MAX as i128;

/// The codec name of a CodecID, from [`CODEC_TAGS`].
pub(super) fn codec_name(codec_id: &str) -> Option<&'static str> {
    CODEC_TAGS
        .iter()
        .find(|(tag, _)| codec_id.starts_with(tag))
        .map(|(_, name)| *name)
}

/// `av_reduce`: the fraction `num/den` reduced, with both terms at most
/// `max`, as the closest fraction when they do not fit.
pub(super) fn av_reduce(num: i128, den: i128, max: i128) -> (i64, i64) {
    let sign = (num < 0) != (den < 0);
    let (mut num, mut den) = (num.abs(), den.abs());
    let divisor = gcd(num, den);
    if divisor != 0 {
        num /= divisor;
        den /= divisor;
    }
    let (mut a0, mut a1) = ((0i128, 1i128), (1i128, 0i128));
    if num <= max && den <= max {
        a1 = (num, den);
        den = 0;
    }
    while den != 0 {
        let x = num / den;
        let next_den = num - den * x;
        let a2 = (x * a1.0 + a0.0, x * a1.1 + a0.1);
        if a2.0 > max || a2.1 > max {
            let mut x = x;
            if a1.0 != 0 {
                x = (max - a0.0) / a1.0;
            }
            if a1.1 != 0 {
                x = x.min((max - a0.1) / a1.1);
            }
            if den * (2 * x * a1.1 + a0.1) > num * a1.1 {
                a1 = (x * a1.0 + a0.0, x * a1.1 + a0.1);
            }
            break;
        }
        a0 = a1;
        a1 = a2;
        num = den;
        den = next_den;
    }
    let num = i64::try_from(a1.0).unwrap_or(i64::MAX);
    let den = i64::try_from(a1.1).unwrap_or(i64::MAX);
    (if sign { -num } else { num }, den)
}

/// The greatest common divisor of `a` and `b`.
fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// A rational from an `av_reduce` pair, or `None` when a term is not
/// positive.
fn positive(pair: (i64, i64)) -> Option<Rational> {
    (pair.0 > 0 && pair.1 > 0)
        .then(|| Rational::new(pair.0, pair.1))
        .flatten()
}

/// What the demuxer keeps about a track after it made its stream.
#[derive(Clone, Debug)]
pub(super) struct TrackInfo {
    pub(super) number: u64,
    pub(super) uid: u64,
    /// The track `TrackTimestampScale`.
    pub(super) timestamp_scale: f64,
    /// `CodecDelay` in time-base units.
    pub(super) codec_delay: i64,
    /// `DefaultDuration` (or `1e9 / FrameRate`) in nanoseconds, or 0.
    pub(super) default_duration: u64,
    /// The encoding of the frames.
    pub(super) encoding: FrameEncoding,
    /// The BlockAddID values that have a mapping, with its type.
    pub(super) mappings: Vec<(u64, u64)>,
    /// A `V_MS/VFW/FOURCC` track: FFmpeg takes the block timestamps as
    /// DTS.
    pub(super) ms_compat: bool,
    /// The metadata of the stream so far.
    pub(super) tags: Dict,
}

/// The Matroska and segment values that a track needs.
pub(super) struct Context<'a> {
    pub(super) timestamp_scale: u64,
    pub(super) muxing_app: Option<&'a str>,
}

/// Makes the stream of a track, or `None` for a track that FFmpeg skips.
/// Fails when the time base of the track does not fit, as FFmpeg.
pub(super) fn track_stream(
    track: &Track,
    context: &Context<'_>,
) -> Result<Option<(StreamState, TrackInfo)>, &'static str> {
    if !matches!(
        track.kind,
        TRACK_VIDEO | TRACK_AUDIO | TRACK_SUBTITLE | TRACK_METADATA
    ) {
        return Ok(None);
    }
    let Some(codec_id) = track.codec_id.as_deref() else {
        return Ok(None);
    };
    let prefix = codec_id.as_bytes().first().copied().unwrap_or(0);
    let consistent = match track.kind {
        TRACK_AUDIO => prefix == b'A',
        TRACK_VIDEO => prefix == b'V',
        _ => prefix == b'D' || prefix == b'S',
    };
    if !consistent {
        return Ok(None);
    }
    let mut codec = codec_name(codec_id);
    let kind = match track.kind {
        TRACK_VIDEO => StreamKind::Video,
        TRACK_AUDIO => StreamKind::Audio,
        _ if codec == Some("webvtt") || track.kind == TRACK_SUBTITLE => StreamKind::Subtitle,
        _ => StreamKind::Data,
    };
    let mut state = StreamState::new(kind);
    let mut tags = Dict::default();
    let stream = &mut state.stream;
    stream.id = Some(track.number);
    stream.codec_tag = Some(codec_id.to_owned());

    let disposition = &mut stream.disposition;
    disposition.default = track.flag_default;
    disposition.forced = track.flag_forced;
    disposition.comment = track.flag_commentary;
    disposition.hearing_impaired = track.flag_hearing_impaired;
    disposition.visual_impaired = track.flag_visual_impaired;
    match track.flag_original {
        Some(true) => disposition.original = true,
        Some(false) => disposition.dub = true,
        None => {}
    }
    if let [encoding] = track.encodings.as_slice()
        && encoding.kind != 0
        && !encoding.key_id.is_empty()
    {
        tags.set("enc_key_id", Some(&base64(&encoding.key_id)));
    }
    stream.encrypted = track.encodings.iter().any(|e| e.kind == 1);
    if track.language != "und" {
        tags.set("language", Some(&track.language));
        stream.language = Some(track.language.clone());
    }
    stream.language_tag = track
        .language_bcp47
        .as_deref()
        .and_then(crate::lang::normalize_bcp47);
    tags.set("title", track.name.as_deref());
    stream.title = track.name.clone();

    // The time base: TimestampScale × TrackTimestampScale / 1e9.
    let track_scale = if track.timestamp_scale < 0.01 || track.timestamp_scale.is_nan() {
        1.0
    } else {
        track.timestamp_scale
    };
    let scaled = context.timestamp_scale as f64 * track_scale;
    if scaled > f64::from(u32::MAX) {
        return Err("the time base of a track is too large");
    }
    let time_base =
        positive(av_reduce(scaled as u32 as i128, 1_000_000_000, INT_MAX)).unwrap_or(Rational {
            numerator: 1,
            denominator: 90000,
        });
    stream.time_base = Some(time_base);
    let codec_delay = rescale_to(track.codec_delay, time_base);

    let mut private = decode_private(&track.encodings, track.codec_private.clone());
    let mut default_duration = track.default_duration;
    match kind {
        StreamKind::Video => {
            if default_duration == 0 && track.video.frame_rate > 0.0 {
                let duration = 1e9 / track.video.frame_rate;
                if duration.is_finite() && duration >= 0.0 && duration < u64::MAX as f64 {
                    default_duration = duration as u64;
                }
            }
            video_codec(codec_id, &mut codec, &mut private);
            video_values(&mut state, &mut tags, &track.video, context);
            if default_duration != 0 {
                let (avg, base) = crate::timing::matroska_default_duration_rates(default_duration);
                state.timing.demuxer_frame_rate = avg;
                state.timing.demuxer_base_rate = base;
            }
        }
        StreamKind::Audio => {
            audio_values(&mut state, codec_id, &mut codec, &mut private, &track.audio)
        }
        StreamKind::Subtitle => {
            let disposition = &mut state.stream.disposition;
            match codec_id {
                "D_WEBVTT/CAPTIONS" => disposition.captions = true,
                "D_WEBVTT/DESCRIPTIONS" => disposition.descriptions = true,
                "D_WEBVTT/METADATA" => disposition.metadata = true,
                _ => {}
            }
            if track.flag_text_descriptions {
                disposition.descriptions = true;
            }
        }
        _ => {}
    }
    state.stream.codec = codec.map(str::to_owned);
    if state.codec.config == CodecConfig::None {
        state.codec.config = config(codec.unwrap_or(""), private, &mut state.codec.framing);
    }
    for mapping in &track.mappings {
        // dvcC and dvvC: the Dolby Vision configuration record.
        if matches!(mapping.kind, 0x6476_6343 | 0x6476_7643)
            && state.codec.dolby_vision_config.is_none()
        {
            state.codec.dolby_vision_config = Some(mapping.extra_data.clone());
        }
    }
    let info = TrackInfo {
        number: track.number,
        uid: track.uid,
        timestamp_scale: track_scale,
        codec_delay,
        default_duration,
        encoding: frame_encoding(&track.encodings),
        mappings: track.mappings.iter().map(|m| (m.value, m.kind)).collect(),
        ms_compat: codec_id == "V_MS/VFW/FOURCC" && track.codec_private.len() >= 40,
        tags,
    };
    Ok(Some((state, info)))
}

/// `av_rescale_q(value, 1/1e9, time_base)` with rounding to the nearest.
fn rescale_to(nanoseconds: u64, time_base: Rational) -> i64 {
    let num = i128::from(nanoseconds) * i128::from(time_base.denominator);
    let den = 1_000_000_000i128 * i128::from(time_base.numerator);
    if den <= 0 {
        return 0;
    }
    i64::try_from((num + den / 2) / den).unwrap_or(i64::MAX)
}

/// The codec of `V_MS/VFW/FOURCC` and `V_QUICKTIME` tracks, and the
/// codec data that FFmpeg passes to the decoder.
fn video_codec(codec_id: &str, codec: &mut Option<&'static str>, private: &mut Vec<u8>) {
    if codec_id == "V_MS/VFW/FOURCC" && private.len() >= 40 {
        *codec = riff::bitmap_codec(private).and_then(|(_, codec)| codec);
        private.drain(..40);
    } else if codec_id == "V_QUICKTIME" && private.len() >= 21 {
        let fourcc = |data: &[u8], at: usize| {
            data.get(at..at + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        // Private data that starts with the FourCC lacks the size field.
        let offset = if fourcc(private, 0)
            .and_then(|tag| riff::lookup(riff::MOV_VIDEO_TAGS, tag))
            .is_some()
        {
            0
        } else {
            4
        };
        let tag = fourcc(private, offset).unwrap_or(0);
        *codec = riff::lookup(riff::MOV_VIDEO_TAGS, tag)
            .or_else(|| (tag == u32::from_le_bytes(*b"SMI ")).then_some("svq3"));
    } else if *codec == Some("vp9") {
        // FFmpeg does not export the CodecPrivate of VP9; the values come
        // from the frame headers.
        private.clear();
    }
    if matches!(*codec, Some("rv10" | "rv20" | "rv30" | "rv40")) && private.len() >= 26 {
        private.drain(..26);
    }
}

/// The codec configuration of a stream with the codec `codec`, and the
/// framing of its packets.
fn config(codec: &str, private: Vec<u8>, framing: &mut Framing) -> CodecConfig {
    let record = |len_at: usize| {
        if private.len() > len_at && private.first() == Some(&1) {
            Framing::LengthPrefixed((private[len_at] & 3) + 1)
        } else {
            Framing::AnnexB
        }
    };
    match codec {
        "h264" => {
            *framing = record(4);
            CodecConfig::Avc(private)
        }
        "hevc" => {
            *framing = record(21);
            CodecConfig::Hevc(private)
        }
        _ if private.is_empty() => CodecConfig::None,
        "av1" => CodecConfig::Av1(private),
        "aac" => CodecConfig::Aac(private),
        "flac" => CodecConfig::Flac(private),
        "opus" => CodecConfig::Opus(private),
        "vorbis" => CodecConfig::Vorbis(private),
        "alac" => CodecConfig::Alac(private),
        "mpeg4" => CodecConfig::Mpeg4Visual(private),
        _ => CodecConfig::Other(private),
    }
}

/// Sets the video values of the container, as `mkv_parse_video`,
/// `mkv_parse_video_color`, and `mkv_parse_video_projection`.
fn video_values(
    state: &mut StreamState,
    tags: &mut Dict,
    video: &VideoTrack,
    context: &Context<'_>,
) {
    let stream = &mut state.stream;
    let Some(details) = stream.video_mut() else {
        return;
    };
    let width = video.pixel_width;
    let height = video.pixel_height;
    if width > 0 {
        details.width = u32::try_from(width).ok();
    }
    if height > 0 {
        details.height = u32::try_from(height).ok();
    }
    match video.interlaced {
        1 => {
            details.interlaced = Some(true);
            details.field_order = field_order(context.muxing_app, video.field_order);
        }
        2 => {
            details.interlaced = Some(false);
            details.field_order = Some(FieldOrder::Progressive);
        }
        _ => {}
    }
    let stereo_mode = video.stereo_mode.filter(|&mode| mode < 15);
    let (mul_w, mul_h) = match stereo_mode {
        Some(1 | 8 | 9 | 11) => (2, 1),
        Some(2 | 3 | 6 | 7) => (1, 2),
        _ => (1, 1),
    };
    if video.display_unit < 4 {
        let display_width = video.display_width.unwrap_or(width);
        let display_height = video.display_height.unwrap_or(height);
        if display_width != 0 && display_height != 0 {
            let num = i128::from(height) * i128::from(display_width) * mul_w;
            let den = i128::from(width) * i128::from(display_height) * mul_h;
            details.sample_aspect_ratio = positive(av_reduce(num, den, INT_MAX));
        }
    }
    if let Some(mode) = stereo_mode {
        tags.set("stereo_mode", STEREO_MODE_NAMES.get(mode as usize).copied());
        if let Some((kind, inverted)) = stereo3d(mode) {
            details.stereo3d = Some(Stereo3d {
                kind,
                inverted,
                view: "packed",
                primary_eye: "none",
                baseline: None,
                horizontal_disparity_adjustment: None,
                horizontal_field_of_view: None,
            });
        }
    }
    if video.alpha_mode != 0 {
        tags.set("alpha_mode", Some("1"));
        details.has_alpha = Some(true);
    }
    if let Some(colour) = &video.colour {
        colour_values(details, colour);
    }
    projection_values(details, &video.projection);
}

/// `mkv_field_order`, with the workaround for Lavf 57.36 to 57.51.
fn field_order(muxing_app: Option<&str>, value: u64) -> Option<FieldOrder> {
    let swapped = muxing_app
        .and_then(|app| app.strip_prefix("Lavf57."))
        .and_then(|rest| {
            let (minor, micro) = rest.split_once('.')?;
            let minor: u32 = minor.parse().ok()?;
            let digits: String = micro.chars().take_while(char::is_ascii_digit).collect();
            let micro: u32 = digits.parse().ok()?;
            Some((36..=51).contains(&minor) && micro >= 100)
        })
        .unwrap_or(false);
    match value {
        0 => Some(FieldOrder::Progressive),
        1 => Some(FieldOrder::Tt),
        6 => Some(FieldOrder::Bb),
        14 if swapped => Some(FieldOrder::Tb),
        14 => Some(FieldOrder::Bt),
        9 if swapped => Some(FieldOrder::Bt),
        9 => Some(FieldOrder::Tb),
        _ => None,
    }
}

/// The stereo 3D type and the inversion of a stereo mode, as
/// `STEREOMODE_STEREO3D_MAPPING`. The anaglyph modes have none.
fn stereo3d(mode: u64) -> Option<(&'static str, bool)> {
    Some(match mode {
        0 => ("2D", false),
        1 => ("side by side", false),
        2 => ("top and bottom", true),
        3 => ("top and bottom", false),
        4 => ("checkerboard", true),
        5 => ("checkerboard", false),
        6 => ("interleaved lines", true),
        7 => ("interleaved lines", false),
        8 => ("interleaved columns", true),
        9 => ("interleaved columns", false),
        11 => ("side by side", true),
        13 => ("frame alternate", false),
        14 => ("frame alternate", true),
        _ => return None,
    })
}

/// Sets the color values of a Colour element.
fn colour_values(details: &mut crate::info::VideoDetails, colour: &Colour) {
    // FFmpeg skips the reserved values; the names of unspecified values
    // are null.
    if colour.matrix != 3
        && let Some(name) = u8::try_from(colour.matrix).ok().and_then(color::matrix)
    {
        details.color_space = Some(name);
    }
    if !matches!(colour.primaries, 0 | 3)
        && let Some(name) = u8::try_from(colour.primaries)
            .ok()
            .and_then(color::primaries)
    {
        details.color_primaries = Some(name);
    }
    if !matches!(colour.transfer, 0 | 3)
        && let Some(name) = u8::try_from(colour.transfer).ok().and_then(color::transfer)
    {
        details.color_transfer = Some(name);
    }
    match colour.range {
        1 => details.color_range = Some(ColorRange::Tv),
        2 => details.color_range = Some(ColorRange::Pc),
        _ => {}
    }
    if colour.max_cll != 0 && colour.max_fall != 0 {
        details.content_light_level = Some(ContentLightLevel {
            max_cll: u32::try_from(colour.max_cll).unwrap_or(u32::MAX),
            max_fall: u32::try_from(colour.max_fall).unwrap_or(u32::MAX),
        });
    }
    let mastering = &colour.mastering;
    let has_primaries = mastering.primaries.iter().all(|&v| v > 0.0);
    let has_luminance = mastering
        .min_luminance
        .is_some_and(|min| mastering.max_luminance > min && min >= 0.0);
    if has_primaries || has_luminance {
        let p = if has_primaries {
            mastering.primaries
        } else {
            [0.0; 8]
        };
        let (min, max) = if has_luminance {
            (
                mastering.min_luminance.unwrap_or(0.0),
                mastering.max_luminance,
            )
        } else {
            (0.0, 0.0)
        };
        details.mastering_display = Some(MasteringDisplay {
            red: (p[0], p[1]),
            green: (p[2], p[3]),
            blue: (p[4], p[5]),
            white_point: (p[6], p[7]),
            min_luminance: min,
            max_luminance: max,
        });
    }
}

/// Sets the rotation and mirroring of a rectangular projection, or the
/// spherical values of an equirectangular or cubemap projection.
fn projection_values(details: &mut crate::info::VideoDetails, projection: &Projection) {
    if projection.private.first().is_some_and(|&b| b != 0) {
        return;
    }
    let to_fixed = |degrees: f64| f64::from((degrees * 65536.0) as i32) / 65536.0;
    let spherical = |name, bounds, padding| Spherical {
        projection: name,
        yaw: to_fixed(projection.yaw),
        pitch: to_fixed(projection.pitch),
        roll: to_fixed(projection.roll),
        bounds,
        padding,
    };
    let u32_at = |at: usize| {
        projection
            .private
            .get(at..at + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            .unwrap_or(0)
    };
    match projection.kind {
        0 => {
            let (yaw, pitch, roll) = (projection.yaw, projection.pitch, projection.roll);
            if (yaw == 0.0 && pitch == 0.0 && roll == 0.0)
                || pitch != 0.0
                || (yaw != 0.0 && yaw.abs() != 180.0)
                || roll.is_nan()
            {
                return;
            }
            let mirrored = yaw != 0.0;
            // ProjectionPoseRoll turns counterclockwise; with the yaw flip
            // FFmpeg negates it again. The result is clockwise.
            let clockwise = if mirrored { roll } else { -roll };
            let quarter = (clockwise / 90.0).round();
            if (clockwise - quarter * 90.0).abs() < 1e-6 && quarter.is_finite() {
                details.rotation = (quarter as i64).rem_euclid(4) as u16 * 90;
            }
            details.mirrored = mirrored;
        }
        1 => {
            let (top, bottom, left, right) = if projection.private.len() == 20 {
                (u32_at(4), u32_at(8), u32_at(12), u32_at(16))
            } else if projection.private.is_empty() {
                (0, 0, 0, 0)
            } else {
                return;
            };
            if bottom >= u32::MAX - top || right >= u32::MAX - left {
                return;
            }
            details.spherical = Some(if left | top | right | bottom != 0 {
                spherical(
                    "tiled equirectangular",
                    Some([left, top, right, bottom]),
                    None,
                )
            } else {
                spherical("equirectangular", None, None)
            });
        }
        2 if projection.private.len() == 12 && u32_at(4) == 0 => {
            details.spherical = Some(spherical("cubemap", None, Some(u32_at(8))));
        }
        _ => {}
    }
}

/// Sets the audio values, as `mka_parse_audio` and
/// `mka_parse_audio_codec`.
fn audio_values(
    state: &mut StreamState,
    codec_id: &str,
    codec: &mut Option<&'static str>,
    private: &mut Vec<u8>,
    audio: &AudioTrack,
) {
    let mut sampling = audio.sampling_frequency;
    if !(0.0..=f64::from(i32::MAX)).contains(&sampling) {
        sampling = 8000.0;
    }
    let output = if audio.output_sampling_frequency != 0.0 {
        audio.output_sampling_frequency
    } else {
        sampling
    };
    let mut channels = audio.channels;
    let stream = &mut state.stream;
    if codec_id == "A_MS/ACM" && private.len() >= 14 {
        if let Some(wave) = riff::parse_wave_format(private) {
            *codec = wave.codec;
            channels = u64::from(wave.channels);
            if wave.bitrate > 0 {
                stream.bitrate = Some(wave.bitrate);
            }
        }
        private.drain(..private.len().min(18));
    } else if codec_id == "A_QUICKTIME" && private.len() >= 32 {
        let fourcc = |at: usize| {
            private
                .get(at..at + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let offset = if fourcc(0)
            .and_then(|tag| riff::lookup(riff::MOV_AUDIO_TAGS, tag))
            .is_some()
        {
            0
        } else {
            4
        };
        let tag = fourcc(offset).unwrap_or(0);
        let sample_size = private
            .get(offset + 22..offset + 24)
            .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
        *codec = match (tag, sample_size) {
            (0, 8) => riff::lookup(riff::MOV_AUDIO_TAGS, u32::from_le_bytes(*b"raw ")),
            (0, 16) => riff::lookup(riff::MOV_AUDIO_TAGS, u32::from_le_bytes(*b"twos")),
            (tag, 8)
                if tag == u32::from_le_bytes(*b"twos") || tag == u32::from_le_bytes(*b"sowt") =>
            {
                Some("pcm_s8")
            }
            (tag, _) => riff::lookup(riff::MOV_AUDIO_TAGS, tag),
        };
    } else {
        let depth = audio.bit_depth;
        *codec = match (*codec, depth) {
            (Some("pcm_s16be"), 8) => Some("pcm_u8"),
            (Some("pcm_s16be"), 24) => Some("pcm_s24be"),
            (Some("pcm_s16be"), 32) => Some("pcm_s32be"),
            (Some("pcm_s16le"), 8) => Some("pcm_u8"),
            (Some("pcm_s16le"), 24) => Some("pcm_s24le"),
            (Some("pcm_s16le"), 32) => Some("pcm_s32le"),
            (Some("pcm_f32le"), 64) => Some("pcm_f64le"),
            (other, _) => other,
        };
        if *codec == Some("aac") && private.is_empty() {
            *private = aac_config(codec_id, sampling, output, channels);
        }
    }
    let Some(details) = stream.audio_mut() else {
        return;
    };
    let rate = output as i64;
    if rate > 0 {
        details.sample_rate = u32::try_from(rate).ok();
    }
    if channels > 0 {
        details.channels = u32::try_from(channels).ok();
    }
}

/// The AudioSpecificConfig that FFmpeg makes for an AAC track without
/// `CodecPrivate`, from the profile in the CodecID and the sample rates.
fn aac_config(codec_id: &str, sampling: f64, output: f64, channels: u64) -> Vec<u8> {
    const RATES: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    let profile = ["MAIN", "LC", "SSR"]
        .iter()
        .position(|p| codec_id.contains(p))
        .unwrap_or(3) as u8
        + 1;
    let index = |rate: f64| {
        RATES
            .iter()
            .position(|&r| f64::from(r) == rate)
            .unwrap_or(RATES.len()) as u8
    };
    let sri = index(sampling);
    let mut config = vec![
        (profile << 3) | ((sri & 0x0E) >> 1),
        ((sri & 0x01) << 7) | ((channels as u8) << 3),
    ];
    if codec_id.contains("SBR") {
        let sri = index(output);
        config.extend_from_slice(&[0x56, 0xE5, 0x80 | (sri << 3)]);
    }
    config
}

/// The mime types of the attachments that FFmpeg shows as attached
/// pictures (`mkv_image_mime_tags`). FFmpeg compares the start of the mime
/// type.
const IMAGE_MIME_TYPES: [(&str, &str); 4] = [
    ("image/gif", "gif"),
    ("image/jpeg", "mjpeg"),
    ("image/png", "png"),
    ("image/tiff", "tiff"),
];
/// The codecs of the other attachments (`mkv_mime_tags`).
const MIME_TYPES: [(&str, &str); 4] = [
    ("application/x-truetype-font", "ttf"),
    ("application/x-font", "ttf"),
    ("application/vnd.ms-opentype", "otf"),
    ("binary", "bin_data"),
];

/// An AttachedFile element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AttachedFile {
    pub(super) uid: u64,
    pub(super) name: Option<String>,
    pub(super) mime_type: Option<String>,
    pub(super) description: Option<String>,
    /// The size of `FileData`.
    pub(super) size: u64,
    /// The first bytes of `FileData` (for the image size), or all of it
    /// with `attachment_data`.
    pub(super) head: Vec<u8>,
    /// All of `FileData`, with `attachment_data`.
    pub(super) data: Option<Vec<u8>>,
}

/// Makes the stream of an attachment and its metadata, or `None` for an
/// incomplete attachment, which FFmpeg skips.
pub(super) fn attachment_stream(file: &AttachedFile) -> Option<(StreamState, Dict)> {
    let (Some(name), Some(mime_type)) = (&file.name, &file.mime_type) else {
        return None;
    };
    if file.size == 0 {
        return None;
    }
    let image = IMAGE_MIME_TYPES
        .iter()
        .find(|(prefix, _)| mime_type.starts_with(prefix))
        .map(|(_, codec)| *codec);
    let mut state = StreamState::new(if image.is_some() {
        StreamKind::Video
    } else {
        StreamKind::Attachment
    });
    let mut tags = Dict::default();
    tags.set("filename", Some(name));
    tags.set("mimetype", Some(mime_type));
    tags.set("title", file.description.as_deref());
    let stream = &mut state.stream;
    stream.time_base = Some(Rational {
        numerator: 1,
        denominator: 90000,
    });
    stream.attachment = Some(Attachment {
        file_name: Some(name.clone()),
        mime_type: mime_type.clone(),
        description: file.description.clone(),
        size: file.size,
        data: file.data.clone(),
    });
    match image {
        Some(codec) => {
            stream.codec = Some(codec.to_owned());
            stream.disposition.attached_picture = true;
            if let Some(details) = stream.video_mut()
                && let Some((width, height)) = image_size(codec, &file.head)
            {
                details.width = Some(width);
                details.height = Some(height);
            }
            // FFmpeg falls back to 1/time base for the base rate.
            state.timing.demuxer_base_rate = Some(Rational {
                numerator: 90000,
                denominator: 1,
            });
        }
        None => {
            stream.codec = MIME_TYPES
                .iter()
                .find(|(prefix, _)| mime_type.starts_with(prefix))
                .map(|(_, codec)| (*codec).to_owned());
        }
    }
    Some((state, tags))
}

/// The size of a PNG, GIF, or JPEG image from its first bytes.
fn image_size(codec: &str, data: &[u8]) -> Option<(u32, u32)> {
    let be32 = |at: usize| {
        data.get(at..at + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let be16 = |at: usize| {
        data.get(at..at + 2)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
    };
    let size = match codec {
        "png" if data.get(12..16) == Some(b"IHDR") => (be32(16)?, be32(20)?),
        "gif" if data.starts_with(b"GIF") => {
            let b = data.get(6..10)?;
            (
                u32::from(u16::from_le_bytes([b[0], b[1]])),
                u32::from(u16::from_le_bytes([b[2], b[3]])),
            )
        }
        "mjpeg" => {
            // Walk the marker segments to the first start of frame.
            let mut at = 2;
            loop {
                if *data.get(at)? != 0xFF {
                    return None;
                }
                let marker = *data.get(at + 1)?;
                if marker == 0xFF {
                    at += 1;
                    continue;
                }
                let len = usize::from(be16(at + 2)?);
                if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                    break (u32::from(be16(at + 7)?), u32::from(be16(at + 5)?));
                }
                at = at.checked_add(2 + len)?;
            }
        }
        _ => return None,
    };
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// Base64 with padding, as `av_base64_encode`.
fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matroska::header::{ContentEncoding, Mastering};

    const CONTEXT: Context<'static> = Context {
        timestamp_scale: 1_000_000,
        muxing_app: None,
    };

    fn track(kind: u64, codec_id: &str) -> Track {
        Track {
            number: 1,
            uid: 1,
            kind,
            codec_id: Some(codec_id.to_owned()),
            ..Track::default()
        }
    }

    fn make(track: &Track) -> (StreamState, TrackInfo) {
        track_stream(track, &CONTEXT).unwrap().unwrap()
    }

    #[test]
    fn skips_tracks_as_ffmpeg() {
        assert!(
            track_stream(&track(3, "V_VP9"), &CONTEXT)
                .unwrap()
                .is_none()
        );
        assert!(
            track_stream(&track(1, "A_OPUS"), &CONTEXT)
                .unwrap()
                .is_none()
        );
        let mut no_codec = track(1, "V_VP9");
        no_codec.codec_id = None;
        assert!(track_stream(&no_codec, &CONTEXT).unwrap().is_none());
        let mut huge = track(1, "V_VP9");
        huge.timestamp_scale = 1e6;
        let context = Context {
            timestamp_scale: 1_000_000_000,
            muxing_app: None,
        };
        assert!(track_stream(&huge, &context).is_err());
    }

    #[test]
    fn makes_video_streams() {
        let mut video = track(1, "V_MPEG4/ISO/AVC");
        video.video.pixel_width = 720;
        video.video.pixel_height = 576;
        video.video.display_width = Some(1024);
        video.video.interlaced = 1;
        video.video.field_order = 9;
        video.video.alpha_mode = 1;
        video.video.stereo_mode = Some(3);
        video.video.colour = Some(Colour {
            matrix: 1,
            range: 2,
            transfer: 18,
            primaries: 9,
            max_cll: 1000,
            max_fall: 0,
            mastering: Mastering {
                primaries: [0.0; 8],
                max_luminance: 1000.0,
                min_luminance: Some(0.005),
            },
        });
        video.video.projection = Projection {
            kind: 0,
            yaw: 180.0,
            roll: 90.0,
            ..Projection::default()
        };
        video.default_duration = 40_000_000;
        video.flag_forced = true;
        video.name = Some("Main".into());
        let (state, info) = make(&video);
        let stream = &state.stream;
        assert_eq!(stream.codec.as_deref(), Some("h264"));
        assert_eq!(stream.title.as_deref(), Some("Main"));
        assert_eq!(stream.language.as_deref(), Some("eng"));
        assert!(stream.disposition.default && stream.disposition.forced);
        let v = stream.video().unwrap();
        // StereoMode top_bottom doubles the height: 576 × 1024 / (720 × 576 × 2).
        assert_eq!(v.sample_aspect_ratio, Rational::new(32, 45));
        assert_eq!(v.field_order, Some(FieldOrder::Tb));
        assert_eq!(v.interlaced, Some(true));
        assert_eq!(v.has_alpha, Some(true));
        assert_eq!(v.stereo3d.as_ref().unwrap().kind, "top and bottom");
        assert_eq!(v.color_space, Some("bt709"));
        assert_eq!(v.color_range, Some(ColorRange::Pc));
        assert_eq!(v.color_transfer, Some("arib-std-b67"));
        // MaxFALL 0: no content light level, as FFmpeg.
        assert_eq!(v.content_light_level, None);
        let md = v.mastering_display.unwrap();
        assert_eq!((md.red, md.max_luminance), ((0.0, 0.0), 1000.0));
        // Yaw 180 mirrors; the roll then turns clockwise.
        assert!(v.mirrored);
        assert_eq!(v.rotation, 90);
        assert_eq!(state.timing.demuxer_frame_rate, Rational::new(25, 1));
        assert_eq!(state.codec.framing, Framing::AnnexB);
        let names: Vec<_> = info
            .tags
            .clone()
            .into_tags()
            .iter()
            .map(|(k, _)| k.to_owned())
            .collect();
        assert_eq!(names, ["language", "title", "stereo_mode", "alpha_mode"]);

        let mut sphere = track(1, "V_VP9");
        sphere.codec_private = vec![1, 1, 2];
        sphere.video.projection = Projection {
            kind: 1,
            private: [
                [0u8; 4],
                [0, 0, 0, 1],
                [0, 0, 0, 2],
                [0, 0, 0, 3],
                [0, 0, 0, 4],
            ]
            .concat(),
            yaw: 10.5,
            ..Projection::default()
        };
        let (state, _) = make(&sphere);
        // FFmpeg drops the CodecPrivate of VP9.
        assert_eq!(state.codec.config, CodecConfig::None);
        let spherical = state.stream.video().unwrap().spherical.clone().unwrap();
        assert_eq!(spherical.projection, "tiled equirectangular");
        assert_eq!(spherical.bounds, Some([3, 1, 4, 2]));
        assert_eq!(spherical.yaw, 10.5);
    }

    #[test]
    fn makes_audio_streams() {
        let mut pcm = track(2, "A_PCM/INT/LIT");
        pcm.audio.bit_depth = 24;
        pcm.audio.channels = 6;
        pcm.audio.sampling_frequency = 48000.0;
        pcm.language = "und".into();
        pcm.language_bcp47 = Some("de-ch".into());
        pcm.flag_original = Some(false);
        let (state, _) = make(&pcm);
        assert_eq!(state.stream.codec.as_deref(), Some("pcm_s24le"));
        assert_eq!(state.stream.language, None);
        assert_eq!(state.stream.language_tag.as_deref(), Some("de-CH"));
        assert!(state.stream.disposition.dub);
        let audio = state.stream.audio().unwrap();
        assert_eq!((audio.sample_rate, audio.channels), (Some(48000), Some(6)));

        let mut aac = track(2, "A_AAC/MPEG4/LC/SBR");
        aac.audio.sampling_frequency = 24000.0;
        aac.audio.output_sampling_frequency = 48000.0;
        aac.audio.channels = 2;
        aac.codec_delay = 6_500_000;
        let (state, info) = make(&aac);
        assert_eq!(
            state.codec.config,
            CodecConfig::Aac(vec![0x13, 0x10, 0x56, 0xE5, 0x98])
        );
        assert_eq!(state.stream.audio().unwrap().sample_rate, Some(48000));
        // 6.5 ms in 1 ms units, rounded.
        assert_eq!(info.codec_delay, 7);

        let mut encrypted = track(2, "A_OPUS");
        encrypted.encodings.push(ContentEncoding {
            scope: 1,
            kind: 1,
            algo: 0,
            settings: Vec::new(),
            key_id: b"key".to_vec(),
        });
        let (state, info) = make(&encrypted);
        assert!(state.stream.encrypted);
        assert_eq!(info.encoding, FrameEncoding::Opaque);
        assert_eq!(info.tags.get("enc_key_id"), Some("a2V5"));
    }

    #[test]
    fn makes_subtitle_and_attachment_streams() {
        let (state, _) = make(&track(0x11, "D_WEBVTT/CAPTIONS"));
        assert_eq!(state.stream.kind(), StreamKind::Subtitle);
        assert!(state.stream.disposition.captions);
        let (state, _) = make(&track(0x21, "D_WEBVTT/METADATA"));
        assert_eq!(state.stream.kind(), StreamKind::Subtitle);
        assert!(state.stream.disposition.metadata);
        let (state, _) = make(&track(0x21, "D_OTHER"));
        assert_eq!(state.stream.kind(), StreamKind::Data);
        assert_eq!(state.stream.codec, None);

        let mut file = AttachedFile {
            uid: 9,
            name: Some("font.otf".into()),
            mime_type: Some("application/vnd.ms-opentype".into()),
            description: None,
            size: 10,
            head: Vec::new(),
            data: None,
        };
        let (state, tags) = attachment_stream(&file).unwrap();
        assert_eq!(state.stream.kind(), StreamKind::Attachment);
        assert_eq!(state.stream.codec.as_deref(), Some("otf"));
        assert_eq!(tags.len(), 2);
        file.mime_type = Some("text/plain".into());
        assert_eq!(attachment_stream(&file).unwrap().0.stream.codec, None);
        file.size = 0;
        assert!(attachment_stream(&file).is_none());
    }

    #[test]
    fn names_codecs() {
        assert_eq!(codec_name("V_MPEG4/ISO/AVC"), Some("h264"));
        assert_eq!(codec_name("A_AAC/MPEG4/LC/SBR"), Some("aac"));
        assert_eq!(codec_name("A_PCM/INT/LIT"), Some("pcm_s16le"));
        assert_eq!(codec_name("S_TEXT/UTF8"), Some("subrip"));
        assert_eq!(codec_name("A_EAC3"), Some("eac3"));
        assert_eq!(codec_name("V_MPEGI/ISO/VVC"), None);
    }

    #[test]
    fn reduces_like_ffmpeg() {
        assert_eq!(av_reduce(1_000_000, 1_000_000_000, INT_MAX), (1, 1000));
        assert_eq!(av_reduce(120 * 320, 160 * 240, INT_MAX), (1, 1));
        assert_eq!(av_reduce(-4, 6, INT_MAX), (-2, 3));
        // 1e9 / 33366667 needs an approximation with terms up to 30000.
        let (num, den) = av_reduce(1_000_000_000, 33_366_667, 30000);
        let (avg, _) = crate::timing::matroska_default_duration_rates(33_366_667);
        assert_eq!(Rational::new(num, den), avg);
    }

    #[test]
    fn makes_aac_configs() {
        assert_eq!(
            aac_config("A_AAC/MPEG4/LC", 48000.0, 48000.0, 2),
            [0x11, 0x90]
        );
        assert_eq!(
            aac_config("A_AAC/MPEG4/LC/SBR", 24000.0, 48000.0, 2),
            [0x13, 0x10, 0x56, 0xE5, 0x98]
        );
    }

    #[test]
    fn reads_image_sizes() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&[0, 0, 0, 64, 0, 0, 0, 48]);
        assert_eq!(image_size("png", &png), Some((64, 48)));
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00,
            0x30, 0x00, 0x40,
        ];
        assert_eq!(image_size("mjpeg", &jpeg), Some((64, 48)));
        assert_eq!(image_size("mjpeg", &jpeg[..10]), None);
        assert_eq!(image_size("gif", b"GIF89a\x40\x00\x30\x00"), Some((64, 48)));
    }

    #[test]
    fn encodes_base64() {
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(&[0xFF, 0xEE, 0xDD, 0xCC]), "/+7dzA==");
    }

    #[test]
    fn orders_fields() {
        assert_eq!(field_order(None, 9), Some(FieldOrder::Tb));
        assert_eq!(field_order(Some("Lavf57.40.100"), 9), Some(FieldOrder::Bt));
        assert_eq!(field_order(Some("Lavf57.60.100"), 14), Some(FieldOrder::Bt));
        assert_eq!(field_order(None, 2), None);
    }
}
