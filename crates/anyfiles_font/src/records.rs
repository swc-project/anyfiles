//! Data returned by the font inspection functions.

use serde::Serialize;
use std::collections::BTreeMap;

/// A source glyph and its nominal character mappings.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NominalGlyph {
    pub variation: Option<String>,
    pub id: Option<u32>,
    pub name: Option<String>,
    pub advance_width: Option<f64>,
    pub code_points: Vec<u32>,
}

/// Features offered by an OpenType language system.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutRecord {
    pub table: String,
    pub script: String,
    pub language: Option<String>,
    pub required_feature: Option<String>,
    pub features: Vec<String>,
}

/// Palette colors and optional labels in CPAL order.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontPalette {
    pub index: usize,
    pub flags: u32,
    pub name_id: Option<u16>,
    pub colors: Vec<u32>,
    pub entry_name_ids: Vec<Option<u16>>,
}

/// A design axis declared by STAT.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatAxis {
    pub ordering: u16,
    pub name_id: u16,
    pub tag: String,
}

/// A design-space coordinate in a STAT value record.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatCoordinate {
    pub axis_index: u16,
    pub value: f64,
}

/// One named style attribute.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatValue {
    pub format: u16,
    pub name_id: u16,
    pub flags: u32,
    pub coordinates: Vec<StatCoordinate>,
    pub range_min: Option<f64>,
    pub range_max: Option<f64>,
    pub linked_value: Option<f64>,
}

/// Style attributes and axis ordering.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontStat {
    pub fallback_name_id: Option<u16>,
    pub axes: Vec<StatAxis>,
    pub values: Vec<StatValue>,
}

/// Localized names identifying a collection member.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontFace {
    pub legacy_family_name: Option<String>,
    pub legacy_subfamily_name: Option<String>,
    pub index: usize,
    pub postscript_name: Option<String>,
    pub family_name: Option<String>,
    pub subfamily_name: Option<String>,
}

/// One naming record with its original platform identifiers.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NameRecord {
    pub name_id: u16,
    pub platform_id: u16,
    pub encoding_id: u16,
    pub language_id: u16,
    pub language: Option<String>,
    pub value: Option<String>,
}

/// The design range of a variation axis.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontAxis {
    pub tag: String,
    pub name_id: u16,
    pub name: Option<String>,
    pub min: f64,
    pub default: f64,
    pub max: f64,
    pub hidden: bool,
}

/// A named location in a variable font.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontInstance {
    pub name: Option<String>,
    pub name_id: u16,
    pub postscript_name: Option<String>,
    pub coordinates: BTreeMap<String, f64>,
}

/// Metadata for one selected face.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontInfo {
    pub best_family_name: Option<String>,
    pub best_subfamily_name: Option<String>,
    pub best_full_name: Option<String>,
    pub typo_ascent: Option<i16>,
    pub typo_descent: Option<i16>,
    pub typo_line_gap: Option<i16>,
    pub win_ascent: Option<u16>,
    pub win_descent: Option<u16>,
    pub fs_selection: Option<u16>,
    pub family_class: Option<i16>,
    pub fixed_pitch: Option<bool>,
    pub use_typo_metrics: Option<bool>,
    pub panose: Option<Vec<u8>>,
    pub effective_ascent: i32,
    pub effective_descent: i32,
    pub effective_line_gap: i32,
    pub font_revision: f64,
    pub created: i64,
    pub modified: i64,
    pub design_languages: Vec<String>,
    pub supported_languages: Vec<String>,
    pub layout: Vec<LayoutRecord>,
    pub stat: Option<FontStat>,
    pub palettes: Vec<FontPalette>,
    pub face: FontFace,
    pub format: String,
    pub outline: String,
    pub full_name: Option<String>,
    pub version: Option<String>,
    pub copyright: Option<String>,
    pub names: Vec<NameRecord>,
    pub units_per_em: u16,
    pub num_glyphs: u32,
    pub ascent: i16,
    pub descent: i16,
    pub line_gap: i16,
    pub underline_position: Option<i16>,
    pub underline_thickness: Option<i16>,
    pub italic_angle: Option<f64>,
    pub cap_height: Option<i16>,
    pub x_height: Option<i16>,
    pub bbox: [i16; 4],
    pub weight_class: Option<u16>,
    pub width_class: Option<u16>,
    pub italic: bool,
    pub embedding_flags: Option<u16>,
    pub axes: Vec<FontAxis>,
    pub instances: Vec<FontInstance>,
    pub features: Vec<String>,
    pub tables: Vec<String>,
}

/// Supported base characters for a variation selector.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VariationCoverage {
    pub selector: u32,
    pub ranges: Vec<(u32, u32)>,
}

/// Nominal and variation-sequence character coverage.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FontCoverage {
    pub ranges: Vec<(u32, u32)>,
    pub variations: Vec<VariationCoverage>,
}
