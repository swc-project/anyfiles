use std::collections::{BTreeMap, BTreeSet};

use super::cell_xml::parse_cell_element;
use super::{ColAxisData, RowAxisData, Worksheet, parse_bool_attr};
use crate::ooxml::ns::{self, OFFICE_RELS, SPREADSHEETML};
use crate::ooxml::part_name::PartName;
use crate::ooxml::relationships::Relationships;
use crate::ooxml::xml::{XmlDocument, XmlElement, XmlNode};
use crate::xlsx::address::{CellCoord, CellRange, MAX_COL, MAX_ROW};
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::objects::{
    parse_autofilter_element, parse_conditional_formatting, parse_data_validations,
    parse_sheet_protection_element, parse_sparklines_ext,
};
use crate::xlsx::shared_strings::SharedStringTable;
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    SheetVisibility, XlsxEditableRange, XlsxHeaders, XlsxIgnoredError, XlsxLink, XlsxMargins,
    XlsxObject, XlsxPageBreak, XlsxView,
};

impl Worksheet {
    /// Parses a worksheet XML document (`xl/worksheets/sheetN.xml`) into a [`Worksheet`].
    #[allow(clippy::too_many_arguments)]
    pub fn parse_xml(
        id: u32,
        name: String,
        visibility: SheetVisibility,
        part_name: PartName,
        doc: &XmlDocument,
        rels: &Relationships,
        sst: &SharedStringTable,
        styles: &StyleSheet,
        date_system: DateSystem,
        max_cells: u64,
        opaque_kinds: &BTreeSet<String>,
    ) -> XlsxResult<Self> {
        let root = &doc.root;
        if !root.name.matches(Some(SPREADSHEETML), "worksheet") {
            return Err(XlsxError::invalid(
                Some(XlsxErrorReason::InvalidXml),
                format!(
                    "unexpected worksheet root element <{}>",
                    root.name.lexical_name()
                ),
            )
            .with_sheet(&name));
        }

        let mut ws = Self::new(id, name.clone(), part_name);
        ws.visibility = visibility;
        ws.dirty = false;
        ws.max_cells = max_cells;
        ws.opaque_kinds = opaque_kinds.clone();

        // Shared formula templates indexed by `si`
        let mut shared_templates: BTreeMap<u32, (CellCoord, CellRange, String)> = BTreeMap::new();
        let mut visited_cells = 0u64;
        let mut hyperlink_cells = 0u64;

        for child in root.child_elements() {
            if !ns::ns_eq(child.name.namespace.as_deref(), Some(SPREADSHEETML)) {
                ws.preserved_extra.push(child.clone());
                continue;
            }
            match child.name.local.as_str() {
                "sheetPr" => {
                    if let Some(tc) = child.child(Some(SPREADSHEETML), "tabColor") {
                        ws.layout.tab_color = crate::xlsx::styles::parse_color_element(tc);
                    }
                    if let Some(op) = child.child(Some(SPREADSHEETML), "outlinePr") {
                        ws.layout.summary_below = parse_bool_attr(op.attr("summaryBelow"));
                        ws.layout.summary_right = parse_bool_attr(op.attr("summaryRight"));
                    }
                }
                "dimension" => {
                    if let Some(r) = child.attr("ref")
                        && let Ok(parsed) = CellRange::parse_a1(r)
                    {
                        ws.declared_range = Some(parsed);
                    }
                }
                "sheetViews" => {
                    if let Some(sv) = child.child(Some(SPREADSHEETML), "sheetView") {
                        ws.layout.grid_lines = parse_bool_attr(sv.attr("showGridLines"));
                        let mut view = XlsxView {
                            mode: sv.attr("view").map(str::to_owned),
                            show_headings: parse_bool_attr(sv.attr("showRowColHeaders")),
                            show_ruler: parse_bool_attr(sv.attr("showRuler")),
                            show_zeros: parse_bool_attr(sv.attr("showZeros")),
                            top_left: sv.attr("topLeftCell").map(str::to_owned),
                            zoom: sv.attr("zoomScale").and_then(|s| s.parse::<f64>().ok()),
                            normal_zoom: sv
                                .attr("zoomScaleNormal")
                                .and_then(|s| s.parse::<f64>().ok()),
                            right_to_left: parse_bool_attr(sv.attr("rightToLeft")),
                            ..XlsxView::default()
                        };
                        if let Some(pane) = sv.child(Some(SPREADSHEETML), "pane") {
                            view.split_x = pane.attr("xSplit").and_then(|s| s.parse::<f64>().ok());
                            view.split_y = pane.attr("ySplit").and_then(|s| s.parse::<f64>().ok());
                            view.pane_top_left = pane.attr("topLeftCell").map(str::to_owned);
                            view.active_pane = pane.attr("activePane").map(str::to_owned);
                            view.state = pane.attr("state").map(str::to_owned);
                            if view.state.as_deref() == Some("frozen")
                                || view.state.as_deref() == Some("frozenSplit")
                            {
                                if let Some(y) = view.split_y
                                    && y > 0.0
                                {
                                    ws.layout.freeze_rows = Some(y as u32);
                                }
                                if let Some(x) = view.split_x
                                    && x > 0.0
                                {
                                    ws.layout.freeze_columns = Some(x as u32);
                                }
                            }
                        }
                        if let Some(sel) = sv.child(Some(SPREADSHEETML), "selection") {
                            view.active_cell = sel.attr("activeCell").map(str::to_owned);
                            view.selection = sel.attr("sqref").map(str::to_owned);
                        }
                        if view != XlsxView::default() {
                            ws.layout.view = Some(view);
                        }
                    }
                }
                "sheetFormatPr" => {
                    ws.layout.default_row_height = child
                        .attr("defaultRowHeight")
                        .and_then(|s| s.parse::<f64>().ok());
                    ws.layout.default_column_width = child
                        .attr("defaultColWidth")
                        .and_then(|s| s.parse::<f64>().ok());
                    ws.layout.default_rows_hidden = parse_bool_attr(child.attr("zeroHeight"));
                }
                "cols" => {
                    for col_el in child.children_named(Some(SPREADSHEETML), "col") {
                        let min = col_el
                            .attr("min")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(1)
                            .clamp(1, MAX_COL);
                        let max = col_el
                            .attr("max")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(min)
                            .clamp(min, MAX_COL);
                        let width = col_el.attr("width").and_then(|s| s.parse::<f64>().ok());
                        let hidden = parse_bool_attr(col_el.attr("hidden"));
                        let outline_level = col_el
                            .attr("outlineLevel")
                            .and_then(|s| s.parse::<u8>().ok());
                        let collapsed = parse_bool_attr(col_el.attr("collapsed"));
                        let style_id = col_el.attr("style").and_then(|s| s.parse::<u32>().ok());
                        let data = ColAxisData {
                            width,
                            hidden,
                            outline_level,
                            collapsed,
                            style_id,
                        };
                        for c in min..=max {
                            ws.col_axes.insert(c, data.clone());
                        }
                    }
                }
                "sheetData" => {
                    let mut implicit_row = 0u32;
                    for row_el in child.children_named(Some(SPREADSHEETML), "row") {
                        let row_num = row_el
                            .attr("r")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(implicit_row + 1);
                        implicit_row = row_num;
                        if row_num == 0 || row_num > MAX_ROW {
                            return Err(XlsxError::invalid(
                                Some(XlsxErrorReason::InvalidXml),
                                format!("row number {row_num} out of Excel bounds"),
                            )
                            .with_sheet(&name));
                        }
                        let row_height = row_el.attr("ht").and_then(|s| s.parse::<f64>().ok());
                        let row_hidden = parse_bool_attr(row_el.attr("hidden"));
                        let row_outline = row_el
                            .attr("outlineLevel")
                            .and_then(|s| s.parse::<u8>().ok());
                        let row_collapsed = parse_bool_attr(row_el.attr("collapsed"));
                        let row_style = row_el.attr("s").and_then(|s| s.parse::<u32>().ok());
                        if row_height.is_some()
                            || row_hidden.is_some()
                            || row_outline.is_some()
                            || row_collapsed.is_some()
                            || row_style.is_some()
                        {
                            ws.row_axes.insert(
                                row_num,
                                RowAxisData {
                                    height: row_height,
                                    hidden: row_hidden,
                                    outline_level: row_outline,
                                    collapsed: row_collapsed,
                                    style_id: row_style,
                                },
                            );
                        }

                        let mut implicit_col = 0u32;
                        for c_el in row_el.children_named(Some(SPREADSHEETML), "c") {
                            let coord = if let Some(r_attr) = c_el.attr("r") {
                                CellCoord::parse_a1(r_attr).map_err(|e| {
                                    XlsxError::invalid(
                                        Some(XlsxErrorReason::InvalidXml),
                                        e.message.clone(),
                                    )
                                    .with_sheet(&name)
                                })?
                            } else {
                                CellCoord::new(row_num, implicit_col + 1)?
                            };
                            implicit_col = coord.col;

                            visited_cells += 1;
                            if visited_cells > max_cells {
                                return Err(XlsxError::limit(format!(
                                    "populated cell count exceeds limit of {max_cells}"
                                ))
                                .with_cell(&name, coord.to_a1()));
                            }

                            let parsed_cell = parse_cell_element(
                                c_el,
                                coord,
                                sst,
                                styles,
                                date_system,
                                &mut shared_templates,
                                &mut ws.formula_groups,
                                &name,
                            )?;
                            ws.cells.insert(coord, parsed_cell);
                        }
                    }
                }
                "mergeCells" => {
                    for mc in child.children_named(Some(SPREADSHEETML), "mergeCell") {
                        if let Some(r) = mc.attr("ref")
                            && let Ok(parsed) = CellRange::parse_a1(r)
                        {
                            ws.merges.push(parsed);
                        }
                    }
                }
                "autoFilter" => {
                    if let Some(af) = parse_autofilter_element(child) {
                        ws.layout.auto_filter = Some(Some(af.range.clone()));
                        ws.layout.filter = Some(af);
                    }
                }
                "sheetProtection" => {
                    ws.layout.protection = Some(Some(parse_sheet_protection_element(child)));
                }
                "protectedRanges" => {
                    for pr in child.children_named(Some(SPREADSHEETML), "protectedRange") {
                        let mut source = pr.clone();
                        // The writer builds a new container, so keep the prefix bindings that the
                        // element inherits from the source container and the worksheet root. The
                        // writer declares `r` as the relationships namespace itself, so only a
                        // different binding of `r` needs to stay on the element.
                        for decl in child.ns_decls.iter().chain(&root.ns_decls) {
                            if let Some(prefix) = decl.prefix.as_deref()
                                && !(prefix == "r" && decl.uri == OFFICE_RELS)
                                && !source
                                    .ns_decls
                                    .iter()
                                    .any(|d| d.prefix.as_deref() == Some(prefix))
                            {
                                source.ensure_ns_decl(Some(prefix), &decl.uri);
                            }
                        }
                        ws.protected_range_sources.push(source);
                    }
                }
                "dataValidations" => {
                    if opaque_kinds.contains("validation") {
                        ws.opaque_xml.push(child.clone());
                    } else {
                        for r in parse_data_validations(child) {
                            ws.objects.push(XlsxObject::Rule(r));
                        }
                    }
                }
                "conditionalFormatting" => {
                    if opaque_kinds.contains("conditionalFormat") {
                        ws.opaque_xml.push(child.clone());
                    } else {
                        let cur_cf = ws
                            .objects
                            .iter()
                            .filter(|o| o.kind() == "conditionalFormat")
                            .count();
                        for r in parse_conditional_formatting(child, styles, cur_cf) {
                            ws.objects.push(XlsxObject::Rule(r));
                        }
                    }
                }
                "hyperlinks" => {
                    for hl in child.children_named(Some(SPREADSHEETML), "hyperlink") {
                        let Some(ref_s) = hl.attr("ref") else {
                            continue;
                        };
                        let Ok(range) = CellRange::parse_a1(ref_s) else {
                            continue;
                        };
                        let rows = u64::from(range.end.row - range.start.row) + 1;
                        let cols = u64::from(range.end.col - range.start.col) + 1;
                        hyperlink_cells = hyperlink_cells.saturating_add(rows.saturating_mul(cols));
                        if hyperlink_cells > max_cells {
                            return Err(XlsxError::limit(format!(
                                "hyperlink range expansion ({hyperlink_cells} cells) exceeds limit of {max_cells}"
                            ))
                            .with_cell(&name, range.to_a1()));
                        }
                        let rid = hl.attr_ns(OFFICE_RELS, "id");
                        let target = rid.and_then(|id| rels.by_id(id)).map(|r| r.target.clone());
                        let location = hl.attr("location").map(str::to_owned);
                        let tooltip = hl.attr("tooltip").map(str::to_owned);
                        let link = XlsxLink {
                            target,
                            location,
                            tooltip,
                        };
                        for r in range.start.row..=range.end.row {
                            for c in range.start.col..=range.end.col {
                                ws.links.insert(CellCoord { row: r, col: c }, link.clone());
                            }
                        }
                    }
                }
                "printOptions" => {
                    ws.layout.print_grid_lines = parse_bool_attr(child.attr("gridLines"));
                    ws.layout.print_headings = parse_bool_attr(child.attr("headings"));
                    ws.layout.center_horizontal = parse_bool_attr(child.attr("horizontalCentered"));
                    ws.layout.center_vertical = parse_bool_attr(child.attr("verticalCentered"));
                }
                "pageMargins" => {
                    ws.layout.margins = Some(XlsxMargins {
                        left: child.attr("left").and_then(|s| s.parse::<f64>().ok()),
                        right: child.attr("right").and_then(|s| s.parse::<f64>().ok()),
                        top: child.attr("top").and_then(|s| s.parse::<f64>().ok()),
                        bottom: child.attr("bottom").and_then(|s| s.parse::<f64>().ok()),
                        header: child.attr("header").and_then(|s| s.parse::<f64>().ok()),
                        footer: child.attr("footer").and_then(|s| s.parse::<f64>().ok()),
                    });
                }
                "pageSetup" => {
                    ws.layout.orientation = child.attr("orientation").map(str::to_owned);
                    ws.layout.paper_size =
                        child.attr("paperSize").and_then(|s| s.parse::<u32>().ok());
                    ws.layout.scale = child.attr("scale").and_then(|s| s.parse::<u32>().ok());
                    ws.layout.fit_width =
                        child.attr("fitToWidth").and_then(|s| s.parse::<u32>().ok());
                    ws.layout.fit_height = child
                        .attr("fitToHeight")
                        .and_then(|s| s.parse::<u32>().ok());
                    ws.layout.page_order = child.attr("pageOrder").map(str::to_owned);
                    if parse_bool_attr(child.attr("useFirstPageNumber")) == Some(true) {
                        ws.layout.first_page_number = child
                            .attr("firstPageNumber")
                            .and_then(|s| s.parse::<u32>().ok());
                    }
                    ws.layout.black_and_white = parse_bool_attr(child.attr("blackAndWhite"));
                    ws.layout.draft_quality = parse_bool_attr(child.attr("draft"));
                    ws.layout.horizontal_dpi = child
                        .attr("horizontalDpi")
                        .and_then(|s| s.parse::<u32>().ok());
                    ws.layout.vertical_dpi = child
                        .attr("verticalDpi")
                        .and_then(|s| s.parse::<u32>().ok());
                    ws.layout.print_errors = child.attr("errors").map(str::to_owned);
                    ws.layout.cell_comments = child.attr("cellComments").map(str::to_owned);
                }
                "headerFooter" => {
                    ws.layout.headers = Some(XlsxHeaders {
                        odd_header: child
                            .child(Some(SPREADSHEETML), "oddHeader")
                            .map(XmlElement::text_content),
                        even_header: child
                            .child(Some(SPREADSHEETML), "evenHeader")
                            .map(XmlElement::text_content),
                        first_header: child
                            .child(Some(SPREADSHEETML), "firstHeader")
                            .map(XmlElement::text_content),
                        odd_footer: child
                            .child(Some(SPREADSHEETML), "oddFooter")
                            .map(XmlElement::text_content),
                        even_footer: child
                            .child(Some(SPREADSHEETML), "evenFooter")
                            .map(XmlElement::text_content),
                        first_footer: child
                            .child(Some(SPREADSHEETML), "firstFooter")
                            .map(XmlElement::text_content),
                        different_first: parse_bool_attr(child.attr("differentFirst")),
                        different_odd_even: parse_bool_attr(child.attr("differentOddEven")),
                    });
                }
                "rowBreaks" => {
                    let (nums, spans) = parse_page_breaks(child);
                    if !nums.is_empty() {
                        ws.layout.row_breaks = Some(nums);
                        ws.layout.row_break_spans = Some(spans);
                    }
                }
                "colBreaks" => {
                    let (nums, spans) = parse_page_breaks(child);
                    if !nums.is_empty() {
                        ws.layout.column_breaks = Some(nums);
                        ws.layout.column_break_spans = Some(spans);
                    }
                }
                "ignoredErrors" => {
                    let mut ies = Vec::new();
                    for ie in child.children_named(Some(SPREADSHEETML), "ignoredError") {
                        if let Some(sq) = ie.attr("sqref") {
                            let types: Vec<String> = ie
                                .attributes
                                .iter()
                                .filter(|a| {
                                    a.name.local != "sqref"
                                        && (a.value == "1" || a.value.eq_ignore_ascii_case("true"))
                                })
                                .map(|a| a.name.local.clone())
                                .collect();
                            ies.push(XlsxIgnoredError {
                                range: sq.to_owned(),
                                types,
                            });
                        }
                    }
                    if !ies.is_empty() {
                        ws.layout.ignored_errors = Some(ies);
                    }
                }
                "extLst" => {
                    const X14: &str =
                        "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main";
                    for ext in child.child_elements() {
                        if ext.name.local == "ext"
                            && ext.child(Some(X14), "sparklineGroups").is_some()
                            && !opaque_kinds.contains("sparkline")
                        {
                            let mut wrapper = XmlElement::new(child.name.clone());
                            wrapper.children.push(XmlNode::Element(ext.clone()));
                            for sp in parse_sparklines_ext(&wrapper) {
                                ws.objects.push(XlsxObject::Sparkline(sp));
                            }
                        } else if ext.name.local == "ext" {
                            ws.preserved_extensions.push(ext.clone());
                        }
                    }
                }
                "drawing" | "legacyDrawing" | "tableParts" | "picture" => {
                    // Handled by workbook-level relationship loader
                }
                _ => {
                    ws.preserved_extra.push(child.clone());
                }
            }
        }

        // Expose the protected ranges through the protection model.
        if let Some(Some(prot)) = &mut ws.layout.protection {
            let ranges: Vec<XlsxEditableRange> = ws
                .protected_range_sources
                .iter()
                .filter_map(|pr| {
                    Some(XlsxEditableRange {
                        name: pr.attr("name")?.to_owned(),
                        range: pr.attr("sqref")?.to_owned(),
                        password: None,
                    })
                })
                .collect();
            if !ranges.is_empty() {
                prot.editable_ranges = Some(ranges);
            }
        }

        // Resolve shared formula followers that appeared before or after master
        for cell in ws.cells.values_mut() {
            if let Some(master) = cell.formula_group_master
                && let Some(grp) = ws.formula_groups.get(&master)
                && grp.kind == "shared"
            {
                let _ = grp;
            }
        }

        Ok(ws)
    }
}

fn parse_page_breaks(el: &XmlElement) -> (Vec<u32>, Vec<XlsxPageBreak>) {
    let mut nums = Vec::new();
    let mut spans = Vec::new();
    for brk in el.children_named(Some(SPREADSHEETML), "brk") {
        if let Some(id) = brk.attr("id").and_then(|s| s.parse::<u32>().ok()) {
            nums.push(id);
            let min = brk.attr("min").and_then(|s| s.parse::<u32>().ok());
            let max = brk.attr("max").and_then(|s| s.parse::<u32>().ok());
            spans.push(XlsxPageBreak {
                after: id,
                first: min,
                last: max,
            });
        }
    }
    (nums, spans)
}
