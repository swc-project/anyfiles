//! Clean-room XLSX (SpreadsheetML) reading, editing, writing, scanning, and streaming engine.
//!
//! Built exclusively on [`crate::ooxml`] and standard workspace crates, implementing ECMA-376
//! Parts 1, 2, 3, and 4 and MS-XLSX / MS-OI29500 without any external XLSX library dependency.

pub mod address;
pub mod bridge;
pub mod bridge_codec;
pub mod charts;
pub mod dates;
pub mod error;
pub mod formula;
pub mod numfmt;
pub mod objects;
pub mod projection;
pub mod scan;
pub mod shared_strings;
pub mod stream;
pub mod styles;
pub mod types;
pub mod workbook;
pub mod worksheet;

pub use address::{CellCoord, CellRange, LongTextPolicy, SheetCollision};
pub use dates::{
    DateEpochMode, DateSystem, DurationMode, InvalidDatesMode, IsoTimeAnchor, LeapDay1900Mode,
    PrecisionMode, TemporalKind,
};
pub use error::{RequestedKey, XlsxError, XlsxErrorCode, XlsxErrorReason, XlsxLimits, XlsxResult};
pub use scan::{PackageSharedStringScanner, XlsxRowScanner, XlsxSheetScanner};
pub use stream::StreamWorkbookBuilder;
pub use styles::StyleSheet;
pub use types::*;
pub use workbook::{ChartSheet, WorkbookTab, XlsxWorkbook, XlsxXmlTarget};
pub use worksheet::Worksheet;
