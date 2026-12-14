//! Read, select and repackage OpenType fonts and collections.

#![deny(unsafe_code)]

mod collection;
mod glyphs;
mod layout;
mod metadata;
pub mod operations;
mod records;
mod subset;
mod woff2;
pub use glyphs::CmapPolicy;
pub use metadata::FontInfoOptions;
pub use records::*;
pub use subset::{AxisSetting, Missing, SubsetOptions};

use std::{
    collections::BTreeSet,
    fmt,
    fs::File,
    io::{self, Read},
    path::Path,
    sync::Arc,
};

use anyfiles::font::{FontFormat, detect};
use fontoxide_ttlib::{
    Flavor, Font, ReadOptions, Tag,
    sfnt::{SfntWriter, WoffLimits, read_ttc_header},
    tables::Name,
};

/// Maximum input size for one snapshot.
pub const MAX_INPUT: usize = 256 << 20;
/// Maximum expanded table data or output size.
pub const MAX_OUTPUT: usize = 512 << 20;

/// Bytes that the allocator may add to each small heap allocation.
const ALLOC_OVERHEAD: usize = 16;

/// The bytes that a result may still retain.
struct Budget(usize);

impl Budget {
    /// A budget of `limit` bytes.
    fn new(limit: usize) -> Self {
        Self(limit)
    }

    /// Reserve `bytes`, or fail with [`Error::Limit`] when too few remain.
    fn charge(&mut self, bytes: usize) -> Result<()> {
        self.0 = self.0.checked_sub(bytes).ok_or(Error::Limit)?;
        Ok(())
    }

    /// Reserve a heap allocation that holds `bytes`.
    fn charge_heap(&mut self, bytes: usize) -> Result<()> {
        self.charge(bytes.saturating_add(ALLOC_OVERHEAD))
    }
}

/// Failure reported by a font operation.
#[derive(Debug)]
pub enum Error {
    /// The source is malformed or truncated.
    Parse(String),
    /// The container or operation is unsupported.
    Unsupported(String),
    /// No unique face matches the supplied selector.
    Face(String),
    /// An argument has an invalid value.
    Value(String),
    /// The operation exceeds a byte limit.
    Limit,
    /// A file could not be read.
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(s) | Self::Unsupported(s) | Self::Face(s) | Self::Value(s) => {
                f.write_str(s)
            }
            Self::Limit => f.write_str("font exceeds the size limit"),
            Self::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl From<fontoxide_ttlib::Error> for Error {
    fn from(error: fontoxide_ttlib::Error) -> Self {
        if let fontoxide_ttlib::Error::TtLib(ref message) = error
            && message.contains("exceeds maximum allowed size")
        {
            return Self::Limit;
        }
        Self::Parse(error.to_string())
    }
}

/// An operation on a font.
pub type Result<T> = std::result::Result<T, Error>;

/// The requested container for a conversion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputFormat {
    /// Standalone SFNT, or TTC for a whole collection.
    Sfnt,
    /// WOFF 1.0.
    Woff,
    /// WOFF 2.0.
    Woff2,
}

impl OutputFormat {
    /// Parse a public output format identifier.
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "sfnt" => Ok(Self::Sfnt),
            "woff" => Ok(Self::Woff),
            "woff2" => Ok(Self::Woff2),
            _ => Err(Error::Value(format!("unknown output format: {value}"))),
        }
    }

    fn flavor(self) -> Option<Flavor> {
        match self {
            Self::Sfnt => None,
            Self::Woff => Some(Flavor::Woff),
            Self::Woff2 => Some(Flavor::Woff2),
        }
    }
}

/// Select one face by index or exact PostScript name.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(untagged)]
pub enum FaceSelector {
    /// Zero-based index.
    Index(usize),
    /// PostScript name from the name table.
    Name(String),
}

/// An immutable, shareable snapshot of a font file.
#[derive(Clone, Debug)]
pub struct FontFile {
    data: Arc<[u8]>,
    format: FontFormat,
    wrapped_collection: Option<Arc<[u8]>>,
    count: usize,
}

impl FontFile {
    /// Read a local file, enforcing the input limit while reading.
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).map_err(Error::Io)?;
        let size = file.metadata().map_err(Error::Io)?.len();
        if size > MAX_INPUT as u64 {
            return Err(Error::Limit);
        }
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(MAX_INPUT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(Error::Io)?;
        Self::from_bytes(bytes.into())
    }

    /// Open owned bytes and identify the outer container.
    pub fn from_bytes(data: Arc<[u8]>) -> Result<Self> {
        if data.len() > MAX_INPUT {
            return Err(Error::Limit);
        }
        let format = detect(&data).ok_or_else(|| Error::Parse("unrecognized font".into()))?;
        match format {
            FontFormat::Ttf
            | FontFormat::Otf
            | FontFormat::Ttc
            | FontFormat::Woff
            | FontFormat::Woff2 => {}
            _ => return Err(Error::Unsupported(format!("unsupported font: {format}"))),
        }
        let wrapped_collection =
            (format == FontFormat::Woff2 && data.get(4..8) == Some(b"ttcf")).then(|| data.clone());
        let data = if wrapped_collection.is_some() {
            woff2::decode_collection(&data)?.into()
        } else {
            if format == FontFormat::Woff2 {
                woff2::preflight(&data)?;
            }
            data
        };
        let count = if data.starts_with(b"ttcf") {
            let header = read_ttc_header(&data)?;
            header
                .offset_table2
                .as_ref()
                .unwrap_or(&header.offset_table)
                .len()
        } else {
            1
        };
        if count == 0 {
            return Err(Error::Parse("empty font collection".into()));
        }
        let file = Self {
            data,
            format,
            wrapped_collection,
            count,
        };
        file.load(0)?;
        Ok(file)
    }

    /// The detected format of the original source.
    pub fn format(&self) -> FontFormat {
        self.format
    }

    /// The number of faces, including the single face in a standalone font.
    pub fn face_count(&self) -> usize {
        self.count
    }

    fn load(&self, index: usize) -> Result<Font> {
        if index >= self.count {
            return Err(Error::Face(format!(
                "face {index} is outside the collection"
            )));
        }
        let font = Font::read(
            self.data.clone(),
            ReadOptions {
                font_number: Some(index),
                recalc_bboxes: false,
                recalc_timestamp: false,
                woff_limits: WoffLimits {
                    max_decompressed_size: Some(MAX_OUTPUT as u64),
                    max_metadata_size: Some(MAX_OUTPUT as u64),
                    max_compression_ratio: None,
                    min_ratio_check_size: 0,
                },
                ..ReadOptions::default()
            },
        )?;
        let reader = font.reader().expect("a loaded font has a reader");
        let mut size = 12 + reader.entries().len() as u64 * 16;
        let mut tags = BTreeSet::new();
        for entry in reader.entries() {
            size += u64::from(entry.orig_length).next_multiple_of(4);
            if size > MAX_OUTPUT as u64 {
                return Err(Error::Limit);
            }
            if !tags.insert(entry.tag) {
                return Err(Error::Parse("duplicate font table".into()));
            }
            if reader.flavor != Some(Flavor::Woff2)
                && u64::from(entry.offset) + u64::from(entry.length) > self.data.len() as u64
            {
                return Err(Error::Parse(format!("truncated {} table", entry.tag)));
            }
        }
        if !font.contains(Tag::new(b"head")) || !font.contains(Tag::new(b"maxp")) {
            return Err(Error::Parse("missing head or maxp table".into()));
        }
        Ok(font)
    }

    fn face_index(&self, face: Option<&FaceSelector>) -> Result<usize> {
        match face {
            None => Ok(0),
            Some(FaceSelector::Index(index)) => Ok(*index),
            Some(FaceSelector::Name(name)) => {
                let mut selected = None;
                for index in 0..self.count {
                    let mut font = self.load(index)?;
                    if font.get::<Name>()?.is_some_and(|t| {
                        t.names
                            .iter()
                            .any(|r| r.name_id == 6 && r.to_unicode().is_ok_and(|n| &n == name))
                    }) {
                        if selected.is_some() {
                            return Err(Error::Face(format!("ambiguous face name: {name}")));
                        }
                        // Reload to avoid recompiling the name table during conversion.
                        selected = Some(index);
                    }
                }
                selected.ok_or_else(|| Error::Face(format!("unknown face: {name}")))
            }
        }
    }

    /// Convert a whole font or extract a face as a standalone font.
    pub fn convert(&self, format: OutputFormat, face: Option<&FaceSelector>) -> Result<Vec<u8>> {
        self.convert_with_quality(format, face, None)
    }

    /// Convert with an explicit WOFF2 compression effort (0 to 11).
    /// Passing `None` keeps the default and can reuse an existing WOFF2 collection.
    pub fn convert_with_quality(
        &self,
        format: OutputFormat,
        face: Option<&FaceSelector>,
        woff2_quality: Option<u32>,
    ) -> Result<Vec<u8>> {
        let quality = compression_quality(format, woff2_quality)?;
        if face.is_none() && self.data.starts_with(b"ttcf") {
            return match format {
                OutputFormat::Sfnt => {
                    for i in 1..self.count {
                        self.load(i)?;
                    }
                    Ok(self.data.to_vec())
                }
                OutputFormat::Woff2 => match &self.wrapped_collection {
                    Some(original) if woff2_quality.is_none() => Ok(original.to_vec()),
                    _ => collection::encode(self, quality),
                },
                OutputFormat::Woff => {
                    Err(Error::Unsupported("select a face for WOFF1 output".into()))
                }
            };
        }
        let mut font = self.load(self.face_index(face)?)?;
        if face.is_some() {
            font.flavor_data = None;
        }
        write_font(&mut font, format, quality)
    }
}

fn compression_quality(format: OutputFormat, quality: Option<u32>) -> Result<u32> {
    match quality {
        None => Ok(8),
        Some(_) if format != OutputFormat::Woff2 => {
            Err(Error::Value("woff2Quality requires WOFF2 output".into()))
        }
        Some(q @ 0..=11) => Ok(q),
        Some(_) => Err(Error::Value("woff2Quality must be from 0 to 11".into())),
    }
}

fn write_font(font: &mut Font, format: OutputFormat, quality: u32) -> Result<Vec<u8>> {
    font.remove(Tag::new(b"DSIG"));
    font.flavor = format.flavor();
    if let Some(data) = font.flavor_data.as_mut() {
        data.flavor = font.flavor;
    }
    let tags = font.tags();
    let mut writer = SfntWriter::new(
        tags.len(),
        font.sfnt_version,
        font.flavor,
        font.flavor_data.clone(),
    );
    writer.set_woff2_compression(quality, None);
    let mut written = BTreeSet::new();
    let mut size = 12 + tags.len() * 16;
    for tag in tags {
        append_table(font, &mut writer, &mut written, &mut size, tag)?;
    }
    let bytes = writer.close()?;
    if bytes.len() > MAX_OUTPUT {
        return Err(Error::Limit);
    }
    Ok(bytes)
}

// Compiling outlines can update loca and head. Compile each table after its
// dependencies and account for its actual length before appending it.
fn append_table(
    font: &mut Font,
    writer: &mut SfntWriter,
    written: &mut BTreeSet<Tag>,
    size: &mut usize,
    tag: Tag,
) -> Result<()> {
    if !written.insert(tag) {
        return Ok(());
    }
    for &dependency in fontoxide_ttlib::table::dependencies(tag) {
        if font.contains(dependency) {
            append_table(font, writer, written, size, dependency)?;
        }
    }
    let data = font.table_data(tag)?;
    *size = size
        .checked_add(data.len().next_multiple_of(4))
        .filter(|&n| n <= MAX_OUTPUT)
        .ok_or(Error::Limit)?;
    writer.add(tag, &data)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use font_test_data::{NOTO_SANS_JP_CFF, VAZIRMATN_VAR, ttc::TTC};

    #[test]
    fn repackage_outlines() {
        for data in [NOTO_SANS_JP_CFF, VAZIRMATN_VAR] {
            let source = FontFile::from_bytes(data.into()).unwrap();
            for format in [OutputFormat::Woff, OutputFormat::Woff2] {
                let packed = source.convert(format, None).unwrap();
                let restored = FontFile::from_bytes(packed.into())
                    .unwrap()
                    .convert(OutputFormat::Sfnt, None)
                    .unwrap();
                let font = FontFile::from_bytes(restored.into()).unwrap();
                assert_eq!(source.format(), font.format());
                assert_eq!(
                    source.load(0).unwrap().glyph_count().unwrap(),
                    font.load(0).unwrap().glyph_count().unwrap()
                );
            }
        }
    }

    #[test]
    fn collection_keeps_every_member_or_extracts_one() {
        let source = FontFile::from_bytes(TTC.into()).unwrap();
        assert!(source.face_count() > 1);
        let packed = source.convert(OutputFormat::Woff2, None).unwrap();
        let restored = FontFile::from_bytes(packed.into()).unwrap();
        assert_eq!(source.face_count(), restored.face_count());
        for i in 0..source.face_count() {
            let face = Some(FaceSelector::Index(i));
            let single = restored.convert(OutputFormat::Sfnt, face.as_ref()).unwrap();
            let font = FontFile::from_bytes(single.into()).unwrap();
            assert_eq!(font.face_count(), 1);
            assert_eq!(
                font.load(0).unwrap().glyph_count().unwrap(),
                source.load(i).unwrap().glyph_count().unwrap()
            );
        }
        assert!(matches!(
            source.convert(OutputFormat::Woff, None),
            Err(Error::Unsupported(_))
        ));
    }
}
