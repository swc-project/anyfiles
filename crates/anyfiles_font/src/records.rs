//! Data returned by the font inspection functions.

use serde::Serialize;
use std::collections::BTreeMap;

/// A source glyph and its nominal character mappings.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NominalGlyph {
    /// How the cmap resolved the requested variation sequence.
    pub variation: Option<String>,
    /// Original glyph ID, or None for a missing character.
    pub id: Option<u32>,
    /// Decoded display name when available.
    pub name: Option<String>,
    /// Nominal horizontal advance in design units.
    pub advance_width: Option<f64>,
    /// Unicode scalar values for this record.
    pub code_points: Vec<u32>,
}

/// Features offered by an OpenType language system.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutRecord {
    /// OpenType layout table tag.
    pub table: String,
    /// Four-byte script tag.
    pub script: String,
    /// Language identifier, when one is available.
    pub language: Option<String>,
    /// Feature required by the language system.
    pub required_feature: Option<String>,
    /// OpenType feature tags.
    pub features: Vec<String>,
}

/// Palette colors and optional labels in CPAL order.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontPalette {
    /// Zero-based source index.
    pub index: usize,
    /// Raw flags from the source table.
    pub flags: u32,
    /// Identifier in the name table.
    pub name_id: Option<u16>,
    /// Packed RGBA colors in source order.
    pub colors: Vec<u32>,
    /// Optional name ID for each palette entry.
    pub entry_name_ids: Vec<Option<u16>>,
}

/// A design axis declared by STAT.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatAxis {
    /// STAT axis ordering.
    pub ordering: u16,
    /// Identifier in the name table.
    pub name_id: u16,
    /// Four-byte OpenType tag.
    pub tag: String,
}

/// A design-space coordinate in a STAT value record.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatCoordinate {
    /// Index into the STAT axis list.
    pub axis_index: u16,
    /// Value stored by this record.
    pub value: f64,
}

/// One named style attribute.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatValue {
    /// Format of the source data.
    pub format: u16,
    /// Identifier in the name table.
    pub name_id: u16,
    /// Raw flags from the source table.
    pub flags: u32,
    /// Axis coordinates in design units.
    pub coordinates: Vec<StatCoordinate>,
    /// Lower bound of a format 2 range.
    pub range_min: Option<f64>,
    /// Upper bound of a format 2 range.
    pub range_max: Option<f64>,
    /// Linked coordinate of a format 3 value.
    pub linked_value: Option<f64>,
}

/// Style attributes and axis ordering.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontStat {
    /// Name ID for elided axis values.
    pub fallback_name_id: Option<u16>,
    /// Axes in source order.
    pub axes: Vec<StatAxis>,
    /// Named style attributes in source order.
    pub values: Vec<StatValue>,
}

/// Localized names identifying a collection member.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontFace {
    /// Localized family name from name ID 1.
    pub legacy_family_name: Option<String>,
    /// Localized subfamily name from name ID 2.
    pub legacy_subfamily_name: Option<String>,
    /// Zero-based source index.
    pub index: usize,
    /// PostScript name when present.
    pub postscript_name: Option<String>,
    /// Localized typographic family with legacy fallback.
    pub family_name: Option<String>,
    /// Localized typographic style with legacy fallback.
    pub subfamily_name: Option<String>,
}

/// One naming record with its original platform identifiers.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NameRecord {
    /// Identifier in the name table.
    pub name_id: u16,
    /// Original naming platform.
    pub platform_id: u16,
    /// Original platform encoding.
    pub encoding_id: u16,
    /// Original platform language identifier.
    pub language_id: u16,
    /// Language identifier, when one is available.
    pub language: Option<String>,
    /// Value stored by this record.
    pub value: Option<String>,
}

/// The design range of a variation axis.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontAxis {
    /// Four-byte OpenType tag.
    pub tag: String,
    /// Identifier in the name table.
    pub name_id: u16,
    /// Decoded display name when available.
    pub name: Option<String>,
    /// Minimum design coordinate.
    pub min: f64,
    /// Default design coordinate.
    pub default: f64,
    /// Maximum design coordinate.
    pub max: f64,
    /// Whether the axis is hidden from font selection interfaces.
    pub hidden: bool,
}

/// A named location in a variable font.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontInstance {
    /// Decoded display name when available.
    pub name: Option<String>,
    /// Identifier in the name table.
    pub name_id: u16,
    /// PostScript name when present.
    pub postscript_name: Option<String>,
    /// Axis coordinates in design units.
    pub coordinates: BTreeMap<String, f64>,
}

/// Metadata for one selected face.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontInfo {
    /// Catalog family selected with the FontTools name preference.
    pub best_family_name: Option<String>,
    /// Catalog style selected with the FontTools name preference.
    pub best_subfamily_name: Option<String>,
    /// Catalog full name selected with the FontTools name preference.
    pub best_full_name: Option<String>,
    /// OS/2 typographic ascender.
    pub typo_ascent: Option<i16>,
    /// OS/2 typographic descender.
    pub typo_descent: Option<i16>,
    /// OS/2 typographic line gap.
    pub typo_line_gap: Option<i16>,
    /// Windows ascent in design units.
    pub win_ascent: Option<u16>,
    /// Windows descent in design units.
    pub win_descent: Option<u16>,
    /// Raw OS/2 style selection flags.
    pub fs_selection: Option<u16>,
    /// Signed OS/2 family class.
    pub family_class: Option<i16>,
    /// Whether the post table declares a monospaced font.
    pub fixed_pitch: Option<bool>,
    /// Whether OS/2 requests typographic line metrics.
    pub use_typo_metrics: Option<bool>,
    /// Ten-byte PANOSE classification.
    pub panose: Option<Vec<u8>>,
    /// Positive ascent from the selected line metrics.
    pub effective_ascent: i32,
    /// Negative descent from the selected line metrics.
    pub effective_descent: i32,
    /// Line gap from the selected line metrics.
    pub effective_line_gap: i32,
    /// Fixed-point revision from head.
    pub font_revision: f64,
    /// Creation time in seconds since 1904-01-01 UTC.
    pub created: i64,
    /// Modification time in seconds since 1904-01-01 UTC.
    pub modified: i64,
    /// Declared design languages in source order.
    pub design_languages: Vec<String>,
    /// Declared supported languages in source order.
    pub supported_languages: Vec<String>,
    /// Script and language systems from GSUB and GPOS.
    pub layout: Vec<LayoutRecord>,
    /// Style attributes, when the face has a STAT table.
    pub stat: Option<FontStat>,
    /// Color palettes requested by the caller.
    pub palettes: Vec<FontPalette>,
    /// Selected collection member.
    pub face: FontFace,
    /// Format of the source data.
    pub format: String,
    /// Outline technology of the selected face, if it has outline tables.
    pub outline: Option<String>,
    /// Localized full name from name ID 4.
    pub full_name: Option<String>,
    /// Localized version string from name ID 5.
    pub version: Option<String>,
    /// Localized copyright string from name ID 0.
    pub copyright: Option<String>,
    /// Naming records in source order.
    pub names: Vec<NameRecord>,
    /// Design units in one em.
    pub units_per_em: u16,
    /// Number of glyphs in the face.
    pub num_glyphs: u32,
    /// Horizontal header ascender.
    pub ascent: i16,
    /// Horizontal header descender.
    pub descent: i16,
    /// Horizontal header line gap.
    pub line_gap: i16,
    /// Underline position from post.
    pub underline_position: Option<i16>,
    /// Underline thickness from post.
    pub underline_thickness: Option<i16>,
    /// Italic angle in degrees.
    pub italic_angle: Option<f64>,
    /// OS/2 capital-letter height when defined.
    pub cap_height: Option<i16>,
    /// OS/2 lowercase x-height when defined.
    pub x_height: Option<i16>,
    /// Minimum x, minimum y, maximum x and maximum y.
    pub bbox: [i16; 4],
    /// OS/2 weight class.
    pub weight_class: Option<u16>,
    /// OS/2 width class.
    pub width_class: Option<u16>,
    /// Whether the face is italic.
    pub italic: bool,
    /// Raw OS/2 embedding permission flags.
    pub embedding_flags: Option<u16>,
    /// Axes in source order.
    pub axes: Vec<FontAxis>,
    /// Named instances in source order.
    pub instances: Vec<FontInstance>,
    /// OpenType feature tags.
    pub features: Vec<String>,
    /// Sorted tags of the selected face.
    pub tables: Vec<String>,
}

/// Supported base characters for a variation selector.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VariationCoverage {
    /// Unicode variation selector.
    pub selector: u32,
    /// Sorted inclusive ranges of Unicode scalar values.
    pub ranges: Vec<(u32, u32)>,
}

/// Nominal and variation-sequence character coverage.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontCoverage {
    /// Sorted inclusive ranges of Unicode scalar values.
    pub ranges: Vec<(u32, u32)>,
    /// Coverage grouped by variation selector.
    pub variations: Vec<VariationCoverage>,
}

/// Nominal coverage of a sample, before shaping or subsetting.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontCoveragePlan {
    /// Covered scalar values as sorted inclusive ranges.
    pub ranges: Vec<(u32, u32)>,
    /// The CSS unicode-range value, or None when no character is covered.
    pub unicode_range: Option<String>,
    /// Distinct uncovered scalar values in ascending order.
    pub missing_code_points: Vec<u32>,
    /// Uncovered characters, including repetitions, in text order.
    pub fallback_text: String,
}
