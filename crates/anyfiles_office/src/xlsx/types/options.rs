use std::collections::BTreeMap;
use std::path::PathBuf;

use super::objects::{XlsxChart, XlsxObject, XlsxRule};
use super::values::{
    XlsxColumnSpan, XlsxFormulaGroup, XlsxScalar, XlsxScannedRowLayout, XlsxStoredCell, XlsxStyle,
    XlsxValue,
};
use super::workbook::{
    SheetVisibility, XlsxBookView, XlsxCalculation, XlsxCoreProps, XlsxCustomPropValue,
    XlsxDefinedName, XlsxLayout, XlsxWorkbookProtection,
};
use crate::ooxml::{SpoolMode, Zip64Mode};
use crate::xlsx::address::{LongTextPolicy, SheetCollision};
use crate::xlsx::dates::{
    DateEpochMode, DateSystem, DurationMode, InvalidDatesMode, IsoTimeAnchor, LeapDay1900Mode,
    PrecisionMode,
};
use crate::xlsx::error::XlsxLimits;

/// A scanned or projected worksheet row (`XlsxRow`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxRow {
    /// One-based physical row index.
    pub index: u32,
    /// Projected row cell values.
    pub values: Vec<XlsxValue>,
    /// Source workbook date system.
    pub date_system: DateSystem,
    /// Physical cells with styles, links, notes, and source shared-string indexes (when `metadata: true`).
    pub cells: Option<Vec<XlsxStoredCell>>,
    /// Row layout metadata with required effective `hidden` (when `metadata: true`).
    pub layout: Option<XlsxScannedRowLayout>,
}

/// A sparse row retaining explicit column offsets (`XlsxSparseRow`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxSparseRow {
    /// One-based physical row index.
    pub index: u32,
    /// Zero-based offsets relative to the selected first column mapped to present values.
    pub values: BTreeMap<u32, XlsxValue>,
}

/// A header-keyed record (`XlsxRecord`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxRecord {
    /// One-based physical row index.
    pub index: u32,
    /// Ordered key-value entries.
    pub values: Vec<(String, XlsxValue)>,
}

/// Formula projection mode.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FormulaProjection {
    /// Return formula expressions (`formula`).
    #[default]
    Formula,
    /// Return cached formula results (`cached`).
    Cached,
}

/// Date projection mode.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DateProjection {
    /// Tagged `XlsxTemporal` serial (`serial`).
    #[default]
    Serial,
    /// Native JS `Date` / Python `date`/`datetime`/`time`/`timedelta` (`native`).
    Native,
    /// Unwrapped numeric Excel serial (`number`).
    Number,
}

/// Number projection mode.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NumberProjection {
    /// Binary64 native number (`native`).
    #[default]
    Native,
    /// Original XML numeric spelling as string (`text`).
    Text,
    /// Tagged `XlsxNumberToken` (`token`).
    Token,
}

/// Display format projection mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisplayFormatMode {
    /// Format every cell in invariant `en-US` Excel display text (`excel`).
    Excel,
    /// Format numeric and date-formatted serial cells; keep booleans and text literal (`numeric`).
    Numeric,
}

/// Row width projection mode.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WidthMode {
    /// Trim trailing blanks independently per row (`ragged`).
    #[default]
    Ragged,
    /// Pad each row through the declared worksheet dimension right bound (`declared`).
    Declared,
}

/// Cell/row projection options (`XlsxProjection`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxProjection {
    /// Date projection mode.
    pub dates: DateProjection,
    /// Additional exact format-code match treated as a date, or built-in short-date display mask.
    pub date_format: Option<String>,
    /// Number projection mode.
    pub numbers: NumberProjection,
    /// Trim whitespace after joining runs (`trim` vs `preserve`).
    pub trim_text: bool,
    /// Flatten rich text runs to plain text (`text` vs `runs`).
    pub flatten_rich_text: bool,
    /// Map Excel error cells to `null`/`None` (`null` vs `preserve`).
    pub errors_as_null: bool,
    /// Map empty strings to `null`/`None` (`null` vs `preserve`).
    pub blanks_as_null: bool,
    /// Omit hidden rows and columns after computing the range.
    pub visible_only: bool,
    /// Optional formatted display projection (`excel` or `numeric`).
    pub display_format: Option<DisplayFormatMode>,
    /// Formula projection (`formula` or `cached`).
    pub formulas: FormulaProjection,
    /// Optional A1 bounding range.
    pub range: Option<String>,
    /// Emit empty rows within the bounds.
    pub empty_rows: bool,
    /// Native timestamp precision override (`None` = binding default: `JsMillisecond` in JS, `Microsecond` in Python).
    pub precision: Option<PrecisionMode>,
    /// 1900 epoch handling (`excel` vs `linear1900`).
    pub date_epoch: DateEpochMode,
    /// ISO time-only anchor date (`workbook` vs `1899-12-31`).
    pub iso_time_anchor: IsoTimeAnchor,
    /// Elapsed duration projection (`serial` vs `nativeDate`).
    pub durations: DurationMode,
    /// Row width mode (`ragged` vs `declared`).
    pub width: WidthMode,
    /// Date field timezone interpretation (`utc` vs `local`).
    pub local_date_fields: bool,
    /// Invalid date policy (`raise`, `error`, `serial`, `invalidDate`).
    pub invalid_dates: InvalidDatesMode,
    /// 1900 leap day policy (`convert`, `number`, `temporalNumber`).
    pub leap_day_1900: LeapDay1900Mode,
}

/// Header naming mode for `records` (`headerMode`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HeaderMode {
    /// Disambiguate empty (`__EMPTY`) and duplicate (`_1`, `_2`) headers (`disambiguate`).
    #[default]
    Disambiguate,
    /// Format headers with number format, keep `""` key for present empty string, `__EMPTY` for absent (`sheetjs`).
    SheetJs,
    /// Use physical column letters (`A`, `B`, ...) and treat first row as data (`letters`).
    Letters,
}

/// Record value policy (`valuePolicy`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RecordValuePolicy {
    /// Standard projected values (`native`).
    #[default]
    Native,
    /// Preserve `#NULL!` as null, substitute `fallback` for other errors and absent/blank cells (`sheetjs`).
    SheetJs,
}

/// Record extraction options (`XlsxRecordOptions`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxRecordOptions {
    /// Physical 1-based header row.
    pub header_row: Option<u32>,
    /// Explicit header names (first selected row becomes data).
    pub headers: Option<Vec<String>>,
    /// Map original/disambiguated header keys to output keys.
    pub aliases: BTreeMap<String, String>,
    /// Missing cell policy (`true` = `null`, `false` = `omit`).
    pub missing_as_null: bool,
    /// Blank cell policy (`true` = `null`, `false` = `omit`).
    pub blanks_as_null: bool,
    /// Duplicate header handling (`"disambiguate"`, `"last"`, `"error"`).
    pub duplicate_headers: Option<String>,
    /// Header mode.
    pub header_mode: HeaderMode,
    /// Value policy.
    pub value_policy: RecordValuePolicy,
    /// Optional fallback scalar for `sheetjs` policy.
    pub fallback: Option<XlsxScalar>,
    /// Base cell projection.
    pub projection: XlsxProjection,
    /// Optional A1 range override.
    pub range: Option<String>,
    /// Omit hidden rows/columns.
    pub visible_only: bool,
}

/// XML character filtering policy (`xmlCharacters`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum XmlCharactersPolicy {
    /// Preserve characters using Excel `_xHHHH_` escaping (`preserve`).
    #[default]
    Preserve,
    /// Strip characters outside XML 1.0 `Char` (`strip`).
    Strip,
    /// Strip XML 1.0 illegal, discouraged, and Unicode noncharacters (`stripDiscouraged`).
    StripDiscouraged,
}

/// Null cell write policy (`nulls`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NullWritePolicy {
    /// Clear cell value (`clear`).
    #[default]
    Clear,
    /// Skip modifying the coordinate (`skip`).
    Skip,
    /// Write Excel `#NULL!` error (`error`).
    Error,
    /// Write a physically present blank cell (`stub`).
    Stub,
}

/// Non-finite floating-point write policy (`nonFinite`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NonFinitePolicy {
    /// Reject NaN/Infinity (`reject`).
    #[default]
    Reject,
    /// Write formula with cached error `#NUM!` / `#DIV/0!` (`error`).
    ErrorFormula,
    /// Write native error `#VALUE!` for NaN and `#DIV/0!` for infinity (`nativeError`).
    NativeError,
}

/// Append anchor policy (`appendAfter`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AppendAfterPolicy {
    /// Append after last value/formula cell (`value`).
    #[default]
    Value,
    /// Append after last physical stored cell including style-only (`stored`).
    Stored,
    /// Append after declared dimension (`declared`).
    Declared,
}

/// Opt-in input coercion options for bulk and streaming writes (`XlsxCoercion`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxCoercion {
    /// Normalize empty string (`"blank"` -> blank cell; default preserves empty string).
    pub empty_string_blank: bool,
    /// Convert complete finite decimal strings to numbers.
    pub strings_to_numbers: bool,
    /// Convert strings starting with `=` to formulas.
    pub strings_to_formulas: bool,
    /// Recognize `{=expression}` braced legacy array formulas when `strings_to_formulas` is true.
    pub legacy_array_formulas: bool,
    /// Expand documented Excel future functions with `_xlfn.` / `_xlfn._xlws.` prefixes.
    pub expand_future_functions: bool,
    /// Detect Excel dynamic-array-returning functions and emit dynamic array anchors.
    pub detect_dynamic_functions: bool,
    /// Convert recognized URI strings to explicit hyperlinks.
    pub strings_to_urls: bool,
    /// Apply default blue underlined hyperlink style to auto-converted URLs.
    pub hyperlink_style: bool,
    /// Default cached scalar assigned to coerced formulas.
    pub formula_cache: Option<XlsxScalar>,
    /// Non-finite float handling.
    pub non_finite: NonFinitePolicy,
    /// Large integer policy (`"round"` vs default reject).
    pub round_large_integers: bool,
    /// Strip Python timezone info (`"strip"` vs default reject).
    pub strip_timezone: bool,
    /// Long cell text policy.
    pub long_text: LongTextPolicy,
    /// XML character policy.
    pub xml_characters: XmlCharactersPolicy,
    /// Null handling in positional writes.
    pub nulls: NullWritePolicy,
    /// Ignore slot 0 in positional rows.
    pub one_based_rows: bool,
    /// Append row discovery policy.
    pub append_after: AppendAfterPolicy,
    /// Display number format mask for native dates.
    pub date_format: Option<String>,
    /// Use host-local wall clock fields for JS Date (`local` vs `utc`).
    pub local_date_fields: bool,
}

/// Editable read options (`XlsxReadOptions`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct XlsxReadOptions {
    /// Resource limits.
    pub limits: XlsxLimits,
    /// Object/subtree kinds kept opaque on read (e.g. `["validation"]`).
    pub opaque: Vec<String>,
    /// Spool mode for non-seekable streams.
    pub spool: SpoolMode,
}

/// String storage strategy when writing XLSX packages.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StringStorage {
    /// Inline strings `<c t="inlineStr">` (default for new workbooks & streaming).
    #[default]
    Inline,
    /// Shared string table `xl/sharedStrings.xml` (`t="s"`).
    Shared,
}

/// Date storage strategy when writing XLSX packages.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DateStorage {
    /// Numeric Excel serials (`serial`, default).
    #[default]
    Serial,
    /// ISO 8601 `t="d"` cells (`iso`).
    Iso,
}

/// Formula write policy (`formulas` in `XlsxWriteOptions`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WriteFormulasMode {
    /// Preserve formulas (`preserve`, default).
    #[default]
    Preserve,
    /// Materialize stored cached values as constants and strip formulas (`cachedValues`).
    CachedValues,
}

/// External links write policy (`externalLinks` in `XlsxWriteOptions`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ExternalLinksMode {
    /// Preserve external link parts and relationships (`preserve`, default).
    #[default]
    Preserve,
    /// Remove external link graph (`remove`).
    Remove,
}

/// Complete XLSX write options (`XlsxWriteOptions`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxWriteOptions {
    /// String storage (`None` preserves existing storage on edited books, `Inline` for new/stream).
    pub strings: Option<StringStorage>,
    /// DEFLATE compression level `0..=9` (default `6`).
    pub compression: Option<u32>,
    /// Date storage (`serial` or `iso`).
    pub date_storage: DateStorage,
    /// ZIP64 policy.
    pub zip64: Zip64Mode,
    /// Spool mode (`auto`, `memory`, `disk`).
    pub spool: SpoolMode,
    /// Optional parent directory for owned temporary disk spools.
    pub spool_directory: Option<PathBuf>,
    /// Optional output date system (rebases calendar serials on editable snapshots).
    pub date_system: Option<DateSystem>,
    /// Opt-in input coercion (used by streaming writers).
    pub coercion: Option<XlsxCoercion>,
    /// Formula publication policy.
    pub formulas: WriteFormulasMode,
    /// External link graph policy.
    pub external_links: ExternalLinksMode,
    /// Selected output A1 rectangles per worksheet name.
    pub sheet_ranges: Option<BTreeMap<String, String>>,
    /// Core document properties override.
    pub properties: Option<XlsxCoreProps>,
    /// Extended properties override.
    pub extended_properties: Option<crate::ooxml::ExtendedProperties>,
    /// Custom properties override.
    pub custom_properties: Option<BTreeMap<String, XlsxCustomPropValue>>,
    /// Active tab name override.
    pub active_tab: Option<String>,
    /// Selected tab names override.
    pub selected_tabs: Option<Vec<String>>,
    /// Defined names override/additions.
    pub defined_names: Option<Vec<XlsxDefinedName>>,
    /// Calculation properties override.
    pub calculation: Option<XlsxCalculation>,
    /// Workbook view override.
    pub view: Option<XlsxBookView>,
    /// Workbook protection override (`Some(None)` clears).
    pub protection: Option<Option<XlsxWorkbookProtection>>,
    /// Workbook filter privacy flag override.
    pub privacy: Option<bool>,
    /// DrawingML theme XML bytes override.
    pub theme: Option<Vec<u8>>,
    /// Workbook default Normal style override.
    pub default_style: Option<XlsxStyle>,
    /// Named styles mapping override.
    pub named_styles: Option<BTreeMap<String, XlsxStyle>>,
}

/// Worksheet scan options (`XlsxScanOptions`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxScanOptions {
    /// Select the workbook's active worksheet (`active: true`; mutually exclusive with `sheet`).
    pub active: bool,
    /// Sheet selector (name or 0-based worksheet index).
    pub sheet: Option<SheetSelector>,
    /// Require case-sensitive exact sheet name match.
    pub exact_name: bool,
    /// Optional A1 bounding range.
    pub range: Option<String>,
    /// Formula projection shorthand.
    pub formulas: Option<FormulaProjection>,
    /// Emit empty rows shorthand.
    pub empty_rows: Option<bool>,
    /// Full cell/row projection.
    pub projection: XlsxProjection,
    /// Populate per-row `cells` (with styles/links/notes/`sharedStringIndex`) and `layout`.
    pub metadata: bool,
    /// Resource limits.
    pub limits: XlsxLimits,
    /// Spool mode for non-seekable streams.
    pub spool: SpoolMode,
}

/// Sheet lookup selector (0-based worksheet index or name).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SheetSelector {
    /// Zero-based worksheet index.
    Index(usize),
    /// Worksheet name.
    Name(String),
}

/// Chart sheet descriptor for streaming writers (`XlsxStreamChartSheet`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxStreamChartSheet {
    /// Tab name.
    pub name: String,
    /// Chart specification.
    pub chart: XlsxChart,
    /// Tab visibility.
    pub visibility: SheetVisibility,
}

/// Data worksheet settings for streaming writers (`XlsxStreamSheet`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxStreamSheet {
    /// Worksheet name.
    pub name: String,
    /// Tab visibility.
    pub visibility: SheetVisibility,
    /// Starting worksheet layout.
    pub layout: Option<XlsxLayout>,
    /// Declared merged A1 ranges.
    pub merges: Vec<String>,
    /// Declared column spans.
    pub columns: Vec<XlsxColumnSpan>,
    /// Shared style dictionary referenced by `styleName`.
    pub styles: BTreeMap<String, XlsxStyle>,
    /// Declared validation/conditional-formatting rules.
    pub rules: Vec<XlsxRule>,
    /// Declared report objects (tables, charts, images, rules, textBoxes, sparklines).
    pub objects: Vec<XlsxObject>,
    /// Declared formula groups (shared/array/dynamic/whatIf).
    pub formula_groups: Vec<XlsxFormulaGroup>,
}

/// Trailing metadata returned by a streaming sheet's `finish(lastRow)` callback (`XlsxSheetEnd`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxSheetEnd {
    /// Late column spans patched after the last row.
    pub columns: Option<Vec<XlsxColumnSpan>>,
    /// Late formula groups.
    pub formula_groups: Option<Vec<XlsxFormulaGroup>>,
    /// Final layout patch.
    pub layout: Option<XlsxLayout>,
    /// Defined names computed from the final row extent.
    pub defined_names: Option<Vec<XlsxDefinedName>>,
    /// Shorthand final AutoFilter range.
    pub auto_filter: Option<String>,
    /// Final validation/conditional-formatting rules.
    pub rules: Option<Vec<XlsxRule>>,
    /// Final report objects.
    pub objects: Option<Vec<XlsxObject>>,
}

/// Helper re-export for collision mode in sheet creation.
pub type AddSheetCollision = SheetCollision;
