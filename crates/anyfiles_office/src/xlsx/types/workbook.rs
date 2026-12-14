use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use super::objects::XlsxFilter;
use super::values::{XlsxMargins, XlsxRun};
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{XlsxError, XlsxResult};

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
    /// Preserved legacy `password` verifier (16-bit hash in hex) from an existing sheet.
    pub legacy_password_hash: Option<String>,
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
