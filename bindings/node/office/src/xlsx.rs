//! Native NAPI-RS bindings for XLSX reading, editing, writing, scanning, and streaming.

pub mod io;
pub mod scanners;
pub mod stream_writer;
pub mod workbook;

use anyfiles::source::errno_name;
use anyfiles_office::xlsx::bridge_codec::error_to_json;
use anyfiles_office::xlsx::error::{XlsxError, XlsxErrorCode};
use napi::bindgen_prelude::*;

pub use io::{
    xlsx_inspect_bytes, xlsx_inspect_bytes_sync, xlsx_inspect_file, xlsx_inspect_file_sync,
    xlsx_open_bytes, xlsx_open_bytes_sync, xlsx_open_file, xlsx_open_file_sync,
};
pub use scanners::{
    NativeXlsxRowScanner, NativeXlsxSharedStringScanner, NativeXlsxSheetScanner,
    xlsx_scan_rows_bytes, xlsx_scan_rows_bytes_sync, xlsx_scan_rows_file, xlsx_scan_rows_file_sync,
    xlsx_scan_sheets_bytes, xlsx_scan_sheets_bytes_sync, xlsx_scan_sheets_file,
    xlsx_scan_sheets_file_sync, xlsx_scan_sst_bytes, xlsx_scan_sst_bytes_sync, xlsx_scan_sst_file,
    xlsx_scan_sst_file_sync,
};
pub use stream_writer::NativeXlsxStreamWriter;
pub use workbook::NativeXlsxWorkbook;

/// Converts an [`XlsxError`] into a JS `Error` carrying the exact structured metadata
/// (`code`, `reason`, `sheet`, `address`, `requested`, `available`, and Node errno `code`/`path`
/// for I/O failures).
pub(super) fn xlsx_err_to_napi(env: &Env, err: XlsxError, path: Option<&str>) -> Error {
    let build = || -> Result<Error> {
        if err.code == XlsxErrorCode::Io
            && let Some(io) = &err.io
        {
            let errno = errno_name(io);
            let msg = match (errno, path) {
                (Some(c), Some(p)) => format!("{c}: {io}, '{p}'"),
                (Some(c), None) => format!("{c}: {io}"),
                (None, Some(p)) => format!("{io}, '{p}'"),
                (None, None) => io.to_string(),
            };
            let mut obj = env.create_error(Error::from_reason(msg))?;
            obj.set_named_property("code", errno.unwrap_or("ERR_IO"))?;
            if let Some(p) = path {
                obj.set_named_property("path", p)?;
            }
            return Ok(Error::from_unknown_without_coercion(obj.to_unknown()));
        }

        let mut obj = env.create_error(Error::from_reason(err.message.clone()))?;
        obj.set_named_property("code", err.code.as_str())?;
        if let Some(reason) = err.reason {
            obj.set_named_property("reason", reason.as_str())?;
        }
        if let Some(sheet) = &err.sheet {
            obj.set_named_property("sheet", sheet.as_str())?;
        }
        if let Some(addr) = &err.address {
            obj.set_named_property("address", addr.as_str())?;
        }
        if let Some(req) = &err.requested {
            match req {
                anyfiles_office::xlsx::error::RequestedKey::Name(s) => {
                    obj.set_named_property("requested", s.as_str())?;
                }
                anyfiles_office::xlsx::error::RequestedKey::Index(i) => {
                    obj.set_named_property("requested", *i as f64)?;
                }
            }
        }
        if let Some(avail) = &err.available {
            obj.set_named_property("available", avail.clone())?;
        }
        obj.set_named_property("__xlsxErrorJson", error_to_json(&err))?;
        Ok(Error::from_unknown_without_coercion(obj.to_unknown()))
    };
    build().unwrap_or_else(|e| e)
}
