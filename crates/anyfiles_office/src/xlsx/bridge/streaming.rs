use std::path::Path;

use serde_json::{Value as Json, json};

use crate::ooxml::ZipSource;
use crate::xlsx::bridge_codec::*;
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::scan::{PackageSharedStringScanner, XlsxRowScanner, XlsxSheetScanner};
use crate::xlsx::stream::StreamWorkbookBuilder;
use crate::xlsx::types::{XlsxRowWrite, XlsxSheetEnd};

// ---------------------------------------------------------------------------
// Streaming Scanners

/// Streaming shared-string table scanner bridge.
pub struct BridgeSharedStringScanner {
    inner: Option<PackageSharedStringScanner>,
}

impl BridgeSharedStringScanner {
    /// Opens from bytes.
    pub fn open_bytes(bytes: Vec<u8>, options_json: Option<&str>) -> XlsxResult<Self> {
        let opts = decode_read_options(options_json)?;
        let inner = PackageSharedStringScanner::open(ZipSource::from_bytes(bytes), opts.limits)?;
        Ok(Self { inner: Some(inner) })
    }

    /// Opens from file path.
    pub fn open_file(path: impl AsRef<Path>, options_json: Option<&str>) -> XlsxResult<Self> {
        let opts = decode_read_options(options_json)?;
        let inner = PackageSharedStringScanner::open(ZipSource::from_path(path)?, opts.limits)?;
        Ok(Self { inner: Some(inner) })
    }

    /// Pulls up to `max_items` shared string entries as a JSON array.
    pub fn next_batch(&mut self, max_items: usize) -> XlsxResult<String> {
        let Some(inner) = self.inner.as_mut() else {
            return Ok("[]".to_owned());
        };
        let cap = max_items.max(1);
        let mut batch = Vec::with_capacity(cap.min(256));
        for _ in 0..cap {
            match inner.next_entry()? {
                Some(entry) => batch.push(encode_shared_string_entry(&entry)),
                None => break,
            }
        }
        Ok(json!(batch).to_string())
    }

    /// Closes the scanner and releases its underlying archive handle/buffer.
    pub fn close(&mut self) {
        self.inner = None;
    }
}

/// Streaming single-worksheet row scanner bridge.
pub struct BridgeRowScanner {
    inner: XlsxRowScanner,
}

impl BridgeRowScanner {
    /// Opens from bytes.
    pub fn open_bytes(
        bytes: Vec<u8>,
        options_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<Self> {
        let opts = decode_scan_options(options_json)?;
        let inner = XlsxRowScanner::open(ZipSource::from_bytes(bytes), opts, for_js)?;
        Ok(Self { inner })
    }

    /// Opens from file path.
    pub fn open_file(
        path: impl AsRef<Path>,
        options_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<Self> {
        let opts = decode_scan_options(options_json)?;
        let inner = XlsxRowScanner::open(ZipSource::from_path(path)?, opts, for_js)?;
        Ok(Self { inner })
    }

    /// Pulls up to `max_rows` rows as a JSON array.
    pub fn next_batch(&mut self, max_rows: usize) -> XlsxResult<String> {
        let batch = self.inner.next_batch(max_rows.max(1))?;
        Ok(json!(batch.iter().map(encode_row).collect::<Vec<_>>()).to_string())
    }

    /// Closes the scanner.
    pub fn close(&mut self) {
        self.inner.close();
    }
}

/// Streaming multi-worksheet scanner bridge.
pub struct BridgeSheetScanner {
    inner: XlsxSheetScanner,
    reading_records: bool,
}

impl BridgeSheetScanner {
    /// Opens from bytes.
    pub fn open_bytes(
        bytes: Vec<u8>,
        options_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<Self> {
        let opts = decode_scan_options(options_json)?;
        let inner = XlsxSheetScanner::open(ZipSource::from_bytes(bytes), opts, for_js)?;
        Ok(Self {
            inner,
            reading_records: false,
        })
    }

    /// Opens from file path.
    pub fn open_file(
        path: impl AsRef<Path>,
        options_json: Option<&str>,
        for_js: bool,
    ) -> XlsxResult<Self> {
        let opts = decode_scan_options(options_json)?;
        let inner = XlsxSheetScanner::open(ZipSource::from_path(path)?, opts, for_js)?;
        Ok(Self {
            inner,
            reading_records: false,
        })
    }

    /// Advances to the next worksheet, returning JSON `{ tab, dateSystem, declaredRange }` or `None`.
    pub fn next_sheet(&mut self) -> XlsxResult<Option<String>> {
        self.reading_records = false;
        let Some((tab, ds, declared)) = self.inner.next_sheet()? else {
            return Ok(None);
        };
        Ok(Some(
            json!({
                "tab": encode_tab(&tab),
                "dateSystem": ds.as_str(),
                "declaredRange": declared,
            })
            .to_string(),
        ))
    }

    /// Pulls up to `max_rows` rows from the current sheet as JSON array.
    pub fn next_row_batch(&mut self, max_rows: usize) -> XlsxResult<String> {
        let batch = self.inner.next_row_batch(max_rows.max(1))?;
        Ok(json!(batch.iter().map(encode_row).collect::<Vec<_>>()).to_string())
    }

    /// Returns up to 128 records. The first call sets the options for the sheet.
    pub fn next_record_batch(&mut self, opts_json: Option<&str>) -> XlsxResult<String> {
        if !self.reading_records {
            let opts = decode_record_options(opts_json)?;
            let has_explicit_projection = opts_json
                .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
                .and_then(|v| v.as_object().map(|m| m.contains_key("projection")))
                .unwrap_or(false);
            self.inner.start_records(opts, has_explicit_projection)?;
            self.reading_records = true;
        }
        let recs = self.inner.next_record_batch()?;
        Ok(json!(recs.iter().map(encode_record).collect::<Vec<_>>()).to_string())
    }

    /// Drains the current sheet and converts all rows to records according to `opts_json`.
    pub fn collect_records(&mut self, opts_json: Option<&str>) -> XlsxResult<String> {
        let opts = decode_record_options(opts_json)?;
        let has_explicit_projection = opts_json
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
            .and_then(|v| v.as_object().map(|m| m.contains_key("projection")))
            .unwrap_or(false);
        let recs = self.inner.collect_records(&opts, has_explicit_projection)?;
        Ok(json!(recs.iter().map(encode_record).collect::<Vec<_>>()).to_string())
    }

    /// Drains any unread rows on the current sheet and returns its merged A1 ranges.
    pub fn take_merge_ranges(&mut self) -> XlsxResult<Vec<String>> {
        self.inner.take_merge_ranges()
    }

    /// Closes the scanner.
    pub fn close(&mut self) {
        self.inner.close();
    }
}

// ---------------------------------------------------------------------------
// Streaming Writer

/// Stateful streaming XLSX writer bridge (powers `streamXlsxRows` and `streamXlsxEvents`).
pub struct BridgeStreamWriter {
    inner: Option<StreamWorkbookBuilder>,
}

impl BridgeStreamWriter {
    /// Creates a new streaming workbook writer.
    pub fn new(options_json: Option<&str>) -> XlsxResult<Self> {
        let opts = decode_write_options(options_json)?;
        let inner = StreamWorkbookBuilder::new(opts)?;
        Ok(Self { inner: Some(inner) })
    }

    fn inner_mut(&mut self) -> XlsxResult<&mut StreamWorkbookBuilder> {
        self.inner
            .as_mut()
            .ok_or_else(|| XlsxError::value("stream writer already finished"))
    }

    /// Declares a worksheet tab.
    pub fn declare_sheet(&mut self, sheet_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(sheet_json)
            .map_err(|e| XlsxError::value(format!("invalid stream sheet JSON: {e}")))?;
        let sh = decode_stream_sheet(&v)?;
        self.inner_mut()?.declare_sheet(sh)
    }

    /// Declares a chart sheet tab.
    pub fn declare_chart_sheet(&mut self, chart_sheet_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(chart_sheet_json)
            .map_err(|e| XlsxError::value(format!("invalid stream chartSheet JSON: {e}")))?;
        let cs = decode_stream_chart_sheet(&v)?;
        self.inner_mut()?.declare_chart_sheet(cs)
    }

    /// Appends a batch of rows to `sheet_name`.
    pub fn push_rows(&mut self, sheet_name: &str, rows_json: &str) -> XlsxResult<()> {
        let v: Json = serde_json::from_str(rows_json)
            .map_err(|e| XlsxError::value(format!("invalid stream rows JSON: {e}")))?;
        let arr = v
            .as_array()
            .ok_or_else(|| XlsxError::value("stream rows must be an array"))?;
        let round = self.inner_mut()?.round_large_integers();
        let mut decoded: Vec<XlsxRowWrite> = Vec::with_capacity(arr.len());
        for item in arr {
            decoded.push(decode_row_write_with_policy(item, round)?);
        }
        let b = self.inner_mut()?;
        for row in decoded {
            b.push_row(sheet_name, row)?;
        }
        Ok(())
    }

    /// Returns the last 1-based row number written to `sheet_name` (or 0 if none).
    pub fn last_row_of(&mut self, sheet_name: &str) -> XlsxResult<u32> {
        self.inner_mut()?.last_row_of(sheet_name)
    }

    /// Finalizes `sheet_name` with optional late [`XlsxSheetEnd`] metadata.
    pub fn finish_sheet(&mut self, sheet_name: &str, end_json: Option<&str>) -> XlsxResult<()> {
        let end = match end_json {
            None => XlsxSheetEnd::default(),
            Some(raw) => {
                let v: Json = serde_json::from_str(raw)
                    .map_err(|e| XlsxError::value(format!("invalid XlsxSheetEnd JSON: {e}")))?;
                decode_sheet_end(&v)?
            }
        };
        self.inner_mut()?.finish_sheet(sheet_name, end)
    }

    /// Finalizes the workbook and returns the complete encoded XLSX bytes.
    pub fn finish_to_bytes(&mut self) -> XlsxResult<Vec<u8>> {
        let builder = self
            .inner
            .take()
            .ok_or_else(|| XlsxError::value("stream writer already finished"))?;
        builder.finish_into_writer(Vec::new())
    }
}
