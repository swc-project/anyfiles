//! The tag model: normalized tags, pictures, and the native tag blocks.

use std::collections::{BTreeMap, HashMap};

use crate::text::leading_number;

macro_rules! define_ids {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $(#[$doc:meta])* $variant:ident => $id:literal, )*
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[non_exhaustive]
        pub enum $name {
            $( $(#[$doc])* $variant, )*
        }

        impl $name {
            /// Every value, in the order of declaration.
            pub const ALL: &'static [$name] = &[$($name::$variant),*];

            /// Returns the stable identifier.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $id,)*
                }
            }

            /// Returns the value of a stable identifier.
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($id => Some($name::$variant),)*
                    _ => None,
                }
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                self.as_str()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

pub(crate) use define_ids;

define_ids! {
    /// A normalized tag key. The same key has the same meaning in every tag
    /// format. The identifiers are stable: a key is never renamed or removed.
    pub enum TagKey {
        /// The title of the track.
        Title => "title",
        /// The artist of the track.
        Artist => "artist",
        /// The title of the album.
        Album => "album",
        /// The artist of the album.
        AlbumArtist => "album-artist",
        /// The number of the track on its disc.
        TrackNumber => "track-number",
        /// The number of tracks on the disc.
        TrackTotal => "track-total",
        /// The number of the disc.
        DiscNumber => "disc-number",
        /// The number of discs.
        DiscTotal => "disc-total",
        /// The release date, as the file stores it, for example `2024` or
        /// `2024-05-01`.
        Date => "date",
        /// The genre.
        Genre => "genre",
        /// The composer.
        Composer => "composer",
        /// A comment.
        Comment => "comment",
        /// The lyrics.
        Lyrics => "lyrics",
        /// `1` when the track is part of a compilation.
        Compilation => "compilation",
        /// The beats per minute.
        Bpm => "bpm",
        /// The International Standard Recording Code.
        Isrc => "isrc",
        /// The copyright notice.
        Copyright => "copyright",
        /// The publisher or the record label.
        Publisher => "publisher",
        /// The software that encoded the file.
        Encoder => "encoder",
    }
}

/// Normalized tags: each key has one or more values, in the order of the
/// file.
pub type TagMap = BTreeMap<TagKey, Vec<String>>;

/// Adds `value` to `key`. Removes NUL characters and white space at the end,
/// and ignores an empty value.
pub(crate) fn push(tags: &mut TagMap, key: TagKey, value: &str) {
    let value = crate::text::trim_end(value);
    if !value.is_empty() {
        tags.entry(key).or_default().push(value.to_owned());
    }
}

/// Adds a value of the form `"3"` or `"3/12"` to a number key and a total
/// key.
pub(crate) fn push_pair(tags: &mut TagMap, number: TagKey, total: TagKey, value: &str) {
    match value.split_once('/') {
        Some((n, t)) => {
            push(tags, number, n.trim());
            push(tags, total, t.trim());
        }
        None => push(tags, number, value.trim()),
    }
}

/// The type of a picture, from the picture types of ID3v2 `APIC` frames and
/// FLAC `PICTURE` blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PictureType {
    /// Other.
    Other,
    /// A 32x32 PNG file icon.
    FileIcon,
    /// Another file icon.
    OtherFileIcon,
    /// The front cover.
    FrontCover,
    /// The back cover.
    BackCover,
    /// A leaflet page.
    Leaflet,
    /// The media, for example the label side of a CD.
    Media,
    /// The lead artist or the soloist.
    LeadArtist,
    /// The artist or the performer.
    Artist,
    /// The conductor.
    Conductor,
    /// The band or the orchestra.
    Band,
    /// The composer.
    Composer,
    /// The lyricist.
    Lyricist,
    /// The recording location.
    RecordingLocation,
    /// A picture taken during the recording.
    DuringRecording,
    /// A picture taken during the performance.
    DuringPerformance,
    /// A screen capture of a movie or a video.
    ScreenCapture,
    /// A bright colored fish.
    BrightColoredFish,
    /// An illustration.
    Illustration,
    /// The logo of the band or the artist.
    BandLogo,
    /// The logo of the publisher or the studio.
    PublisherLogo,
}

impl PictureType {
    const BY_NUMBER: [PictureType; 21] = [
        Self::Other,
        Self::FileIcon,
        Self::OtherFileIcon,
        Self::FrontCover,
        Self::BackCover,
        Self::Leaflet,
        Self::Media,
        Self::LeadArtist,
        Self::Artist,
        Self::Conductor,
        Self::Band,
        Self::Composer,
        Self::Lyricist,
        Self::RecordingLocation,
        Self::DuringRecording,
        Self::DuringPerformance,
        Self::ScreenCapture,
        Self::BrightColoredFish,
        Self::Illustration,
        Self::BandLogo,
        Self::PublisherLogo,
    ];

    /// Returns the type of a picture type number of ID3v2 and FLAC. An
    /// unknown number is [`PictureType::Other`].
    pub fn from_number(number: u32) -> Self {
        usize::try_from(number)
            .ok()
            .and_then(|n| Self::BY_NUMBER.get(n))
            .copied()
            .unwrap_or(Self::Other)
    }

    /// Returns the stable identifier, for example `"front-cover"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Other => "other",
            Self::FileIcon => "file-icon",
            Self::OtherFileIcon => "other-file-icon",
            Self::FrontCover => "front-cover",
            Self::BackCover => "back-cover",
            Self::Leaflet => "leaflet",
            Self::Media => "media",
            Self::LeadArtist => "lead-artist",
            Self::Artist => "artist",
            Self::Conductor => "conductor",
            Self::Band => "band",
            Self::Composer => "composer",
            Self::Lyricist => "lyricist",
            Self::RecordingLocation => "recording-location",
            Self::DuringRecording => "during-recording",
            Self::DuringPerformance => "during-performance",
            Self::ScreenCapture => "screen-capture",
            Self::BrightColoredFish => "bright-colored-fish",
            Self::Illustration => "illustration",
            Self::BandLogo => "band-logo",
            Self::PublisherLogo => "publisher-logo",
        }
    }
}

/// A picture in a tag, for example the front cover.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Picture {
    /// The type of the picture.
    pub picture_type: PictureType,
    /// The MIME type of the picture. When the tag does not give it, the MIME
    /// type that `anyfiles` detects, or an empty string.
    pub mime_type: String,
    /// The description of the picture. Often empty.
    pub description: String,
    /// The size of the picture data in bytes.
    pub size: u64,
    /// The picture data, when the options ask for it.
    pub data: Option<Vec<u8>>,
    // A directly addressable payload. Cleared before returning to the caller.
    pub(crate) payload_offset: Option<u64>,
}

impl Picture {
    /// Makes a picture. Detects the MIME type from `data` when `mime_type` is
    /// empty or not a MIME type. Keeps `data` only when `keep_data` is true.
    pub(crate) fn new(
        picture_type: PictureType,
        mime_type: String,
        description: String,
        data: &[u8],
        keep_data: bool,
    ) -> Self {
        Self {
            picture_type,
            mime_type: picture_mime_type(mime_type, data),
            description,
            size: data.len() as u64,
            data: keep_data.then(|| data.to_vec()),
            payload_offset: None,
        }
    }
}

/// Returns `mime_type` when it is a MIME type, and the MIME type that
/// `anyfiles` detects from `data` otherwise.
pub(crate) fn picture_mime_type(mime_type: String, data: &[u8]) -> String {
    let mime_type = match mime_type.to_ascii_lowercase().as_str() {
        // ID3v2.2 image formats and short forms.
        "jpg" | "jpeg" | "image/jpg" => "image/jpeg".to_owned(),
        "png" => "image/png".to_owned(),
        _ => mime_type,
    };
    let essence = mime_type.split(';').next().unwrap_or_default().trim();
    let token = |part: &str| {
        !part.is_empty()
            && part != "*"
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^`_|~".contains(&byte))
    };
    if essence
        .split_once('/')
        .is_some_and(|(kind, subtype)| token(kind) && token(subtype))
    {
        return mime_type;
    }
    anyfiles::image::detect(data).map_or_else(String::new, |format| format.mime_type().to_owned())
}

define_ids! {
    /// The kind of a tag block.
    pub enum TagBlockKind {
        /// An ID3v2 tag: in MP3 files, and in `id3 ` chunks of WAV and AIFF
        /// files.
        Id3v2 => "id3v2",
        /// An ID3v1 tag at the end of an MP3 file.
        Id3v1 => "id3v1",
        /// An APEv1 or APEv2 tag at the end of an MP3 file.
        Ape => "ape",
        /// A Vorbis comment: in FLAC, Ogg Vorbis, Opus, and Speex files.
        VorbisComment => "vorbis-comment",
        /// The `ilst` box of an MP4 file.
        Mp4Ilst => "mp4-ilst",
        /// The `LIST` `INFO` chunk of a WAV file.
        RiffInfo => "riff-info",
        /// The text chunks of an AIFF file: `NAME`, `AUTH`, `(c) `, and
        /// `ANNO`.
        AiffText => "aiff-text",
    }
}

impl TagBlockKind {
    /// The priority of the block when tags of more than one block have the
    /// same key. A smaller value wins.
    const fn priority(self) -> u8 {
        match self {
            Self::Id3v2 | Self::VorbisComment | Self::Mp4Ilst => 0,
            Self::Ape => 1,
            Self::RiffInfo | Self::AiffText => 2,
            Self::Id3v1 => 3,
        }
    }
}

/// A text entry of a tag block, with the key that the format uses.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TagEntry {
    /// The native key, for example `TIT2`, `TXXX:REPLAYGAIN_TRACK_GAIN`,
    /// `TITLE`, `©nam`, or `INAM`.
    pub key: String,
    /// The values.
    pub values: Vec<String>,
}

/// A tag block in the file, with its text entries in the order of the file.
/// Binary entries, for example pictures, are not in `entries`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TagBlock {
    /// The kind of the block.
    pub kind: TagBlockKind,
    /// The version of the tag format, for example `2.4` for ID3v2.4.
    pub version: Option<String>,
    /// The text entries.
    pub entries: Vec<TagEntry>,
}

impl TagBlock {
    pub(crate) fn new(kind: TagBlockKind, version: Option<String>) -> Self {
        Self {
            kind,
            version,
            entries: Vec::new(),
        }
    }
}

/// A parsed tag block: the native block, its normalized tags, and its
/// pictures.
#[derive(Debug)]
pub(crate) struct ParsedBlock {
    pub(crate) block: TagBlock,
    pub(crate) tags: TagMap,
    pub(crate) pictures: Vec<Picture>,
    /// The index of the entry of each key in `block.entries`.
    entry_index: HashMap<String, usize>,
}

impl ParsedBlock {
    pub(crate) fn new(kind: TagBlockKind, version: Option<String>) -> Self {
        Self {
            block: TagBlock::new(kind, version),
            tags: TagMap::new(),
            pictures: Vec::new(),
            entry_index: HashMap::new(),
        }
    }

    /// Adds `values` to the entry of the block with `key`, or adds an
    /// entry. Ignores empty values.
    pub(crate) fn push_entry(&mut self, key: &str, values: impl IntoIterator<Item = String>) {
        let values: Vec<String> = values
            .into_iter()
            .map(|v| crate::text::trim_end(&v).to_owned())
            .filter(|v| !v.is_empty())
            .collect();
        if values.is_empty() {
            return;
        }
        let entries = &mut self.block.entries;
        match self.entry_index.get(key) {
            Some(&i) => entries[i].values.extend(values),
            None => {
                self.entry_index.insert(key.to_owned(), entries.len());
                entries.push(TagEntry {
                    key: key.to_owned(),
                    values,
                });
            }
        }
    }
}

/// The tags of a file, merged from its tag blocks.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Tags {
    pub(crate) tags: TagMap,
    pub(crate) pictures: Vec<Picture>,
    pub(crate) blocks: Vec<TagBlock>,
}

/// Merges the blocks of a file, in the order of the file. For each key, the
/// values come from the block with the highest priority that has the key:
/// ID3v2, Vorbis comment, and MP4 first, then APE, then RIFF and AIFF text,
/// then ID3v1. The pictures of every block are kept.
pub(crate) fn merge(blocks: Vec<ParsedBlock>) -> Tags {
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    order.sort_by_key(|&i| blocks[i].block.kind.priority());
    let mut tags = TagMap::new();
    for &i in &order {
        for (key, values) in &blocks[i].tags {
            tags.entry(*key).or_insert_with(|| values.clone());
        }
    }
    let mut result = Tags {
        tags,
        ..Tags::default()
    };
    for block in blocks {
        result.pictures.extend(block.pictures);
        result.blocks.push(block.block);
    }
    result
}

/// The common tags as single values, for code that needs one value of each
/// tag. Each field is the first value of its key in the [`TagMap`].
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct CommonTags {
    /// The title of the track.
    pub title: Option<String>,
    /// The artist of the track.
    pub artist: Option<String>,
    /// The title of the album.
    pub album: Option<String>,
    /// The artist of the album.
    pub album_artist: Option<String>,
    /// The number of the track on its disc.
    pub track_number: Option<u32>,
    /// The number of tracks on the disc.
    pub track_total: Option<u32>,
    /// The number of the disc.
    pub disc_number: Option<u32>,
    /// The number of discs.
    pub disc_total: Option<u32>,
    /// The release date, as the file stores it.
    pub date: Option<String>,
    /// The year of the release date: its first four digits.
    pub year: Option<u32>,
    /// The genre.
    pub genre: Option<String>,
    /// The composer.
    pub composer: Option<String>,
    /// A comment.
    pub comment: Option<String>,
    /// The lyrics.
    pub lyrics: Option<String>,
    /// True when the track is part of a compilation.
    pub compilation: Option<bool>,
    /// The beats per minute.
    pub bpm: Option<f64>,
    /// The International Standard Recording Code.
    pub isrc: Option<String>,
    /// The copyright notice.
    pub copyright: Option<String>,
    /// The publisher or the record label.
    pub publisher: Option<String>,
    /// The software that encoded the file.
    pub encoder: Option<String>,
}

impl CommonTags {
    /// Takes the first value of each key of `tags`.
    pub fn from_tags(tags: &TagMap) -> Self {
        let text = |key| tags.get(&key).and_then(|v| v.first()).cloned();
        let number = |key| text(key).as_deref().and_then(leading_number);
        let date = text(TagKey::Date);
        let year = date.as_deref().and_then(|date| {
            let digits = date.get(..4)?;
            digits
                .bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| digits.parse().ok())?
        });
        Self {
            title: text(TagKey::Title),
            artist: text(TagKey::Artist),
            album: text(TagKey::Album),
            album_artist: text(TagKey::AlbumArtist),
            track_number: number(TagKey::TrackNumber),
            track_total: number(TagKey::TrackTotal),
            disc_number: number(TagKey::DiscNumber),
            disc_total: number(TagKey::DiscTotal),
            date,
            year,
            genre: text(TagKey::Genre),
            composer: text(TagKey::Composer),
            comment: text(TagKey::Comment),
            lyrics: text(TagKey::Lyrics),
            compilation: text(TagKey::Compilation).and_then(|v| {
                match v.trim().to_ascii_lowercase().as_str() {
                    "1" | "true" | "yes" => Some(true),
                    "0" | "false" | "no" => Some(false),
                    _ => None,
                }
            }),
            // `f64::from_str` also accepts words such as "nan" and "inf".
            bpm: text(TagKey::Bpm)
                .and_then(|v| v.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite()),
            isrc: text(TagKey::Isrc),
            copyright: text(TagKey::Copyright),
            publisher: text(TagKey::Publisher),
            encoder: text(TagKey::Encoder),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_stable_ids() {
        for &key in TagKey::ALL {
            assert_eq!(TagKey::from_name(key.as_str()), Some(key));
        }
        assert_eq!(TagKey::AlbumArtist.as_str(), "album-artist");
        assert_eq!(PictureType::from_number(3), PictureType::FrontCover);
        assert_eq!(PictureType::from_number(20).as_str(), "publisher-logo");
        assert_eq!(PictureType::from_number(99), PictureType::Other);
    }

    #[test]
    fn splits_pairs() {
        let mut tags = TagMap::new();
        push_pair(
            &mut tags,
            TagKey::TrackNumber,
            TagKey::TrackTotal,
            " 3 / 12",
        );
        push_pair(&mut tags, TagKey::DiscNumber, TagKey::DiscTotal, "1");
        push(&mut tags, TagKey::Title, "\0 ");
        assert_eq!(tags[&TagKey::TrackNumber], ["3"]);
        assert_eq!(tags[&TagKey::TrackTotal], ["12"]);
        assert_eq!(tags[&TagKey::DiscNumber], ["1"]);
        assert!(!tags.contains_key(&TagKey::DiscTotal));
        assert!(!tags.contains_key(&TagKey::Title));
    }

    #[test]
    fn merges_by_priority() {
        let mut v1 = ParsedBlock::new(TagBlockKind::Id3v1, None);
        push(&mut v1.tags, TagKey::Title, "short");
        push(&mut v1.tags, TagKey::Genre, "Rock");
        let mut v2 = ParsedBlock::new(TagBlockKind::Id3v2, None);
        push(&mut v2.tags, TagKey::Title, "long title");
        let tags = merge(vec![v1, v2]);
        assert_eq!(tags.tags[&TagKey::Title], ["long title"]);
        assert_eq!(tags.tags[&TagKey::Genre], ["Rock"]);
        assert_eq!(tags.blocks[0].kind, TagBlockKind::Id3v1);
    }

    #[test]
    fn makes_common_tags() {
        let mut tags = TagMap::new();
        push(&mut tags, TagKey::Artist, "A");
        push(&mut tags, TagKey::Artist, "B");
        push(&mut tags, TagKey::TrackNumber, "04");
        push(&mut tags, TagKey::Date, "2024-05-01");
        push(&mut tags, TagKey::Compilation, "1");
        push(&mut tags, TagKey::Bpm, "120.5");
        let common = CommonTags::from_tags(&tags);
        assert_eq!(common.artist.as_deref(), Some("A"));
        assert_eq!(common.track_number, Some(4));
        assert_eq!(common.year, Some(2024));
        assert_eq!(common.compilation, Some(true));
        assert_eq!(common.bpm, Some(120.5));
        for word in ["nan", "inf", "-Infinity"] {
            let mut tags = TagMap::new();
            push(&mut tags, TagKey::Bpm, word);
            assert_eq!(CommonTags::from_tags(&tags).bpm, None, "{word}");
        }
        assert_eq!(common.title, None);
    }

    #[test]
    fn detects_picture_types() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        let picture = Picture::new(
            PictureType::FrontCover,
            String::new(),
            String::new(),
            png,
            false,
        );
        assert_eq!(picture.mime_type, "image/png");
        assert_eq!(picture.size, 16);
        assert_eq!(picture.data, None);
        assert_eq!(picture_mime_type("JPG".into(), b""), "image/jpeg");
        assert_eq!(picture_mime_type("-->".into(), b""), "");
        for malformed in ["image/", "/png", "image/p ng", "image/png/extra", "image/*"] {
            assert_eq!(picture_mime_type(malformed.into(), png), "image/png");
        }
        for declared in [
            "image/jpeg",
            "IMAGE/SVG+XML",
            "image/vnd.icon; charset=utf-8",
        ] {
            assert_eq!(picture_mime_type(declared.into(), png), declared);
        }
    }
}
