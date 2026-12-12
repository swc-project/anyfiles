use std::collections::BTreeMap;
use std::io::Write;

use crate::ooxml::xml::XmlWriter;
use crate::ooxml::xml::chars::{escape_excel_xstring, needs_xml_space_preserve};
use crate::xlsx::address::{CellCoord, CellRange};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::shared_strings::SharedStringTable;
use crate::xlsx::types::XlsxFormulaGroup;

pub(super) fn filter_formula_groups_for_range(
    groups: &[XlsxFormulaGroup],
    selected_range: Option<CellRange>,
    sheet_name: &str,
) -> XlsxResult<Vec<XlsxFormulaGroup>> {
    let Some(sr) = selected_range else {
        return Ok(groups.to_vec());
    };
    let mut out = Vec::new();
    for g in groups {
        let range = CellRange::parse_a1(&g.range)?;
        if !range.intersects(sr) {
            continue;
        }
        if sr.contains_range(range) {
            out.push(g.clone());
            continue;
        }
        if g.kind == "shared" {
            let master = CellCoord::parse_a1(&g.master)?;
            let clipped = CellRange {
                start: CellCoord {
                    row: range.start.row.max(sr.start.row),
                    col: range.start.col.max(sr.start.col),
                },
                end: CellCoord {
                    row: range.end.row.min(sr.end.row),
                    col: range.end.col.min(sr.end.col),
                },
            };
            let new_master = clipped.start;
            let translated = g.formula.as_deref().map(|expr| {
                let clean = expr.strip_prefix('=').unwrap_or(expr);
                crate::xlsx::formula::translate_formula(
                    clean,
                    i64::from(new_master.row) - i64::from(master.row),
                    i64::from(new_master.col) - i64::from(master.col),
                )
            });
            out.push(XlsxFormulaGroup {
                master: new_master.to_a1(),
                range: clipped.to_a1(),
                formula: translated,
                ..g.clone()
            });
        } else {
            return Err(XlsxError::value(format!(
                "sheetRange {} partially intersects {} formulaGroup {}",
                sr.to_a1(),
                g.kind,
                g.range
            ))
            .with_sheet(sheet_name));
        }
    }
    Ok(out)
}

#[derive(Clone)]
struct FormulaGroupCellSpec {
    kind: String,
    expr: Option<String>,
    si: Option<u32>,
    ref_range: Option<String>,
    is_dynamic: bool,
    two_dimensional: Option<bool>,
    row_input: Option<bool>,
    input1: Option<String>,
    input2: Option<String>,
    deleted1: Option<bool>,
    deleted2: Option<bool>,
}

enum CompiledFormulaGroup {
    Shared {
        master: CellCoord,
        range: CellRange,
        range_a1: String,
        expr: String,
        si: u32,
    },
    Point {
        coord: CellCoord,
        spec: FormulaGroupCellSpec,
    },
}

/// Compact representation of formula groups that generates per-row cell specs
/// on demand in O(number of groups) memory instead of materializing every cell upfront.
pub(super) struct FormulaGroupPlan {
    groups: Vec<CompiledFormulaGroup>,
}

impl FormulaGroupPlan {
    fn compile(groups: &[XlsxFormulaGroup]) -> XlsxResult<Self> {
        let mut compiled = Vec::with_capacity(groups.len());
        let mut next_si = 0u32;
        for g in groups {
            let master = CellCoord::parse_a1(&g.master)?;
            let range = CellRange::parse_a1(&g.range)?;
            match g.kind.as_str() {
                "shared" => {
                    if let Some(expr) = &g.formula {
                        let expr_clean = expr.strip_prefix('=').unwrap_or(expr).to_owned();
                        let si = next_si;
                        next_si += 1;
                        compiled.push(CompiledFormulaGroup::Shared {
                            master,
                            range,
                            range_a1: range.to_a1(),
                            expr: expr_clean,
                            si,
                        });
                    }
                }
                "array" | "dynamic" => {
                    if let Some(expr) = &g.formula {
                        let expr_clean = expr.strip_prefix('=').unwrap_or(expr).to_owned();
                        compiled.push(CompiledFormulaGroup::Point {
                            coord: master,
                            spec: FormulaGroupCellSpec {
                                kind: "array".to_owned(),
                                expr: Some(expr_clean),
                                si: None,
                                ref_range: Some(range.to_a1()),
                                is_dynamic: g.kind == "dynamic",
                                two_dimensional: None,
                                row_input: None,
                                input1: None,
                                input2: None,
                                deleted1: None,
                                deleted2: None,
                            },
                        });
                    }
                }
                "whatIf" => {
                    compiled.push(CompiledFormulaGroup::Point {
                        coord: master,
                        spec: FormulaGroupCellSpec {
                            kind: "dataTable".to_owned(),
                            expr: None,
                            si: None,
                            ref_range: Some(range.to_a1()),
                            is_dynamic: false,
                            two_dimensional: g.two_dimensional,
                            row_input: g.row_input,
                            input1: g.input1.clone(),
                            input2: g.input2.clone(),
                            deleted1: g.deleted1,
                            deleted2: g.deleted2,
                        },
                    });
                }
                _ => {}
            }
        }
        Ok(Self { groups: compiled })
    }

    fn next_row_at_or_after(&self, min_row: u32) -> Option<u32> {
        let mut best: Option<u32> = None;
        for g in &self.groups {
            let cand = match g {
                CompiledFormulaGroup::Shared { range, .. } => {
                    if range.end.row >= min_row {
                        Some(min_row.max(range.start.row))
                    } else {
                        None
                    }
                }
                CompiledFormulaGroup::Point { coord, .. } => {
                    if coord.row >= min_row {
                        Some(coord.row)
                    } else {
                        None
                    }
                }
            };
            if let Some(r) = cand {
                best = Some(best.map_or(r, |b| b.min(r)));
            }
        }
        best
    }

    fn cells_for_row(&self, row: u32) -> BTreeMap<u32, FormulaGroupCellSpec> {
        let mut cells = BTreeMap::new();
        for g in &self.groups {
            match g {
                CompiledFormulaGroup::Shared {
                    master,
                    range,
                    range_a1,
                    expr,
                    si,
                } => {
                    if row >= range.start.row && row <= range.end.row {
                        for c in range.start.col..=range.end.col {
                            let is_master = row == master.row && c == master.col;
                            cells.insert(
                                c,
                                FormulaGroupCellSpec {
                                    kind: "shared".to_owned(),
                                    expr: is_master.then(|| expr.clone()),
                                    si: Some(*si),
                                    ref_range: is_master.then(|| range_a1.clone()),
                                    is_dynamic: false,
                                    two_dimensional: None,
                                    row_input: None,
                                    input1: None,
                                    input2: None,
                                    deleted1: None,
                                    deleted2: None,
                                },
                            );
                        }
                    }
                }
                CompiledFormulaGroup::Point { coord, spec } => {
                    if coord.row == row {
                        cells.insert(coord.col, spec.clone());
                    }
                }
            }
        }
        cells
    }
}

fn write_formula_group_f_element<W: Write>(
    w: &mut XmlWriter<W>,
    spec: &FormulaGroupCellSpec,
) -> XlsxResult<()> {
    let mut f_el = w.start_element("f")?;
    f_el.attr("t", &spec.kind)?;
    if let Some(si_n) = spec.si {
        f_el.attr("si", &si_n.to_string())?;
    }
    if let Some(ref_s) = &spec.ref_range {
        f_el.attr("ref", ref_s)?;
    }
    if spec.two_dimensional == Some(true) {
        f_el.attr("dt2D", "1")?;
    }
    if spec.row_input == Some(true) {
        f_el.attr("dtr", "1")?;
    }
    if let Some(r1) = &spec.input1 {
        f_el.attr("r1", r1)?;
    }
    if let Some(r2) = &spec.input2 {
        f_el.attr("r2", r2)?;
    }
    if spec.deleted1 == Some(true) {
        f_el.attr("del1", "1")?;
    }
    if spec.deleted2 == Some(true) {
        f_el.attr("del2", "1")?;
    }
    if let Some(expr) = &spec.expr {
        f_el.finish()?;
        w.write_text(expr)?;
        w.end_element("f")?;
    } else {
        f_el.finish_empty()?;
    }
    Ok(())
}

fn write_formula_group_cell<W: Write>(
    w: &mut XmlWriter<W>,
    row: u32,
    col: u32,
    spec: &FormulaGroupCellSpec,
) -> XlsxResult<()> {
    let coord = CellCoord { row, col };
    let mut c_el = w.start_element("c")?;
    c_el.attr("r", &coord.to_a1())?;
    if spec.is_dynamic {
        c_el.attr("cm", "1")?;
    }
    c_el.finish()?;
    write_formula_group_f_element(w, spec)?;
    w.end_element("c")?;
    Ok(())
}

fn write_formula_group_row<W: Write>(
    w: &mut XmlWriter<W>,
    row: u32,
    cells: &BTreeMap<u32, FormulaGroupCellSpec>,
) -> XlsxResult<()> {
    let mut r_el = w.start_element("row")?;
    r_el.attr("r", &row.to_string())?;
    r_el.finish()?;
    for (&col, spec) in cells {
        write_formula_group_cell(w, row, col, spec)?;
    }
    w.end_element("row")?;
    Ok(())
}

pub(super) fn write_standalone_formula_groups<W: Write>(
    writer: &mut W,
    groups: &[XlsxFormulaGroup],
) -> XlsxResult<()> {
    let plan = FormulaGroupPlan::compile(groups)?;
    let mut w = XmlWriter::new(writer);
    let mut cur_row = 1u32;
    while let Some(r) = plan.next_row_at_or_after(cur_row) {
        let cells = plan.cells_for_row(r);
        if !cells.is_empty() {
            write_formula_group_row(&mut w, r, &cells)?;
        }
        let Some(next) = r.checked_add(1) else {
            break;
        };
        cur_row = next;
    }
    Ok(())
}

pub(super) fn merge_spool_with_formula_groups<R: std::io::Read, W: Write>(
    spool_reader: R,
    writer: &mut W,
    groups: &[XlsxFormulaGroup],
    sst: &SharedStringTable,
) -> XlsxResult<()> {
    use std::io::Read as _;

    use crate::ooxml::xml::{XmlEvent, XmlReader, XmlReaderOptions};

    let plan = FormulaGroupPlan::compile(groups)?;
    let chained = std::io::Cursor::new(&b"<sheetData>"[..])
        .chain(spool_reader)
        .chain(std::io::Cursor::new(&b"</sheetData>"[..]));
    let mut xml = XmlReader::new(chained, XmlReaderOptions::default())?;
    let mut w = XmlWriter::new(writer);

    // Consume opening <sheetData>
    loop {
        match xml.next_event()? {
            XmlEvent::StartElement(se) if se.name.local == "sheetData" => break,
            XmlEvent::Eof => return Ok(()),
            _ => {}
        }
    }

    let mut next_row_idx = 0u32;
    let mut next_fg_row = 1u32;
    loop {
        match xml.next_event()? {
            XmlEvent::StartElement(se) if se.name.local == "row" => {
                let row_num = se
                    .attr("r")
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(next_row_idx + 1);
                next_row_idx = row_num;

                // Flush any formula-group rows that strictly precede this spooled row.
                while let Some(er) = plan.next_row_at_or_after(next_fg_row) {
                    if er >= row_num {
                        break;
                    }
                    let cells = plan.cells_for_row(er);
                    if !cells.is_empty() {
                        write_formula_group_row(&mut w, er, &cells)?;
                    }
                    next_fg_row = er.saturating_add(1);
                }

                let mut fg_cells = plan.cells_for_row(row_num);
                next_fg_row = row_num.saturating_add(1);
                let mut r_el = w.start_element("row")?;
                for attr in &se.attributes {
                    r_el.attr(&attr.name.local, &attr.value)?;
                }
                r_el.finish()?;

                // Stream cells within this `<row>`
                loop {
                    match xml.next_event()? {
                        XmlEvent::StartElement(ce) if ce.name.local == "c" => {
                            let col = ce
                                .attr("r")
                                .and_then(|a| CellCoord::parse_a1(a).ok())
                                .map_or(0, |cc| cc.col);

                            // Emit any formula-group cells strictly before `col`.
                            let earlier_cols: Vec<u32> =
                                fg_cells.range(..col).map(|(&c, _)| c).collect();
                            for ec in earlier_cols {
                                if let Some(spec) = fg_cells.remove(&ec) {
                                    write_formula_group_cell(&mut w, row_num, ec, &spec)?;
                                }
                            }

                            if let Some(spec) = fg_cells.remove(&col) {
                                // Read the spooled cell's children first so shared/inline strings
                                // can be converted into `t="str"` formula caches before emitting `<c>`.
                                let orig_t = ce.attr("t").map(str::to_owned);
                                let mut depth = 1usize;
                                let mut in_v = false;
                                let mut in_is = false;
                                let mut in_t = false;
                                let mut v_text: Option<String> = None;
                                let mut saw_is = false;
                                let mut inline_text = String::new();
                                while depth > 0 {
                                    match xml.next_event()? {
                                        XmlEvent::StartElement(child) => {
                                            depth += 1;
                                            if depth == 2 && child.name.local == "v" {
                                                in_v = true;
                                                v_text = Some(String::new());
                                            } else if depth == 2 && child.name.local == "is" {
                                                in_is = true;
                                                saw_is = true;
                                            } else if in_is && child.name.local == "t" {
                                                in_t = true;
                                            }
                                        }
                                        XmlEvent::Text(t) => {
                                            if in_v {
                                                if let Some(buf) = &mut v_text {
                                                    buf.push_str(&t);
                                                }
                                            } else if in_t {
                                                inline_text.push_str(&t);
                                            }
                                        }
                                        XmlEvent::EndElement(_) => {
                                            if in_t && in_is {
                                                in_t = false;
                                            }
                                            if depth == 2 {
                                                in_v = false;
                                                in_is = false;
                                            }
                                            depth -= 1;
                                        }
                                        XmlEvent::Eof => break,
                                        _ => {}
                                    }
                                }

                                let (merged_t, cached_v): (Option<String>, Option<String>) =
                                    match orig_t.as_deref() {
                                        Some("s") => {
                                            let resolved = v_text
                                                .as_deref()
                                                .and_then(|s| s.trim().parse::<u32>().ok())
                                                .and_then(|idx| sst.get(idx))
                                                .map(|entry| escape_excel_xstring(&entry.text));
                                            if resolved.is_some() {
                                                (Some("str".to_owned()), resolved)
                                            } else {
                                                (None, None)
                                            }
                                        }
                                        Some("inlineStr") => {
                                            if saw_is {
                                                let decoded =
                                                    crate::ooxml::xml::chars::unescape_excel_xstring(
                                                        &inline_text,
                                                    );
                                                (
                                                    Some("str".to_owned()),
                                                    Some(escape_excel_xstring(&decoded)),
                                                )
                                            } else {
                                                (None, None)
                                            }
                                        }
                                        _ => (orig_t, v_text),
                                    };

                                let mut c_el = w.start_element("c")?;
                                for attr in &ce.attributes {
                                    if matches!(attr.name.local.as_str(), "r" | "s") {
                                        c_el.attr(&attr.name.local, &attr.value)?;
                                    }
                                }
                                if let Some(t_val) = &merged_t {
                                    c_el.attr("t", t_val)?;
                                }
                                if spec.is_dynamic {
                                    c_el.attr("cm", "1")?;
                                }
                                c_el.finish()?;
                                write_formula_group_f_element(&mut w, &spec)?;
                                if let Some(v_str) = &cached_v {
                                    let mut v_el = w.start_element("v")?;
                                    if merged_t.as_deref() == Some("str")
                                        && needs_xml_space_preserve(v_str)
                                    {
                                        v_el.attr("xml:space", "preserve")?;
                                    }
                                    v_el.finish()?;
                                    w.write_text(v_str)?;
                                    w.end_element("v")?;
                                }
                                w.end_element("c")?;
                            } else {
                                // Replay spooled `<c>` element verbatim
                                let mut c_el = w.start_element("c")?;
                                for attr in &ce.attributes {
                                    c_el.attr(&attr.name.local, &attr.value)?;
                                }
                                c_el.finish()?;
                                let mut depth = 1usize;
                                let mut tag_stack: Vec<String> = Vec::new();
                                while depth > 0 {
                                    match xml.next_event()? {
                                        XmlEvent::StartElement(child) => {
                                            depth += 1;
                                            let lname = child.name.lexical_name();
                                            let mut ch_el = w.start_element(&lname)?;
                                            for attr in &child.attributes {
                                                ch_el
                                                    .attr(&attr.name.lexical_name(), &attr.value)?;
                                            }
                                            ch_el.finish()?;
                                            tag_stack.push(lname);
                                        }
                                        XmlEvent::Text(t) => {
                                            w.write_text(&t)?;
                                        }
                                        XmlEvent::EndElement(_) => {
                                            depth -= 1;
                                            if let Some(tag) = tag_stack.pop() {
                                                w.end_element(&tag)?;
                                            }
                                        }
                                        XmlEvent::Eof => break,
                                        _ => {}
                                    }
                                }
                                w.end_element("c")?;
                            }
                        }
                        XmlEvent::EndElement(_) => {
                            // Emit any remaining formula-group cells after the last spooled cell.
                            for (rc, spec) in fg_cells {
                                write_formula_group_cell(&mut w, row_num, rc, &spec)?;
                            }
                            w.end_element("row")?;
                            break;
                        }
                        XmlEvent::Eof => break,
                        _ => {}
                    }
                }
            }
            XmlEvent::EndElement(_) | XmlEvent::Eof => break,
            _ => {}
        }
    }

    // Flush any remaining formula-group rows after the last spooled row.
    while let Some(r) = plan.next_row_at_or_after(next_fg_row) {
        let cells = plan.cells_for_row(r);
        if !cells.is_empty() {
            write_formula_group_row(&mut w, r, &cells)?;
        }
        let Some(next) = r.checked_add(1) else {
            break;
        };
        next_fg_row = next;
    }
    Ok(())
}
