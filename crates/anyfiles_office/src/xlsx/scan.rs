//! Bounded-memory streaming XLSX scanners:
//! - [`PackageSharedStringScanner`] (`scanXlsxSharedStrings`)
//! - [`XlsxRowScanner`] (`scanXlsxRows`)
//! - [`XlsxSheetScanner`] (`scanXlsxSheets`, including `declaredRange` and `mergeRanges`)

mod cursor;
mod row_parser;

pub use cursor::ActiveSheetCursor;

use cursor::ScanWorkbookContext;

use crate::ooxml::ns::rel_type;
use crate::ooxml::{PackageReader, ZipPartReader, ZipSource};
use crate::xlsx::address::CellRange;
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxLimits, XlsxResult};
use crate::xlsx::projection::build_records_from_rows;
use crate::xlsx::shared_strings::SharedStringScanner;
use crate::xlsx::types::{
    FormulaProjection, XlsxProjection, XlsxRecord, XlsxRecordOptions, XlsxRow, XlsxScanOptions,
    XlsxSharedStringEntry, XlsxTab,
};
use crate::xlsx::workbook::resolve_workbook_part;

/// Streaming scanner over the original `xl/sharedStrings.xml` entries.
pub struct PackageSharedStringScanner {
    _reader: PackageReader,
    inner: SharedStringScanner<ZipPartReader>,
}

impl PackageSharedStringScanner {
    /// Opens a streaming shared-string scanner from `source` with `limits`.
    pub fn open(source: ZipSource, limits: XlsxLimits) -> XlsxResult<Self> {
        limits.validate()?;
        let reader = PackageReader::open(source, limits.to_ooxml_limits())?;
        let wb_part = resolve_workbook_part(&reader)?;
        let wb_rels = reader.read_part_rels(&wb_part)?;

        let inner = if let Some(rel) = wb_rels.first_by_type(rel_type::SHARED_STRINGS) {
            let target = rel.resolve_internal(Some(&wb_part))?;
            if !reader.has_part(&target) {
                return Err(XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidZip),
                    format!("sharedStrings relationship targets missing part {target}"),
                ));
            }
            let part_reader = reader.open_part(&target)?;
            SharedStringScanner::new(part_reader, reader.limits().max_xml_depth)?
        } else {
            SharedStringScanner::empty()
        };

        Ok(Self {
            _reader: reader,
            inner,
        })
    }

    /// Pulls the next `<si>` entry in source order, or `None` at EOF.
    pub fn next_entry(&mut self) -> XlsxResult<Option<XlsxSharedStringEntry>> {
        self.inner.next_entry()
    }
}

/// Streaming single-sheet row scanner (`scanXlsxRows`).
pub struct XlsxRowScanner {
    ctx: ScanWorkbookContext,
    cursor: ActiveSheetCursor,
    proj: XlsxProjection,
    metadata: bool,
    for_js: bool,
    closed: bool,
}

impl XlsxRowScanner {
    /// Opens a streaming row scanner for one worksheet.
    pub fn open(source: ZipSource, options: XlsxScanOptions, for_js: bool) -> XlsxResult<Self> {
        let mut proj = options.projection.clone();
        if let Some(r) = &options.range {
            proj.range = Some(r.clone());
        }
        if let Some(f) = options.formulas {
            proj.formulas = f;
        }
        if let Some(e) = options.empty_rows {
            proj.empty_rows = e;
        }
        let explicit_range = proj.range.as_deref().map(CellRange::parse_a1).transpose()?;

        let ctx = ScanWorkbookContext::open(source, options.limits)?;
        let tab_idx = ctx.resolve_target_worksheet(&options)?;
        let (tab, part_opt) = ctx.tabs[tab_idx].clone();
        let part = part_opt.ok_or_else(|| {
            XlsxError::invalid(
                Some(XlsxErrorReason::InvalidZip),
                format!("worksheet {:?} has no valid OPC part", tab.name),
            )
        })?;
        let cursor = ActiveSheetCursor::open(&ctx, tab, &part, explicit_range, options.metadata)?;

        Ok(Self {
            ctx,
            cursor,
            proj,
            metadata: options.metadata,
            for_js,
            closed: false,
        })
    }

    /// Pulls the next row, or `Ok(None)` at end of sheet.
    pub fn next_row(&mut self) -> XlsxResult<Option<XlsxRow>> {
        if self.closed {
            return Ok(None);
        }
        self.cursor
            .next_row(&self.ctx, &self.proj, self.metadata, self.for_js)
    }

    /// Pulls up to `max_rows` rows in one batch (used by async Node thread pool / Python GIL-free batching).
    pub fn next_batch(&mut self, max_rows: usize) -> XlsxResult<Vec<XlsxRow>> {
        let mut batch = Vec::with_capacity(max_rows.min(256));
        for _ in 0..max_rows {
            match self.next_row()? {
                Some(row) => batch.push(row),
                None => break,
            }
        }
        Ok(batch)
    }

    /// Closes the scanner and releases underlying resources.
    pub fn close(&mut self) {
        self.closed = true;
        self.cursor.xml = None;
    }
}

/// Multi-sheet streaming scanner (`scanXlsxSheets`).
pub struct XlsxSheetScanner {
    ctx: ScanWorkbookContext,
    ws_tab_indices: Vec<usize>,
    next_ws_pos: usize,
    current: Option<ActiveSheetCursor>,
    proj: XlsxProjection,
    explicit_range: Option<CellRange>,
    metadata: bool,
    for_js: bool,
    closed: bool,
}

impl XlsxSheetScanner {
    /// Opens a streaming scanner over worksheets in workbook order.
    pub fn open(source: ZipSource, options: XlsxScanOptions, for_js: bool) -> XlsxResult<Self> {
        let mut proj = options.projection.clone();
        if let Some(r) = &options.range {
            proj.range = Some(r.clone());
        }
        if let Some(f) = options.formulas {
            proj.formulas = f;
        }
        if let Some(e) = options.empty_rows {
            proj.empty_rows = e;
        }
        let explicit_range = proj.range.as_deref().map(CellRange::parse_a1).transpose()?;

        let ctx = ScanWorkbookContext::open(source, options.limits)?;
        let ws_tab_indices = if options.active || options.sheet.is_some() {
            vec![ctx.resolve_target_worksheet(&options)?]
        } else {
            ctx.tabs
                .iter()
                .enumerate()
                .filter_map(|(i, (t, _))| (t.kind == "worksheet").then_some(i))
                .collect()
        };

        Ok(Self {
            ctx,
            ws_tab_indices,
            next_ws_pos: 0,
            current: None,
            proj,
            explicit_range,
            metadata: options.metadata,
            for_js,
            closed: false,
        })
    }

    /// Advances to the next worksheet, closing the previous sheet cursor.
    ///
    /// Returns `(tab, date_system, declared_range)` immediately after parsing the worksheet header.
    pub fn next_sheet(&mut self) -> XlsxResult<Option<(XlsxTab, DateSystem, Option<String>)>> {
        if self.closed {
            return Ok(None);
        }
        // Close previous sheet first
        self.current = None;

        if self.next_ws_pos >= self.ws_tab_indices.len() {
            return Ok(None);
        }
        let tab_idx = self.ws_tab_indices[self.next_ws_pos];
        self.next_ws_pos += 1;

        let (tab, part_opt) = self.ctx.tabs[tab_idx].clone();
        let part = part_opt.ok_or_else(|| {
            XlsxError::invalid(
                Some(XlsxErrorReason::InvalidZip),
                format!("worksheet {:?} has no valid OPC part", tab.name),
            )
        })?;
        let cursor = ActiveSheetCursor::open(
            &self.ctx,
            tab.clone(),
            &part,
            self.explicit_range,
            self.metadata,
        )?;
        let declared = cursor.declared_range_str();
        self.current = Some(cursor);
        Ok(Some((tab, self.ctx.date_system, declared)))
    }

    /// Pulls the next row from the currently active scanned sheet.
    pub fn next_row(&mut self) -> XlsxResult<Option<XlsxRow>> {
        let Some(cur) = self.current.as_mut() else {
            return Ok(None);
        };
        cur.next_row(&self.ctx, &self.proj, self.metadata, self.for_js)
    }

    /// Pulls a batch of rows from the currently active scanned sheet.
    pub fn next_row_batch(&mut self, max_rows: usize) -> XlsxResult<Vec<XlsxRow>> {
        let mut out = Vec::with_capacity(max_rows.min(256));
        for _ in 0..max_rows {
            match self.next_row()? {
                Some(r) => out.push(r),
                None => break,
            }
        }
        Ok(out)
    }

    /// Drains the active scanned sheet with record selection and projection options applied,
    /// converting the selected rows into [`XlsxRecord`] entries.
    pub fn collect_records(
        &mut self,
        opts: &XlsxRecordOptions,
        has_explicit_projection: bool,
    ) -> XlsxResult<Vec<XlsxRecord>> {
        let Some(cur) = self.current.as_mut() else {
            return Ok(Vec::new());
        };
        let mut proj = if has_explicit_projection || opts.projection != XlsxProjection::default() {
            opts.projection.clone()
        } else {
            self.proj.clone()
        };
        if let Some(r) = &opts.range {
            proj.range = Some(r.clone());
        }
        if opts.visible_only {
            proj.visible_only = true;
        }
        let explicit_range = proj.range.as_deref().map(CellRange::parse_a1).transpose()?;
        let col_start = explicit_range.map_or(1, |r| r.start.col);

        cur.explicit_range = explicit_range;
        if cur.last_emitted_row == 0 {
            cur.next_gap_row = explicit_range.map_or(1, |r| r.start.row);
        }

        let need_formatted = opts.header_mode == crate::xlsx::types::HeaderMode::SheetJs;
        let mut all_rows = Vec::new();
        while let Some((r, fmt)) =
            cur.next_row_with_formatted(&self.ctx, &proj, false, self.for_js, need_formatted)?
        {
            let formatted = if need_formatted {
                fmt
            } else {
                vec![None; r.values.len()]
            };
            all_rows.push((r.index, r.values, formatted));
        }
        build_records_from_rows(all_rows, col_start, opts)
    }

    /// Drains any unread rows on the current sheet and returns its merged A1 ranges in source order.
    pub fn take_merge_ranges(&mut self) -> XlsxResult<Vec<String>> {
        let Some(cur) = self.current.as_mut() else {
            return Ok(Vec::new());
        };
        cur.take_merge_ranges()
    }

    /// Closes the sheet scanner and drops any open sheet streams.
    pub fn close(&mut self) {
        self.closed = true;
        self.current = None;
    }
}

/// Ensures `FormulaProjection` import stays used for doc tests.
const _: FormulaProjection = FormulaProjection::Formula;
