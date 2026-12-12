//! Complete public XLSX data model types matching the Node.js and Python binding contracts.

use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{DateTime, Utc};

use crate::ooxml::{SpoolMode, Zip64Mode};
use crate::xlsx::address::{LongTextPolicy, SheetCollision};
use crate::xlsx::dates::{
    DateEpochMode, DateSystem, DurationMode, InvalidDatesMode, IsoTimeAnchor, LeapDay1900Mode,
    PrecisionMode, TemporalKind,
};
use crate::xlsx::error::{XlsxError, XlsxLimits, XlsxResult};

/// A timezone-free Excel date, datetime, time, or duration serial.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct XlsxTemporal {
    /// Numeric Excel serial in the workbook's date system.
    pub serial: f64,
    /// Semantic temporal kind (`date`, `datetime`, `time`, or `duration`).
    pub kind: TemporalKind,
}

/// An Excel error value token (e.g. `"#DIV/0!"`, `"#N/A"`, `"#SPILL!"`).
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct XlsxErrorValue {
    /// Exact Excel error token text.
    pub error: String,
}

/// Raw lexical numeric spelling preserved from or written to XML.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct XlsxNumberToken {
    /// Original XML Schema decimal/exponent spelling (e.g. `"1.20"`, `"1E+05"`).
    pub number_text: String,
}

impl XlsxNumberToken {
    /// Validates XML Schema numeric lexical syntax and constructs a token.
    pub fn parse(text: impl Into<String>) -> XlsxResult<Self> {
        let s = text.into();
        let trimmed = s.trim();
        if trimmed.is_empty() || trimmed != s {
            return Err(XlsxError::value(format!(
                "invalid XML numeric token {s:?}: must not be empty or padded"
            )));
        }
        let parsed = trimmed
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| {
                XlsxError::value(format!(
                    "invalid XML numeric token {s:?}: must be finite decimal"
                ))
            })?;
        // Reject non-XML-Schema spellings like "NaN", "inf", "0x10", leading/trailing weirdness
        let bytes = trimmed.as_bytes();
        let valid_chars = bytes
            .iter()
            .all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'));
        if !valid_chars || !parsed.is_finite() {
            return Err(XlsxError::value(format!("invalid XML numeric token {s:?}")));
        }
        Ok(Self { number_text: s })
    }
}

/// Scalar cell or cached formula value.
#[derive(Clone, Debug, PartialEq)]
pub enum XlsxScalar {
    /// Blank / absent value (`null` / `None`).
    Null,
    /// Text string (empty string stays `String("")`, distinct from `Null`).
    String(String),
    /// Boolean value (`TRUE` / `FALSE`).
    Bool(bool),
    /// Finite IEEE 754 binary64 number.
    Number(f64),
    /// Tagged Excel date/time/duration serial.
    Temporal(XlsxTemporal),
    /// Excel error token (`#DIV/0!`, `#N/A`, etc.).
    Error(XlsxErrorValue),
    /// Raw lexical numeric token (`numbers: 'token'`).
    NumberToken(XlsxNumberToken),
    /// Native UTC millisecond timestamp (produced when `dates: 'native'` in JS or native date input).
    NativeDateMillis(i64),
    /// Node-only invalid native Date (`Date(NaN)` when `invalidDates: 'invalidDate'`).
    InvalidNativeDate,
    /// Native ISO-parsed naive calendar date/datetime/time with sub-second precision.
    NativeDateTime {
        /// Year.
        year: i32,
        /// Month (`1..=12`).
        month: u32,
        /// Day (`1..=31`).
        day: u32,
        /// Hour (`0..=23`).
        hour: u32,
        /// Minute (`0..=59`).
        minute: u32,
        /// Second (`0..=59`).
        second: u32,
        /// Microsecond (`0..=999_999`).
        microsecond: u32,
        /// Semantic kind (`date`, `datetime`, `time`).
        kind: TemporalKind,
    },
    /// Native elapsed duration in microseconds (for Python `timedelta`).
    NativeDurationMicros(i64),
}

/// Formula kind.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum XlsxFormulaKind {
    /// Ordinary cell formula (`normal`).
    #[default]
    Normal,
    /// Legacy CSE array formula (`array`).
    Array,
    /// Dynamic array formula (`dynamic`, emits `cm` metadata).
    Dynamic,
}

impl XlsxFormulaKind {
    /// Returns `"normal"`, `"array"`, or `"dynamic"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Array => "array",
            Self::Dynamic => "dynamic",
        }
    }

    /// Parses a formula kind string.
    pub fn parse(s: &str) -> XlsxResult<Self> {
        match s {
            "normal" => Ok(Self::Normal),
            "array" => Ok(Self::Array),
            "dynamic" => Ok(Self::Dynamic),
            other => Err(XlsxError::value(format!("invalid formula kind {other:?}"))),
        }
    }
}

/// Formula cell value with optional stored cached result and array range.
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxFormula {
    /// Excel file-syntax formula expression (no leading `=`).
    pub formula: String,
    /// Optional stored cached result. `None` means no stored result (`Some(Null)` is absent).
    pub cached: Option<Box<XlsxScalar>>,
    /// Array anchor range (e.g. `"A1:C3"`), when `kind` is `Array` or `Dynamic`.
    pub range: Option<String>,
    /// Formula kind (`normal`, `array`, or `dynamic`).
    pub kind: XlsxFormulaKind,
}

/// Single formatted run inside rich text or a comment note.
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxRun {
    /// Run text.
    pub text: String,
    /// Optional run font styling.
    pub font: Option<XlsxFont>,
}

/// Complete worksheet cell value.
#[derive(Clone, Debug, PartialEq)]
pub enum XlsxValue {
    /// Scalar value.
    Scalar(XlsxScalar),
    /// Formula cell.
    Formula(XlsxFormula),
    /// Rich text runs.
    RichText(Vec<XlsxRun>),
}

impl XlsxValue {
    /// Returns `true` if this value represents a blank (`Scalar(Null)`).
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Scalar(XlsxScalar::Null))
    }

    /// Returns the plain text concatenation of a string or rich-text value.
    pub fn as_plain_text(&self) -> Option<String> {
        match self {
            Self::Scalar(XlsxScalar::String(s)) => Some(s.clone()),
            Self::RichText(runs) => {
                let mut out = String::new();
                for r in runs {
                    out.push_str(&r.text);
                }
                Some(out)
            }
            _ => None,
        }
    }
}

/// Font styling properties (`XlsxFont`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxFont {
    /// Font family name (e.g. `"Calibri"`, `"Aptos Narrow"`).
    pub name: Option<String>,
    /// Font size in points.
    pub size: Option<f64>,
    /// Bold flag.
    pub bold: Option<bool>,
    /// Italic flag.
    pub italic: Option<bool>,
    /// Underline flag.
    pub underline: Option<bool>,
    /// Specific underline style (`single`, `double`, `singleAccounting`, `doubleAccounting`, `none`).
    pub underline_style: Option<String>,
    /// Color token (`RRGGBB`, `AARRGGBB`, `#...`, `theme:N[:tint]`, `indexed:N`).
    pub color: Option<String>,
    /// Strikethrough flag.
    pub strike: Option<bool>,
    /// Vertical script (`baseline`, `superscript`, `subscript`).
    pub script: Option<String>,
    /// Theme font scheme (`major`, `minor`, `none`).
    pub scheme: Option<String>,
    /// Font family integer (`0..=14`).
    pub family: Option<u32>,
    /// Character set integer (`0..=255`).
    pub charset: Option<u32>,
    /// Outline effect flag.
    pub outline: Option<bool>,
    /// Shadow effect flag.
    pub shadow: Option<bool>,
}

/// Single border edge specification (`XlsxBorder`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxBorder {
    /// Border line style (`thin`, `medium`, `thick`, `dashed`, `dotted`, `double`, `hair`, `none`, etc.).
    pub style: String,
    /// Optional color token.
    pub color: Option<String>,
}

/// Border edges on a cell style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxBorders {
    /// Top border edge.
    pub top: Option<XlsxBorder>,
    /// Bottom border edge.
    pub bottom: Option<XlsxBorder>,
    /// Left border edge.
    pub left: Option<XlsxBorder>,
    /// Right border edge.
    pub right: Option<XlsxBorder>,
    /// Diagonal border edge.
    pub diagonal: Option<XlsxBorder>,
}

/// Gradient stop (`XlsxStop`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxStop {
    /// Stop position in `[0.0, 1.0]`.
    pub position: f64,
    /// Color token.
    pub color: String,
}

/// Pattern or gradient fill (`XlsxFill`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxFill {
    /// Fill type (`"pattern"` or `"gradient"`).
    pub fill_type: Option<String>,
    /// Pattern type (`solid`, `gray125`, `darkGray`, `lightGrid`, etc.).
    pub pattern: Option<String>,
    /// Pattern foreground color token.
    pub foreground: Option<String>,
    /// Pattern background color token.
    pub background: Option<String>,
    /// Gradient type (`"linear"` or `"path"`).
    pub gradient: Option<String>,
    /// Linear gradient angle in degrees.
    pub degree: Option<f64>,
    /// Path gradient left offset `[0, 1]`.
    pub left: Option<f64>,
    /// Path gradient top offset `[0, 1]`.
    pub top: Option<f64>,
    /// Path gradient right offset `[0, 1]`.
    pub right: Option<f64>,
    /// Path gradient bottom offset `[0, 1]`.
    pub bottom: Option<f64>,
    /// Ordered gradient stops.
    pub stops: Option<Vec<XlsxStop>>,
}

/// Complete cell style patch/record (`XlsxStyle`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxStyle {
    /// Custom Excel number format code string.
    pub number_format: Option<String>,
    /// Explicit Excel built-in number format ID.
    pub number_format_id: Option<u32>,
    /// Font specification.
    pub font: Option<XlsxFont>,
    /// Solid fill color shorthand.
    pub fill: Option<String>,
    /// Pattern or gradient fill.
    pub fill_pattern: Option<XlsxFill>,
    /// Border edges.
    pub borders: Option<XlsxBorders>,
    /// Diagonal up border flag.
    pub diagonal_up: Option<bool>,
    /// Diagonal down border flag.
    pub diagonal_down: Option<bool>,
    /// Horizontal alignment (`general`, `left`, `center`, `right`, `fill`, `justify`, `centerContinuous`, `distributed`).
    pub horizontal: Option<String>,
    /// Vertical alignment (`top`, `center`, `bottom`, `justify`, `distributed`).
    pub vertical: Option<String>,
    /// Wrap text flag.
    pub wrap: Option<bool>,
    /// Shrink to fit flag.
    pub shrink_to_fit: Option<bool>,
    /// Text rotation in degrees (`-90..=90` or `255` for vertical text).
    pub rotation: Option<i32>,
    /// Indent level.
    pub indent: Option<u32>,
    /// Reading order (`0` context, `1` LTR, `2` RTL).
    pub reading_order: Option<u32>,
    /// Protection locked flag.
    pub locked: Option<bool>,
    /// Protection hidden formula flag.
    pub hidden: Option<bool>,
    /// Excel quote prefix bit (`xf/@quotePrefix`).
    pub quote_prefix: Option<bool>,
    /// Native Excel in-cell checkbox formatting.
    pub checkbox: Option<bool>,
}

/// Row or column axis layout patch (`XlsxAxisLayout`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxAxisLayout {
    /// Row height in points or column width in Excel character units.
    pub size: Option<f64>,
    /// Size in 96-DPI pixels.
    pub pixels: Option<f64>,
    /// Explicit hidden flag.
    pub hidden: Option<bool>,
    /// Outline level (`0..=7`).
    pub outline_level: Option<u8>,
    /// Outline collapsed flag.
    pub collapsed: Option<bool>,
    /// Default row/column style.
    pub style: Option<XlsxStyle>,
}

/// Scanned row layout with required effective `hidden` flag (`XlsxScannedRowLayout`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxScannedRowLayout {
    /// Effective row visibility derived from explicit row override and `sheetFormatPr/@zeroHeight`.
    pub hidden: bool,
    /// Explicit row height in points (absent for default height).
    pub size: Option<f64>,
    /// Size in pixels when specified.
    pub pixels: Option<f64>,
    /// Outline level (`0..=7`).
    pub outline_level: Option<u8>,
    /// Outline collapsed flag.
    pub collapsed: Option<bool>,
    /// Explicit row style when present.
    pub style: Option<XlsxStyle>,
}

/// Inclusive 1-based column span layout (`XlsxColumnSpan`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxColumnSpan {
    /// First 1-based column index.
    pub first: u32,
    /// Last 1-based column index (inclusive).
    pub last: u32,
    /// Axis layout settings for this column span.
    pub layout: XlsxAxisLayout,
}

/// Hyperlink target / internal location (`XlsxLink`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct XlsxLink {
    /// External URI or relative external workbook target.
    pub target: Option<String>,
    /// Internal sheet cell/range reference or defined name.
    pub location: Option<String>,
    /// Optional hover tooltip text.
    pub tooltip: Option<String>,
}

/// Single note entry within a legacy cell comment (`XlsxNoteEntry`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxNoteEntry {
    /// Author display name.
    pub author: String,
    /// Plain text content.
    pub text: String,
    /// Optional rich text runs.
    pub runs: Option<Vec<XlsxRun>>,
}

/// Drawing marker coordinate (`XlsxMarker`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxMarker {
    /// Cell coordinate in A1 form (e.g. `"B2"`).
    pub cell: Option<String>,
    /// Horizontal offset in 96-DPI pixels.
    pub x: Option<f64>,
    /// Vertical offset in 96-DPI pixels.
    pub y: Option<f64>,
    /// Horizontal fractional cell offset.
    pub fraction_x: Option<f64>,
    /// Vertical fractional cell offset.
    pub fraction_y: Option<f64>,
    /// Fractional cell metric (`"cell"` or `"exceljs"`).
    pub fraction_metric: Option<String>,
}

/// Drawing anchor specification (`XlsxAnchor`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxAnchor {
    /// Top-left cell marker (one-cell or two-cell anchor).
    pub from: Option<XlsxMarker>,
    /// Bottom-right cell marker (two-cell anchor).
    pub to: Option<XlsxMarker>,
    /// Absolute X coordinate in 96-DPI pixels.
    pub x: Option<f64>,
    /// Absolute Y coordinate in 96-DPI pixels.
    pub y: Option<f64>,
    /// Width in 96-DPI pixels (one-cell or absolute anchor).
    pub width: Option<f64>,
    /// Height in 96-DPI pixels (one-cell or absolute anchor).
    pub height: Option<f64>,
    /// Positioning behavior (`"moveAndSize"`, `"move"`, `"fixed"`).
    pub positioning: Option<String>,
}

/// Anchor argument: either an A1 rectangle string or structured [`XlsxAnchor`].
#[derive(Clone, Debug, PartialEq)]
pub enum XlsxAnchorSpec {
    /// A1 range rectangle string (e.g. `"D2:K16"` or `"B2"` for in-cell image).
    Range(String),
    /// Structured anchor geometry.
    Anchor(Box<XlsxAnchor>),
}

/// Page margins in inches (`XlsxMargins`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxMargins {
    /// Left margin in inches.
    pub left: Option<f64>,
    /// Right margin in inches.
    pub right: Option<f64>,
    /// Top margin in inches.
    pub top: Option<f64>,
    /// Bottom margin in inches.
    pub bottom: Option<f64>,
    /// Header margin in inches.
    pub header: Option<f64>,
    /// Footer margin in inches.
    pub footer: Option<f64>,
}

/// Note box geometry and protection settings (`XlsxNoteBox`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxNoteBox {
    /// Optional explicit anchor.
    pub anchor: Option<XlsxAnchor>,
    /// Box width in 96-DPI pixels.
    pub width: Option<f64>,
    /// Box height in 96-DPI pixels.
    pub height: Option<f64>,
    /// Text margins in inches.
    pub margins: Option<XlsxMargins>,
    /// Locked shape flag.
    pub locked: Option<bool>,
    /// Locked text flag.
    pub lock_text: Option<bool>,
    /// Positioning (`moveAndSize`, `move`, `fixed`).
    pub positioning: Option<String>,
}

/// Legacy cell note/comment (`XlsxNote`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxNote {
    /// Primary author name.
    pub author: String,
    /// Primary plain text.
    pub text: String,
    /// Optional rich text runs.
    pub runs: Option<Vec<XlsxRun>>,
    /// Initial visibility flag.
    pub visible: Option<bool>,
    /// Optional box geometry.
    pub box_geom: Option<XlsxNoteBox>,
    /// Optional multiple ordered note entries at the same cell.
    pub entries: Option<Vec<XlsxNoteEntry>>,
}

/// Shared, what-if data table, or array formula group (`XlsxFormulaGroup`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxFormulaGroup {
    /// Master cell A1 address.
    pub master: String,
    /// Group A1 range.
    pub range: String,
    /// Group kind (`"shared"`, `"array"`, `"dynamic"`, `"whatIf"`).
    pub kind: String,
    /// Master formula expression (no leading `=`).
    pub formula: Option<String>,
    /// What-if data table `r1` cell reference.
    pub input1: Option<String>,
    /// What-if data table `r2` cell reference.
    pub input2: Option<String>,
    /// What-if data table row-input flag (`dt2D`/`dtr`).
    pub row_input: Option<bool>,
    /// What-if data table two-dimensional flag (`dt2D`).
    pub two_dimensional: Option<bool>,
    /// What-if `del1` flag.
    pub deleted1: Option<bool>,
    /// What-if `del2` flag.
    pub deleted2: Option<bool>,
}

/// Full physical stored cell descriptor (`XlsxStoredCell`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxStoredCell {
    /// Cell A1 address.
    pub address: String,
    /// One-based row index.
    pub index: u32,
    /// One-based column index.
    pub column: u32,
    /// Cell value.
    pub value: XlsxValue,
    /// Original zero-based shared-string index when read from a `t="s"` cell.
    pub shared_string_index: Option<u32>,
    /// Formula group descriptor when cell participates in a group.
    pub formula_group: Option<XlsxFormulaGroup>,
    /// Resolved cell style when present.
    pub style: Option<XlsxStyle>,
    /// Assigned named style name when present.
    pub style_name: Option<String>,
    /// Attached hyperlink when present.
    pub link: Option<XlsxLink>,
    /// Attached legacy note when present.
    pub note: Option<XlsxNote>,
}

/// Annotated cell write payload (`XlsxCellWrite`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxCellWrite {
    /// Cell value (`None` leaves value unset when `value_present` is false; `Some(Null)` clears/writes physical blank).
    pub value: Option<XlsxValue>,
    /// Inline style patch.
    pub style: Option<XlsxStyle>,
    /// Named style key.
    pub style_name: Option<String>,
    /// Hyperlink.
    pub link: Option<XlsxLink>,
    /// Legacy note.
    pub note: Option<XlsxNote>,
    /// Skip modifying this coordinate.
    pub skip: bool,
    /// Merge row span (`>= 1`).
    pub row_span: Option<u32>,
    /// Merge column span (`>= 1`).
    pub column_span: Option<u32>,
    /// Border handling for merged spans (`"anchor"` or `"copy"`).
    pub span_borders: Option<String>,
    /// Positive row height hint in points.
    pub height: Option<f64>,
}

/// A single cell in a bulk/streaming input row (`XlsxInputCell`).
#[derive(Clone, Debug, PartialEq)]
pub enum XlsxInputCell {
    /// Sparse hole / JS `undefined` — skips the cell coordinate.
    Skip,
    /// Plain value.
    Value(XlsxValue),
    /// Annotated cell write record.
    Write(Box<XlsxCellWrite>),
}

/// A bulk/streaming input row (`XlsxInputRow`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxRowWrite {
    /// Optional explicit 1-based row index.
    pub index: Option<u32>,
    /// Optional row axis layout.
    pub layout: Option<XlsxAxisLayout>,
    /// Positional cells.
    pub values: Vec<XlsxInputCell>,
}

/// Chart point/title cell-linked label (`XlsxPointLabel`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxPointLabel {
    /// Single sheet-qualified cell reference.
    pub cell: String,
    /// Optional cached display text.
    pub cached: Option<String>,
    /// Optional label position.
    pub position: Option<String>,
}

/// Per-point chart styling and label override (`XlsxSeriesPoint`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxSeriesPoint {
    /// Zero-based point index.
    pub index: u32,
    /// Optional cell-linked point label.
    pub label: Option<XlsxPointLabel>,
    /// Optional fill color token.
    pub fill: Option<String>,
    /// Optional border color token.
    pub border: Option<String>,
}

/// Chart marker styling (`XlsxChartMarker`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxChartMarker {
    /// Marker symbol (`circle`, `square`, `diamond`, `triangle`, `x`, `star`, `dash`, `dot`, `plus`, `none`, `auto`).
    pub symbol: String,
    /// Optional marker size (`2..=72`).
    pub size: Option<u32>,
    /// Optional fill color token.
    pub fill: Option<String>,
    /// Optional border color token.
    pub border: Option<String>,
}

/// Chart error bars (`XlsxErrorBars`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxErrorBars {
    /// Axis (`"x"` or `"y"`).
    pub axis: String,
    /// Error bar type (`"standardError"`, `"standardDeviation"`, `"percentage"`, `"fixed"`, `"custom"`).
    pub err_type: String,
    /// Direction (`"both"`, `"plus"`, `"minus"`).
    pub direction: Option<String>,
    /// Magnitude for fixed/percentage/standardDeviation.
    pub value: Option<f64>,
    /// Plus formula reference for `"custom"`.
    pub plus: Option<String>,
    /// Minus formula reference for `"custom"`.
    pub minus: Option<String>,
}

/// Chart data labels (`XlsxLabel`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxLabel {
    /// Show numeric values.
    pub value: Option<bool>,
    /// Show category names.
    pub category: Option<bool>,
    /// Show series names.
    pub series: Option<bool>,
    /// Show percentages.
    pub percentage: Option<bool>,
    /// Label position (`bestFit`, `b`, `ctr`, `inBase`, `inEnd`, `l`, `outEnd`, `r`, `t`).
    pub position: Option<String>,
    /// Number format code.
    pub number_format: Option<String>,
}

/// Chart trendline (`XlsxTrendline`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxTrendline {
    /// Trendline type (`linear`, `exp`, `log`, `movingAvg`, `poly`, `power`).
    pub trend_type: Option<String>,
    /// Polynomial order (`2..=6`).
    pub order: Option<u32>,
    /// Moving average period (`>= 2`).
    pub period: Option<u32>,
}

/// Explicit category cache on a chart series.
#[derive(Clone, Debug, PartialEq)]
pub enum XlsxCategoryCache {
    /// String category cache (`c:strCache`).
    Strings(Vec<Option<String>>),
    /// Numeric category cache (`c:numCache`).
    Numbers(Vec<Option<f64>>),
}

/// Single chart data series (`XlsxSeries`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxSeries {
    /// Values range formula (no leading `=`).
    pub values: String,
    /// Optional literal series name.
    pub name: Option<String>,
    /// Optional cell-linked series name reference (mutually exclusive with `name`).
    pub name_ref: Option<XlsxPointLabel>,
    /// Optional categories range formula.
    pub categories: Option<String>,
    /// Optional explicit category point cache.
    pub category_cache: Option<XlsxCategoryCache>,
    /// Optional explicit numeric value point cache.
    pub value_cache: Option<Vec<Option<f64>>>,
    /// Optional X-values range formula (scatter/bubble).
    pub x_values: Option<String>,
    /// Optional bubble sizes range formula.
    pub bubble_sizes: Option<String>,
    /// Target axis (`"primary"` or `"secondary"`).
    pub axis: Option<String>,
    /// Combination chart series type override.
    pub series_type: Option<String>,
    /// Series color token.
    pub color: Option<String>,
    /// Data labels configuration.
    pub labels: Option<XlsxLabel>,
    /// Trendline configuration.
    pub trendline: Option<XlsxTrendline>,
    /// Point marker styling.
    pub marker: Option<XlsxChartMarker>,
    /// Error bars.
    pub error_bars: Option<Vec<XlsxErrorBars>>,
    /// Per-point styling/label overrides.
    pub points: Option<Vec<XlsxSeriesPoint>>,
}

/// Chart axis configuration (`XlsxChartAxis`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxChartAxis {
    /// Axis type (`"category"`, `"date"`, `"value"`, `"series"`).
    pub axis_type: Option<String>,
    /// Base time unit for date axes (`"days"`, `"months"`, `"years"`).
    pub base_time_unit: Option<String>,
    /// Major time unit for date axes (`"days"`, `"months"`, `"years"`).
    pub major_time_unit: Option<String>,
    /// Minor time unit for date axes (`"days"`, `"months"`, `"years"`).
    pub minor_time_unit: Option<String>,
    /// Axis minimum value.
    pub min: Option<f64>,
    /// Axis maximum value.
    pub max: Option<f64>,
    /// Major tick/grid unit.
    pub major_unit: Option<f64>,
    /// Minor tick/grid unit.
    pub minor_unit: Option<f64>,
    /// Logarithmic base.
    pub log_base: Option<f64>,
    /// Reverse axis orientation (`maxMin`).
    pub reverse: Option<bool>,
    /// Axis title text.
    pub title: Option<String>,
    /// Axis number format code.
    pub number_format: Option<String>,
}

/// On-chart data table configuration.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxChartDataTable {
    /// Horizontal borders (default `true`).
    pub horizontal: Option<bool>,
    /// Vertical borders (default `true`).
    pub vertical: Option<bool>,
    /// Outer outline border (default `true`).
    pub outline: Option<bool>,
    /// Legend keys in data table (default `false`).
    pub legend_keys: Option<bool>,
}

/// Embedded or chartsheet chart specification (`XlsxChart`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxChart {
    /// Object name (unique per worksheet among charts).
    pub name: String,
    /// Placement anchor.
    pub anchor: XlsxAnchorSpec,
    /// Chart type (`area`, `bar`, `column`, `line`, `pie`, `doughnut`, `scatter`, `bubble`, `radar`, `stock`, `surface3D`, `contour`).
    pub chart_type: String,
    /// Ordered series list.
    pub series: Vec<XlsxSeries>,
    /// Literal chart title.
    pub title: Option<String>,
    /// Cell-linked chart title reference (mutually exclusive with `title`).
    pub title_ref: Option<XlsxPointLabel>,
    /// Legend position (`b`, `tr`, `l`, `r`, `t`, `none`).
    pub legend: Option<String>,
    /// Literal X-axis title.
    pub x_title: Option<String>,
    /// Cell-linked X-axis title reference.
    pub x_title_ref: Option<XlsxPointLabel>,
    /// Literal Y-axis title.
    pub y_title: Option<String>,
    /// Cell-linked Y-axis title reference.
    pub y_title_ref: Option<XlsxPointLabel>,
    /// Grouping (`clustered`, `stacked`, `percentStacked`, `standard`).
    pub grouping: Option<String>,
    /// Built-in Excel chart style index (`1..=48`).
    pub style_index: Option<u32>,
    /// Wireframe flag for `surface3D` and `contour`.
    pub wireframe: Option<bool>,
    /// Doughnut hole size percentage (`10..=90`).
    pub hole_size: Option<u32>,
    /// Blank cell display policy (`"gap"`, `"zero"`, `"span"`).
    pub display_blanks: Option<String>,
    /// Whether hidden worksheet cells are plotted (inverse of `plotVisOnly`).
    pub show_hidden_data: Option<bool>,
    /// On-chart data table.
    pub data_table: Option<XlsxChartDataTable>,
    /// Primary X axis.
    pub x_axis: Option<XlsxChartAxis>,
    /// Primary Y axis.
    pub y_axis: Option<XlsxChartAxis>,
    /// Secondary X axis.
    pub secondary_x_axis: Option<XlsxChartAxis>,
    /// Secondary Y axis.
    pub secondary_y_axis: Option<XlsxChartAxis>,
}

/// Stored series caches extracted from a chartsheet (`XlsxChartCache`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxChartCache {
    /// Series name.
    pub name: String,
    /// Cached category values.
    pub categories: Option<Vec<XlsxScalar>>,
    /// Cached numeric values.
    pub values: Option<Vec<XlsxScalar>>,
    /// Cached X values.
    pub x_values: Option<Vec<XlsxScalar>>,
}

/// Date-group filter item (`XlsxDateGroup`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxDateGroup {
    /// Grouping precision (`year`, `month`, `day`, `hour`, `minute`, `second`).
    pub unit: String,
    /// Calendar year.
    pub year: i32,
    /// Calendar month (`1..=12`).
    pub month: Option<u32>,
    /// Day of month (`1..=31`).
    pub day: Option<u32>,
    /// Hour (`0..=23`).
    pub hour: Option<u32>,
    /// Minute (`0..=59`).
    pub minute: Option<u32>,
    /// Second (`0..=59`).
    pub second: Option<u32>,
}

/// AutoFilter column criterion (`XlsxFilterColumn`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxFilterColumn {
    /// Zero-based column offset within the filter range.
    pub column: Option<u32>,
    /// Criterion kind (`values`, `custom`, `top10`, `dynamic`, `color`).
    pub filter_type: Option<String>,
    /// Selected string values.
    pub values: Option<Vec<String>>,
    /// Selected date-group items.
    pub date_groups: Option<Vec<XlsxDateGroup>>,
    /// Primary comparison operator.
    pub operator: Option<String>,
    /// Primary comparison value (string or number).
    pub value: Option<String>,
    /// Secondary comparison operator.
    pub second_operator: Option<String>,
    /// Secondary comparison value.
    pub second_value: Option<String>,
    /// Logical join (`"and"` or `"or"`).
    pub join: Option<String>,
    /// Explicit include-blank flag.
    pub blank: Option<bool>,
}

/// AutoFilter sort key (`XlsxSortKey`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxSortKey {
    /// Zero-based column offset within the filter range.
    pub column: Option<u32>,
    /// Descending sort flag.
    pub descending: Option<bool>,
}

/// Worksheet or table AutoFilter settings (`XlsxFilter`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxFilter {
    /// Absolute A1 filter range.
    pub range: String,
    /// Per-column filter criteria.
    pub columns: Option<Vec<XlsxFilterColumn>>,
    /// Ordered sort keys.
    pub sort: Option<Vec<XlsxSortKey>>,
}

/// Excel table column specification (`XlsxTableColumn`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxTableColumn {
    /// Column header name (unique within table).
    pub name: String,
    /// Calculated body column formula.
    pub formula: Option<String>,
    /// Built-in totals row function (`sum`, `average`, `count`, `countNums`, `min`, `max`, `stdDev`, `var`, `custom`, `none`).
    pub total_function: Option<String>,
    /// Totals row literal label.
    pub total_label: Option<String>,
    /// Custom totals row formula expression.
    pub total_formula: Option<String>,
    /// Cached value for custom totals cell.
    pub total_cached: Option<XlsxScalar>,
    /// Whether this column's filter dropdown is shown.
    pub filter_button: Option<bool>,
    /// Differential body style (`dataDxfId`).
    pub body_style: Option<XlsxStyle>,
}

/// Excel table specification (`XlsxTable`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxTable {
    /// Workbook-unique table name.
    pub name: String,
    /// Table A1 range (including header and totals rows when enabled).
    pub range: String,
    /// Ordered table columns.
    pub columns: Vec<XlsxTableColumn>,
    /// Table style preset name (e.g. `"TableStyleMedium2"`).
    pub style: Option<String>,
    /// Totals row enabled (default `false`).
    pub totals: Option<bool>,
    /// Header row enabled (default `true`).
    pub header: Option<bool>,
    /// Filter enabled (default `true`).
    pub filter: Option<bool>,
    /// Row stripes shorthand (aliases `row_bands`, default `true`).
    pub stripes: Option<bool>,
    /// First column emphasis.
    pub first_column: Option<bool>,
    /// Last column emphasis.
    pub last_column: Option<bool>,
    /// Row bands emphasis.
    pub row_bands: Option<bool>,
    /// Column bands emphasis.
    pub column_bands: Option<bool>,
    /// Detailed table filter criteria and sort state.
    pub filter_settings: Option<XlsxFilter>,
}

/// Table body splice edit (`XlsxTableEdit`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxTableEdit {
    /// Zero-based body row or column index (`None` appends).
    pub index: Option<u32>,
    /// Explicit append flag.
    pub append: Option<bool>,
    /// Number of body rows/columns to delete.
    pub delete_count: Option<u32>,
    /// Replacement/inserted body rows (for row axis).
    pub rows: Option<Vec<XlsxRowWrite>>,
    /// Replacement/inserted columns (for column axis).
    pub columns: Option<Vec<XlsxTableColumn>>,
}

/// Embedded image object (`XlsxImage`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxImage {
    /// Object name.
    pub name: String,
    /// Placement anchor.
    pub anchor: XlsxAnchorSpec,
    /// Raw encoded media bytes.
    pub data: Vec<u8>,
    /// Media MIME type (`image/png`, `image/jpeg`, `image/gif`, `image/bmp`, `image/svg+xml`, `image/x-wmf`, `image/x-emf`).
    pub media_type: String,
    /// Optional fallback PNG bytes for SVG images.
    pub fallback_png: Option<Vec<u8>>,
    /// Alternative description text (`descr`).
    pub alt: Option<String>,
    /// Title text (`title`).
    pub title: Option<String>,
    /// Optional click hyperlink.
    pub link: Option<XlsxLink>,
    /// Placement mode (`"floating"`, `"inCell"`, `"background"`).
    pub placement: Option<String>,
    /// Decorative accessibility flag.
    pub decorative: Option<bool>,
}

/// Conditional format threshold (`XlsxThreshold`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxThreshold {
    /// Threshold type (`min`, `max`, `num`, `percent`, `percentile`, `formula`, `autoMin`, `autoMax`).
    pub threshold_type: String,
    /// Optional threshold value (string formula or number formatted as string).
    pub value: Option<String>,
    /// Optional color token.
    pub color: Option<String>,
}

/// Conditional formatting visual condition details (`XlsxCondition`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxCondition {
    /// Ordered thresholds (`cfvo`).
    pub thresholds: Option<Vec<XlsxThreshold>>,
    /// Ordered colors for color scales.
    pub colors: Option<Vec<String>>,
    /// Icon set name (`3Arrows`, `3TrafficLights1`, etc.).
    pub icon_set: Option<String>,
    /// Reverse icon order flag.
    pub reverse: Option<bool>,
    /// Icons only (hide cell value).
    pub icons_only: Option<bool>,
    /// Show cell value flag.
    pub show_value: Option<bool>,
    /// Data bar fill color.
    pub bar_color: Option<String>,
    /// Negative data bar fill color.
    pub negative_color: Option<String>,
    /// Data bar axis color.
    pub axis_color: Option<String>,
    /// Data bar gradient fill flag.
    pub gradient: Option<bool>,
    /// Data bar minimum length percentage.
    pub min_length: Option<f64>,
    /// Data bar maximum length percentage.
    pub max_length: Option<f64>,
    /// Data bar direction (`context`, `leftToRight`, `rightToLeft`).
    pub direction: Option<String>,
    /// Data bar border flag.
    pub bar_border: Option<bool>,
    /// Data bar border color.
    pub border_color: Option<String>,
    /// Data bar axis position (`automatic`, `middle`, `none`).
    pub axis_position: Option<String>,
    /// Top-N rank value.
    pub rank: Option<f64>,
    /// Top-N percent flag.
    pub percent: Option<bool>,
    /// Top-N bottom flag.
    pub bottom: Option<bool>,
    /// Text matching substring.
    pub text: Option<String>,
    /// Time period token (`today`, `yesterday`, `last7Days`, `thisMonth`, etc.).
    pub time_period: Option<String>,
    /// Above average flag.
    pub above_average: Option<bool>,
    /// Equal average flag.
    pub equal_average: Option<bool>,
    /// Standard deviations offset.
    pub std_dev: Option<f64>,
}

/// Data validation or conditional formatting rule (`XlsxRule`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxRule {
    /// Rule kind (`"validation"` or `"conditionalFormat"`).
    pub kind: String,
    /// Stable rule name within its worksheet and kind.
    pub name: String,
    /// Space-separated A1 ranges (`sqref`).
    pub range: String,
    /// Rule type (e.g. `whole`, `list`, `custom`, `any` for validation; `cellIs`, `expression`, `dataBar`, `colorScale`, `iconSet`, etc. for CF).
    pub rule_type: String,
    /// Comparison operator (`between`, `notBetween`, `equal`, `notEqual`, `lessThan`, `lessThanOrEqual`, `greaterThan`, `greaterThanOrEqual`).
    pub operator: Option<String>,
    /// Rule formula expressions.
    pub formulas: Vec<String>,
    /// Differential style for conditional formats.
    pub style: Option<XlsxStyle>,
    /// Allow blank flag (validation).
    pub allow_blank: Option<bool>,
    /// Shorthand prompt/error message.
    pub message: Option<String>,
    /// Input prompt title.
    pub prompt_title: Option<String>,
    /// Input prompt body text.
    pub prompt: Option<String>,
    /// Error alert title.
    pub error_title: Option<String>,
    /// Error alert body text.
    pub error_text: Option<String>,
    /// Show input prompt flag.
    pub show_prompt: Option<bool>,
    /// Show error alert flag.
    pub show_error: Option<bool>,
    /// Show dropdown arrow flag (default `true`).
    pub show_dropdown: Option<bool>,
    /// Error alert style (`stop`, `warning`, `information`).
    pub error_style: Option<String>,
    /// Conditional formatting priority (1-based, lower wins).
    pub priority: Option<u32>,
    /// Conditional formatting stop-if-true flag.
    pub stop_if_true: Option<bool>,
    /// Visual/ranking condition details.
    pub condition: Option<XlsxCondition>,
}

/// Drawing text box object (`XlsxTextBox`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxTextBox {
    /// Object name.
    pub name: String,
    /// Placement anchor.
    pub anchor: XlsxAnchorSpec,
    /// Plain text or cached caption when `text_ref` is set.
    pub text: String,
    /// Optional workbook-internal single-cell reference for linked caption.
    pub text_ref: Option<String>,
    /// Optional click hyperlink.
    pub link: Option<XlsxLink>,
    /// Optional formatted rich text runs.
    pub runs: Option<Vec<XlsxRun>>,
    /// Optional box/text style.
    pub style: Option<XlsxStyle>,
}

/// Sparkline group object (`XlsxSparkline`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxSparkline {
    /// Group name.
    pub name: String,
    /// Optional target range summary.
    pub range: Option<String>,
    /// Target cell addresses aligned by index with `sources`.
    pub targets: Vec<String>,
    /// Source data range formulas aligned by index with `targets`.
    pub sources: Vec<String>,
    /// Sparkline type (`"line"`, `"column"`, `"stacked"`).
    pub sparkline_type: Option<String>,
    /// Series color token.
    pub color: Option<String>,
    /// Highlight negative values flag.
    pub highlight_negative: Option<bool>,
    /// Negative point color token.
    pub negative_color: Option<String>,
}

/// Union of worksheet report objects (`XlsxObject`).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum XlsxObject {
    /// Excel table.
    Table(XlsxTable),
    /// Embedded chart.
    Chart(XlsxChart),
    /// Embedded image.
    Image(XlsxImage),
    /// Data validation or conditional format rule.
    Rule(XlsxRule),
    /// Drawing text box.
    TextBox(XlsxTextBox),
    /// Sparkline group.
    Sparkline(XlsxSparkline),
}

impl XlsxObject {
    /// Returns the object kind string (`"table"`, `"chart"`, `"image"`, `"validation"`, `"conditionalFormat"`, `"textBox"`, `"sparkline"`).
    pub fn kind(&self) -> &str {
        match self {
            Self::Table(_) => "table",
            Self::Chart(_) => "chart",
            Self::Image(_) => "image",
            Self::Rule(r) => &r.kind,
            Self::TextBox(_) => "textBox",
            Self::Sparkline(_) => "sparkline",
        }
    }

    /// Returns the object's identifying name within its worksheet and kind.
    pub fn name(&self) -> &str {
        match self {
            Self::Table(t) => &t.name,
            Self::Chart(c) => &c.name,
            Self::Image(i) => &i.name,
            Self::Rule(r) => &r.name,
            Self::TextBox(t) => &t.name,
            Self::Sparkline(s) => &s.name,
        }
    }
}

/// Worksheet manual page break span (`XlsxPageBreak`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxPageBreak {
    /// 1-based row or column index to break after.
    pub after: u32,
    /// Inclusive 1-based orthogonal start coordinate.
    pub first: Option<u32>,
    /// Inclusive 1-based orthogonal end coordinate.
    pub last: Option<u32>,
}

/// Header or footer graphic (`XlsxHeaderImage`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxHeaderImage {
    /// Horizontal section (`"left"`, `"center"`, `"right"`).
    pub section: String,
    /// Page slot (`"oddHeader"`, `"evenHeader"`, `"firstHeader"`, `"oddFooter"`, `"evenFooter"`, `"firstFooter"`).
    pub page: String,
    /// Raw encoded image bytes.
    pub data: Vec<u8>,
    /// Media MIME type.
    pub media_type: String,
    /// Optional width in points.
    pub width: Option<f64>,
    /// Optional height in points.
    pub height: Option<f64>,
}

/// Worksheet header/footer text strings (`XlsxHeaders`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxHeaders {
    /// Odd-page header.
    pub odd_header: Option<String>,
    /// Even-page header.
    pub even_header: Option<String>,
    /// First-page header.
    pub first_header: Option<String>,
    /// Odd-page footer.
    pub odd_footer: Option<String>,
    /// Even-page footer.
    pub even_footer: Option<String>,
    /// First-page footer.
    pub first_footer: Option<String>,
    /// Different first page flag.
    pub different_first: Option<bool>,
    /// Different odd/even pages flag.
    pub different_odd_even: Option<bool>,
}

/// Protected editable range exception (`XlsxEditableRange`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxEditableRange {
    /// Range title.
    pub name: String,
    /// Range A1 coordinates.
    pub range: String,
    /// Optional password.
    pub password: Option<String>,
}

/// Worksheet protection settings (`XlsxProtection`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxProtection {
    /// Optional plaintext password (hashed with SHA-512 on save).
    pub password: Option<String>,
    /// Preserved password hash fields when loaded from an existing sheet.
    pub hash_algorithm: Option<String>,
    /// Preserved base64 hash value.
    pub hash_value: Option<String>,
    /// Preserved base64 salt value.
    pub salt_value: Option<String>,
    /// Hash iteration count (default `100000`).
    pub spin_count: Option<u32>,
    /// Allowed operations (e.g. `selectLockedCells`, `selectUnlockedCells`, `formatCells`, ...).
    pub allowed: Option<Vec<String>>,
    /// Editable range exceptions.
    pub editable_ranges: Option<Vec<XlsxEditableRange>>,
}

/// Worksheet view configuration (`XlsxView`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxView {
    /// View mode (`normal`, `pageBreakPreview`, `pageLayout`).
    pub mode: Option<String>,
    /// Show row/column headings.
    pub show_headings: Option<bool>,
    /// Show page layout ruler.
    pub show_ruler: Option<bool>,
    /// Show zero values.
    pub show_zeros: Option<bool>,
    /// Active cell address.
    pub active_cell: Option<String>,
    /// Selection `sqref`.
    pub selection: Option<String>,
    /// Top-left visible cell.
    pub top_left: Option<String>,
    /// Frozen/split pane top-left cell.
    pub pane_top_left: Option<String>,
    /// Horizontal split position.
    pub split_x: Option<f64>,
    /// Vertical split position.
    pub split_y: Option<f64>,
    /// Zoom scale percentage (`10..=400`).
    pub zoom: Option<f64>,
    /// Normal view zoom percentage.
    pub normal_zoom: Option<f64>,
    /// Right-to-left sheet flag.
    pub right_to_left: Option<bool>,
    /// Pane state (`frozen`, `frozenSplit`, `split`).
    pub state: Option<String>,
    /// Active pane (`bottomRight`, `topRight`, `bottomLeft`, `topLeft`).
    pub active_pane: Option<String>,
}

/// Ignored error entry (`XlsxIgnoredError`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxIgnoredError {
    /// Target `sqref` range.
    pub range: String,
    /// SpreadsheetML ignoredError attribute tokens (e.g. `"numberStoredAsText"`).
    pub types: Vec<String>,
}

/// Optional worksheet report layout settings (`XlsxLayout`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxLayout {
    /// Number of frozen header rows.
    pub freeze_rows: Option<u32>,
    /// Number of frozen left columns.
    pub freeze_columns: Option<u32>,
    /// Shorthand AutoFilter range (`Some(None)` clears, `Some(Some(r))` sets).
    pub auto_filter: Option<Option<String>>,
    /// Structured AutoFilter criteria and sort state.
    pub filter: Option<XlsxFilter>,
    /// Page orientation (`"portrait"` or `"landscape"`).
    pub orientation: Option<String>,
    /// Paper size code.
    pub paper_size: Option<u32>,
    /// Single print area shortcut (`Some(None)` clears).
    pub print_area: Option<Option<String>>,
    /// Ordered list of print area rectangles.
    pub print_areas: Option<Vec<String>>,
    /// Print area encoding (`"union"` or `"exceljs"`).
    pub print_area_encoding: Option<String>,
    /// Repeat print rows (`Some(None)` clears, e.g. `"1:2"`).
    pub repeat_rows: Option<Option<String>>,
    /// Repeat print columns (`Some(None)` clears, e.g. `"A:B"`).
    pub repeat_columns: Option<Option<String>>,
    /// Display gridlines flag.
    pub grid_lines: Option<bool>,
    /// Print gridlines flag.
    pub print_grid_lines: Option<bool>,
    /// Print row/column headings flag.
    pub print_headings: Option<bool>,
    /// Fit-to-pages width.
    pub fit_width: Option<u32>,
    /// Fit-to-pages height.
    pub fit_height: Option<u32>,
    /// Explicit print scale percentage (`10..=400`, mutually exclusive with fitWidth/fitHeight).
    pub scale: Option<u32>,
    /// Page order (`"downThenOver"` or `"overThenDown"`).
    pub page_order: Option<String>,
    /// First page number (emits `firstPageNumber` and `useFirstPageNumber="1"`).
    pub first_page_number: Option<u32>,
    /// Black-and-white monochrome printing.
    pub black_and_white: Option<bool>,
    /// Draft quality printing (`pageSetup/@draft`).
    pub draft_quality: Option<bool>,
    /// Horizontal print DPI (`pageSetup/@horizontalDpi`).
    pub horizontal_dpi: Option<u32>,
    /// Vertical print DPI (`pageSetup/@verticalDpi`).
    pub vertical_dpi: Option<u32>,
    /// Error cell print treatment (`"displayed"`, `"blank"`, `"dash"`, `"NA"`).
    pub print_errors: Option<String>,
    /// Cell comment printing mode (`"none"`, `"atEnd"`, `"asDisplayed"`).
    pub cell_comments: Option<String>,
    /// Worksheet protection (`Some(None)` clears).
    pub protection: Option<Option<XlsxProtection>>,
    /// Sheet view configuration.
    pub view: Option<XlsxView>,
    /// Tab color token.
    pub tab_color: Option<String>,
    /// Default row height in points.
    pub default_row_height: Option<f64>,
    /// Default row visibility (`sheetFormatPr/@zeroHeight`).
    pub default_rows_hidden: Option<bool>,
    /// Default column width in Excel character units.
    pub default_column_width: Option<f64>,
    /// Outline summary rows below detail.
    pub summary_below: Option<bool>,
    /// Outline summary columns right of detail.
    pub summary_right: Option<bool>,
    /// Page margins in inches.
    pub margins: Option<XlsxMargins>,
    /// Headers and footers text.
    pub headers: Option<XlsxHeaders>,
    /// Header/footer images.
    pub headers_images: Option<Vec<XlsxHeaderImage>>,
    /// Center horizontally on page.
    pub center_horizontal: Option<bool>,
    /// Center vertically on page.
    pub center_vertical: Option<bool>,
    /// Manual row breaks (1-based break-after positions).
    pub row_breaks: Option<Vec<u32>>,
    /// Manual column breaks (1-based break-after positions).
    pub column_breaks: Option<Vec<u32>>,
    /// Manual row break spans.
    pub row_break_spans: Option<Vec<XlsxPageBreak>>,
    /// Manual column break spans.
    pub column_break_spans: Option<Vec<XlsxPageBreak>>,
    /// Default display format for native dates written to this sheet.
    pub default_date_format: Option<String>,
    /// Ignored error entries.
    pub ignored_errors: Option<Vec<XlsxIgnoredError>>,
}

/// Workbook window view geometry (`XlsxBookView`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct XlsxBookView {
    /// Window X position in twips.
    pub x: Option<i32>,
    /// Window Y position in twips.
    pub y: Option<i32>,
    /// Window width in twips.
    pub width: Option<u32>,
    /// Window height in twips.
    pub height: Option<u32>,
    /// Zero-based first visible tab index.
    pub first_tab: Option<u32>,
    /// Window visibility (`visible`, `hidden`, `veryHidden`).
    pub visibility: Option<String>,
}

/// Workbook calculation settings (`XlsxCalculation`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct XlsxCalculation {
    /// Calculation mode (`"auto"`, `"manual"`, `"autoExceptTables"`).
    pub mode: Option<String>,
    /// Full calculation on load flag.
    pub full_calc_on_load: Option<bool>,
    /// Force full calculation flag.
    pub force_full_calc: Option<bool>,
    /// Enable iterative calculation.
    pub iterate: Option<bool>,
    /// Maximum iterations (positive integer).
    pub iterate_count: Option<u32>,
    /// Maximum change delta (nonnegative finite float).
    pub iterate_delta: Option<f64>,
}

/// Workbook-level structure/window protection (`XlsxWorkbookProtection`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct XlsxWorkbookProtection {
    /// Lock workbook tab structure.
    pub lock_structure: Option<bool>,
    /// Lock workbook windows.
    pub lock_windows: Option<bool>,
    /// Optional password.
    pub password: Option<String>,
}

/// Workbook defined name (`XlsxDefinedName`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxDefinedName {
    /// Name identifier.
    pub name: String,
    /// Formula expression (no leading `=`).
    pub formula: String,
    /// Optional comment string.
    pub comment: Option<String>,
    /// Optional sheet scope (exact worksheet name; `None` for workbook-global).
    pub sheet: Option<String>,
    /// Hidden flag (`definedName/@hidden`).
    pub hidden: Option<bool>,
}

/// Workbook tab visibility.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum SheetVisibility {
    /// Visible tab (`"visible"`).
    #[default]
    Visible,
    /// Hidden tab (`"hidden"`).
    Hidden,
    /// Very hidden tab (`"veryHidden"`).
    VeryHidden,
}

impl SheetVisibility {
    /// Returns `"visible"`, `"hidden"`, or `"veryHidden"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Hidden => "hidden",
            Self::VeryHidden => "veryHidden",
        }
    }

    /// Parses a sheet visibility string.
    pub fn parse(s: &str) -> XlsxResult<Self> {
        match s {
            "visible" => Ok(Self::Visible),
            "hidden" => Ok(Self::Hidden),
            "veryHidden" => Ok(Self::VeryHidden),
            other => Err(XlsxError::value(format!(
                "invalid sheet visibility {other:?}"
            ))),
        }
    }
}

/// Workbook tab descriptor (`XlsxTab`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxTab {
    /// Persistent numeric sheet ID (`sheet/@sheetId`).
    pub id: u32,
    /// Tab name.
    pub name: String,
    /// Tab kind (`"worksheet"`, `"chartsheet"`, or `"opaque"`).
    pub kind: String,
    /// Tab visibility.
    pub visibility: SheetVisibility,
}

/// Calculation chain entry (`XlsxChainEntry`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XlsxChainEntry {
    /// Resolved numeric sheet ID.
    pub sheet_id: u32,
    /// Cell A1 address.
    pub address: String,
    /// `l` attribute (new dependency level).
    pub new_level: Option<bool>,
    /// `s` attribute (child chain).
    pub child_chain: Option<bool>,
    /// `t` attribute (new thread).
    pub new_thread: Option<bool>,
    /// `a` attribute (array formula).
    pub array: Option<bool>,
}

/// Custom property scalar/tagged value for XLSX bindings.
#[derive(Clone, Debug, PartialEq)]
pub enum XlsxCustomPropValue {
    /// String (`vt:lpwstr`).
    String(String),
    /// Signed 32-bit integer (`vt:i4`).
    I4(i32),
    /// IEEE 754 binary64 float (`vt:r8`).
    R8(f64),
    /// Boolean (`vt:bool`).
    Bool(bool),
    /// UTC timestamp (`vt:filetime`).
    DateTime(DateTime<Utc>),
    /// Linked property referencing a workbook defined name with optional cached value.
    Linked {
        /// Target defined name (`linkTarget`).
        link_target: String,
        /// Optional cached scalar value (defaults to empty string when omitted).
        cached: Option<Box<XlsxCustomPropValue>>,
    },
}

/// Combined core properties exposed on XLSX workbooks (including `company` / `manager` from `app.xml`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct XlsxCoreProps {
    /// Document title.
    pub title: Option<String>,
    /// Document subject.
    pub subject: Option<String>,
    /// Document creator.
    pub creator: Option<String>,
    /// Last modifier.
    pub last_modified_by: Option<String>,
    /// Document description.
    pub description: Option<String>,
    /// Keywords.
    pub keywords: Option<String>,
    /// Category.
    pub category: Option<String>,
    /// Content status.
    pub status: Option<String>,
    /// Identifier.
    pub identifier: Option<String>,
    /// Language.
    pub language: Option<String>,
    /// Revision.
    pub revision: Option<String>,
    /// Version.
    pub version: Option<String>,
    /// Created UTC timestamp.
    pub created: Option<DateTime<Utc>>,
    /// Modified UTC timestamp.
    pub modified: Option<DateTime<Utc>>,
    /// Last printed UTC timestamp.
    pub last_printed: Option<DateTime<Utc>>,
    /// Company (stored in `docProps/app.xml`).
    pub company: Option<String>,
    /// Manager (stored in `docProps/app.xml`).
    pub manager: Option<String>,
}

/// Workbook metadata returned by `inspectXlsx` (`XlsxInfo`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxInfo {
    /// Ordered tab inventory.
    pub tabs: Vec<XlsxTab>,
    /// Active tab name.
    pub active_tab: String,
    /// Workbook date system.
    pub date_system: DateSystem,
    /// Core properties (including `company`/`manager`).
    pub properties: XlsxCoreProps,
    /// Extended properties.
    pub extended_properties: crate::ooxml::ExtendedProperties,
    /// Custom properties map.
    pub custom_properties: BTreeMap<String, XlsxCustomPropValue>,
}

/// Single shared-string entry yielded by `scanXlsxSharedStrings` (`XlsxSharedStringEntry`).
#[derive(Clone, Debug, PartialEq)]
pub struct XlsxSharedStringEntry {
    /// Original zero-based shared-string index.
    pub index: u32,
    /// Decoded plain text (concatenation of displayed runs, excluding phonetic annotations).
    pub text: String,
    /// Rich text runs when the `<si>` entry is rich; `None` for plain `<t>` entries.
    pub runs: Option<Vec<XlsxRun>>,
}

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
