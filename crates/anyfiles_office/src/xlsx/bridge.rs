//! High-level stateful bridge handles shared by the Node.js and Python bindings.
//!
//! Every public method takes or returns canonical JSON payloads (decoded/encoded via
//! [`crate::xlsx::bridge_codec`]) plus raw byte buffers for binary payloads, so Node.js and
//! Python expose identical behavior, validation, and structured error metadata.

mod cells;
mod sheet_ops;
mod streaming;
mod workbook;

use std::path::Path;

pub use streaming::{
    BridgeRowScanner, BridgeSharedStringScanner, BridgeSheetScanner, BridgeStreamWriter,
};

use crate::ooxml::ZipSource;
use crate::xlsx::bridge_codec::{decode_read_options, encode_info};
use crate::xlsx::error::XlsxResult;
use crate::xlsx::workbook::XlsxWorkbook;

/// Inspects an XLSX byte buffer without inflating worksheet XML.
pub fn inspect_bytes(bytes: Vec<u8>, options_json: Option<&str>) -> XlsxResult<String> {
    let opts = decode_read_options(options_json)?;
    let info = XlsxWorkbook::inspect(ZipSource::from_bytes(bytes), opts.limits)?;
    Ok(encode_info(&info).to_string())
}

/// Inspects an XLSX file on disk without inflating worksheet XML.
pub fn inspect_file(path: impl AsRef<Path>, options_json: Option<&str>) -> XlsxResult<String> {
    let opts = decode_read_options(options_json)?;
    let src = ZipSource::from_path(path)?;
    let info = XlsxWorkbook::inspect(src, opts.limits)?;
    Ok(encode_info(&info).to_string())
}

/// Stateful editable workbook handle for host language bindings.
pub struct BridgeWorkbook {
    /// Underlying workbook model.
    pub inner: XlsxWorkbook,
}

impl Default for BridgeWorkbook {
    fn default() -> Self {
        Self::new()
    }
}
