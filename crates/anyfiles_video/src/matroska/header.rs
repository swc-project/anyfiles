//! The level-1 elements before and around the Clusters: the EBML header,
//! SeekHead, Info, Tracks, Chapters, Tags, and Cues. Each parser takes the
//! data of the element in memory and keeps the values that FFmpeg reads,
//! with the defaults of `matroskadec.c`.

use super::ebml::{self, children, float, id, string, uint};

/// The most streams, chapters, or tags in one block (§5 Errors and
/// limits).
pub(super) const MAX_ITEMS: usize = 1024;

/// The deepest nesting of SimpleTag elements that the parser follows.
const MAX_TAG_DEPTH: usize = 16;

/// The EBML header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct EbmlHeader {
    /// `DocType`, for example `"webm"`.
    pub(super) doc_type: Option<String>,
    /// `DocTypeVersion` (default 1).
    pub(super) doc_type_version: u64,
    /// `EBMLMaxIDLength` (default 4).
    pub(super) max_id_length: u64,
    /// `EBMLMaxSizeLength` (default 8).
    pub(super) max_size_length: u64,
}

/// Parses the data of the EBML header element.
pub(super) fn parse_ebml_header(data: &[u8]) -> EbmlHeader {
    let mut header = EbmlHeader {
        doc_type: None,
        doc_type_version: 1,
        max_id_length: 4,
        max_size_length: 8,
    };
    for (element, value) in children(data) {
        match element {
            id::DOC_TYPE => header.doc_type = Some(string(value)),
            id::DOC_TYPE_VERSION => header.doc_type_version = uint(value).unwrap_or(1),
            id::EBML_MAX_ID_LENGTH => header.max_id_length = uint(value).unwrap_or(4),
            id::EBML_MAX_SIZE_LENGTH => header.max_size_length = uint(value).unwrap_or(8),
            _ => {}
        }
    }
    header
}

/// The Info element.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Info {
    /// `TimestampScale` in nanoseconds (default 1,000,000; 0 also gives the
    /// default, as FFmpeg).
    pub(super) timestamp_scale: u64,
    /// `Duration` in `TimestampScale` units, when it is set and not 0.
    pub(super) duration: Option<f64>,
    pub(super) title: Option<String>,
    pub(super) muxing_app: Option<String>,
    pub(super) writing_app: Option<String>,
    /// `DateUTC` in nanoseconds since 2001-01-01, when it has 8 bytes.
    pub(super) date_utc: Option<i64>,
}

/// Parses the data of an Info element.
pub(super) fn parse_info(data: &[u8]) -> Info {
    let mut info = Info {
        timestamp_scale: 1_000_000,
        ..Info::default()
    };
    for (element, value) in children(data) {
        match element {
            id::TIMESTAMP_SCALE => info.timestamp_scale = uint(value).unwrap_or(1_000_000),
            id::DURATION => info.duration = float(value),
            id::TITLE => info.title = Some(string(value)),
            id::MUXING_APP => info.muxing_app = Some(string(value)),
            id::WRITING_APP => info.writing_app = Some(string(value)),
            id::DATE_UTC => {
                info.date_utc = <[u8; 8]>::try_from(value).ok().map(i64::from_be_bytes);
            }
            _ => {}
        }
    }
    if info.timestamp_scale == 0 {
        info.timestamp_scale = 1_000_000;
    }
    info.duration = info.duration.filter(|d| d.is_finite() && *d != 0.0);
    info
}

/// A ContentEncoding element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ContentEncoding {
    /// `ContentEncodingScope` (default 1: the frames).
    pub(super) scope: u64,
    /// `ContentEncodingType` (0 compression, 1 encryption).
    pub(super) kind: u64,
    /// `ContentCompAlgo` (default 0: zlib).
    pub(super) algo: u64,
    /// `ContentCompSettings`: the stripped header bytes.
    pub(super) settings: Vec<u8>,
    /// `ContentEncKeyID`.
    pub(super) key_id: Vec<u8>,
}

/// A BlockAdditionMapping element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BlockAdditionMapping {
    /// `BlockAddIDValue`.
    pub(super) value: u64,
    /// `BlockAddIDType` (default 0).
    pub(super) kind: u64,
    /// `BlockAddIDExtraData`.
    pub(super) extra_data: Vec<u8>,
}

/// The MasteringMetadata element.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Mastering {
    /// Red, green, blue, and white point x and y, in this order.
    pub(super) primaries: [f64; 8],
    pub(super) max_luminance: f64,
    /// `LuminanceMin`, when the element is present.
    pub(super) min_luminance: Option<f64>,
}

/// The Colour element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Colour {
    pub(super) matrix: u64,
    pub(super) range: u64,
    pub(super) transfer: u64,
    pub(super) primaries: u64,
    pub(super) max_cll: u64,
    pub(super) max_fall: u64,
    pub(super) mastering: Mastering,
}

impl Default for Colour {
    fn default() -> Self {
        // The FFmpeg defaults: unspecified.
        Self {
            matrix: 2,
            range: 0,
            transfer: 2,
            primaries: 2,
            max_cll: 0,
            max_fall: 0,
            mastering: Mastering::default(),
        }
    }
}

/// The Projection element.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Projection {
    pub(super) kind: u64,
    pub(super) private: Vec<u8>,
    pub(super) yaw: f64,
    pub(super) pitch: f64,
    pub(super) roll: f64,
}

/// The Video element of a track.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct VideoTrack {
    pub(super) pixel_width: u64,
    pub(super) pixel_height: u64,
    /// `DisplayWidth`; FFmpeg uses `PixelWidth` when it is missing.
    pub(super) display_width: Option<u64>,
    pub(super) display_height: Option<u64>,
    pub(super) display_unit: u64,
    /// `FlagInterlaced` (default 0: undetermined).
    pub(super) interlaced: u64,
    /// `FieldOrder` (default 2: undetermined).
    pub(super) field_order: u64,
    /// `StereoMode`, when the element is present.
    pub(super) stereo_mode: Option<u64>,
    pub(super) alpha_mode: u64,
    /// `FrameRate` (deprecated), or 0.
    pub(super) frame_rate: f64,
    /// The last Colour element.
    pub(super) colour: Option<Colour>,
    pub(super) projection: Projection,
}

impl Default for VideoTrack {
    fn default() -> Self {
        Self {
            pixel_width: 0,
            pixel_height: 0,
            display_width: None,
            display_height: None,
            display_unit: 0,
            interlaced: 0,
            field_order: 2,
            stereo_mode: None,
            alpha_mode: 0,
            frame_rate: 0.0,
            colour: None,
            projection: Projection::default(),
        }
    }
}

/// The Audio element of a track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AudioTrack {
    /// `SamplingFrequency` (default 8000).
    pub(super) sampling_frequency: f64,
    /// `OutputSamplingFrequency`, or 0.
    pub(super) output_sampling_frequency: f64,
    /// `Channels` (default 1).
    pub(super) channels: u64,
    pub(super) bit_depth: u64,
}

impl Default for AudioTrack {
    fn default() -> Self {
        Self {
            sampling_frequency: 8000.0,
            output_sampling_frequency: 0.0,
            channels: 1,
            bit_depth: 0,
        }
    }
}

/// A TrackEntry element.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Track {
    pub(super) number: u64,
    pub(super) uid: u64,
    pub(super) kind: u64,
    pub(super) codec_id: Option<String>,
    pub(super) codec_private: Vec<u8>,
    /// `CodecDelay` in nanoseconds.
    pub(super) codec_delay: u64,
    /// `Language` (default `eng`).
    pub(super) language: String,
    pub(super) language_bcp47: Option<String>,
    pub(super) name: Option<String>,
    /// `DefaultDuration` in nanoseconds, or 0.
    pub(super) default_duration: u64,
    /// `TrackTimestampScale` (default 1.0).
    pub(super) timestamp_scale: f64,
    pub(super) flag_default: bool,
    pub(super) flag_forced: bool,
    pub(super) flag_hearing_impaired: bool,
    pub(super) flag_visual_impaired: bool,
    pub(super) flag_text_descriptions: bool,
    /// `FlagOriginal`, when the element is present.
    pub(super) flag_original: Option<bool>,
    pub(super) flag_commentary: bool,
    pub(super) max_block_addition_id: u64,
    pub(super) mappings: Vec<BlockAdditionMapping>,
    pub(super) encodings: Vec<ContentEncoding>,
    pub(super) video: VideoTrack,
    pub(super) audio: AudioTrack,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            number: 0,
            uid: 0,
            kind: 0,
            codec_id: None,
            codec_private: Vec::new(),
            codec_delay: 0,
            language: "eng".to_owned(),
            language_bcp47: None,
            name: None,
            default_duration: 0,
            timestamp_scale: 1.0,
            flag_default: true,
            flag_forced: false,
            flag_hearing_impaired: false,
            flag_visual_impaired: false,
            flag_text_descriptions: false,
            flag_original: None,
            flag_commentary: false,
            max_block_addition_id: 0,
            mappings: Vec::new(),
            encodings: Vec::new(),
            video: VideoTrack::default(),
            audio: AudioTrack::default(),
        }
    }
}

/// Parses the data of a Tracks element. Fails with a description when
/// there are more than [`MAX_ITEMS`] tracks.
pub(super) fn parse_tracks(data: &[u8]) -> Result<Vec<Track>, &'static str> {
    let mut tracks = Vec::new();
    for (element, value) in children(data) {
        if element != id::TRACK_ENTRY {
            continue;
        }
        if tracks.len() >= MAX_ITEMS {
            return Err("more than 1024 tracks");
        }
        tracks.push(parse_track(value));
    }
    Ok(tracks)
}

/// A flag element: any value other than 0 is true.
fn flag(value: &[u8], default: bool) -> bool {
    uint(value).map_or(default, |v| v != 0)
}

/// Parses the data of a TrackEntry element.
fn parse_track(data: &[u8]) -> Track {
    let mut track = Track::default();
    for (element, value) in children(data) {
        match element {
            id::TRACK_NUMBER => track.number = uint(value).unwrap_or(0),
            id::TRACK_UID => track.uid = uint(value).unwrap_or(0),
            id::TRACK_TYPE => track.kind = uint(value).unwrap_or(0),
            id::CODEC_ID => track.codec_id = Some(string(value)),
            id::CODEC_PRIVATE => track.codec_private = value.to_vec(),
            id::CODEC_DELAY => track.codec_delay = uint(value).unwrap_or(0),
            id::LANGUAGE => {
                track.language = if value.is_empty() {
                    "eng".to_owned()
                } else {
                    string(value)
                };
            }
            id::LANGUAGE_BCP47 => track.language_bcp47 = Some(string(value)),
            id::NAME => track.name = Some(string(value)),
            id::DEFAULT_DURATION => track.default_duration = uint(value).unwrap_or(0),
            id::TRACK_TIMESTAMP_SCALE => {
                track.timestamp_scale = float(value)
                    .filter(|s| !value.is_empty() && s.is_finite())
                    .unwrap_or(1.0);
            }
            id::FLAG_DEFAULT => track.flag_default = flag(value, true),
            id::FLAG_FORCED => track.flag_forced = flag(value, false),
            id::FLAG_HEARING_IMPAIRED => track.flag_hearing_impaired = flag(value, false),
            id::FLAG_VISUAL_IMPAIRED => track.flag_visual_impaired = flag(value, false),
            id::FLAG_TEXT_DESCRIPTIONS => track.flag_text_descriptions = flag(value, false),
            id::FLAG_ORIGINAL => track.flag_original = Some(flag(value, false)),
            id::FLAG_COMMENTARY => track.flag_commentary = flag(value, false),
            id::MAX_BLOCK_ADDITION_ID => track.max_block_addition_id = uint(value).unwrap_or(0),
            id::BLOCK_ADDITION_MAPPING if track.mappings.len() < MAX_ITEMS => {
                track.mappings.push(parse_mapping(value));
            }
            id::CONTENT_ENCODINGS => {
                for (element, value) in children(value) {
                    if element == id::CONTENT_ENCODING && track.encodings.len() < MAX_ITEMS {
                        track.encodings.push(parse_encoding(value));
                    }
                }
            }
            id::VIDEO => parse_video(value, &mut track.video),
            id::AUDIO => parse_audio(value, &mut track.audio),
            _ => {}
        }
    }
    track
}

/// Parses the data of a BlockAdditionMapping element.
fn parse_mapping(data: &[u8]) -> BlockAdditionMapping {
    let mut mapping = BlockAdditionMapping {
        value: 0,
        kind: 0,
        extra_data: Vec::new(),
    };
    for (element, value) in children(data) {
        match element {
            id::BLOCK_ADD_ID_VALUE => mapping.value = uint(value).unwrap_or(0),
            id::BLOCK_ADD_ID_TYPE => mapping.kind = uint(value).unwrap_or(0),
            id::BLOCK_ADD_ID_EXTRA_DATA => mapping.extra_data = value.to_vec(),
            _ => {}
        }
    }
    mapping
}

/// Parses the data of a ContentEncoding element.
fn parse_encoding(data: &[u8]) -> ContentEncoding {
    let mut encoding = ContentEncoding {
        scope: 1,
        kind: 0,
        algo: 0,
        settings: Vec::new(),
        key_id: Vec::new(),
    };
    for (element, value) in children(data) {
        match element {
            id::CONTENT_ENCODING_SCOPE => encoding.scope = uint(value).unwrap_or(1),
            id::CONTENT_ENCODING_TYPE => encoding.kind = uint(value).unwrap_or(0),
            id::CONTENT_COMPRESSION => {
                for (element, value) in children(value) {
                    match element {
                        id::CONTENT_COMP_ALGO => encoding.algo = uint(value).unwrap_or(0),
                        id::CONTENT_COMP_SETTINGS => encoding.settings = value.to_vec(),
                        _ => {}
                    }
                }
            }
            id::CONTENT_ENCRYPTION => {
                for (element, value) in children(value) {
                    if element == id::CONTENT_ENC_KEY_ID {
                        encoding.key_id = value.to_vec();
                    }
                }
            }
            _ => {}
        }
    }
    encoding
}

/// Parses the data of a Video element into `video`. A repeated element
/// overwrites the earlier values, as FFmpeg.
fn parse_video(data: &[u8], video: &mut VideoTrack) {
    for (element, value) in children(data) {
        match element {
            id::PIXEL_WIDTH => video.pixel_width = uint(value).unwrap_or(0),
            id::PIXEL_HEIGHT => video.pixel_height = uint(value).unwrap_or(0),
            id::DISPLAY_WIDTH => video.display_width = uint(value),
            id::DISPLAY_HEIGHT => video.display_height = uint(value),
            id::DISPLAY_UNIT => video.display_unit = uint(value).unwrap_or(0),
            id::FLAG_INTERLACED => video.interlaced = uint(value).unwrap_or(0),
            id::FIELD_ORDER => video.field_order = uint(value).unwrap_or(2),
            id::STEREO_MODE => video.stereo_mode = uint(value),
            id::ALPHA_MODE => video.alpha_mode = uint(value).unwrap_or(0),
            id::FRAME_RATE => video.frame_rate = float(value).unwrap_or(0.0),
            id::COLOUR => video.colour = Some(parse_colour(value)),
            id::PROJECTION => video.projection = parse_projection(value),
            _ => {}
        }
    }
}

/// Parses the data of a Colour element.
fn parse_colour(data: &[u8]) -> Colour {
    let mut colour = Colour::default();
    for (element, value) in children(data) {
        match element {
            id::MATRIX_COEFFICIENTS => colour.matrix = uint(value).unwrap_or(2),
            id::RANGE => colour.range = uint(value).unwrap_or(0),
            id::TRANSFER_CHARACTERISTICS => colour.transfer = uint(value).unwrap_or(2),
            id::PRIMARIES => colour.primaries = uint(value).unwrap_or(2),
            id::MAX_CLL => colour.max_cll = uint(value).unwrap_or(0),
            id::MAX_FALL => colour.max_fall = uint(value).unwrap_or(0),
            id::MASTERING_METADATA => {
                for (element, value) in children(value) {
                    let number = float(value).unwrap_or(0.0);
                    match element {
                        id::PRIMARY_R_X..=0x55D8 => {
                            let index = (element - id::PRIMARY_R_X) as usize;
                            if let Some(slot) = colour.mastering.primaries.get_mut(index) {
                                *slot = number;
                            }
                        }
                        id::LUMINANCE_MAX => colour.mastering.max_luminance = number,
                        id::LUMINANCE_MIN => colour.mastering.min_luminance = Some(number),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    colour
}

/// Parses the data of a Projection element.
fn parse_projection(data: &[u8]) -> Projection {
    let mut projection = Projection::default();
    for (element, value) in children(data) {
        match element {
            id::PROJECTION_TYPE => projection.kind = uint(value).unwrap_or(0),
            id::PROJECTION_PRIVATE => projection.private = value.to_vec(),
            id::PROJECTION_POSE_YAW => projection.yaw = float(value).unwrap_or(0.0),
            id::PROJECTION_POSE_PITCH => projection.pitch = float(value).unwrap_or(0.0),
            id::PROJECTION_POSE_ROLL => projection.roll = float(value).unwrap_or(0.0),
            _ => {}
        }
    }
    projection
}

/// Parses the data of an Audio element into `audio`.
fn parse_audio(data: &[u8], audio: &mut AudioTrack) {
    for (element, value) in children(data) {
        match element {
            id::SAMPLING_FREQUENCY => {
                audio.sampling_frequency = if value.is_empty() {
                    8000.0
                } else {
                    float(value).unwrap_or(8000.0)
                };
            }
            id::OUTPUT_SAMPLING_FREQUENCY => {
                audio.output_sampling_frequency = float(value).unwrap_or(0.0);
            }
            id::CHANNELS => audio.channels = uint(value).unwrap_or(1),
            id::BIT_DEPTH => audio.bit_depth = uint(value).unwrap_or(0),
            _ => {}
        }
    }
}

/// A SeekHead entry: the element ID and its position from the start of the
/// Segment data.
pub(super) type Seek = (u32, u64);

/// Parses the data of a SeekHead element.
pub(super) fn parse_seek_head(data: &[u8]) -> Vec<Seek> {
    let mut seeks = Vec::new();
    for (element, value) in children(data) {
        if element != id::SEEK || seeks.len() >= MAX_ITEMS {
            continue;
        }
        let mut seek_id = None;
        let mut position = None;
        for (element, value) in children(value) {
            match element {
                id::SEEK_ID => {
                    seek_id = uint(value).and_then(|v| u32::try_from(v).ok());
                }
                id::SEEK_POSITION => position = uint(value),
                _ => {}
            }
        }
        if let (Some(seek_id), Some(position)) = (seek_id, position) {
            seeks.push((seek_id, position));
        }
    }
    seeks
}

/// A ChapterAtom of an EditionEntry. Nested atoms are ignored, as FFmpeg.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ChapterAtom {
    pub(super) uid: u64,
    /// `ChapterTimeStart` in nanoseconds.
    pub(super) start: Option<u64>,
    pub(super) end: Option<u64>,
    /// The `ChapString` of the last ChapterDisplay.
    pub(super) title: Option<String>,
}

/// Parses the data of a Chapters element: the atoms of every edition, in
/// order. Fails when there are more than [`MAX_ITEMS`] atoms.
pub(super) fn parse_chapters(data: &[u8]) -> Result<Vec<ChapterAtom>, &'static str> {
    let mut atoms = Vec::new();
    for (element, edition) in children(data) {
        if element != id::EDITION_ENTRY {
            continue;
        }
        for (element, atom) in children(edition) {
            if element != id::CHAPTER_ATOM {
                continue;
            }
            if atoms.len() >= MAX_ITEMS {
                return Err("more than 1024 chapters");
            }
            let mut chapter = ChapterAtom {
                uid: 0,
                start: None,
                end: None,
                title: None,
            };
            for (element, value) in children(atom) {
                match element {
                    id::CHAPTER_UID => chapter.uid = uint(value).unwrap_or(0),
                    id::CHAPTER_TIME_START => chapter.start = uint(value),
                    id::CHAPTER_TIME_END => chapter.end = uint(value),
                    id::CHAPTER_DISPLAY => {
                        for (element, value) in children(value) {
                            if element == id::CHAP_STRING {
                                chapter.title = Some(string(value));
                            }
                        }
                    }
                    _ => {}
                }
            }
            atoms.push(chapter);
        }
    }
    Ok(atoms)
}

/// The target of a Tag element.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Targets {
    /// `TargetType`, for example `"MOVIE"`.
    pub(super) kind: Option<String>,
    pub(super) track_uid: u64,
    pub(super) chapter_uid: u64,
    pub(super) attachment_uid: u64,
}

/// A SimpleTag element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SimpleTag {
    pub(super) name: Option<String>,
    /// `TagString`. A tag without it removes the key, as `av_dict_set` with
    /// a null value.
    pub(super) value: Option<String>,
    /// `TagLanguage` (default `und`).
    pub(super) language: String,
    pub(super) default: bool,
    pub(super) children: Vec<SimpleTag>,
}

/// A Tag element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Tag {
    pub(super) targets: Targets,
    pub(super) tags: Vec<SimpleTag>,
}

/// Parses the data of a Tags element. Fails when a Tag has more than
/// [`MAX_ITEMS`] SimpleTags.
pub(super) fn parse_tags(data: &[u8]) -> Result<Vec<Tag>, &'static str> {
    let mut list = Vec::new();
    for (element, value) in children(data) {
        if element != id::TAG {
            continue;
        }
        let mut tag = Tag {
            targets: Targets::default(),
            tags: Vec::new(),
        };
        let mut count = 0;
        for (element, value) in children(value) {
            match element {
                id::TARGETS => tag.targets = parse_targets(value),
                id::SIMPLE_TAG => tag.tags.push(parse_simple_tag(value, 0, &mut count)?),
                _ => {}
            }
        }
        list.push(tag);
    }
    Ok(list)
}

/// Parses the data of a Targets element.
fn parse_targets(data: &[u8]) -> Targets {
    let mut targets = Targets::default();
    for (element, value) in children(data) {
        match element {
            id::TARGET_TYPE => targets.kind = Some(string(value)),
            id::TAG_TRACK_UID => targets.track_uid = uint(value).unwrap_or(0),
            id::TAG_CHAPTER_UID => targets.chapter_uid = uint(value).unwrap_or(0),
            id::TAG_ATTACHMENT_UID => targets.attachment_uid = uint(value).unwrap_or(0),
            _ => {}
        }
    }
    targets
}

/// Parses the data of a SimpleTag element and its nested tags. `count`
/// counts the tags of the Tag element.
fn parse_simple_tag(
    data: &[u8],
    depth: usize,
    count: &mut usize,
) -> Result<SimpleTag, &'static str> {
    *count += 1;
    if *count > MAX_ITEMS {
        return Err("more than 1024 tags in a Tag element");
    }
    let mut tag = SimpleTag {
        name: None,
        value: None,
        language: "und".to_owned(),
        default: false,
        children: Vec::new(),
    };
    for (element, value) in children(data) {
        match element {
            id::TAG_NAME => tag.name = Some(string(value)),
            id::TAG_STRING => tag.value = Some(string(value)),
            id::TAG_LANGUAGE => {
                tag.language = if value.is_empty() {
                    "und".to_owned()
                } else {
                    string(value)
                };
            }
            id::TAG_DEFAULT | id::TAG_DEFAULT_BUG => tag.default = flag(value, false),
            id::SIMPLE_TAG if depth < MAX_TAG_DEPTH => {
                tag.children
                    .push(parse_simple_tag(value, depth + 1, count)?);
            }
            _ => {}
        }
    }
    Ok(tag)
}

/// Parses the data of a Cues element: the largest `CueClusterPosition`,
/// from the start of the Segment data.
pub(super) fn parse_cues(data: &[u8]) -> Option<u64> {
    let mut last = None;
    for (element, point) in children(data) {
        if element != id::CUE_POINT {
            continue;
        }
        for (element, positions) in children(point) {
            if element != id::CUE_TRACK_POSITIONS {
                continue;
            }
            for (element, value) in children(positions) {
                if element == id::CUE_CLUSTER_POSITION
                    && let Some(position) = uint(value)
                {
                    last = Some(last.map_or(position, |l: u64| l.max(position)));
                }
            }
        }
    }
    last
}

/// The element-ID check of FFmpeg (`is_ebml_id_valid`): the length of the
/// ID matches its marker bit. Every ID that [`ebml::read_id`] returns
/// passes it.
pub(super) fn valid_seek_id(value: u32) -> bool {
    let bytes = value.to_be_bytes();
    let skip = bytes.iter().take_while(|&&b| b == 0).count();
    bytes
        .get(skip..)
        .and_then(ebml::read_id)
        .is_some_and(|(id, len)| id == value && len == 4 - skip)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encodes an element with a 1-byte or 8-byte size.
    pub(crate) fn el(id: u32, body: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = id
            .to_be_bytes()
            .into_iter()
            .skip_while(|&b| b == 0)
            .collect();
        if body.len() < 127 {
            out.push(0x80 | body.len() as u8);
        } else {
            out.push(0x01);
            out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
        }
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn parses_info() {
        let data = [
            el(id::TIMESTAMP_SCALE, &[0x0F, 0x42, 0x40]),
            el(id::DURATION, &1008.0f64.to_be_bytes()),
            el(id::MUXING_APP, b"Lavf61.1.100"),
            el(id::WRITING_APP, b"Lavf61.1.100"),
            el(id::DATE_UTC, &[0, 0, 0, 0, 0, 0, 0, 1]),
        ]
        .concat();
        let info = parse_info(&data);
        assert_eq!(info.timestamp_scale, 1_000_000);
        assert_eq!(info.duration, Some(1008.0));
        assert_eq!(info.muxing_app.as_deref(), Some("Lavf61.1.100"));
        assert_eq!(info.date_utc, Some(1));
        let info = parse_info(&el(id::TIMESTAMP_SCALE, &[0]));
        assert_eq!(info.timestamp_scale, 1_000_000);
        assert_eq!(info.duration, None);
    }

    #[test]
    fn parses_tracks() {
        let video = el(
            id::VIDEO,
            &[
                el(id::PIXEL_WIDTH, &[160]),
                el(id::PIXEL_HEIGHT, &[120]),
                el(id::STEREO_MODE, &[1]),
                el(
                    id::COLOUR,
                    &[
                        el(id::PRIMARIES, &[9]),
                        el(
                            id::MASTERING_METADATA,
                            &[
                                el(id::PRIMARY_R_X, &0.68f64.to_be_bytes()),
                                el(id::LUMINANCE_MIN, &0.0001f64.to_be_bytes()),
                            ]
                            .concat(),
                        ),
                    ]
                    .concat(),
                ),
            ]
            .concat(),
        );
        let entry = el(
            id::TRACK_ENTRY,
            &[
                el(id::TRACK_NUMBER, &[1]),
                el(id::TRACK_TYPE, &[1]),
                el(id::CODEC_ID, b"V_VP9"),
                el(id::LANGUAGE, b"und"),
                el(id::FLAG_DEFAULT, &[0]),
                el(id::FLAG_ORIGINAL, &[1]),
                el(
                    id::CONTENT_ENCODINGS,
                    &el(
                        id::CONTENT_ENCODING,
                        &el(id::CONTENT_COMPRESSION, &el(id::CONTENT_COMP_ALGO, &[3])),
                    ),
                ),
                video,
            ]
            .concat(),
        );
        let tracks = parse_tracks(&entry).unwrap();
        let track = &tracks[0];
        assert_eq!(track.codec_id.as_deref(), Some("V_VP9"));
        assert_eq!(track.language, "und");
        assert!(!track.flag_default);
        assert_eq!(track.flag_original, Some(true));
        assert_eq!(track.encodings[0].algo, 3);
        assert_eq!(track.encodings[0].scope, 1);
        assert_eq!(track.video.pixel_width, 160);
        assert_eq!(track.video.stereo_mode, Some(1));
        let colour = track.video.colour.unwrap();
        assert_eq!(colour.primaries, 9);
        assert_eq!(colour.matrix, 2);
        assert_eq!(colour.mastering.primaries[0], 0.68);
        assert_eq!(colour.mastering.min_luminance, Some(0.0001));
        assert_eq!(track.audio.sampling_frequency, 8000.0);

        let many: Vec<u8> = (0..1025).flat_map(|_| el(id::TRACK_ENTRY, &[])).collect();
        assert!(parse_tracks(&many).is_err());
    }

    #[test]
    fn parses_tags_and_chapters() {
        let simple = el(
            id::SIMPLE_TAG,
            &[
                el(id::TAG_NAME, b"TITLE"),
                el(id::TAG_STRING, b"x"),
                el(id::TAG_LANGUAGE, b"eng"),
                el(
                    id::SIMPLE_TAG,
                    &[el(id::TAG_NAME, b"SUB"), el(id::TAG_STRING, b"y")].concat(),
                ),
            ]
            .concat(),
        );
        let tag = el(
            id::TAG,
            &[el(id::TARGETS, &el(id::TAG_TRACK_UID, &[7])), simple].concat(),
        );
        let tags = parse_tags(&tag).unwrap();
        assert_eq!(tags[0].targets.track_uid, 7);
        assert_eq!(tags[0].tags[0].language, "eng");
        assert_eq!(tags[0].tags[0].children[0].value.as_deref(), Some("y"));

        let atom = el(
            id::CHAPTER_ATOM,
            &[
                el(id::CHAPTER_UID, &[1]),
                el(id::CHAPTER_TIME_START, &[0]),
                el(id::CHAPTER_DISPLAY, &el(id::CHAP_STRING, b"Intro")),
            ]
            .concat(),
        );
        let chapters = parse_chapters(&el(id::EDITION_ENTRY, &atom)).unwrap();
        assert_eq!(chapters[0].title.as_deref(), Some("Intro"));
        assert_eq!(chapters[0].start, Some(0));
        assert_eq!(chapters[0].end, None);
    }

    #[test]
    fn parses_seek_heads_and_cues() {
        let seek = el(
            id::SEEK,
            &[
                el(id::SEEK_ID, &[0x15, 0x49, 0xA9, 0x66]),
                el(id::SEEK_POSITION, &[0x40]),
            ]
            .concat(),
        );
        assert_eq!(parse_seek_head(&seek), [(id::INFO, 0x40)]);
        assert!(valid_seek_id(id::INFO));
        assert!(valid_seek_id(id::CUE_POINT));
        assert!(!valid_seek_id(0x0015_49A9));
        let point = |pos: u8| {
            el(
                id::CUE_POINT,
                &el(
                    id::CUE_TRACK_POSITIONS,
                    &el(id::CUE_CLUSTER_POSITION, &[pos]),
                ),
            )
        };
        assert_eq!(
            parse_cues(&[point(3), point(9), point(5)].concat()),
            Some(9)
        );
        assert_eq!(parse_cues(&[]), None);
    }
}
