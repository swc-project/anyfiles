//! The result types and the options of the video info API.

use std::fmt;
use std::sync::Arc;

use crate::VideoFormat;
use crate::tags::Tags;

/// A rational number, for example a time base or a frame rate. The
/// constructors reduce the fraction and keep the denominator positive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rational {
    /// The numerator.
    pub numerator: i64,
    /// The denominator. Always positive.
    pub denominator: i64,
}

impl Rational {
    /// Makes a reduced rational number. Returns `None` when `denominator` is
    /// 0.
    pub fn new(numerator: i64, denominator: i64) -> Option<Self> {
        if denominator == 0 {
            return None;
        }
        let divisor = gcd(numerator.unsigned_abs(), denominator.unsigned_abs()).max(1);
        let sign = if denominator < 0 { -1 } else { 1 };
        // The quotients fit in i64: the divisor is at least 1, and only
        // i64::MIN / 1 overflows, which `checked_mul` catches.
        let numerator = (numerator / divisor as i64).checked_mul(sign)?;
        let denominator = (denominator / divisor as i64).checked_mul(sign)?;
        Some(Self {
            numerator,
            denominator,
        })
    }

    /// The value as a floating-point number.
    pub fn as_f64(self) -> f64 {
        self.numerator as f64 / self.denominator as f64
    }

    /// The inverse, or `None` when the numerator is 0.
    pub fn inverse(self) -> Option<Self> {
        Self::new(self.denominator, self.numerator)
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.numerator, self.denominator)
    }
}

/// The greatest common divisor of `a` and `b`.
pub(crate) fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// The kind of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StreamKind {
    /// Video, including attached pictures.
    Video,
    /// Audio.
    Audio,
    /// Subtitles.
    Subtitle,
    /// Data, for example a timecode or a metadata track.
    Data,
    /// An attached file, for example a font.
    Attachment,
}

impl StreamKind {
    /// The lowercase name of the kind, for example `"video"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Subtitle => "subtitle",
            Self::Data => "data",
            Self::Attachment => "attachment",
        }
    }
}

/// The flags of a stream, with the meaning of the FFmpeg disposition flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(clippy::struct_excessive_bools)]
pub struct Disposition {
    /// The stream is the default stream of its kind.
    pub default: bool,
    /// The stream is a dub.
    pub dub: bool,
    /// The stream is in the original language.
    pub original: bool,
    /// The stream is a commentary.
    pub comment: bool,
    /// The stream has lyrics.
    pub lyrics: bool,
    /// The stream is karaoke.
    pub karaoke: bool,
    /// The subtitles are forced.
    pub forced: bool,
    /// The stream is for the hearing impaired.
    pub hearing_impaired: bool,
    /// The stream is for the visually impaired.
    pub visual_impaired: bool,
    /// The audio has no dialogue.
    pub clean_effects: bool,
    /// The stream is a cover image: an MP4 `covr` image or a Matroska image
    /// attachment.
    pub attached_picture: bool,
    /// The stream has timed thumbnails.
    pub timed_thumbnails: bool,
    /// The subtitles are captions.
    pub captions: bool,
    /// The subtitles describe the audio.
    pub descriptions: bool,
    /// The stream has metadata.
    pub metadata: bool,
    /// The stream depends on another stream.
    pub dependent: bool,
    /// The video is a still image.
    pub still_image: bool,
    /// The audio is not part of the scene, for example a narration.
    pub non_diegetic: bool,
    /// The stream has several layers, for example MV-HEVC spatial video.
    pub multilayer: bool,
}

impl Disposition {
    /// The name of each flag, in the order of the fields, with its value.
    /// The names are the snake_case names of the fields.
    pub fn flags(&self) -> [(&'static str, bool); 19] {
        [
            ("default", self.default),
            ("dub", self.dub),
            ("original", self.original),
            ("comment", self.comment),
            ("lyrics", self.lyrics),
            ("karaoke", self.karaoke),
            ("forced", self.forced),
            ("hearing_impaired", self.hearing_impaired),
            ("visual_impaired", self.visual_impaired),
            ("clean_effects", self.clean_effects),
            ("attached_picture", self.attached_picture),
            ("timed_thumbnails", self.timed_thumbnails),
            ("captions", self.captions),
            ("descriptions", self.descriptions),
            ("metadata", self.metadata),
            ("dependent", self.dependent),
            ("still_image", self.still_image),
            ("non_diegetic", self.non_diegetic),
            ("multilayer", self.multilayer),
        ]
    }
}

/// A file attached to the container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    /// The file name.
    pub file_name: Option<String>,
    /// The MIME type.
    pub mime_type: String,
    /// The description.
    pub description: Option<String>,
    /// The size of the data in bytes.
    pub size: u64,
    /// The data, when `attachment_data` is set in the options.
    pub data: Option<Vec<u8>>,
}

/// The mastering display color volume (SMPTE ST 2086).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasteringDisplay {
    /// CIE 1931 xy chromaticity of the red primary.
    pub red: (f64, f64),
    /// CIE 1931 xy chromaticity of the green primary.
    pub green: (f64, f64),
    /// CIE 1931 xy chromaticity of the blue primary.
    pub blue: (f64, f64),
    /// CIE 1931 xy chromaticity of the white point.
    pub white_point: (f64, f64),
    /// The minimum luminance in cd/m².
    pub min_luminance: f64,
    /// The maximum luminance in cd/m².
    pub max_luminance: f64,
}

/// The content light level (CTA-861.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentLightLevel {
    /// MaxCLL in cd/m².
    pub max_cll: u32,
    /// MaxFALL in cd/m².
    pub max_fall: u32,
}

/// The Dolby Vision configuration record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct DolbyVisionConfig {
    /// The Dolby Vision profile.
    pub profile: u8,
    /// The Dolby Vision level.
    pub level: u8,
    /// The stream has a reference processing unit.
    pub rpu_present: bool,
    /// The stream has an enhancement layer.
    pub el_present: bool,
    /// The stream has a base layer.
    pub bl_present: bool,
    /// The compatibility of the base layer.
    pub bl_signal_compatibility_id: u8,
}

/// An HDR format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HdrFormat {
    /// HDR10: PQ with BT.2020 primaries and a mastering display.
    Hdr10,
    /// HDR10+ dynamic metadata (SMPTE ST 2094-40).
    Hdr10Plus,
    /// Hybrid log-gamma.
    Hlg,
    /// Dolby Vision.
    DolbyVision,
}

impl HdrFormat {
    /// The name of the format: `"hdr10"`, `"hdr10+"`, `"hlg"`, or
    /// `"dolby-vision"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hdr10 => "hdr10",
            Self::Hdr10Plus => "hdr10+",
            Self::Hlg => "hlg",
            Self::DolbyVision => "dolby-vision",
        }
    }
}

/// Stereo 3D, with the names that ffprobe prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stereo3d {
    /// The packing, for example `"side by side"` or `"2D"`.
    pub kind: &'static str,
    /// The right view comes first.
    pub inverted: bool,
    /// `"packed"`, `"left"`, `"right"`, or `"unspecified"`.
    pub view: &'static str,
    /// `"none"`, `"left"`, or `"right"`.
    pub primary_eye: &'static str,
    /// The camera baseline in micrometers (Apple spatial video).
    pub baseline: Option<u32>,
    /// The horizontal disparity adjustment.
    pub horizontal_disparity_adjustment: Option<Rational>,
    /// The horizontal field of view.
    pub horizontal_field_of_view: Option<Rational>,
}

/// Spherical (360°) video, with the names that ffprobe prints.
#[derive(Clone, Debug, PartialEq)]
pub struct Spherical {
    /// The projection, for example `"equirectangular"`.
    pub projection: &'static str,
    /// The yaw in degrees.
    pub yaw: f64,
    /// The pitch in degrees.
    pub pitch: f64,
    /// The roll in degrees.
    pub roll: f64,
    /// The tiled equirectangular bounds: left, top, right, bottom.
    pub bounds: Option<[u32; 4]>,
    /// The cubemap padding in pixels.
    pub padding: Option<u32>,
}

/// The chroma subsampling of a video stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChromaSubsampling {
    /// 4:2:0.
    Yuv420,
    /// 4:2:2.
    Yuv422,
    /// 4:4:4.
    Yuv444,
    /// 4:0:0 (monochrome).
    Yuv400,
}

impl ChromaSubsampling {
    /// The name, for example `"4:2:0"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Yuv420 => "4:2:0",
            Self::Yuv422 => "4:2:2",
            Self::Yuv444 => "4:4:4",
            Self::Yuv400 => "4:0:0",
        }
    }
}

/// The color range of a video stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorRange {
    /// Limited range (`"tv"`).
    Tv,
    /// Full range (`"pc"`).
    Pc,
}

impl ColorRange {
    /// The FFmpeg name: `"tv"` or `"pc"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tv => "tv",
            Self::Pc => "pc",
        }
    }
}

/// The tier of an HEVC, VVC, or AV1 stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tier {
    /// The main tier.
    Main,
    /// The high tier.
    High,
}

impl Tier {
    /// `"main"` or `"high"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::High => "high",
        }
    }
}

/// The field order of a video stream, with the FFmpeg names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldOrder {
    /// Progressive.
    Progressive,
    /// Top field first, coded and displayed.
    Tt,
    /// Bottom field first, coded and displayed.
    Bb,
    /// Top coded first, bottom displayed first.
    Tb,
    /// Bottom coded first, top displayed first.
    Bt,
}

impl FieldOrder {
    /// The FFmpeg name: `"progressive"`, `"tt"`, `"bb"`, `"tb"`, or `"bt"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Progressive => "progressive",
            Self::Tt => "tt",
            Self::Bb => "bb",
            Self::Tb => "tb",
            Self::Bt => "bt",
        }
    }
}

/// The fields of a video stream.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoDetails {
    /// The coded width after the cropping that the codec signals.
    pub width: Option<u32>,
    /// The coded height after the cropping that the codec signals.
    pub height: Option<u32>,
    /// The width that a player shows: `width` × the sample aspect ratio,
    /// then swapped with the height when `rotation` is 90 or 270.
    pub display_width: Option<u32>,
    /// The height that a player shows.
    pub display_height: Option<u32>,
    /// The sample aspect ratio.
    pub sample_aspect_ratio: Option<Rational>,
    /// The display aspect ratio.
    pub display_aspect_ratio: Option<Rational>,
    /// Degrees clockwise to turn the coded picture so that it is upright:
    /// 0, 90, 180, or 270.
    pub rotation: u16,
    /// The display matrix also mirrors the picture horizontally.
    pub mirrored: bool,
    /// The average frame rate (ffprobe `avg_frame_rate`).
    pub frame_rate: Option<Rational>,
    /// The base frame rate (ffprobe `r_frame_rate`).
    pub base_frame_rate: Option<Rational>,
    /// The frame rate of `av_guess_frame_rate`.
    pub guessed_frame_rate: Option<Rational>,
    /// CFR or VFR with the rules of MediaInfo.
    pub variable_frame_rate: Option<bool>,
    /// The bit depth of the luma samples.
    pub bit_depth: Option<u8>,
    /// The chroma subsampling.
    pub chroma_subsampling: Option<ChromaSubsampling>,
    /// The FFmpeg pixel format, for example `"yuv420p"`. Never a `yuvj`
    /// format.
    pub pixel_format: Option<String>,
    /// The FFmpeg name of the color primaries, for example `"bt709"`.
    pub color_primaries: Option<&'static str>,
    /// The FFmpeg name of the transfer characteristics, for example
    /// `"smpte2084"`.
    pub color_transfer: Option<&'static str>,
    /// The FFmpeg name of the matrix coefficients, for example `"bt709"`.
    pub color_space: Option<&'static str>,
    /// The color range.
    pub color_range: Option<ColorRange>,
    /// Every HDR format of the stream.
    pub hdr_formats: Vec<HdrFormat>,
    /// The mastering display color volume.
    pub mastering_display: Option<MasteringDisplay>,
    /// The content light level.
    pub content_light_level: Option<ContentLightLevel>,
    /// The Dolby Vision configuration.
    pub dolby_vision: Option<DolbyVisionConfig>,
    /// The tier of an HEVC, VVC, or AV1 stream.
    pub tier: Option<Tier>,
    /// The stream has B-frames.
    pub has_b_frames: Option<bool>,
    /// The video is interlaced.
    pub interlaced: Option<bool>,
    /// The field order.
    pub field_order: Option<FieldOrder>,
    /// The video has an alpha channel.
    pub has_alpha: Option<bool>,
    /// The video carries closed captions that FFmpeg exports as A/53 side
    /// data.
    pub closed_captions: Option<bool>,
    /// Stereo 3D.
    pub stereo3d: Option<Stereo3d>,
    /// Spherical video.
    pub spherical: Option<Spherical>,
}

/// The fields of an audio stream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioDetails {
    /// The sample rate in Hz.
    pub sample_rate: Option<u32>,
    /// The number of channels.
    pub channels: Option<u32>,
    /// The FFmpeg channel layout name, for example `"stereo"` or
    /// `"5.1(side)"`.
    pub channel_layout: Option<String>,
    /// The bits of each stored sample for PCM and lossless codecs. `None`
    /// for lossy codecs.
    pub bits_per_sample: Option<u32>,
}

/// The fields of a stream that depend on its kind.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamDetails {
    /// A video stream.
    Video(Box<VideoDetails>),
    /// An audio stream.
    Audio(AudioDetails),
    /// A subtitle stream.
    Subtitle,
    /// A data stream.
    Data,
    /// An attachment stream.
    Attachment,
}

/// A stream of the container.
#[derive(Clone, Debug, PartialEq)]
pub struct Stream {
    /// The index of the stream, equal to the FFmpeg stream index.
    pub index: u32,
    /// The MP4 track ID, the Matroska track number, the MPEG-TS PID, or the
    /// MPEG-PS stream ID.
    pub id: Option<u64>,
    /// The FFmpeg codec name, for example `"h264"`.
    pub codec: Option<String>,
    /// The FFmpeg long name of the codec.
    pub codec_long_name: Option<&'static str>,
    /// The sample-entry type, the FourCC, or the Matroska CodecID.
    pub codec_tag: Option<String>,
    /// The RFC 6381 codec string, for example `"avc1.64001f"`.
    pub codec_string: Option<String>,
    /// The profile with the FFmpeg name, for example `"High"`.
    pub profile: Option<String>,
    /// The level as text, for example `"4.1"`.
    pub level: Option<String>,
    /// The level as the integer of ffprobe `level`.
    pub level_idc: Option<i32>,
    /// The time base of the timestamps.
    pub time_base: Option<Rational>,
    /// The time of the first sample in seconds.
    pub start_time: Option<f64>,
    /// `start_time` in `time_base` units.
    pub start_pts: Option<i64>,
    /// The duration in seconds.
    pub duration: Option<f64>,
    /// `duration` in `time_base` units.
    pub duration_ts: Option<i64>,
    /// The average bitrate in bits per second.
    pub bitrate: Option<u64>,
    /// The number of frames (video) or packets (other kinds).
    pub frame_count: Option<u64>,
    /// The size of the stream data in bytes.
    pub size: Option<u64>,
    /// The ISO 639-2 language code as FFmpeg reports it.
    pub language: Option<String>,
    /// The language as a BCP 47 tag.
    pub language_tag: Option<String>,
    /// The Matroska track name or the MP4 user-data name.
    pub title: Option<String>,
    /// The flags of the stream.
    pub disposition: Disposition,
    /// The stream is encrypted.
    pub encrypted: bool,
    /// The attachment data, for an attached picture or an attachment
    /// stream.
    pub attachment: Option<Attachment>,
    /// The metadata of the stream: the FFmpeg metadata dictionary.
    pub tags: Tags,
    /// The fields that depend on the kind of the stream.
    pub details: StreamDetails,
}

impl Stream {
    /// Makes a stream of the kind `kind` with no fields set.
    pub fn new(kind: StreamKind) -> Self {
        Self {
            index: 0,
            id: None,
            codec: None,
            codec_long_name: None,
            codec_tag: None,
            codec_string: None,
            profile: None,
            level: None,
            level_idc: None,
            time_base: None,
            start_time: None,
            start_pts: None,
            duration: None,
            duration_ts: None,
            bitrate: None,
            frame_count: None,
            size: None,
            language: None,
            language_tag: None,
            title: None,
            disposition: Disposition::default(),
            encrypted: false,
            attachment: None,
            tags: Tags::default(),
            details: match kind {
                StreamKind::Video => StreamDetails::Video(Box::default()),
                StreamKind::Audio => StreamDetails::Audio(AudioDetails::default()),
                StreamKind::Subtitle => StreamDetails::Subtitle,
                StreamKind::Data => StreamDetails::Data,
                StreamKind::Attachment => StreamDetails::Attachment,
            },
        }
    }

    /// The kind of the stream.
    pub fn kind(&self) -> StreamKind {
        match self.details {
            StreamDetails::Video(_) => StreamKind::Video,
            StreamDetails::Audio(_) => StreamKind::Audio,
            StreamDetails::Subtitle => StreamKind::Subtitle,
            StreamDetails::Data => StreamKind::Data,
            StreamDetails::Attachment => StreamKind::Attachment,
        }
    }

    /// The video fields, for a video stream.
    pub fn video(&self) -> Option<&VideoDetails> {
        match &self.details {
            StreamDetails::Video(video) => Some(video),
            _ => None,
        }
    }

    /// The video fields of a video stream, to change them.
    pub fn video_mut(&mut self) -> Option<&mut VideoDetails> {
        match &mut self.details {
            StreamDetails::Video(video) => Some(video),
            _ => None,
        }
    }

    /// The audio fields, for an audio stream.
    pub fn audio(&self) -> Option<&AudioDetails> {
        match &self.details {
            StreamDetails::Audio(audio) => Some(audio),
            _ => None,
        }
    }

    /// The audio fields of an audio stream, to change them.
    pub fn audio_mut(&mut self) -> Option<&mut AudioDetails> {
        match &mut self.details {
            StreamDetails::Audio(audio) => Some(audio),
            _ => None,
        }
    }
}

/// A chapter.
#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    /// The chapter ID in the container: the Matroska ChapterUID, or the
    /// position for MP4.
    pub id: u64,
    /// The start in seconds.
    pub start: f64,
    /// The end in seconds.
    pub end: f64,
    /// The title.
    pub title: Option<String>,
    /// The metadata of the chapter.
    pub tags: Tags,
}

/// A geographic location.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Location {
    /// The latitude in degrees.
    pub latitude: f64,
    /// The longitude in degrees.
    pub longitude: f64,
    /// The altitude in meters.
    pub altitude: Option<f64>,
}

/// The fields of an MP4, M4A, MOV, or 3GP file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mp4Details {
    /// The major brand with its padding, for example `"qt  "`. `None` for a
    /// QuickTime file without `ftyp`.
    pub major_brand: Option<String>,
    /// The minor version of the major brand.
    pub minor_version: Option<u32>,
    /// The compatible brands.
    pub compatible_brands: Vec<String>,
    /// The `moov` box comes before the first `mdat` box.
    pub fast_start: bool,
    /// The `moov` box has an `mvex` box.
    pub fragmented: bool,
    /// The values that come from fragments cover every fragment. `true` for
    /// a file that is not fragmented.
    pub all_fragments_read: bool,
    /// The time scale of the `mvhd` box.
    pub timescale: u32,
}

/// The fields of a Matroska or WebM file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MatroskaDetails {
    /// The EBML `DocType`, for example `"webm"`.
    pub doc_type: String,
    /// The EBML `DocTypeVersion`.
    pub doc_type_version: u64,
    /// The `MuxingApp` element.
    pub muxing_app: Option<String>,
    /// The `WritingApp` element.
    pub writing_app: Option<String>,
}

/// The fields that depend on the container format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContainerDetails {
    /// MP4, M4A, MOV, and 3GP.
    Mp4(Mp4Details),
    /// Matroska and WebM.
    Matroska(MatroskaDetails),
    /// AVI, FLV, MPEG-TS, and MPEG-PS.
    Other,
}

/// The info of a video file.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoInfo {
    /// The container format.
    pub format: VideoFormat,
    /// The FFmpeg long name of the format.
    pub format_long_name: &'static str,
    /// The MIME type. For the MP4 family, `"audio/mp4"` when there is no
    /// video stream other than attached pictures.
    pub mime_type: &'static str,
    /// The `codecs` parameter: the `codec_string` of each stream that has
    /// one, joined with `,`.
    pub codecs: Option<String>,
    /// The size of the input in bytes.
    pub size: Option<u64>,
    /// The input ends before the end that the container declares.
    pub truncated: bool,
    /// The duration in seconds.
    pub duration: Option<f64>,
    /// The container stores the duration, or `scan` measured it.
    pub duration_exact: bool,
    /// The start time in seconds.
    pub start_time: Option<f64>,
    /// The overall bitrate in bits per second.
    pub bitrate: Option<u64>,
    /// Every stream, in FFmpeg stream order.
    pub streams: Vec<Stream>,
    /// The index in `streams` of the default video stream, or of the first
    /// video stream that is not an attached picture.
    pub video: Option<usize>,
    /// The index in `streams` of the default audio stream, or of the first
    /// audio stream.
    pub audio: Option<usize>,
    /// The metadata of the container: the FFmpeg metadata dictionary.
    pub tags: Tags,
    /// The creation time in milliseconds since the Unix epoch (UTC).
    pub creation_time: Option<i64>,
    /// The modification time in milliseconds since the Unix epoch (UTC).
    pub modification_time: Option<i64>,
    /// The location of the recording.
    pub location: Option<Location>,
    /// The start timecode, `HH:MM:SS:FF`, or `HH:MM:SS;FF` for drop frame.
    pub timecode: Option<String>,
    /// The chapters.
    pub chapters: Vec<Chapter>,
    /// The fields that depend on the container format.
    pub details: ContainerDetails,
}

impl VideoInfo {
    /// Makes an empty result for `format`.
    pub(crate) fn new(format: VideoFormat, details: ContainerDetails) -> Self {
        Self {
            format,
            format_long_name: crate::format_support(format).long_name,
            mime_type: format.mime_type(),
            codecs: None,
            size: None,
            truncated: false,
            duration: None,
            duration_exact: false,
            start_time: None,
            bitrate: None,
            streams: Vec::new(),
            video: None,
            audio: None,
            tags: Tags::default(),
            creation_time: None,
            modification_time: None,
            location: None,
            timecode: None,
            chapters: Vec::new(),
            details,
        }
    }

    /// The default video stream, or the first video stream that is not an
    /// attached picture.
    pub fn video_stream(&self) -> Option<&Stream> {
        self.video.and_then(|index| self.streams.get(index))
    }

    /// The default audio stream, or the first audio stream.
    pub fn audio_stream(&self) -> Option<&Stream> {
        self.audio.and_then(|index| self.streams.get(index))
    }
}

/// The default value of [`ReadVideoInfoOptions::max_header_bytes`]: 256 MiB.
pub const DEFAULT_MAX_HEADER_BYTES: u64 = 256 << 20;

/// The default value of [`ReadVideoInfoOptions::probe_size`]: 5,000,000
/// bytes, as ffprobe.
pub const DEFAULT_PROBE_SIZE: u64 = 5_000_000;

/// A function that returns `true` when the read must stop, for example
/// because of a timeout. The function is called between reads and after
/// each 64 KiB of parsed input.
pub type Interrupt = Arc<dyn Fn() -> bool + Send + Sync>;

/// The options of the read functions.
#[derive(Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct ReadVideoInfoOptions {
    /// Accept only these formats. `None` accepts every format.
    pub formats: Option<Vec<VideoFormat>>,
    /// Read the tags of the container, the streams, and the chapters.
    pub tags: bool,
    /// Read the chapters.
    pub chapters: bool,
    /// Read the data of attachments and attached pictures.
    pub attachment_data: bool,
    /// Read the first packets of each stream.
    pub first_packets: bool,
    /// The most input bytes that the first-packet step reads.
    pub probe_size: u64,
    /// Read the packet headers of the whole file.
    pub scan: bool,
    /// The maximum size of a header that the function reads into memory.
    pub max_header_bytes: u64,
    /// Stops the read when it returns `true`. The read then fails with an
    /// I/O error of the kind [`std::io::ErrorKind::TimedOut`].
    pub interrupt: Option<Interrupt>,
}

impl Default for ReadVideoInfoOptions {
    fn default() -> Self {
        Self {
            formats: None,
            tags: true,
            chapters: true,
            attachment_data: false,
            first_packets: true,
            probe_size: DEFAULT_PROBE_SIZE,
            scan: false,
            max_header_bytes: DEFAULT_MAX_HEADER_BYTES,
            interrupt: None,
        }
    }
}

impl fmt::Debug for ReadVideoInfoOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadVideoInfoOptions")
            .field("formats", &self.formats)
            .field("tags", &self.tags)
            .field("chapters", &self.chapters)
            .field("attachment_data", &self.attachment_data)
            .field("first_packets", &self.first_packets)
            .field("probe_size", &self.probe_size)
            .field("scan", &self.scan)
            .field("max_header_bytes", &self.max_header_bytes)
            .field("interrupt", &self.interrupt.is_some())
            .finish()
    }
}

/// What the read functions can do with a format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatSupport {
    /// The format.
    pub format: VideoFormat,
    /// The MIME type of the format.
    pub mime_type: &'static str,
    /// The FFmpeg long name of the format, for example `"QuickTime / MOV"`.
    pub long_name: &'static str,
    /// The read functions can read files of the format.
    pub read_info: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduces_rationals() {
        assert_eq!(
            Rational::new(60000, 2002),
            Some(Rational {
                numerator: 30000,
                denominator: 1001
            })
        );
        assert_eq!(Rational::new(3, -6).unwrap().to_string(), "-1/2");
        assert_eq!(Rational::new(0, 5).unwrap().to_string(), "0/1");
        assert_eq!(Rational::new(1, 0), None);
        assert_eq!(Rational::new(i64::MIN, -1), None);
        assert_eq!(
            Rational::new(25, 1).unwrap().inverse().unwrap().as_f64(),
            0.04
        );
    }

    #[test]
    fn makes_streams() {
        let stream = Stream::new(StreamKind::Audio);
        assert_eq!(stream.kind(), StreamKind::Audio);
        assert!(stream.audio().is_some());
        assert!(stream.video().is_none());
        assert_eq!(Disposition::default().flags().len(), 19);
    }
}
