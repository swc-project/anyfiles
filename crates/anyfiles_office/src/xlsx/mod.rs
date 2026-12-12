//! Clean-room XLSX (SpreadsheetML) reading, editing, writing, scanning, and streaming engine.
//!
//! Built exclusively on [`crate::ooxml`] and standard workspace crates, implementing ECMA-376
//! Parts 1, 2, 3, and 4 and MS-XLSX / MS-OI29500 without any external XLSX library dependency.

pub mod address;
pub mod dates;
pub mod error;
pub mod formula;
pub mod numfmt;
pub mod types;

pub use address::{CellCoord, CellRange, LongTextPolicy, SheetCollision};
pub use dates::{
    DateEpochMode, DateSystem, DurationMode, InvalidDatesMode, IsoTimeAnchor, LeapDay1900Mode,
    PrecisionMode, TemporalKind,
};
pub use error::{RequestedKey, XlsxError, XlsxErrorCode, XlsxErrorReason, XlsxLimits, XlsxResult};
pub use types::*;
