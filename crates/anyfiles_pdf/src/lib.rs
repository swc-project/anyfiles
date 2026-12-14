//! High-performance PDF processing.
//!
//! This crate holds the page operations of the PDF family: it copies,
//! merges, splits, selects, removes, reorders, and rotates the pages of PDF
//! files, and it reads the page count and the page boxes. The `anyfiles`
//! crate detects PDF formats (`anyfiles::pdf`).

#![deny(unsafe_code)]

mod copy;
mod error;
mod info;
mod input;
mod load;
mod merge;
mod ranges;
mod rotate;
mod selection;
mod split;
#[cfg(test)]
mod test_pdf;
mod tree;
mod write;

pub use error::{Error, ErrorKind, Result};
pub use info::{PageBox, PageInfo, PdfInfo, PdfSummary, Rect, read_pdf_info, read_pdf_summary};
pub use input::{MAX_FILE_SIZE, read_file, read_source};
pub use load::Password;
pub use merge::{
    CopyOptions, FormFields, MergeOptions, Part, merge_pdfs, remove_pages, select_page_ranges,
    select_pages,
};
pub use ranges::{MAX_PAGE_COUNT, parse_page_ranges};
pub use rotate::{PageAngles, RotateMode, check_angle, rotate_pages};
pub use selection::{
    MAX_SELECTED_PAGES, PageRange, SelectionItem, has_page_index, resolve_selection,
};
pub use split::{SplitBy, SplitOptions, split_pdf};
pub use write::WriteOptions;
