use crate::xlsx::dates::TemporalKind;
use crate::xlsx::error::{XlsxError, XlsxResult};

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
