use std::collections::{BTreeMap, BTreeSet};

use super::cursor::ScanWorkbookContext;
use crate::ooxml::ZipPartReader;
use crate::ooxml::ns::{OFFICE_RELS, SPREADSHEETML};
use crate::ooxml::part_name::PartName;
use crate::ooxml::xml::{XmlEvent, XmlReader};
use crate::xlsx::address::{CellCoord, CellRange, MAX_COL};
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::formula::translate_formula;
use crate::xlsx::numfmt::classify_temporal_format;
use crate::xlsx::projection::{ProjectCellContext, iso_string_to_temporal, project_cell_value};
use crate::xlsx::shared_strings::{read_element_text, read_rich_run};
use crate::xlsx::types::{
    XlsxErrorValue, XlsxFormula, XlsxFormulaGroup, XlsxFormulaKind, XlsxLink, XlsxNote,
    XlsxProjection, XlsxRow, XlsxRun, XlsxScalar, XlsxScannedRowLayout, XlsxStoredCell,
    XlsxTemporal, XlsxValue,
};

pub(super) fn parse_cols_metadata(
    xml: &mut XmlReader<ZipPartReader>,
    hidden_cols: &mut BTreeSet<u32>,
    col_styles: &mut BTreeMap<u32, u32>,
) -> XlsxResult<()> {
    let mut depth = 1usize;
    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if depth == 1 && se.name.matches(Some(SPREADSHEETML), "col") {
                    let is_hidden = se
                        .attr("hidden")
                        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
                    let style_id = se.attr("style").and_then(|s| s.parse::<u32>().ok());
                    if is_hidden || style_id.is_some() {
                        let min = se
                            .attr("min")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(1)
                            .clamp(1, MAX_COL);
                        let max = se
                            .attr("max")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(min)
                            .clamp(min, MAX_COL);
                        if is_hidden {
                            for c in min..=max {
                                hidden_cols.insert(c);
                            }
                        }
                        if let Some(sid) = style_id {
                            for c in min..=max {
                                col_styles.insert(c, sid);
                            }
                        }
                    }
                }
                depth += 1;
            }
            XmlEvent::EndElement(_) => depth -= 1,
            XmlEvent::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

/// Loads the per-cell hyperlink map. The cells that the hyperlink ranges cover count toward
/// `max_cells`, as in the editable worksheet reader.
pub(super) fn load_worksheet_hyperlinks(
    ctx: &ScanWorkbookContext,
    part: &PartName,
    ws_rels: Option<&crate::ooxml::Relationships>,
    sheet_name: &str,
) -> XlsxResult<BTreeMap<CellCoord, XlsxLink>> {
    let mut links = BTreeMap::new();
    let mut hyperlink_cells = 0u64;
    let mut xml = ctx.reader()?.open_xml_part(part)?;
    let mut in_worksheet = false;
    loop {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if !in_worksheet {
                    in_worksheet = true;
                    continue;
                }
                if se.name.matches(Some(SPREADSHEETML), "hyperlinks") {
                    loop {
                        match xml.next_event()? {
                            XmlEvent::StartElement(hl)
                                if hl.name.matches(Some(SPREADSHEETML), "hyperlink") =>
                            {
                                if let Some(ref_s) = hl.attr("ref")
                                    && let Ok(range) = CellRange::parse_a1(ref_s)
                                {
                                    let rows = u64::from(range.end.row - range.start.row) + 1;
                                    let cols = u64::from(range.end.col - range.start.col) + 1;
                                    hyperlink_cells =
                                        hyperlink_cells.saturating_add(rows.saturating_mul(cols));
                                    if hyperlink_cells > ctx.max_cells {
                                        return Err(XlsxError::limit(format!(
                                            "hyperlink range expansion ({hyperlink_cells} cells) exceeds limit of {}",
                                            ctx.max_cells
                                        ))
                                        .with_cell(sheet_name, range.to_a1()));
                                    }
                                    let rid = hl.attr_ns(OFFICE_RELS, "id");
                                    let target = rid
                                        .and_then(|id| ws_rels.and_then(|r| r.by_id(id)))
                                        .map(|r| r.target.clone());
                                    let location = hl.attr("location").map(str::to_owned);
                                    let tooltip = hl.attr("tooltip").map(str::to_owned);
                                    let link = XlsxLink {
                                        target,
                                        location,
                                        tooltip,
                                    };
                                    for r in range.start.row..=range.end.row {
                                        for c in range.start.col..=range.end.col {
                                            links
                                                .insert(CellCoord { row: r, col: c }, link.clone());
                                        }
                                    }
                                }
                                xml.skip_element()?;
                            }
                            XmlEvent::StartElement(_) => xml.skip_element()?,
                            XmlEvent::EndElement(_) | XmlEvent::Eof => break,
                            _ => {}
                        }
                    }
                    break;
                }
                xml.skip_element()?;
            }
            XmlEvent::Eof => break,
            _ => {}
        }
    }
    Ok(links)
}

/// Scans an excluded `<row>` solely to record any `<f t="shared" si="..." ref="...">` master
/// definitions so follower cells in subsequent included rows can expand their formulas. Every
/// visited cell counts toward `max_cells`, like the cells of included rows.
pub(super) fn scan_excluded_row_shared_masters(
    xml: &mut XmlReader<ZipPartReader>,
    row_num: u32,
    shared_templates: &mut BTreeMap<u32, (CellCoord, CellRange, String)>,
    visited_cells: &mut u64,
    max_cells: u64,
    sheet_name: &str,
) -> XlsxResult<()> {
    let mut implicit_col = 0u32;
    loop {
        match xml.next_event()? {
            XmlEvent::StartElement(se) if se.name.matches(Some(SPREADSHEETML), "c") => {
                let coord = if let Some(r_attr) = se.attr("r") {
                    CellCoord::parse_a1(r_attr).unwrap_or(CellCoord {
                        row: row_num,
                        col: implicit_col.saturating_add(1),
                    })
                } else {
                    CellCoord {
                        row: row_num,
                        col: implicit_col.saturating_add(1),
                    }
                };
                implicit_col = coord.col;

                *visited_cells += 1;
                if *visited_cells > max_cells {
                    return Err(XlsxError::limit(format!(
                        "populated cell count exceeds limit of {max_cells}"
                    ))
                    .with_cell(sheet_name, coord.to_a1()));
                }

                let mut depth = 1usize;
                while depth > 0 {
                    match xml.next_event()? {
                        XmlEvent::StartElement(fe)
                            if depth == 1 && fe.name.matches(Some(SPREADSHEETML), "f") =>
                        {
                            let is_shared = fe.attr("t") == Some("shared");
                            let fsi = fe.attr("si").and_then(|s| s.parse::<u32>().ok());
                            let fref = fe.attr("ref").map(str::to_owned);
                            let raw_expr = xml.read_text_element()?;
                            let trimmed = raw_expr.strip_prefix('=').unwrap_or(&raw_expr);
                            if is_shared
                                && let Some(si) = fsi
                                && !trimmed.is_empty()
                            {
                                // The inferred coordinate of a cell without a valid `r` can lie
                                // outside the worksheet. Reject it before a follower formats it.
                                let master = CellCoord::new(coord.row, coord.col).map_err(|e| {
                                    XlsxError::invalid(
                                        Some(XlsxErrorReason::InvalidXml),
                                        e.message.clone(),
                                    )
                                })?;
                                let gr = fref
                                    .as_deref()
                                    .and_then(|r| CellRange::parse_a1(r).ok())
                                    .unwrap_or_else(|| CellRange::single(master));
                                shared_templates.insert(si, (master, gr, trimmed.to_owned()));
                            }
                        }
                        XmlEvent::StartElement(_) => {
                            depth += 1;
                        }
                        XmlEvent::EndElement(_) => {
                            depth -= 1;
                        }
                        XmlEvent::Eof => break,
                        _ => {}
                    }
                }
            }
            XmlEvent::StartElement(_) => {
                xml.skip_element()?;
            }
            XmlEvent::EndElement(_) | XmlEvent::Eof => break,
            _ => {}
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn parse_streaming_row(
    xml: &mut XmlReader<ZipPartReader>,
    row_num: u32,
    row_height: Option<f64>,
    eff_hidden: bool,
    row_outline: Option<u8>,
    row_collapsed: Option<bool>,
    row_style_id: Option<u32>,
    start_col: u32,
    target_right_col: Option<u32>,
    explicit_range: Option<CellRange>,
    hidden_cols: &BTreeSet<u32>,
    col_styles: &BTreeMap<u32, u32>,
    shared_templates: &mut BTreeMap<u32, (CellCoord, CellRange, String)>,
    visited_cells: &mut u64,
    notes: &BTreeMap<CellCoord, XlsxNote>,
    links: &BTreeMap<CellCoord, XlsxLink>,
    sheet_name: &str,
    ctx: &ScanWorkbookContext,
    proj: &XlsxProjection,
    metadata: bool,
    for_js: bool,
    collect_formatted: bool,
) -> XlsxResult<Option<(XlsxRow, Vec<Option<String>>)>> {
    let mut row_cells: BTreeMap<u32, (XlsxValue, Option<XlsxStoredCell>, Option<String>)> =
        BTreeMap::new();
    let fmt_proj = collect_formatted.then(|| {
        let mut p = proj.clone();
        p.display_format = Some(crate::xlsx::types::DisplayFormatMode::Excel);
        p
    });
    let mut implicit_col = 0u32;
    let mut depth = 1usize;

    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if depth == 1 && se.name.matches(Some(SPREADSHEETML), "c") {
                    let coord = if let Some(r_attr) = se.attr("r") {
                        CellCoord::parse_a1(r_attr).map_err(|e| {
                            XlsxError::invalid(Some(XlsxErrorReason::InvalidXml), e.message.clone())
                                .with_sheet(sheet_name)
                        })?
                    } else {
                        CellCoord::new(row_num, implicit_col + 1)?
                    };
                    implicit_col = coord.col;

                    *visited_cells += 1;
                    if *visited_cells > ctx.max_cells {
                        return Err(XlsxError::limit(format!(
                            "populated cell count exceeds limit of {}",
                            ctx.max_cells
                        ))
                        .with_cell(sheet_name, coord.to_a1()));
                    }

                    let cell_style_id = se.attr("s").and_then(|s| s.parse::<u32>().ok());
                    let effective_style_id = cell_style_id
                        .or(row_style_id)
                        .or_else(|| col_styles.get(&coord.col).copied());
                    let cell_type = se.attr("t").unwrap_or("n").to_owned();
                    let has_cm = se.attr("cm").is_some();

                    let (raw_val, ss_idx, raw_num, raw_iso, grp) = parse_streaming_cell_body(
                        xml,
                        coord,
                        effective_style_id,
                        &cell_type,
                        has_cm,
                        shared_templates,
                        sheet_name,
                        ctx,
                    )?;

                    if let Some(er) = explicit_range
                        && (coord.col < er.start.col || coord.col > er.end.col)
                    {
                        continue;
                    }
                    if coord.col < start_col {
                        continue;
                    }

                    let addr = coord.to_a1();
                    let cell_ctx = ProjectCellContext {
                        date_system: ctx.date_system,
                        style_id: effective_style_id,
                        styles: &ctx.styles,
                        raw_number_text: raw_num.as_deref(),
                        raw_iso_text: raw_iso.as_deref(),
                        for_js,
                        sheet: Some(sheet_name),
                        address: Some(&addr),
                    };
                    let projected = project_cell_value(&raw_val, proj, &cell_ctx)?;
                    let formatted_text = if let Some(fp) = fmt_proj.as_ref() {
                        project_cell_value(&raw_val, fp, &cell_ctx)?.as_plain_text()
                    } else {
                        None
                    };

                    let stored_meta = if metadata {
                        Some(XlsxStoredCell {
                            address: addr,
                            index: coord.row,
                            column: coord.col,
                            value: projected.clone(),
                            shared_string_index: ss_idx,
                            formula_group: grp,
                            style: cell_style_id.map(|sid| ctx.styles.resolve_xf(sid)),
                            style_name: cell_style_id
                                .and_then(|sid| ctx.styles.style_name_of_xf(sid)),
                            link: links.get(&coord).cloned(),
                            note: notes.get(&coord).cloned(),
                        })
                    } else {
                        None
                    };

                    row_cells.insert(coord.col, (projected, stored_meta, formatted_text));
                } else {
                    xml.skip_element()?;
                }
            }
            XmlEvent::EndElement(_) => depth -= 1,
            XmlEvent::Eof => break,
            _ => {}
        }
    }

    let max_col = row_cells.keys().next_back().copied();
    let last_col = match (target_right_col, max_col) {
        (Some(tr), Some(mc)) => Some(tr.max(mc)),
        (Some(tr), None) => Some(tr),
        (None, Some(mc)) => Some(mc),
        (None, None) => None,
    };

    let mut values = Vec::new();
    let mut formatted = Vec::new();
    let mut stored_cells = Vec::new();
    let mut has_non_null = false;

    if let Some(lc) = last_col {
        for col in start_col..=lc {
            if proj.visible_only && hidden_cols.contains(&col) {
                continue;
            }
            if let Some((val, meta, fmt_text)) = row_cells.remove(&col) {
                if !val.is_null() {
                    has_non_null = true;
                }
                values.push(val);
                if collect_formatted {
                    formatted.push(fmt_text);
                }
                if let Some(m) = meta {
                    stored_cells.push(m);
                }
            } else {
                values.push(XlsxValue::Scalar(XlsxScalar::Null));
                if collect_formatted {
                    formatted.push(None);
                }
            }
        }
    }

    if explicit_range.is_none() && target_right_col.is_none() {
        while values.last().is_some_and(XlsxValue::is_null) {
            values.pop();
            if collect_formatted {
                formatted.pop();
            }
        }
    }

    if !has_non_null && !proj.empty_rows {
        return Ok(None);
    }

    let layout = if metadata {
        Some(XlsxScannedRowLayout {
            hidden: eff_hidden,
            size: row_height,
            pixels: None,
            outline_level: row_outline,
            collapsed: row_collapsed,
            style: row_style_id.map(|sid| ctx.styles.resolve_xf(sid)),
        })
    } else {
        None
    };

    Ok(Some((
        XlsxRow {
            index: row_num,
            values,
            date_system: ctx.date_system,
            cells: if metadata { Some(stored_cells) } else { None },
            layout,
        },
        formatted,
    )))
}

type StreamingCellParsed = (
    XlsxValue,
    Option<u32>,
    Option<String>,
    Option<String>,
    Option<XlsxFormulaGroup>,
);

#[allow(clippy::too_many_arguments)]
fn parse_streaming_cell_body(
    xml: &mut XmlReader<ZipPartReader>,
    coord: CellCoord,
    style_id: Option<u32>,
    cell_type: &str,
    has_cm: bool,
    shared_templates: &mut BTreeMap<u32, (CellCoord, CellRange, String)>,
    sheet_name: &str,
    ctx: &ScanWorkbookContext,
) -> XlsxResult<StreamingCellParsed> {
    struct StreamingFormulaInfo {
        ft: String,
        fref: Option<String>,
        fsi: Option<u32>,
        expr: String,
        r1: Option<String>,
        r2: Option<String>,
        dtr: Option<bool>,
        dt2d: Option<bool>,
        del1: Option<bool>,
        del2: Option<bool>,
    }
    let mut v_text: Option<String> = None;
    let mut f_info: Option<StreamingFormulaInfo> = None;
    let mut inline_val: Option<XlsxValue> = None;
    let mut depth = 1usize;

    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if depth == 1 && se.name.matches(Some(SPREADSHEETML), "v") {
                    v_text = Some(read_element_text(xml)?);
                } else if depth == 1 && se.name.matches(Some(SPREADSHEETML), "f") {
                    let ft = se.attr("t").unwrap_or("normal").to_owned();
                    let fref = se.attr("ref").map(str::to_owned);
                    let fsi = se.attr("si").and_then(|s| s.parse::<u32>().ok());
                    let r1 = se.attr("r1").map(str::to_owned);
                    let r2 = se.attr("r2").map(str::to_owned);
                    let parse_bool =
                        |v: Option<&str>| v.map(|s| s == "1" || s.eq_ignore_ascii_case("true"));
                    let dtr = parse_bool(se.attr("dtr"));
                    let dt2d = parse_bool(se.attr("dt2D"));
                    let del1 = parse_bool(se.attr("del1"));
                    let del2 = parse_bool(se.attr("del2"));
                    let expr = read_element_text(xml)?;
                    f_info = Some(StreamingFormulaInfo {
                        ft,
                        fref,
                        fsi,
                        expr,
                        r1,
                        r2,
                        dtr,
                        dt2d,
                        del1,
                        del2,
                    });
                } else if depth == 1 && se.name.matches(Some(SPREADSHEETML), "is") {
                    inline_val = Some(read_inline_str_streaming(xml)?);
                } else {
                    xml.skip_element()?;
                }
            }
            XmlEvent::EndElement(_) => depth -= 1,
            XmlEvent::Eof => break,
            _ => {}
        }
    }

    let (nf_id, custom) = style_id
        .map(|sid| ctx.styles.num_fmt_of_xf(sid))
        .unwrap_or((0, None));
    let temporal_kind = classify_temporal_format(Some(nf_id), custom, None);

    // Formula cell
    if let Some(fi) = f_info {
        let StreamingFormulaInfo {
            ft,
            fref,
            fsi,
            expr: raw_expr,
            r1,
            r2,
            dtr,
            dt2d,
            del1,
            del2,
        } = fi;
        let (expr, kind, range, grp) = match ft.as_str() {
            "shared" => {
                if let Some(si) = fsi {
                    if !raw_expr.is_empty() {
                        let gr = fref
                            .as_deref()
                            .and_then(|r| CellRange::parse_a1(r).ok())
                            .unwrap_or_else(|| CellRange::single(coord));
                        shared_templates.insert(si, (coord, gr, raw_expr.clone()));
                        let fg = XlsxFormulaGroup {
                            master: coord.to_a1(),
                            range: gr.to_a1(),
                            kind: "shared".to_owned(),
                            formula: Some(raw_expr.clone()),
                            input1: None,
                            input2: None,
                            row_input: None,
                            two_dimensional: None,
                            deleted1: None,
                            deleted2: None,
                        };
                        (raw_expr, XlsxFormulaKind::Normal, None, Some(fg))
                    } else if let Some((master, gr, mexpr)) = shared_templates.get(&si) {
                        let tr = translate_formula(
                            mexpr,
                            i64::from(coord.row) - i64::from(master.row),
                            i64::from(coord.col) - i64::from(master.col),
                        );
                        let fg = XlsxFormulaGroup {
                            master: master.to_a1(),
                            range: gr.to_a1(),
                            kind: "shared".to_owned(),
                            formula: Some(mexpr.clone()),
                            input1: None,
                            input2: None,
                            row_input: None,
                            two_dimensional: None,
                            deleted1: None,
                            deleted2: None,
                        };
                        (tr, XlsxFormulaKind::Normal, None, Some(fg))
                    } else {
                        (raw_expr, XlsxFormulaKind::Normal, None, None)
                    }
                } else {
                    (raw_expr, XlsxFormulaKind::Normal, None, None)
                }
            }
            "array" => {
                let k = if has_cm {
                    XlsxFormulaKind::Dynamic
                } else {
                    XlsxFormulaKind::Array
                };
                let gr = fref.unwrap_or_else(|| coord.to_a1());
                let fg = XlsxFormulaGroup {
                    master: coord.to_a1(),
                    range: gr.clone(),
                    kind: k.as_str().to_owned(),
                    formula: Some(raw_expr.clone()),
                    input1: None,
                    input2: None,
                    row_input: None,
                    two_dimensional: None,
                    deleted1: None,
                    deleted2: None,
                };
                (raw_expr, k, Some(gr), Some(fg))
            }
            "dataTable" => {
                let gr = fref.unwrap_or_else(|| coord.to_a1());
                let fg = XlsxFormulaGroup {
                    master: coord.to_a1(),
                    range: gr.clone(),
                    kind: "whatIf".to_owned(),
                    formula: None,
                    input1: r1,
                    input2: r2,
                    row_input: dtr,
                    two_dimensional: dt2d,
                    deleted1: del1,
                    deleted2: del2,
                };
                (raw_expr, XlsxFormulaKind::Normal, Some(gr), Some(fg))
            }
            _ => (raw_expr, XlsxFormulaKind::Normal, None, None),
        };

        let mut raw_num = None;
        let cached = if let Some(txt) = v_text {
            match cell_type {
                "str" => Some(Box::new(XlsxScalar::String(
                    crate::ooxml::xml::chars::unescape_excel_xstring(&txt),
                ))),
                "b" => Some(Box::new(XlsxScalar::Bool(
                    txt == "1" || txt.eq_ignore_ascii_case("true"),
                ))),
                "e" => Some(Box::new(XlsxScalar::Error(XlsxErrorValue { error: txt }))),
                "d" => {
                    let temp = iso_string_to_temporal(&txt, ctx.date_system)?;
                    Some(Box::new(XlsxScalar::Temporal(temp)))
                }
                _ => {
                    if txt.is_empty() {
                        None
                    } else if let Ok(n) = txt.trim().parse::<f64>()
                        && n.is_finite()
                    {
                        raw_num = Some(txt);
                        if let Some(tk) = temporal_kind {
                            Some(Box::new(XlsxScalar::Temporal(XlsxTemporal {
                                serial: n,
                                kind: tk,
                            })))
                        } else {
                            Some(Box::new(XlsxScalar::Number(n)))
                        }
                    } else {
                        None
                    }
                }
            }
        } else {
            None
        };

        return Ok((
            XlsxValue::Formula(XlsxFormula {
                formula: expr,
                cached,
                range,
                kind,
            }),
            None,
            raw_num,
            None,
            grp,
        ));
    }

    // Non-formula cells
    match cell_type {
        "s" => {
            let Some(txt) = v_text else {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            };
            if txt.is_empty() {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            }
            let idx: u32 = txt.trim().parse().map_err(|_| {
                XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    format!("malformed shared string index {txt:?}"),
                )
                .with_cell(sheet_name, coord.to_a1())
            })?;
            let entry = ctx.sst.get(idx).ok_or_else(|| {
                XlsxError::invalid(
                    Some(XlsxErrorReason::InvalidXml),
                    format!(
                        "shared string index {idx} out of bounds (table length {})",
                        ctx.sst.len()
                    ),
                )
                .with_cell(sheet_name, coord.to_a1())
            })?;
            let val = if let Some(runs) = &entry.runs {
                XlsxValue::RichText(runs.clone())
            } else {
                XlsxValue::Scalar(XlsxScalar::String(entry.text.clone()))
            };
            Ok((val, Some(idx), None, None, None))
        }
        "inlineStr" => Ok((
            inline_val.unwrap_or_else(|| XlsxValue::Scalar(XlsxScalar::String(String::new()))),
            None,
            None,
            None,
            None,
        )),
        "str" => Ok((
            XlsxValue::Scalar(XlsxScalar::String(
                v_text
                    .map(|s| crate::ooxml::xml::chars::unescape_excel_xstring(&s))
                    .unwrap_or_default(),
            )),
            None,
            None,
            None,
            None,
        )),
        "b" => {
            let txt = v_text.unwrap_or_default();
            let b = txt.trim() == "1" || txt.trim().eq_ignore_ascii_case("true");
            Ok((
                XlsxValue::Scalar(XlsxScalar::Bool(b)),
                None,
                None,
                None,
                None,
            ))
        }
        "e" => Ok((
            XlsxValue::Scalar(XlsxScalar::Error(XlsxErrorValue {
                error: v_text.unwrap_or_default(),
            })),
            None,
            None,
            None,
            None,
        )),
        "d" => {
            let Some(txt) = v_text else {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            };
            if txt.trim().is_empty() {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            }
            let temp = iso_string_to_temporal(&txt, ctx.date_system)
                .map_err(|e| e.with_cell(sheet_name, coord.to_a1()))?;
            Ok((
                XlsxValue::Scalar(XlsxScalar::Temporal(temp)),
                None,
                None,
                Some(txt),
                None,
            ))
        }
        _ => {
            let Some(txt) = v_text else {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            };
            if txt.trim().is_empty() {
                return Ok((XlsxValue::Scalar(XlsxScalar::Null), None, None, None, None));
            }
            let n: f64 = txt
                .trim()
                .parse()
                .ok()
                .filter(|v: &f64| v.is_finite())
                .ok_or_else(|| {
                    XlsxError::invalid(
                        Some(XlsxErrorReason::InvalidXml),
                        format!("invalid numeric cell value {txt:?}"),
                    )
                    .with_cell(sheet_name, coord.to_a1())
                })?;
            let val = if let Some(tk) = temporal_kind {
                XlsxValue::Scalar(XlsxScalar::Temporal(XlsxTemporal {
                    serial: n,
                    kind: tk,
                }))
            } else {
                XlsxValue::Scalar(XlsxScalar::Number(n))
            };
            Ok((val, None, Some(txt), None, None))
        }
    }
}

fn read_inline_str_streaming(xml: &mut XmlReader<ZipPartReader>) -> XlsxResult<XlsxValue> {
    let mut text = String::new();
    let mut runs: Vec<XlsxRun> = Vec::new();
    let mut is_rich = false;
    let mut depth = 1usize;

    while depth > 0 {
        match xml.next_event()? {
            XmlEvent::StartElement(se) => {
                if depth == 1 && se.name.matches(Some(SPREADSHEETML), "t") {
                    let raw = read_element_text(xml)?;
                    text.push_str(&crate::ooxml::xml::chars::unescape_excel_xstring(&raw));
                } else if depth == 1 && se.name.matches(Some(SPREADSHEETML), "r") {
                    is_rich = true;
                    runs.push(read_rich_run(xml)?);
                } else {
                    xml.skip_element()?;
                }
            }
            XmlEvent::EndElement(_) => depth -= 1,
            XmlEvent::Eof => break,
            _ => {}
        }
    }

    if is_rich {
        Ok(XlsxValue::RichText(runs))
    } else {
        Ok(XlsxValue::Scalar(XlsxScalar::String(text)))
    }
}
