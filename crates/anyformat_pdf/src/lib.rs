//! High-performance PDF processing.
//!
//! This crate holds the page operations of the PDF family: it copies,
//! merges, splits, selects, removes, reorders, and rotates the pages of PDF
//! files, and it reads the page count and the page boxes. The `anyformat`
//! crate detects PDF formats (`anyformat::pdf`).

#![deny(unsafe_code)]

mod error;
mod ranges;
mod selection;

pub use error::{Error, ErrorKind, Result};
pub use ranges::{MAX_PAGE_COUNT, parse_page_ranges};
pub use selection::{PageRange, SelectionItem, has_page_index, resolve_selection};
