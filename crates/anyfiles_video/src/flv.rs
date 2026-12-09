//! The FLV demuxer, after FFmpeg 7.0.2 `libavformat/flvdec.c`.
//!
//! FLV has no stream headers: FFmpeg creates a stream when the first tag of
//! the stream arrives. The demuxer walks the tags from the start:
//!
//! 1. Discovery: the `onMetaData` script tag, and the first tags of each
//!    stream, until every stream that the file header announces exists and
//!    has its sequence header (AVC, HEVC, AV1, VP9, AAC) and a first packet.
//! 2. The first-packet step ([`Probe`]) from the first tag again.
//! 3. The MediaInfo walk of up to [`timing::FLV_VFR_TIMESTAMPS`] video tag
//!    timestamps, when `onMetaData` has no frame rate.
//!
//! Each tag is "visited" once, in file order, whichever walk reaches it
//! first: the visit parses script tags and collects the video timestamps.
//! The duration comes from `onMetaData.duration`, else from the timestamp
//! of the last tag, which `PreviousTagSize` at the end of the file finds.

use std::io;

use crate::codec::{self, CodecConfig, Framing};
use crate::demux::{Demuxed, Probe, StreamState};
use crate::info::{
    ChromaSubsampling, ContainerDetails, ContentLightLevel, MasteringDisplay, Rational, StreamKind,
};
use crate::input::{self, Input};
use crate::tags::{Tags, decode_text};
use crate::timing::{self, PacketTime, ScanPts};
use crate::{ReadVideoInfoOptions, SourceKind, VideoError, VideoFormat, riff_tags};

/// The size of a tag header.
const TAG_HEADER: u64 = 11;

/// `FLV_HEADER_FLAG_HASVIDEO`.
const HAS_VIDEO: u8 = 1;

/// `FLV_HEADER_FLAG_HASAUDIO`.
const HAS_AUDIO: u8 = 4;

/// The tag types.
const TAG_AUDIO: u8 = 8;
const TAG_VIDEO: u8 = 9;
const TAG_SCRIPT: u8 = 18;

/// `FLV_FRAME_VIDEO_INFO_CMD`: a video info or command frame.
const FRAME_INFO_CMD: u8 = 5 << 4;

/// The Enhanced FLV packet types.
const PACKET_SEQUENCE_START: u8 = 0;
const PACKET_CODED_FRAMES: u8 = 1;
const PACKET_CODED_FRAMES_X: u8 = 3;
const PACKET_METADATA: u8 = 4;

/// `MAX_DEPTH` of the AMF parser.
const MAX_AMF_DEPTH: u32 = 16;

/// The buffer size of the AMF strings of FFmpeg: longer strings fail.
const MAX_AMF_STRING: usize = 1024;

/// The most streams of a file (§5 "Errors and limits").
const MAX_STREAMS: usize = 1024;

/// The most tags of the metadata dictionary.
const MAX_TAGS: usize = 1024;

/// The most bytes that a resync searches.
const MAX_RESYNC: u64 = 1 << 20;

/// The most tags that the MediaInfo walk reads after the other walks.
const MAX_WALK_TAGS: u32 = 1 << 16;

/// The most tags that the duration search steps back over (tags with
/// timestamp 0 at the end).
const MAX_END_STEPS: u32 = 64;

/// The `onMetaData` keys that FFmpeg does not put in the metadata.
const STREAM_INFO_KEYS: [&str; 13] = [
    "duration",
    "filesize",
    "width",
    "height",
    "videodatarate",
    "framerate",
    "videocodecid",
    "audiodatarate",
    "audiosamplerate",
    "audiosamplesize",
    "stereo",
    "audiocodecid",
    "datastream",
];

/// The header of a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TagHeader {
    /// The offset of the tag.
    pos: u64,
    /// The tag type, masked with 0x1F as FFmpeg.
    kind: u8,
    /// The size of the tag body.
    size: u32,
    /// The timestamp in milliseconds.
    timestamp: u32,
}

impl TagHeader {
    /// The offset of the body.
    fn body(&self) -> u64 {
        self.pos + TAG_HEADER
    }

    /// The offset of the next tag.
    fn next(&self) -> u64 {
        self.body() + u64::from(self.size) + 4
    }
}

/// What the first bytes of an audio or video tag say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MediaHead {
    /// The kind of the stream of the tag.
    kind: StreamKind,
    /// The codec of the tag.
    codec: CodecKey,
    /// The first byte of the tag body.
    flags: u8,
    /// The packet type: the AVC/AAC packet type byte, or the Enhanced FLV
    /// packet type. `None` for codecs without one.
    packet_type: Option<u8>,
    /// The composition time offset in milliseconds.
    cts: Option<i32>,
    /// The bytes before the packet data.
    header_len: u32,
    /// An Enhanced FLV video tag.
    enhanced: bool,
    /// The byte after the flags of a VP6 tag: the size adjustment.
    vp6_adjust: Option<u8>,
}

/// The codec of a tag, as `flv_same_audio_codec` and
/// `flv_same_video_codec` compare them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CodecKey {
    /// A known codec with its FFmpeg name. For audio, also the sample size
    /// of the tag (8 or 16), which FFmpeg compares.
    Known(&'static str, u8),
    /// A codec that FFmpeg does not know: the codec ID (the sound format,
    /// the video codec ID, or the Enhanced FLV FourCC).
    Unknown(u32),
}

impl CodecKey {
    /// The FFmpeg codec name, for a known codec.
    fn name(self) -> Option<&'static str> {
        match self {
            Self::Known(name, _) => Some(name),
            Self::Unknown(_) => None,
        }
    }
}

/// The audio codec of the sound format `format` with `bits` bits per
/// sample, as `flv_set_audio_codec`.
fn audio_codec(format: u8, bits: u8) -> CodecKey {
    let name = match format {
        0 | 3 if bits == 8 => "pcm_u8",
        0 | 3 => "pcm_s16le",
        1 => "adpcm_swf",
        2 => "mp3",
        4..=6 => "nellymoser",
        7 => "pcm_alaw",
        8 => "pcm_mulaw",
        10 => "aac",
        11 => "speex",
        _ => return CodecKey::Unknown(u32::from(format)),
    };
    CodecKey::Known(name, bits)
}

/// The video codec of a codec ID or an Enhanced FLV FourCC, as
/// `flv_set_video_codec`.
fn video_codec(id: u32) -> CodecKey {
    let name = match id {
        2 => "flv1",
        3 => "flashsv",
        4 => "vp6f",
        5 => "vp6a",
        6 => "flashsv2",
        7 => "h264",
        8 => "h263",
        9 => "mpeg4",
        0x6876_6331 => "hevc",
        0x6176_3031 => "av1",
        0x7670_3039 => "vp9",
        _ => return CodecKey::Unknown(id),
    };
    CodecKey::Known(name, 0)
}

/// Codecs with a packet type byte (`AVCPacketType`) and sequence headers.
fn has_packet_type(codec: &str) -> bool {
    matches!(codec, "aac" | "h264" | "mpeg4" | "hevc" | "av1" | "vp9")
}

/// Reads the first bytes of an audio or video tag body. Returns `None` for
/// a tag that is not a packet of a stream: an empty tag or a video info or
/// command frame.
fn media_head(kind: u8, size: u32, head: &[u8]) -> Option<MediaHead> {
    let &flags = head.first()?;
    if size == 0 {
        return None;
    }
    let mut pos = 1usize;
    let (stream_kind, codec, enhanced) = if kind == TAG_AUDIO {
        let bits = if flags & 2 != 0 { 16 } else { 8 };
        (StreamKind::Audio, audio_codec(flags >> 4, bits), false)
    } else {
        let enhanced = flags & 0x80 != 0;
        let id = if enhanced {
            let fourcc = head.get(1..5)?;
            pos += 4;
            u32::from_be_bytes(fourcc.try_into().ok()?)
        } else {
            u32::from(flags & 0x0F)
        };
        if flags & 0x70 == FRAME_INFO_CMD {
            return None;
        }
        (StreamKind::Video, video_codec(id), enhanced)
    };
    let mut packet_type = None;
    let mut cts = None;
    let mut vp6_adjust = None;
    if let Some(name) = codec.name() {
        if has_packet_type(name) {
            let packet = if enhanced {
                flags & 0x0F
            } else {
                let byte = *head.get(pos)?;
                pos += 1;
                byte
            };
            packet_type = Some(packet);
            if matches!(name, "h264" | "mpeg4") || (name == "hevc" && packet == PACKET_CODED_FRAMES)
            {
                let bytes = head.get(pos..pos + 3)?;
                let raw = u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]);
                // Sign extension of the 24-bit value.
                cts = Some(((raw << 8) as i32) >> 8);
                pos += 3;
            }
        } else if matches!(name, "vp6f" | "vp6a") {
            vp6_adjust = Some(*head.get(pos)?);
            pos += 1;
        }
    }
    Some(MediaHead {
        kind: stream_kind,
        codec,
        flags,
        packet_type,
        cts,
        header_len: u32::try_from(pos).unwrap_or(u32::MAX),
        enhanced,
        vp6_adjust,
    })
}

/// One stream of the file.
#[derive(Clone, Debug)]
struct FlvStream {
    /// The kind of the stream.
    kind: StreamKind,
    /// The codec of the stream.
    codec: CodecKey,
    /// The sample rate of an audio stream, which `flv_same_audio_codec`
    /// compares for A-law and µ-law.
    sample_rate: u32,
    /// The stream needs a sequence header that has not come yet.
    needs_config: bool,
    /// The PTS of the first packet.
    first_pts: Option<i64>,
}

/// The values of `onMetaData` that FFmpeg and MediaInfo use.
#[derive(Clone, Debug, Default)]
struct Metadata {
    /// `duration` in seconds.
    duration: Option<f64>,
    /// `filesize` in bytes.
    filesize: Option<f64>,
    /// `framerate`.
    framerate: Option<f64>,
    /// `videoframerate`, which MediaInfo reads when `framerate` is missing.
    videoframerate: Option<f64>,
    /// `videodatarate` × 1024.
    video_bitrate: Option<u64>,
    /// `audiodatarate` × 1024.
    audio_bitrate: Option<u64>,
    /// The encoder writes wrong `PreviousTagSize` values (`broken_sizes`).
    broken_sizes: bool,
}

/// The `colorInfo` of an Enhanced FLV metadata frame.
#[derive(Clone, Debug, Default)]
struct ColorInfo {
    /// `maxCLL`.
    max_cll: f64,
    /// `maxFall`.
    max_fall: f64,
    /// Red, green, blue, and white point x and y.
    primaries: [f64; 8],
    /// `maxLuminance`.
    max_luminance: f64,
    /// `minLuminance`.
    min_luminance: f64,
}

/// The state of the demuxer.
struct Flv {
    /// The offset of the first tag.
    first_tag: u64,
    /// The stream flags of the file header.
    header_flags: u8,
    /// The streams, in FFmpeg order.
    streams: Vec<FlvStream>,
    /// The stream states, in the same order.
    states: Vec<StreamState>,
    /// The values of `onMetaData`.
    meta: Metadata,
    /// The container tags.
    tags: Tags,
    /// A `colorInfo` that the next Enhanced FLV video packet takes.
    color: Option<ColorInfo>,
    /// The offset after the last visited tag.
    visited_end: u64,
    /// The timestamps of the visited video tags.
    video_timestamps: Vec<u32>,
    /// The input ends inside a tag.
    truncated: bool,
    /// For `scan` on a forward-only input: the tags that the walks have
    /// read. The input may no longer have the first tags when the scan
    /// starts.
    counted: Option<Counted>,
}

/// Reads the info of an FLV file.
pub(crate) fn demux(
    input: &mut Input<'_>,
    options: &ReadVideoInfoOptions,
) -> input::Result<Demuxed> {
    let header = input.peek(0, 9)?.to_vec();
    if header.len() < 9 || !header.starts_with(b"FLV") {
        return input::invalid(VideoFormat::Flv, "not an FLV file");
    }
    let offset = u64::from(u32::from_be_bytes([
        header[5], header[6], header[7], header[8],
    ]));
    let mut flv = Flv {
        first_tag: offset + 4,
        header_flags: header[4] & (HAS_VIDEO | HAS_AUDIO),
        streams: Vec::new(),
        states: Vec::new(),
        meta: Metadata::default(),
        tags: Tags::default(),
        color: None,
        visited_end: offset + 4,
        video_timestamps: Vec::new(),
        truncated: false,
        counted: (options.scan && input.kind() == SourceKind::Forward).then(Counted::default),
    };
    flv.discover(input, options)?;
    if options.first_packets {
        flv.probe(input, options)?;
    }
    let has_video = flv.streams.iter().any(|s| s.kind == StreamKind::Video);
    let metadata_rate = flv.meta.framerate.or(flv.meta.videoframerate);
    if options.first_packets && has_video && !metadata_rate.is_some_and(|r| r != 0.0) {
        flv.timestamp_walk(input)?;
    }
    let scanned = if options.scan {
        Some(flv.scan(input)?)
    } else {
        None
    };
    flv.finish(input, options, scanned)
}

impl Flv {
    /// Reads a tag header at `pos`. `None` at the end of the input.
    fn tag_header(&mut self, input: &mut Input<'_>, pos: u64) -> io::Result<Option<TagHeader>> {
        let data = input.peek(pos, TAG_HEADER as usize)?;
        if data.len() < TAG_HEADER as usize {
            if !data.is_empty() {
                self.truncated = true;
            }
            return Ok(None);
        }
        Ok(Some(TagHeader {
            pos,
            kind: data[0] & 0x1F,
            size: u32::from_be_bytes([0, data[1], data[2], data[3]]),
            timestamp: u32::from_be_bytes([data[7], data[4], data[5], data[6]]),
        }))
    }

    /// Returns the offset of the tag after `tag`: the next tag, or the tag
    /// that a resync finds when `PreviousTagSize` does not match, as
    /// `flv_read_packet`.
    fn next_tag(&mut self, input: &mut Input<'_>, tag: &TagHeader) -> io::Result<Option<u64>> {
        let next = self.find_next_tag(input, tag)?;
        if let Some(counted) = &mut self.counted
            && counted.last == Some(*tag)
        {
            counted.next = Some(next);
        }
        Ok(next)
    }

    /// Finds the offset of the tag after `tag`, for [`Self::next_tag`].
    fn find_next_tag(&mut self, input: &mut Input<'_>, tag: &TagHeader) -> io::Result<Option<u64>> {
        let at = tag.body() + u64::from(tag.size);
        let data = input.peek(at, 4)?;
        if data.len() < 4 {
            if input.size().is_some_and(|size| at > size) {
                self.truncated = true;
            }
            return Ok(None);
        }
        let last = u64::from(u32::from_be_bytes([data[0], data[1], data[2], data[3]]));
        let size = u64::from(tag.size);
        let at_end = input.size().is_some_and(|s| at + 4 >= s);
        let valid = last == size + 11
            || last == size + 10
            || at_end
            || (last == size && last != 0)
            || self.meta.broken_sizes;
        // FFmpeg also accepts the sum of the tag sizes, which some muxers
        // write. The demuxer walks the tags more than once, so it accepts
        // any value when a tag header follows.
        if valid || looks_like_tag(input.peek(tag.next(), TAG_HEADER as usize)?) {
            return Ok(Some(tag.next()));
        }
        resync(input, tag.pos + 1)
    }

    /// Visits a tag for the first time, in file order: parses a script tag
    /// and collects the timestamp of a video tag.
    fn visit(
        &mut self,
        input: &mut Input<'_>,
        tag: &TagHeader,
        options: &ReadVideoInfoOptions,
    ) -> input::Result<()> {
        if tag.pos < self.visited_end {
            return Ok(());
        }
        self.visited_end = tag.next();
        match tag.kind {
            TAG_VIDEO => {
                self.video_timestamps.push(tag.timestamp);
                if tag.size >= 6 {
                    let head = input.peek(tag.body(), 5)?.to_vec();
                    if let Some(&flags) = head.first()
                        && flags & 0x80 != 0
                        && flags & 0x70 == FRAME_INFO_CMD
                        && flags & 0x0F == PACKET_METADATA
                    {
                        let body = self.tag_body(input, tag, options)?;
                        self.read_color_info(body.get(5..).unwrap_or_default())?;
                    }
                }
            }
            TAG_SCRIPT if tag.size > 13 + 1 + 4 => {
                let body = self.tag_body(input, tag, options)?;
                self.read_script(&body, tag)?;
            }
            TAG_SCRIPT if tag.size > 0 => {
                self.find_or_create(StreamKind::Subtitle, CodecKey::Known("text", 0), 0)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Reads the body of a tag that is a header, at most
    /// `max_header_bytes`.
    fn tag_body(
        &mut self,
        input: &mut Input<'_>,
        tag: &TagHeader,
        options: &ReadVideoInfoOptions,
    ) -> input::Result<Vec<u8>> {
        if u64::from(tag.size) > options.max_header_bytes {
            return Err(
                VideoError::limit(VideoFormat::Flv, "an FLV script tag is too large").into(),
            );
        }
        let body = input.read(tag.body(), u64::from(tag.size))?;
        if body.len() < tag.size as usize {
            self.truncated = true;
        }
        Ok(body)
    }

    /// Reads a script tag, as `flv_read_metabody` and the script part of
    /// `flv_read_packet`.
    fn read_script(&mut self, body: &[u8], tag: &TagHeader) -> input::Result<()> {
        let mut amf = Amf::new(body);
        let name = match amf.u8() {
            Some(2) => amf.string(32),
            _ => None,
        };
        let Some(name) = name else {
            // An unknown type: an opaque data stream.
            self.find_or_create(StreamKind::Data, CodecKey::Unknown(0), 0)?;
            return Ok(());
        };
        match name.as_slice() {
            b"onTextData" | b"onCaption" => {
                self.find_or_create(StreamKind::Subtitle, CodecKey::Known("text", 0), 0)?;
            }
            b"onCaptionInfo" => {
                self.find_or_create(StreamKind::Subtitle, CodecKey::Known("text", 0), 0)?;
            }
            b"onMetaData" | b"onCuePoint" | b"|RtmpSampleAccess" => {
                let mut values = Vec::new();
                let parsed = amf.value(Some(&name), 0, &mut values).is_some();
                self.apply_metadata(&values)?;
                if parsed && tag.timestamp != 0 {
                    self.find_or_create(StreamKind::Subtitle, CodecKey::Known("text", 0), 0)?;
                }
            }
            _ => {
                self.find_or_create(StreamKind::Data, CodecKey::Unknown(0), 0)?;
            }
        }
        Ok(())
    }

    /// Applies the values of an `onMetaData` object, as the end of
    /// `amf_parse_object`.
    fn apply_metadata(&mut self, values: &[AmfEntry]) -> input::Result<()> {
        for entry in values {
            let key = entry.key.as_str();
            if entry.depth == 1 {
                if let AmfValue::Number(number) = entry.value {
                    match key {
                        "duration" => self.meta.duration = Some(number),
                        "filesize" => self.meta.filesize = Some(number),
                        "videodatarate" => self.meta.video_bitrate = datarate(number),
                        "audiodatarate" => self.meta.audio_bitrate = datarate(number),
                        "framerate" => {
                            self.meta.framerate = Some(number);
                            for (stream, state) in self.streams.iter().zip(&mut self.states) {
                                if stream.kind == StreamKind::Video {
                                    state.timing.demuxer_frame_rate =
                                        timing::flv_frame_rate(number);
                                }
                            }
                        }
                        "videoframerate" => self.meta.videoframerate = Some(number),
                        _ => {}
                    }
                }
                if let AmfValue::String(text) = &entry.value {
                    let text = c_text(text);
                    if key == "encoder"
                        && let Some(version) = text.strip_prefix("Open Broadcaster Software v0.")
                    {
                        let digits: String =
                            version.chars().take_while(char::is_ascii_digit).collect();
                        if digits.parse::<u32>().is_ok_and(|v| (1..=655).contains(&v)) {
                            self.meta.broken_sizes = true;
                        }
                    }
                    if key == "metadatacreator"
                        && (text == "MEGA" || text.starts_with("FlixEngine"))
                    {
                        self.meta.broken_sizes = true;
                    }
                }
            }
            if STREAM_INFO_KEYS.contains(&key) {
                continue;
            }
            let value = match &entry.value {
                AmfValue::Bool(true) => "true".to_owned(),
                AmfValue::Bool(false) => "false".to_owned(),
                AmfValue::Number(number) => format_number(*number),
                AmfValue::String(text) => c_text(text),
                AmfValue::Date(ms) => match format_date(*ms) {
                    Some(date) => date,
                    None => continue,
                },
                AmfValue::Other => continue,
            };
            if self.tags.get(key).is_none() && self.tags.len() >= MAX_TAGS {
                return Err(
                    VideoError::limit(VideoFormat::Flv, "too many FLV metadata tags").into(),
                );
            }
            self.tags.set(key, value);
        }
        Ok(())
    }

    /// Reads the `colorInfo` object of an Enhanced FLV metadata frame, as
    /// `flv_parse_video_color_info`.
    fn read_color_info(&mut self, body: &[u8]) -> input::Result<()> {
        let mut amf = Amf::new(body);
        if amf.u8() != Some(2) || amf.string(32).as_deref() != Some(b"colorInfo") {
            return Ok(());
        }
        let mut values = Vec::new();
        amf.value(Some(b"colorInfo"), 0, &mut values);
        let mut color = ColorInfo::default();
        for entry in &values {
            let number = match entry.value {
                AmfValue::Number(n) => n,
                AmfValue::Bool(b) => f64::from(u8::from(b)),
                _ => continue,
            };
            match entry.key.as_str() {
                "maxCLL" => color.max_cll = number,
                "maxFall" => color.max_fall = number,
                "redX" => color.primaries[0] = number,
                "redY" => color.primaries[1] = number,
                "greenX" => color.primaries[2] = number,
                "greenY" => color.primaries[3] = number,
                "blueX" => color.primaries[4] = number,
                "blueY" => color.primaries[5] = number,
                "whitePointX" => color.primaries[6] = number,
                "whitePointY" => color.primaries[7] = number,
                "maxLuminance" => color.max_luminance = number,
                "minLuminance" => color.min_luminance = number,
                _ => {}
            }
        }
        self.color = Some(color);
        self.apply_metadata(&values)
    }

    /// Finds the stream of a tag, or creates it, as the stream search of
    /// `flv_read_packet` and `create_stream`. Returns its index.
    fn find_or_create(
        &mut self,
        kind: StreamKind,
        codec: CodecKey,
        flags: u8,
    ) -> input::Result<usize> {
        let sample_rate = audio_sample_rate(flags, codec);
        if let Some(index) = self.streams.iter().position(|s| {
            s.kind == kind
                && match kind {
                    StreamKind::Audio => {
                        s.codec == codec
                            && (!matches!(codec.name(), Some("pcm_alaw" | "pcm_mulaw"))
                                || s.sample_rate == 8000)
                    }
                    StreamKind::Video => s.codec == codec,
                    _ => true,
                }
        }) {
            return Ok(index);
        }
        if self.streams.len() >= MAX_STREAMS {
            return Err(VideoError::limit(VideoFormat::Flv, "too many FLV streams").into());
        }
        let mut state = StreamState::new(kind);
        let stream = &mut state.stream;
        stream.time_base = Rational::new(1, 1000);
        stream.codec = codec.name().map(str::to_owned);
        match codec {
            CodecKey::Unknown(id) if kind == StreamKind::Video => {
                stream.codec_tag = Some(riff_tags::fourcc_string(id.to_le_bytes()));
            }
            CodecKey::Unknown(id) if kind == StreamKind::Audio => {
                stream.codec_tag = Some(riff_tags::fourcc_string(id.to_le_bytes()));
            }
            _ => {}
        }
        match kind {
            StreamKind::Audio => {
                stream.bitrate = self.meta.audio_bitrate;
                let channels = if flags & 1 != 0 { 2 } else { 1 };
                if let Some(audio) = stream.audio_mut() {
                    audio.sample_rate = Some(sample_rate);
                    audio.channels = Some(channels);
                    audio.channel_layout =
                        Some(if channels == 2 { "stereo" } else { "mono" }.to_owned());
                }
            }
            StreamKind::Video => {
                stream.bitrate = self.meta.video_bitrate;
                state.timing.demuxer_frame_rate =
                    self.meta.framerate.and_then(timing::flv_frame_rate);
                if let Some(video) = stream.video_mut()
                    && let Some(name) = codec.name()
                {
                    match name {
                        "flv1" | "h263" | "vp6f" => {
                            video.bit_depth = Some(8);
                            video.chroma_subsampling = Some(ChromaSubsampling::Yuv420);
                        }
                        "vp6a" => {
                            video.bit_depth = Some(8);
                            video.chroma_subsampling = Some(ChromaSubsampling::Yuv420);
                            video.has_alpha = Some(true);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        let needs_config = codec.name().is_some_and(has_packet_type);
        if !needs_config {
            codec::apply_config(&mut state.stream, &mut state.codec);
        }
        self.streams.push(FlvStream {
            kind,
            codec,
            sample_rate,
            needs_config,
            first_pts: None,
        });
        self.states.push(state);
        Ok(self.streams.len() - 1)
    }

    /// Reads the first bytes of a media tag and finds its stream.
    fn media(
        &mut self,
        input: &mut Input<'_>,
        tag: &TagHeader,
    ) -> input::Result<Option<(MediaHead, usize)>> {
        let head = input.peek(tag.body(), 9.min(tag.size as usize))?.to_vec();
        let Some(head) = media_head(tag.kind, tag.size, &head) else {
            return Ok(None);
        };
        if head.header_len > tag.size {
            return Ok(None);
        }
        let index = self.find_or_create(head.kind, head.codec, head.flags)?;
        Ok(Some((head, index)))
    }

    /// Applies a sequence header to stream `index`, as the extra data of
    /// FFmpeg. Only the first sequence header counts.
    fn apply_sequence_header(&mut self, index: usize, data: &[u8]) {
        let (Some(stream), Some(state)) = (self.streams.get_mut(index), self.states.get_mut(index))
        else {
            return;
        };
        if !stream.needs_config {
            return;
        }
        stream.needs_config = false;
        let codec = stream.codec.name().unwrap_or("");
        let (config, framing) = match codec {
            "h264" => (
                CodecConfig::Avc(data.to_vec()),
                Framing::LengthPrefixed(data.get(4).map_or(4, |b| (b & 3) + 1)),
            ),
            "hevc" => (
                CodecConfig::Hevc(data.to_vec()),
                Framing::LengthPrefixed(data.get(21).map_or(4, |b| (b & 3) + 1)),
            ),
            "av1" => (CodecConfig::Av1(data.to_vec()), Framing::Raw),
            "vp9" => (
                CodecConfig::Vp(data.get(4..).unwrap_or_default().to_vec()),
                Framing::Raw,
            ),
            "aac" => (CodecConfig::Aac(data.to_vec()), Framing::Raw),
            "mpeg4" => (CodecConfig::Mpeg4Visual(data.to_vec()), Framing::Raw),
            _ => (CodecConfig::None, Framing::Raw),
        };
        state.codec.config = config;
        state.codec.framing = framing;
        codec::apply_config(&mut state.stream, &mut state.codec);
    }

    /// Marks that stream `index` has a coded packet with `pts`: a stream
    /// without a sequence header so far gets none (FFmpeg opens the decoder
    /// without extra data).
    fn note_packet(&mut self, index: usize, pts: Option<i64>) {
        let Some(stream) = self.streams.get_mut(index) else {
            return;
        };
        if stream.needs_config {
            stream.needs_config = false;
            if let Some(state) = self.states.get_mut(index) {
                if matches!(stream.codec.name(), Some("h264" | "hevc")) {
                    state.codec.framing = Framing::LengthPrefixed(4);
                }
                codec::apply_config(&mut state.stream, &mut state.codec);
            }
        }
        if stream.first_pts.is_none() {
            stream.first_pts = pts;
        }
    }

    /// Returns `true` when discovery has every stream that the file header
    /// announces, each with its sequence header and a first packet.
    fn discovered(&self) -> bool {
        let has = |kind| self.streams.iter().any(|s| s.kind == kind);
        let wanted_video = self.header_flags & HAS_VIDEO != 0;
        let wanted_audio = self.header_flags & HAS_AUDIO != 0;
        let present = if self.header_flags == 0 {
            has(StreamKind::Video) || has(StreamKind::Audio)
        } else {
            (!wanted_video || has(StreamKind::Video)) && (!wanted_audio || has(StreamKind::Audio))
        };
        present
            && self
                .streams
                .iter()
                .filter(|s| matches!(s.kind, StreamKind::Video | StreamKind::Audio))
                .all(|s| !s.needs_config && s.first_pts.is_some())
    }

    /// The packet timing of a media tag.
    fn packet_time(tag: &TagHeader, head: &MediaHead) -> PacketTime {
        let dts = i64::from(tag.timestamp);
        let (dts, pts) = match head.cts {
            Some(cts) => {
                let pts = dts.saturating_add(i64::from(cts));
                if cts >= 0 && (dts - pts).abs() > 1000 * 60 * 15 {
                    (None, None)
                } else {
                    (Some(dts), Some(pts))
                }
            }
            None => (Some(dts), Some(dts)),
        };
        PacketTime {
            dts,
            pts,
            ..PacketTime::default()
        }
    }

    /// Returns `true` when a media tag is a sequence header, and `false`
    /// for a packet. `None` when the tag is neither.
    fn is_sequence_header(head: &MediaHead) -> Option<bool> {
        match head.packet_type {
            Some(PACKET_SEQUENCE_START) => Some(true),
            Some(PACKET_CODED_FRAMES | PACKET_CODED_FRAMES_X) => Some(false),
            Some(_) if head.enhanced => None,
            _ => Some(false),
        }
    }

    /// Walk 1: discovery.
    fn discover(
        &mut self,
        input: &mut Input<'_>,
        options: &ReadVideoInfoOptions,
    ) -> input::Result<()> {
        let mut pos = self.first_tag;
        let mut budget = options.probe_size.max(1);
        while let Some(tag) = self.tag_header(input, pos)? {
            input.tick(TAG_HEADER + u64::from(tag.size))?;
            self.visit(input, &tag, options)?;
            if matches!(tag.kind, TAG_AUDIO | TAG_VIDEO)
                && let Some((head, index)) = self.media(input, &tag)?
            {
                match Self::is_sequence_header(&head) {
                    Some(true) => {
                        if self.streams[index].needs_config {
                            let len = tag.size - head.header_len;
                            let data = input
                                .read(tag.body() + u64::from(head.header_len), u64::from(len))?;
                            self.apply_sequence_header(index, &data);
                        }
                    }
                    Some(false) if tag.size > head.header_len => {
                        let time = Self::packet_time(&tag, &head);
                        self.note_packet(index, time.pts);
                        if head.enhanced
                            && let Some(color) = self.color.take()
                        {
                            apply_color(&mut self.states[index], &color);
                        }
                    }
                    _ => {}
                }
            }
            self.count_walked(input, &tag)?;
            budget = budget.saturating_sub(tag.next() - tag.pos);
            if self.discovered() || budget == 0 {
                break;
            }
            match self.next_tag(input, &tag)? {
                Some(next) => pos = next,
                None => break,
            }
        }
        for index in 0..self.streams.len() {
            if self.streams[index].needs_config {
                self.streams[index].needs_config = false;
                let state = &mut self.states[index];
                codec::apply_config(&mut state.stream, &mut state.codec);
            }
        }
        Ok(())
    }

    /// Walk 2: the first-packet step from the first tag.
    fn probe(
        &mut self,
        input: &mut Input<'_>,
        options: &ReadVideoInfoOptions,
    ) -> input::Result<()> {
        if !input.can_read(self.first_tag) {
            return Ok(());
        }
        let mut probe = Probe::new(VideoFormat::Flv, options, &self.states);
        let mut pos = self.first_tag;
        while !probe.done() {
            let Some(tag) = self.tag_header(input, pos)? else {
                break;
            };
            input.tick(TAG_HEADER + u64::from(tag.size))?;
            self.visit(input, &tag, options)?;
            probe.count(tag.next() - tag.pos);
            if matches!(tag.kind, TAG_AUDIO | TAG_VIDEO)
                && let Some((head, index)) = self.media(input, &tag)?
                && Self::is_sequence_header(&head) == Some(false)
                && tag.size > head.header_len
            {
                let time = Self::packet_time(&tag, &head);
                self.note_packet(index, time.pts);
                if head.enhanced
                    && let Some(color) = self.color.take()
                {
                    apply_color(&mut self.states[index], &color);
                }
                if probe.wants(index) {
                    let len = tag.size - head.header_len;
                    let data =
                        input.read(tag.body() + u64::from(head.header_len), u64::from(len))?;
                    if data.len() < len as usize {
                        self.truncated = true;
                    }
                    self.read_picture_size(index, &head, &data);
                    probe.feed(&mut self.states, index, &data, time);
                }
            }
            self.count_walked(input, &tag)?;
            match self.next_tag(input, &tag)? {
                Some(next) => pos = next,
                None => break,
            }
        }
        Ok(())
    }

    /// Sets the picture size of the codecs that have no codec parser:
    /// Sorenson H.263, H.263, VP6, and Screen Video, from the first
    /// packet, as their FFmpeg decoders do.
    fn read_picture_size(&mut self, index: usize, head: &MediaHead, data: &[u8]) {
        let (Some(stream), Some(state)) = (self.streams.get_mut(index), self.states.get_mut(index))
        else {
            return;
        };
        let Some(video) = state.stream.video_mut() else {
            return;
        };
        if video.width.is_some() {
            return;
        }
        let size = match stream.codec.name() {
            Some("flv1") => flv1_size(data),
            Some("h263") => h263_size(data),
            Some(name @ ("vp6f" | "vp6a")) => {
                let frame = if name == "vp6a" {
                    data.get(3..).unwrap_or_default()
                } else {
                    data
                };
                vp6_size(frame).map(|(w, h)| {
                    let adjust = head.vp6_adjust.unwrap_or(0);
                    (
                        w.saturating_sub(u32::from(adjust >> 4)),
                        h.saturating_sub(u32::from(adjust & 0x0F)),
                    )
                })
            }
            Some("flashsv" | "flashsv2") => {
                let w = data
                    .get(..2)
                    .map(|b| u32::from(u16::from_be_bytes([b[0], b[1]]) & 0x0FFF));
                let h = data
                    .get(2..4)
                    .map(|b| u32::from(u16::from_be_bytes([b[0], b[1]]) & 0x0FFF));
                w.zip(h)
            }
            _ => None,
        };
        if let Some((width, height)) = size.filter(|&(w, h)| w > 0 && h > 0) {
            video.width = Some(width);
            video.height = Some(height);
        }
    }

    /// Walk 3: the MediaInfo walk of the video tag timestamps, after the
    /// tags that the other walks visited.
    fn timestamp_walk(&mut self, input: &mut Input<'_>) -> input::Result<()> {
        if timing::flv_vfr_walk_done(&self.video_timestamps) {
            return Ok(());
        }
        let mut pos = self.visited_end;
        if !input.can_read(pos) {
            return Ok(());
        }
        let mut steps = 0;
        while let Some(tag) = self.tag_header(input, pos)? {
            input.tick(TAG_HEADER)?;
            self.count_walked(input, &tag)?;
            if tag.kind == TAG_VIDEO {
                self.video_timestamps.push(tag.timestamp);
                if timing::flv_vfr_walk_done(&self.video_timestamps) {
                    break;
                }
            }
            self.visited_end = tag.next();
            steps += 1;
            if steps > MAX_WALK_TAGS {
                break;
            }
            match self.next_tag(input, &tag)? {
                Some(next) => pos = next,
                None => break,
            }
        }
        Ok(())
    }

    /// Counts a tag that a walk before `scan` reads, once, for `scan` on a
    /// forward-only input. The last tag is counted when a walk reads the
    /// tag after it, or in `scan`: the input size, which tells whether its
    /// data ends after the input, may not be known before.
    fn count_walked(&mut self, input: &mut Input<'_>, tag: &TagHeader) -> io::Result<()> {
        let Some(counted) = &mut self.counted else {
            return Ok(());
        };
        // A walk reads the tags in file order, and a resync goes forward.
        if counted.last.is_some_and(|last| tag.pos <= last.pos) {
            return Ok(());
        }
        // Keep the start of the body now: the walk may skip its block on a
        // forward-only input.
        let prefix = media_prefix(input, tag)?;
        counted.next = None;
        let last_prefix = std::mem::replace(&mut counted.prefix, prefix);
        if let Some(last) = counted.last.replace(*tag) {
            counted.scanned.count(
                &last,
                &last_prefix,
                input.size(),
                &self.streams,
                &mut self.truncated,
            );
        }
        Ok(())
    }

    /// Reads the tag headers of the whole file, for `scan`, after the tags
    /// that the walks have read.
    fn scan(&mut self, input: &mut Input<'_>) -> input::Result<Scanned> {
        let Counted {
            mut scanned,
            last,
            prefix,
            next,
        } = self.counted.take().unwrap_or_default();
        // The tag after the last walked tag, with the check of its
        // `PreviousTagSize`, unless the walk that read it has done it.
        let start = match (last, next) {
            (None, _) => Some(self.first_tag),
            (Some(_), Some(next)) => next,
            (Some(last), None) => self.next_tag(input, &last)?,
        };
        let known = self.streams.clone();
        if let Some(last) = last {
            scanned.count(&last, &prefix, input.size(), &known, &mut self.truncated);
        }
        if let Some(mut pos) = start
            && input.can_read(pos)
        {
            while let Some(tag) = self.tag_header(input, pos)? {
                input.tick(TAG_HEADER)?;
                // Read the start of the body before the next tag: on a
                // forward-only input, reading up to the next tag can skip
                // its block. Reading up to it can also make the input size
                // known, so the tag is counted after.
                let prefix = media_prefix(input, &tag)?;
                let next = self.next_tag(input, &tag)?;
                scanned.count(&tag, &prefix, input.size(), &known, &mut self.truncated);
                match next {
                    Some(next) => pos = next,
                    None => break,
                }
            }
        }
        scanned.resize(known.len());
        Ok(scanned)
    }

    /// Finds the timestamp of the last tag from `PreviousTagSize` at the
    /// end of the file, as `flv_read_packet` does for a seekable input.
    fn last_timestamp(&mut self, input: &mut Input<'_>) -> io::Result<Option<u32>> {
        let mut fsize = match input.size() {
            Some(size) => size,
            None => input.find_size()?,
        };
        for _ in 0..MAX_END_STEPS {
            if fsize < 4 || !input.can_read(fsize - 4) {
                return Ok(None);
            }
            let data = input.peek(fsize - 4, 4)?;
            let Ok(bytes) = <[u8; 4]>::try_from(data) else {
                return Ok(None);
            };
            let size = u64::from(u32::from_be_bytes(bytes));
            // The tag starts `size` bytes before the four bytes of
            // `PreviousTagSize`.
            let Some(start) = fsize.checked_sub(4 + size) else {
                return Ok(None);
            };
            if size == 0 || !input.can_read(start) {
                return Ok(None);
            }
            let head = input.peek(start, 8)?;
            if head.len() < 8 {
                return Ok(None);
            }
            let data_size = u64::from(u32::from_be_bytes([0, head[1], head[2], head[3]]));
            if size != data_size + 11 {
                return Ok(None);
            }
            let timestamp = u32::from_be_bytes([head[7], head[4], head[5], head[6]]);
            if timestamp != 0 {
                return Ok(Some(timestamp));
            }
            if fsize < 8 || fsize - 8 < size {
                return Ok(None);
            }
            fsize -= size + 4;
        }
        Ok(None)
    }

    /// Fills the result.
    fn finish(
        mut self,
        input: &mut Input<'_>,
        options: &ReadVideoInfoOptions,
        scanned: Option<Scanned>,
    ) -> input::Result<Demuxed> {
        let metadata_rate = self.meta.framerate.or(self.meta.videoframerate);
        for (stream, state) in self.streams.iter().zip(&mut self.states) {
            if let Some(pts) = stream.first_pts {
                state.stream.start_pts = Some(pts);
            }
            if stream.kind == StreamKind::Video {
                state.timing.demuxer_frame_rate = state
                    .timing
                    .demuxer_frame_rate
                    .or_else(|| self.meta.framerate.and_then(timing::flv_frame_rate));
                if options.first_packets || metadata_rate.is_some_and(|r| r != 0.0) {
                    state.timing.container_vfr =
                        timing::flv_vfr(metadata_rate, &self.video_timestamps);
                } else {
                    // Without the timestamp walk the value is null (§5
                    // First packets), also for an H.264 stream without
                    // `fixed_frame_rate_flag`, whose codec fallback the
                    // timing rules would use.
                    state.codec.fixed_frame_rate = None;
                }
            }
        }
        let mut demuxed = Demuxed::new(VideoFormat::Flv, ContainerDetails::Other);
        let info = &mut demuxed.info;
        let metadata_duration = self
            .meta
            .duration
            .filter(|d| d.is_finite() && *d > 0.0 && *d < 1e12)
            .map(|d| (d * 1e6) as i64);
        if let Some(scanned) = &scanned {
            for (index, state) in self.states.iter_mut().enumerate() {
                state.stream.frame_count = Some(scanned.packets[index]);
                state.stream.size = Some(scanned.bytes[index]);
                if state.stream.kind() == StreamKind::Video {
                    let mut pts = scanned.pts[index].clone();
                    state.timing.scan_pts = ScanPts::from_pts(&mut pts);
                }
            }
            info.duration = scanned.last_timestamp.map(|t| f64::from(t) / 1000.0);
            info.duration_exact = info.duration.is_some();
        } else if let Some(us) = metadata_duration {
            info.duration = Some(us as f64 / 1e6);
            info.duration_exact = true;
        } else if let Some(timestamp) = self.last_timestamp(input)? {
            info.duration = Some(f64::from(timestamp) / 1000.0);
        } else if input.size().is_some_and(|s| s > self.first_tag) {
            // The end of the file is not the end of a tag.
            self.truncated = true;
        }
        info.size = input.size();
        if let (Some(filesize), Some(size)) = (self.meta.filesize, info.size)
            && filesize.is_finite()
            && filesize > size as f64
        {
            self.truncated = true;
        }
        info.truncated = self.truncated;
        info.start_time = self
            .streams
            .iter()
            .filter_map(|s| s.first_pts)
            .min()
            .map(|pts| pts as f64 / 1000.0);
        info.tags = self.tags;
        for state in &self.states {
            if let Some(timecode) = &state.codec.video.timecode {
                info.timecode = Some(timecode.clone());
                break;
            }
        }
        demuxed.streams = self.states;
        Ok(demuxed)
    }
}

/// Applies the HDR values of a `colorInfo`, as
/// `flv_update_video_color_info`: the content light level when both values
/// are set, and the mastering display when its primaries or luminances are.
fn apply_color(state: &mut StreamState, color: &ColorInfo) {
    let Some(video) = state.stream.video_mut() else {
        return;
    };
    if color.max_cll > 0.0 && color.max_fall > 0.0 {
        video.content_light_level = Some(ContentLightLevel {
            max_cll: color.max_cll as u32,
            max_fall: color.max_fall as u32,
        });
    }
    let has_primaries = color.primaries.iter().all(|&v| v > 0.0);
    let has_luminance = color.max_luminance > 0.0 && color.min_luminance > 0.0;
    if has_primaries || has_luminance {
        let [rx, ry, gx, gy, bx, by, wx, wy] = if has_primaries {
            color.primaries
        } else {
            [0.0; 8]
        };
        let (max, min) = if has_luminance {
            (color.max_luminance, color.min_luminance)
        } else {
            (0.0, 0.0)
        };
        video.mastering_display = Some(MasteringDisplay {
            red: (rx, ry),
            green: (gx, gy),
            blue: (bx, by),
            white_point: (wx, wy),
            min_luminance: min,
            max_luminance: max,
        });
    }
}

/// The sample rate of an audio tag: from the flags, or the fixed rate of
/// the codec, as `flv_set_audio_codec`.
fn audio_sample_rate(flags: u8, codec: CodecKey) -> u32 {
    let from_flags = (44100u32 << ((flags & 0x0C) >> 2)) >> 3;
    match (codec.name(), flags >> 4) {
        (Some("speex"), _) => 16000,
        (Some("nellymoser"), 5) => 8000,
        (Some("nellymoser"), 4) => 16000,
        (Some("pcm_alaw" | "pcm_mulaw"), _) => 8000,
        _ => from_flags,
    }
}

/// The bitrate of an `onMetaData` data rate in kbit/s, as FFmpeg: × 1024.
fn datarate(value: f64) -> Option<u64> {
    let bits = value * 1024.0;
    if !(0.0..2_147_483_648.0).contains(&bits) {
        return None;
    }
    let bits = bits as u64;
    (bits > 0).then_some(bits)
}

/// The text of an AMF string as FFmpeg keeps it: the bytes before the
/// first NUL.
fn c_text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    decode_text(&bytes[..end])
}

/// Formats a number as `printf("%.f")`.
fn format_number(value: f64) -> String {
    if value.is_nan() {
        return if value.is_sign_negative() {
            "-nan"
        } else {
            "nan"
        }
        .to_owned();
    }
    format!("{value:.0}")
}

/// Formats an AMF date (milliseconds since the Unix epoch, UTC) as
/// `avpriv_dict_set_timestamp`: `YYYY-MM-DDTHH:MM:SS.ffffffZ`.
fn format_date(ms: f64) -> Option<String> {
    if !ms.is_finite() || ms <= (i64::MIN / 1000) as f64 || ms >= (i64::MAX / 1000) as f64 {
        return None;
    }
    let micros = (ms as i64).checked_mul(1000)?;
    let seconds = micros / 1_000_000;
    let fraction = micros % 1_000_000;
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{fraction:06}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    ))
}

/// The date of the proleptic Gregorian calendar of a day count since
/// 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Returns `true` when `data` starts with a plausible tag header: an
/// audio, video, or script tag with stream ID 0.
fn looks_like_tag(data: &[u8]) -> bool {
    data.len() >= TAG_HEADER as usize
        && matches!(data[0] & 0x1F, TAG_AUDIO | TAG_VIDEO | TAG_SCRIPT)
        && data[8..11] == [0, 0, 0]
}

/// Finds the next tag after damaged data at `pos`: a position where two
/// tags follow each other with matching `PreviousTagSize` values, as
/// `resync`.
fn resync(input: &mut Input<'_>, pos: u64) -> io::Result<Option<u64>> {
    let mut start = pos;
    let end = pos.saturating_add(MAX_RESYNC);
    while start < end {
        let data = input.peek(start, 4096 + 16)?.to_vec();
        input.tick(data.len() as u64)?;
        if data.len() < 16 {
            return Ok(None);
        }
        for i in 0..data.len() - 15 {
            let kind = data[i] & 0x1F;
            if !matches!(kind, TAG_AUDIO | TAG_VIDEO | TAG_SCRIPT)
                || data[i + 8..i + 11] != [0, 0, 0]
            {
                continue;
            }
            let size = u64::from(u32::from_be_bytes([
                0,
                data[i + 1],
                data[i + 2],
                data[i + 3],
            ]));
            let at = start + i as u64;
            let tail = input.peek(at + TAG_HEADER + size, 4)?;
            if tail.len() == 4
                && u64::from(u32::from_be_bytes([tail[0], tail[1], tail[2], tail[3]])) == size + 11
            {
                return Ok(Some(at));
            }
        }
        start += (data.len() - 15) as u64;
    }
    Ok(None)
}

/// The tags that the walks before `scan` have read, for `scan` on a
/// forward-only input.
#[derive(Clone, Debug, Default)]
struct Counted {
    /// The counts of the tags before `last`.
    scanned: Scanned,
    /// The last tag that a walk has read. It is not counted yet.
    last: Option<TagHeader>,
    /// The start of the body of `last`, from [`media_prefix`].
    prefix: Vec<u8>,
    /// The offset of the tag after `last`, when a walk has found it.
    /// `Some(None)` when no tag follows.
    next: Option<Option<u64>>,
}

/// The result of `scan`.
#[derive(Clone, Debug, Default)]
struct Scanned {
    /// The packets of each stream.
    packets: Vec<u64>,
    /// The packet bytes of each stream.
    bytes: Vec<u64>,
    /// The PTS of the packets of each video stream.
    pts: Vec<Vec<i64>>,
    /// The largest timestamp of a media tag.
    last_timestamp: Option<u32>,
}

impl Scanned {
    /// Makes room for the values of `streams` streams.
    fn resize(&mut self, streams: usize) {
        if self.packets.len() < streams {
            self.packets.resize(streams, 0);
            self.bytes.resize(streams, 0);
            self.pts.resize(streams, Vec::new());
        }
    }

    /// Counts a tag of one of `streams`, as a packet that `flv_read_packet`
    /// returns. `prefix` is the start of its body, from [`media_prefix`],
    /// and `input_size` the size of the input when it is known. Sets
    /// `truncated` when its data ends after the input.
    fn count(
        &mut self,
        tag: &TagHeader,
        prefix: &[u8],
        input_size: Option<u64>,
        streams: &[FlvStream],
        truncated: &mut bool,
    ) {
        if !matches!(tag.kind, TAG_AUDIO | TAG_VIDEO) {
            return;
        }
        let Some(head) = media_head(tag.kind, tag.size, prefix) else {
            return;
        };
        if head.header_len >= tag.size || Flv::is_sequence_header(&head) != Some(false) {
            return;
        }
        let Some(index) = streams
            .iter()
            .position(|s| s.kind == head.kind && s.codec == head.codec)
        else {
            return;
        };
        let mut len = u64::from(tag.size - head.header_len);
        if let Some(size) = input_size {
            let available = size.saturating_sub(tag.body() + u64::from(head.header_len));
            if available < len {
                *truncated = true;
                len = available;
            }
        }
        if len == 0 {
            return;
        }
        self.resize(index + 1);
        self.packets[index] += 1;
        self.bytes[index] += len;
        let time = Flv::packet_time(tag, &head);
        if head.kind == StreamKind::Video
            && let Some(pts) = time.pts
            && self.pts[index].len() < 1 << 24
        {
            self.pts[index].push(pts);
        }
        self.last_timestamp = Some(
            self.last_timestamp
                .map_or(tag.timestamp, |t| t.max(tag.timestamp)),
        );
    }
}

/// The start of the body of a media tag: the bytes that
/// [`Scanned::count`] reads. Empty for other tags.
fn media_prefix(input: &mut Input<'_>, tag: &TagHeader) -> io::Result<Vec<u8>> {
    if !matches!(tag.kind, TAG_AUDIO | TAG_VIDEO) {
        return Ok(Vec::new());
    }
    Ok(input.peek(tag.body(), 9.min(tag.size as usize))?.to_vec())
}

/// The picture size of a Sorenson H.263 frame, as
/// `ff_flv_decode_picture_header`.
fn flv1_size(data: &[u8]) -> Option<(u32, u32)> {
    let mut bits = crate::input::BitReader::new(data);
    if bits.bits(17)? != 1 {
        return None;
    }
    bits.bits(5)?;
    bits.bits(8)?;
    Some(match bits.bits(3)? {
        0 => (bits.u32(8)?, bits.u32(8)?),
        1 => (bits.u32(16)?, bits.u32(16)?),
        2 => (352, 288),
        3 => (176, 144),
        4 => (128, 96),
        5 => (320, 240),
        6 => (160, 120),
        _ => return None,
    })
}

/// The picture size of an H.263 frame with a standard source format.
fn h263_size(data: &[u8]) -> Option<(u32, u32)> {
    let mut bits = crate::input::BitReader::new(data);
    if bits.bits(22)? != 0x20 {
        return None;
    }
    bits.bits(8)?; // temporal reference
    bits.bits(5)?; // PTYPE bits 1-5
    Some(match bits.bits(3)? {
        1 => (128, 96),
        2 => (176, 144),
        3 => (352, 288),
        4 => (704, 576),
        5 => (1408, 1152),
        _ => return None,
    })
}

/// The coded picture size of a VP6 key frame, as `vp6_parse_header`.
fn vp6_size(data: &[u8]) -> Option<(u32, u32)> {
    let &first = data.first()?;
    if first & 0x80 != 0 {
        return None;
    }
    let &second = data.get(1)?;
    if second >> 3 > 8 || second & 1 != 0 {
        return None;
    }
    let filter_header = second & 0x06;
    let offset = if first & 1 != 0 || filter_header == 0 {
        2
    } else {
        0
    };
    let rows = u32::from(*data.get(offset + 2)?);
    let cols = u32::from(*data.get(offset + 3)?);
    (rows > 0 && cols > 0).then_some((cols * 16, rows * 16))
}

/// A value of an AMF0 entry.
#[derive(Clone, Debug, PartialEq)]
enum AmfValue {
    /// A number.
    Number(f64),
    /// A boolean.
    Bool(bool),
    /// A string.
    String(Vec<u8>),
    /// A date in milliseconds since the Unix epoch.
    Date(f64),
    /// An object, an array, or a null value.
    Other,
}

/// A keyed AMF0 value and its depth: 1 for the entries of `onMetaData`.
#[derive(Clone, Debug, PartialEq)]
struct AmfEntry {
    /// The key.
    key: String,
    /// The nesting level.
    depth: u32,
    /// The value.
    value: AmfValue,
}

/// An AMF0 reader, as `amf_parse_object` of FFmpeg. The parse fails on an
/// unknown type, a string of 1024 bytes or more, an object without its end
/// marker, the end of the data, and more than 16 levels.
struct Amf<'a> {
    /// The bytes of the script tag.
    data: &'a [u8],
    /// The read position.
    pos: usize,
}

impl<'a> Amf<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let bytes = self.data.get(self.pos..self.pos.checked_add(len)?)?;
        self.pos += len;
        Some(bytes)
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.bytes(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes(4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f64(&mut self) -> Option<f64> {
        self.bytes(8)
            .map(|b| f64::from_be_bytes(b.try_into().unwrap_or_default()))
    }

    /// `amf_get_string` with a buffer of `max` bytes: `None` when the
    /// string is too long or cut.
    fn string(&mut self, max: usize) -> Option<Vec<u8>> {
        let len = usize::from(self.u16()?);
        let bytes = self.bytes(len)?;
        (len < max).then(|| bytes.to_vec())
    }

    /// Reads the keys and values of an object or an ECMA array until the
    /// end marker.
    fn members(&mut self, depth: u32, out: &mut Vec<AmfEntry>) -> Option<()> {
        while self.pos + 2 < self.data.len() {
            let key = self.string(MAX_AMF_STRING)?;
            if key.is_empty() {
                break;
            }
            self.value(Some(&key), depth + 1, out)?;
        }
        (self.u8()? == 9).then_some(())
    }

    /// Reads one value with the key `key` at `depth`, and adds the keyed
    /// values to `out`.
    fn value(&mut self, key: Option<&[u8]>, depth: u32, out: &mut Vec<AmfEntry>) -> Option<()> {
        if depth > MAX_AMF_DEPTH || out.len() > 1 << 16 {
            return None;
        }
        let value = match self.u8()? {
            0 => AmfValue::Number(self.f64()?),
            1 => AmfValue::Bool(self.u8()? != 0),
            2 => AmfValue::String(self.string(MAX_AMF_STRING)?),
            3 => {
                self.members(depth, out)?;
                AmfValue::Other
            }
            5 | 6 | 13 => AmfValue::Other,
            8 => {
                self.bytes(4)?;
                self.members(depth, out)?;
                AmfValue::Other
            }
            10 => {
                let len = self.u32()?;
                let mut i = 0;
                while i < len && self.pos + 1 < self.data.len() {
                    self.value(None, depth + 1, out)?;
                    i += 1;
                }
                AmfValue::Other
            }
            11 => {
                let ms = self.f64()?;
                self.bytes(2)?;
                AmfValue::Date(ms)
            }
            _ => return None,
        };
        if let Some(key) = key {
            out.push(AmfEntry {
                key: c_text(key),
                depth,
                value,
            });
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encodes an AMF0 string without its type byte.
    fn key(text: &str) -> Vec<u8> {
        let mut out = (text.len() as u16).to_be_bytes().to_vec();
        out.extend(text.as_bytes());
        out
    }

    fn number(value: f64) -> Vec<u8> {
        let mut out = vec![0];
        out.extend(value.to_be_bytes());
        out
    }

    /// An `onMetaData` body with `entries`.
    fn metadata(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = vec![2];
        out.extend(key("onMetaData"));
        out.push(8);
        out.extend((entries.len() as u32).to_be_bytes());
        for (name, value) in entries {
            out.extend(key(name));
            out.extend(value);
        }
        out.extend([0, 0, 9]);
        out
    }

    #[test]
    fn parses_amf() {
        let mut string = vec![2];
        string.extend(key("Lavf61.1.100"));
        let mut object = vec![3];
        object.extend(key("nested"));
        object.extend(number(2.5));
        object.extend([0, 0, 9]);
        let mut date = vec![11];
        date.extend(1_000_000_000_000f64.to_be_bytes());
        date.extend([0, 0]);
        let body = metadata(&[
            ("duration", number(1.5)),
            ("encoder", string),
            ("stereo", vec![1, 1]),
            ("flag", vec![1, 1]),
            ("obj", object),
            ("created", date),
        ]);
        let mut amf = Amf::new(&body);
        assert_eq!(amf.u8(), Some(2));
        let name = amf.string(32).unwrap();
        let mut values = Vec::new();
        amf.value(Some(&name), 0, &mut values).unwrap();
        let keys: Vec<_> = values.iter().map(|e| (e.key.as_str(), e.depth)).collect();
        assert_eq!(
            keys,
            [
                ("duration", 1),
                ("encoder", 1),
                ("stereo", 1),
                ("flag", 1),
                ("nested", 2),
                ("obj", 1),
                ("created", 1),
                ("onMetaData", 0)
            ]
        );

        let mut flv = test_flv();
        flv.apply_metadata(&values).unwrap();
        assert_eq!(flv.meta.duration, Some(1.5));
        let tags: Vec<_> = flv.tags.iter().collect();
        assert_eq!(
            tags,
            [
                ("encoder", "Lavf61.1.100"),
                ("flag", "true"),
                ("nested", "2"),
                ("created", "2001-09-09T01:46:40.000000Z")
            ]
        );
    }

    #[test]
    fn stops_on_bad_amf() {
        // Too deep.
        let mut deep = Vec::new();
        for _ in 0..20 {
            deep.push(3);
            deep.extend(key("a"));
        }
        let mut values = Vec::new();
        assert!(Amf::new(&deep).value(None, 0, &mut values).is_none());
        // A long string.
        let mut long = vec![2];
        long.extend(key(&"x".repeat(1100)));
        assert!(Amf::new(&long).value(None, 0, &mut values).is_none());
        // An unknown type.
        assert!(Amf::new(&[0x42]).value(None, 0, &mut values).is_none());
        // A huge array length on little data.
        let array = [10, 0xFF, 0xFF, 0xFF, 0xFF, 5];
        assert!(Amf::new(&array).value(None, 0, &mut values).is_some());
    }

    fn test_flv() -> Flv {
        Flv {
            first_tag: 13,
            header_flags: HAS_AUDIO | HAS_VIDEO,
            streams: Vec::new(),
            states: Vec::new(),
            meta: Metadata::default(),
            tags: Tags::default(),
            color: None,
            visited_end: 13,
            video_timestamps: Vec::new(),
            truncated: false,
            counted: None,
        }
    }

    #[test]
    fn formats_values() {
        assert_eq!(format_number(2.5), "2");
        assert_eq!(format_number(3.5), "4");
        assert_eq!(format_number(-0.4), "-0");
        assert_eq!(format_number(f64::NAN), "nan");
        assert_eq!(
            format_date(0.0).as_deref(),
            Some("1970-01-01T00:00:00.000000Z")
        );
        assert_eq!(format_date(f64::INFINITY), None);
        assert_eq!(datarate(46.875), Some(48000));
        assert_eq!(datarate(0.0), None);
        assert_eq!(datarate(-1.0), None);
    }

    #[test]
    fn reads_media_heads() {
        // AVC NALU with a composition time of -2.
        let head = media_head(TAG_VIDEO, 20, &[0x27, 1, 0xFF, 0xFF, 0xFE]).unwrap();
        assert_eq!(head.codec, CodecKey::Known("h264", 0));
        assert_eq!(head.packet_type, Some(1));
        assert_eq!(head.cts, Some(-2));
        assert_eq!(head.header_len, 5);
        // Enhanced FLV HEVC coded frames.
        let head = media_head(TAG_VIDEO, 20, &[0x91, b'h', b'v', b'c', b'1', 0, 0, 80]).unwrap();
        assert_eq!(head.codec, CodecKey::Known("hevc", 0));
        assert_eq!(head.cts, Some(80));
        assert_eq!(head.header_len, 8);
        // Info frames are not packets.
        assert_eq!(media_head(TAG_VIDEO, 5, &[0x57, 0]), None);
        // AAC raw, 44.1 kHz stereo.
        let head = media_head(TAG_AUDIO, 10, &[0xAF, 1]).unwrap();
        assert_eq!(head.codec, CodecKey::Known("aac", 16));
        assert_eq!(head.header_len, 2);
        assert_eq!(audio_sample_rate(0xAF, head.codec), 44100);
        assert_eq!(audio_sample_rate(0x52, audio_codec(5, 16)), 8000);
        // Unknown codecs keep their ID.
        assert_eq!(audio_codec(9, 16), CodecKey::Unknown(9));
    }

    #[test]
    fn reads_picture_sizes() {
        // Sorenson H.263: start code, version 0, temporal reference 0,
        // size 6 (160×120).
        let data = [0x00, 0x00, 0x80, 0x03, 0x00];
        assert_eq!(flv1_size(&data), Some((160, 120)));
        assert_eq!(flv1_size(&[0, 0, 0, 0, 0]), None);
        // VP6 key frame with 8×10 macroblocks.
        assert_eq!(vp6_size(&[0x00, 0x46, 8, 10]), Some((160, 128)));
        assert_eq!(vp6_size(&[0x00, 0x40, 0, 0, 8, 10]), Some((160, 128)));
        assert_eq!(vp6_size(&[0x80, 0x46, 0, 0, 8, 10]), None);
    }
}
