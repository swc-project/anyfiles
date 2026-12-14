use std::collections::{BTreeMap, BTreeSet};

use super::open::split_formula_areas;
use super::{ChartSheet, WorkbookTab, XlsxWorkbook};
use crate::xlsx::address::{
    CellCoord, CellRange, SheetCollision, quote_sheet_name, resolve_sheet_name, sheet_names_eq,
    split_sheet_qualified_ref, validate_sheet_name,
};
use crate::xlsx::charts::validate_chart;
use crate::xlsx::dates::DateSystem;
use crate::xlsx::error::{RequestedKey, XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::formula::{formula_references_sheet, rewrite_formula_on_sheet_rename};
use crate::xlsx::styles::{OFFICE_2023_THEME_XML, StyleSheet};
use crate::xlsx::types::{
    SheetSelector, SheetVisibility, XlsxChart, XlsxDefinedName, XlsxObject, XlsxValue,
};
use crate::xlsx::worksheet::Worksheet;

impl XlsxWorkbook {
    /// Returns an unused `sheetId`. After the largest ID, it reuses the smallest free ID.
    fn allocate_sheet_id(&mut self) -> XlsxResult<u32> {
        let used: BTreeSet<u32> = self.tabs.iter().map(WorkbookTab::id).collect();
        let id = if self.next_sheet_id != 0 && !used.contains(&self.next_sheet_id) {
            self.next_sheet_id
        } else {
            (1..=u32::MAX)
                .find(|candidate| !used.contains(candidate))
                .ok_or_else(|| XlsxError::limit("no free worksheet ID is left"))?
        };
        self.next_sheet_id = id.saturating_add(1);
        Ok(id)
    }

    /// Adds a new worksheet with optional name collision resolution, returning its `sheetId`.
    pub fn add_sheet(&mut self, name: &str, collision: SheetCollision) -> XlsxResult<u32> {
        self.package.ensure_writable()?;
        let existing: Vec<String> = self.tabs.iter().map(|t| t.name().to_owned()).collect();
        let final_name = resolve_sheet_name(name, &existing, collision)?;
        let id = self.allocate_sheet_id()?;
        let part = self.allocate_worksheet_part();
        let ws = Worksheet::new(id, final_name.clone(), part);
        self.tabs.push(WorkbookTab::Worksheet(ws));
        if self.active_tab.is_empty() {
            self.active_tab = final_name.clone();
            self.selected_tabs = vec![final_name];
        }
        self.content_dirty = true;
        Ok(id)
    }

    /// Adds a dedicated chartsheet tab.
    pub fn add_chart_sheet(&mut self, name: &str, mut chart: XlsxChart) -> XlsxResult<u32> {
        self.package.ensure_writable()?;
        validate_sheet_name(name)?;
        if self.tabs.iter().any(|t| sheet_names_eq(t.name(), name)) {
            return Err(XlsxError::value(format!(
                "tab name {name:?} already exists"
            )));
        }
        validate_chart(&chart)?;
        if chart.name.is_empty() {
            chart.name = name.to_owned();
        }
        let id = self.allocate_sheet_id()?;
        let part = self.allocate_chartsheet_part();
        self.tabs.push(WorkbookTab::ChartSheet(ChartSheet {
            id,
            name: name.to_owned(),
            visibility: SheetVisibility::Visible,
            part_name: part,
            chart,
            cache: Vec::new(),
        }));
        if self.active_tab.is_empty() {
            self.active_tab = name.to_owned();
            self.selected_tabs = vec![name.to_owned()];
        }
        self.content_dirty = true;
        Ok(id)
    }

    /// Looks up a chartsheet by name (case-insensitive).
    pub fn chart_sheet(&self, name: &str) -> XlsxResult<&ChartSheet> {
        for tab in &self.tabs {
            if let WorkbookTab::ChartSheet(cs) = tab
                && sheet_names_eq(&cs.name, name)
            {
                return Ok(cs);
            }
        }
        let avail: Vec<String> = self
            .tabs
            .iter()
            .filter_map(|t| match t {
                WorkbookTab::ChartSheet(cs) => Some(cs.name.clone()),
                _ => None,
            })
            .collect();
        Err(XlsxError::lookup(
            RequestedKey::Name(name.to_owned()),
            avail,
            format!("chart sheet {name:?} not found"),
        ))
    }

    /// Mutably looks up a chartsheet by name (case-insensitive).
    pub fn chart_sheet_mut(&mut self, name: &str) -> XlsxResult<&mut ChartSheet> {
        let pos = self.tabs.iter().position(
            |t| matches!(t, WorkbookTab::ChartSheet(cs) if sheet_names_eq(&cs.name, name)),
        );
        let Some(pos) = pos else {
            let avail: Vec<String> = self
                .tabs
                .iter()
                .filter_map(|t| match t {
                    WorkbookTab::ChartSheet(cs) => Some(cs.name.clone()),
                    _ => None,
                })
                .collect();
            return Err(XlsxError::lookup(
                RequestedKey::Name(name.to_owned()),
                avail,
                format!("chart sheet {name:?} not found"),
            ));
        };
        match &mut self.tabs[pos] {
            WorkbookTab::ChartSheet(cs) => Ok(cs),
            _ => unreachable!(),
        }
    }

    /// Removes a worksheet by name, rejecting unsafe cross-sheet references atomically.
    pub fn remove_sheet(&mut self, name: &str) -> XlsxResult<u32> {
        self.package.ensure_writable()?;
        let tab_idx =
            self.resolve_worksheet_tab_index(&SheetSelector::Name(name.to_owned()), false)?;
        let exact_name = self.tabs[tab_idx].name().to_owned();
        let removed_id = self.tabs[tab_idx].id();

        // Check for formulas and object/chart references on other tabs referencing the removed sheet
        for (i, tab) in self.tabs.iter().enumerate() {
            if i == tab_idx {
                continue;
            }
            match tab {
                WorkbookTab::Worksheet(ws) => {
                    for cell in ws.cells.values() {
                        if let XlsxValue::Formula(f) = &cell.value
                            && formula_references_sheet(&f.formula, &exact_name)
                        {
                            return Err(XlsxError::unsupported(
                                Some(XlsxErrorReason::UnsupportedEdit),
                                format!(
                                    "cannot remove sheet {exact_name:?}: referenced by formula on {:?}",
                                    ws.name
                                ),
                            ));
                        }
                    }
                    for obj in &ws.objects {
                        let referenced = match obj {
                            XlsxObject::Chart(ch) => chart_references_sheet(ch, &exact_name),
                            XlsxObject::TextBox(tb) => tb
                                .text_ref
                                .as_deref()
                                .is_some_and(|r| formula_references_sheet(r, &exact_name)),
                            XlsxObject::Sparkline(sp) => sp
                                .sources
                                .iter()
                                .any(|s| formula_references_sheet(s, &exact_name)),
                            XlsxObject::Rule(r) if r.kind == "conditionalFormat" => {
                                r.formulas
                                    .iter()
                                    .any(|f| formula_references_sheet(f, &exact_name))
                                    || r.condition
                                        .as_ref()
                                        .and_then(|c| c.thresholds.as_deref())
                                        .unwrap_or_default()
                                        .iter()
                                        .filter(|t| t.threshold_type == "formula")
                                        .filter_map(|t| t.value.as_deref())
                                        .any(|v| formula_references_sheet(v, &exact_name))
                            }
                            XlsxObject::Table(tb) => tb.columns.iter().any(|c| {
                                [&c.formula, &c.total_formula]
                                    .into_iter()
                                    .flatten()
                                    .any(|f| formula_references_sheet(f, &exact_name))
                            }),
                            _ => false,
                        };
                        if referenced {
                            return Err(XlsxError::unsupported(
                                Some(XlsxErrorReason::UnsupportedEdit),
                                format!(
                                    "cannot remove sheet {exact_name:?}: referenced by {:?} on {:?}",
                                    obj.name(),
                                    ws.name
                                ),
                            ));
                        }
                    }
                }
                WorkbookTab::ChartSheet(cs) => {
                    if chart_references_sheet(&cs.chart, &exact_name) {
                        return Err(XlsxError::unsupported(
                            Some(XlsxErrorReason::UnsupportedEdit),
                            format!(
                                "cannot remove sheet {exact_name:?}: referenced by chart sheet {:?}",
                                cs.name
                            ),
                        ));
                    }
                }
                WorkbookTab::Opaque(_) => {}
            }
        }
        // Check defined names referencing the removed sheet (other than sheet-local names)
        for dn in &self.defined_names {
            if dn
                .sheet
                .as_deref()
                .is_none_or(|s| !sheet_names_eq(s, &exact_name))
                && formula_references_sheet(&dn.formula, &exact_name)
            {
                return Err(XlsxError::unsupported(
                    Some(XlsxErrorReason::UnsupportedEdit),
                    format!(
                        "cannot remove sheet {exact_name:?}: referenced by defined name {:?}",
                        dn.name
                    ),
                ));
            }
        }

        // Drop sheet-local defined names for removed sheet
        self.defined_names.retain(|dn| {
            dn.sheet
                .as_deref()
                .is_none_or(|s| !sheet_names_eq(s, &exact_name))
        });

        let removed_tab = self.tabs.remove(tab_idx);
        if let WorkbookTab::Worksheet(ws) = removed_tab {
            self.removed_sheet_parts.push(ws.part_name);
        }
        self.selected_tabs
            .retain(|s| !sheet_names_eq(s, &exact_name));
        if sheet_names_eq(&self.active_tab, &exact_name) {
            self.active_tab = self
                .tabs
                .iter()
                .find(|t| t.visibility() == SheetVisibility::Visible)
                .or_else(|| self.tabs.first())
                .map(|t| t.name().to_owned())
                .unwrap_or_default();
            if !self.active_tab.is_empty() && !self.selected_tabs.contains(&self.active_tab) {
                self.selected_tabs.insert(0, self.active_tab.clone());
            }
        }
        self.mark_content_dirty();
        Ok(removed_id)
    }

    /// Moves worksheet `name` to zero-based worksheet position `target_ws_index`.
    pub fn move_sheet(&mut self, name: &str, target_ws_index: usize) -> XlsxResult<()> {
        self.package.ensure_writable()?;
        let cur_tab_idx =
            self.resolve_worksheet_tab_index(&SheetSelector::Name(name.to_owned()), false)?;
        let ws_positions: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| matches!(t, WorkbookTab::Worksheet(_)).then_some(i))
            .collect();
        if target_ws_index >= ws_positions.len() {
            return Err(XlsxError::value(format!(
                "moveSheet target index {target_ws_index} out of range (0..{})",
                ws_positions.len()
            )));
        }
        let target_tab_idx = ws_positions[target_ws_index];
        let item = self.tabs.remove(cur_tab_idx);
        let clamped = target_tab_idx.min(self.tabs.len());
        self.tabs.insert(clamped, item);
        self.content_dirty = true;
        Ok(())
    }

    /// Renames a worksheet by `sheet_id`, rewriting supported formulas, defined names, chart
    /// series references, and internal hyperlinks across the workbook atomically.
    pub fn rename_sheet(&mut self, sheet_id: u32, new_name: &str) -> XlsxResult<()> {
        self.package.ensure_writable()?;
        validate_sheet_name(new_name)?;
        let tab_idx = self.resolve_worksheet_by_id(sheet_id)?;
        let old_name = self.tabs[tab_idx].name().to_owned();
        if old_name == new_name {
            return Ok(());
        }
        // Check collision with any other tab
        for (i, t) in self.tabs.iter().enumerate() {
            if i != tab_idx && sheet_names_eq(t.name(), new_name) {
                return Err(XlsxError::value(format!(
                    "cannot rename sheet {old_name:?} to {new_name:?}: name already exists"
                )));
            }
        }

        // Update sheet name
        if let WorkbookTab::Worksheet(ws) = &mut self.tabs[tab_idx] {
            ws.name = new_name.to_owned();
            ws.dirty = true;
        }
        if sheet_names_eq(&self.active_tab, &old_name) {
            self.active_tab = new_name.to_owned();
        }
        for sel in &mut self.selected_tabs {
            if sheet_names_eq(sel, &old_name) {
                *sel = new_name.to_owned();
            }
        }

        // Rewrite formulas, chart series, textBox textRef, sparklines, and internal links on all tabs
        for tab in &mut self.tabs {
            match tab {
                WorkbookTab::Worksheet(ws) => {
                    for cell in ws.cells.values_mut() {
                        if let XlsxValue::Formula(f) = &mut cell.value {
                            let updated =
                                rewrite_formula_on_sheet_rename(&f.formula, &old_name, new_name);
                            if updated != f.formula {
                                f.formula = updated;
                                ws.dirty = true;
                            }
                        }
                    }
                    for link in ws.links.values_mut() {
                        if let Some(loc) = &mut link.location
                            && let Some((sh, local)) = split_sheet_qualified_ref(loc)
                            && sheet_names_eq(&sh, &old_name)
                        {
                            *loc = format!("{}!{local}", quote_sheet_name(new_name));
                            ws.dirty = true;
                        }
                    }
                    for obj in &mut ws.objects {
                        rewrite_object_on_rename(obj, &old_name, new_name);
                    }
                }
                WorkbookTab::ChartSheet(cs) => {
                    rewrite_chart_on_rename(&mut cs.chart, &old_name, new_name);
                }
                WorkbookTab::Opaque(_) => {}
            }
        }

        // Rewrite defined names (both scope and formula)
        for dn in &mut self.defined_names {
            if let Some(sc) = &mut dn.sheet
                && sheet_names_eq(sc, &old_name)
            {
                *sc = new_name.to_owned();
            }
            dn.formula = rewrite_formula_on_sheet_rename(&dn.formula, &old_name, new_name);
        }

        self.mark_content_dirty();
        Ok(())
    }

    /// Copies a worksheet from `source_book` (or self) into `self` under `new_name`.
    pub fn copy_sheet_from(
        &mut self,
        source_ws: &Worksheet,
        source_styles: &StyleSheet,
        source_date_system: DateSystem,
        new_name: &str,
    ) -> XlsxResult<u32> {
        self.package.ensure_writable()?;
        validate_sheet_name(new_name)?;
        if self.tabs.iter().any(|t| sheet_names_eq(t.name(), new_name)) {
            return Err(XlsxError::value(format!(
                "tab name {new_name:?} already exists"
            )));
        }

        let id = self.allocate_sheet_id()?;
        let part = self.allocate_worksheet_part();
        let mut cloned = source_ws.clone();
        cloned.id = id;
        cloned.name = new_name.to_owned();
        cloned.part_name = part;
        cloned.dirty = true;

        // Rebase calendar serials when copying across 1900 <-> 1904 workbooks,
        // before remapping style IDs into the destination stylesheet.
        if source_date_system != self.date_system {
            use crate::xlsx::dates::{TemporalKind, rebase_calendar_serial};
            use crate::xlsx::types::XlsxScalar;
            let rebase_scalar = |sc: &mut XlsxScalar, is_cal_fmt: bool| -> XlsxResult<()> {
                match sc {
                    XlsxScalar::Temporal(t)
                        if matches!(t.kind, TemporalKind::Date | TemporalKind::DateTime) =>
                    {
                        t.serial =
                            rebase_calendar_serial(t.serial, source_date_system, self.date_system)?;
                    }
                    XlsxScalar::Number(n) if is_cal_fmt => {
                        *n = rebase_calendar_serial(*n, source_date_system, self.date_system)?;
                    }
                    XlsxScalar::NumberToken(tok) if is_cal_fmt => {
                        if let Ok(n) = tok.number_text.trim().parse::<f64>() {
                            let rebased =
                                rebase_calendar_serial(n, source_date_system, self.date_system)?;
                            tok.number_text = crate::xlsx::numfmt::format_general_number(rebased);
                        }
                    }
                    _ => {}
                }
                Ok(())
            };
            for (coord, cell) in &mut cloned.cells {
                let eff_sid = source_ws.effective_style_id(*coord);
                let (num_fmt_id, custom_code) = eff_sid
                    .map(|sid| source_styles.num_fmt_of_xf(sid))
                    .unwrap_or((0, None));
                let is_cal_fmt = matches!(
                    crate::xlsx::numfmt::classify_temporal_format(
                        Some(num_fmt_id),
                        custom_code,
                        None,
                    ),
                    Some(TemporalKind::Date | TemporalKind::DateTime)
                );
                match &mut cell.value {
                    XlsxValue::Scalar(sc) => rebase_scalar(sc, is_cal_fmt)?,
                    XlsxValue::Formula(f) => {
                        if let Some(cached) = &mut f.cached {
                            rebase_scalar(cached, is_cal_fmt)?;
                        }
                    }
                    _ => {}
                }
            }
        }

        // Remap style indices into destination workbook stylesheet!
        for cell in cloned.cells.values_mut() {
            cell.shared_string_index = None;
            if let Some(old_sid) = cell.style_id {
                let st = source_styles.resolve_xf(old_sid);
                cell.style_id = Some(self.styles.patch_xf(None, &st)?);
            }
        }
        for ax in cloned.row_axes.values_mut() {
            if let Some(old_sid) = ax.style_id {
                let st = source_styles.resolve_xf(old_sid);
                ax.style_id = Some(self.styles.patch_xf(None, &st)?);
            }
        }
        for ax in cloned.col_axes.values_mut() {
            if let Some(old_sid) = ax.style_id {
                let st = source_styles.resolve_xf(old_sid);
                ax.style_id = Some(self.styles.patch_xf(None, &st)?);
            }
        }

        // Remap table names to remain unique across destination workbook
        let mut existing_tables: BTreeSet<String> = self
            .tabs
            .iter()
            .flat_map(|t| match t {
                WorkbookTab::Worksheet(w) => w
                    .objects
                    .iter()
                    .filter_map(|o| match o {
                        XlsxObject::Table(tb) => Some(tb.name.to_ascii_lowercase()),
                        _ => None,
                    })
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect();
        let mut table_renames: Vec<(String, String)> = Vec::new();
        for obj in &mut cloned.objects {
            if let XlsxObject::Table(tb) = obj {
                if existing_tables.contains(&tb.name.to_ascii_lowercase()) {
                    let old_name = tb.name.clone();
                    let mut n = 2u32;
                    loop {
                        let cand = format!("{old_name}_{n}");
                        if !existing_tables.contains(&cand.to_ascii_lowercase()) {
                            existing_tables.insert(cand.to_ascii_lowercase());
                            tb.name = cand.clone();
                            table_renames.push((old_name, cand));
                            break;
                        }
                        n += 1;
                    }
                } else {
                    existing_tables.insert(tb.name.to_ascii_lowercase());
                }
            }
        }
        if !table_renames.is_empty() {
            for cell in cloned.cells.values_mut() {
                if let XlsxValue::Formula(f) = &mut cell.value {
                    f.formula = rewrite_formula_table_names(&f.formula, &table_renames);
                }
            }
            for grp in cloned.formula_groups.values_mut() {
                if let Some(f) = &mut grp.formula {
                    *f = rewrite_formula_table_names(f, &table_renames);
                }
            }
            for obj in &mut cloned.objects {
                match obj {
                    XlsxObject::Table(tb) => {
                        for col in &mut tb.columns {
                            if let Some(f) = &mut col.formula {
                                *f = rewrite_formula_table_names(f, &table_renames);
                            }
                            if let Some(tf) = &mut col.total_formula {
                                *tf = rewrite_formula_table_names(tf, &table_renames);
                            }
                        }
                    }
                    XlsxObject::Rule(r) => {
                        for f in &mut r.formulas {
                            *f = rewrite_formula_table_names(f, &table_renames);
                        }
                    }
                    _ => {}
                }
            }
        }

        self.tabs.push(WorkbookTab::Worksheet(cloned));
        self.content_dirty = true;
        Ok(id)
    }

    /// Sets `activeTab` by tab name (must exist and be visible).
    pub fn set_active_tab(&mut self, name: &str) -> XlsxResult<()> {
        let Some(tab) = self.tabs.iter().find(|t| sheet_names_eq(t.name(), name)) else {
            return Err(XlsxError::lookup(
                RequestedKey::Name(name.to_owned()),
                self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                format!("tab {name:?} not found"),
            ));
        };
        if tab.visibility() != SheetVisibility::Visible {
            return Err(XlsxError::value(format!(
                "activeTab {name:?} must be a visible tab"
            )));
        }
        let exact = tab.name().to_owned();
        self.active_tab = exact.clone();
        if !self.selected_tabs.iter().any(|s| sheet_names_eq(s, &exact)) {
            self.selected_tabs.push(exact);
        }
        Ok(())
    }

    /// Sets `selectedTabs`, automatically ensuring `activeTab` is included.
    pub fn set_selected_tabs(&mut self, names: &[String]) -> XlsxResult<()> {
        let mut resolved = Vec::new();
        for n in names {
            let Some(tab) = self.tabs.iter().find(|t| sheet_names_eq(t.name(), n)) else {
                return Err(XlsxError::lookup(
                    RequestedKey::Name(n.clone()),
                    self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                    format!("selected tab {n:?} not found"),
                ));
            };
            let exact = tab.name().to_owned();
            if !resolved.contains(&exact) {
                resolved.push(exact);
            }
        }
        if !self.active_tab.is_empty() && !resolved.contains(&self.active_tab) {
            resolved.insert(0, self.active_tab.clone());
        }
        self.selected_tabs = resolved;
        Ok(())
    }

    /// Applies the Office 2023 theme preset (`applyTheme("office2023")`).
    pub fn apply_theme(&mut self, preset: &str) -> XlsxResult<()> {
        if preset != "office2023" {
            return Err(XlsxError::value(format!(
                "unsupported theme preset {preset:?}; expected 'office2023'"
            )));
        }
        self.theme = Some(OFFICE_2023_THEME_XML.as_bytes().to_vec());
        self.styles.apply_office_2023_preset();
        for tab in &mut self.tabs {
            if let WorkbookTab::Worksheet(ws) = tab {
                if ws.layout.default_row_height.is_none() {
                    ws.layout.default_row_height = Some(15.0);
                }
                if ws.layout.default_column_width.is_none() {
                    ws.layout.default_column_width = Some(8.43);
                }
            }
        }
        Ok(())
    }

    /// Upserts a defined name (workbook-global or sheet-scoped).
    pub fn put_name(&mut self, def: XlsxDefinedName) -> XlsxResult<()> {
        if def.name.trim().is_empty() {
            return Err(XlsxError::value("defined name cannot be empty"));
        }
        if let Some(sh) = &def.sheet
            && !self.tabs.iter().any(|t| sheet_names_eq(t.name(), sh))
        {
            return Err(XlsxError::lookup(
                RequestedKey::Name(sh.clone()),
                self.tabs.iter().map(|t| t.name().to_owned()).collect(),
                format!("defined name scope sheet {sh:?} not found"),
            ));
        }
        let clean = XlsxDefinedName {
            formula: def
                .formula
                .strip_prefix('=')
                .unwrap_or(&def.formula)
                .to_owned(),
            ..def
        };
        if let Some(pos) = self.defined_names.iter().position(|d| {
            d.name.eq_ignore_ascii_case(&clean.name)
                && match (&d.sheet, &clean.sheet) {
                    (None, None) => true,
                    (Some(a), Some(b)) => sheet_names_eq(a, b),
                    _ => false,
                }
        }) {
            self.defined_names[pos] = clean;
        } else {
            self.defined_names.push(clean);
        }
        self.content_dirty = true;
        Ok(())
    }

    /// Deletes a defined name by `(name, optional sheet)`.
    pub fn delete_name(&mut self, name: &str, sheet: Option<&str>) {
        self.defined_names.retain(|d| {
            let name_match = d.name.eq_ignore_ascii_case(name);
            let scope_match = match (&d.sheet, sheet) {
                (None, None) => true,
                (Some(a), Some(b)) => sheet_names_eq(a, b),
                _ => false,
            };
            !(name_match && scope_match)
        });
        self.content_dirty = true;
    }

    /// Convenience workbook-scope `names` map.
    pub fn global_names_map(&self) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for dn in &self.defined_names {
            if dn.sheet.is_none() {
                out.insert(dn.name.clone(), dn.formula.clone());
            }
        }
        out
    }

    /// Convenience `defineName(name, formula | null)`.
    pub fn define_name(&mut self, name: &str, formula: Option<&str>) -> XlsxResult<()> {
        match formula {
            Some(f) => self.put_name(XlsxDefinedName {
                name: name.to_owned(),
                formula: f.to_owned(),
                comment: None,
                sheet: None,
                hidden: None,
            }),
            None => {
                self.delete_name(name, None);
                Ok(())
            }
        }
    }

    /// Returns all defined names whose formula encloses `(sheet, coord)`, resolving multi-area lists.
    pub fn names_at(&self, sheet: &str, coord: CellCoord) -> Vec<XlsxDefinedName> {
        let mut out = Vec::new();
        for dn in &self.defined_names {
            if let Some(scope) = &dn.sheet
                && !sheet_names_eq(scope, sheet)
            {
                continue;
            }
            for area in split_formula_areas(&dn.formula) {
                let area = area.trim().trim_matches(|c| c == '(' || c == ')');
                if let Some((sh, local)) = split_sheet_qualified_ref(area)
                    && sheet_names_eq(&sh, sheet)
                    && let Ok(range) = CellRange::parse_a1(local)
                    && range.contains(coord)
                {
                    out.push(dn.clone());
                    break;
                }
            }
        }
        out
    }
}

fn rewrite_object_on_rename(obj: &mut XlsxObject, old_name: &str, new_name: &str) {
    match obj {
        XlsxObject::Chart(ch) => rewrite_chart_on_rename(ch, old_name, new_name),
        XlsxObject::TextBox(tb) => {
            if let Some(tref) = &mut tb.text_ref {
                *tref = rewrite_formula_on_sheet_rename(tref, old_name, new_name);
            }
        }
        XlsxObject::Sparkline(sp) => {
            for s in &mut sp.sources {
                *s = rewrite_formula_on_sheet_rename(s, old_name, new_name);
            }
        }
        XlsxObject::Rule(r) => {
            for f in &mut r.formulas {
                *f = rewrite_formula_on_sheet_rename(f, old_name, new_name);
            }
        }
        XlsxObject::Table(tb) => {
            for col in &mut tb.columns {
                for f in [&mut col.formula, &mut col.total_formula]
                    .into_iter()
                    .flatten()
                {
                    *f = rewrite_formula_on_sheet_rename(f, old_name, new_name);
                }
            }
        }
        _ => {}
    }
}

fn rewrite_chart_on_rename(ch: &mut XlsxChart, old_name: &str, new_name: &str) {
    if let Some(tr) = &mut ch.title_ref {
        tr.cell = rewrite_formula_on_sheet_rename(&tr.cell, old_name, new_name);
    }
    if let Some(tr) = &mut ch.x_title_ref {
        tr.cell = rewrite_formula_on_sheet_rename(&tr.cell, old_name, new_name);
    }
    if let Some(tr) = &mut ch.y_title_ref {
        tr.cell = rewrite_formula_on_sheet_rename(&tr.cell, old_name, new_name);
    }
    for s in &mut ch.series {
        s.values = rewrite_formula_on_sheet_rename(&s.values, old_name, new_name);
        if let Some(c) = &mut s.categories {
            *c = rewrite_formula_on_sheet_rename(c, old_name, new_name);
        }
        if let Some(x) = &mut s.x_values {
            *x = rewrite_formula_on_sheet_rename(x, old_name, new_name);
        }
        if let Some(b) = &mut s.bubble_sizes {
            *b = rewrite_formula_on_sheet_rename(b, old_name, new_name);
        }
        if let Some(nr) = &mut s.name_ref {
            nr.cell = rewrite_formula_on_sheet_rename(&nr.cell, old_name, new_name);
        }
        for eb in s.error_bars.iter_mut().flatten() {
            for r in [&mut eb.plus, &mut eb.minus].into_iter().flatten() {
                *r = rewrite_formula_on_sheet_rename(r, old_name, new_name);
            }
        }
        for pt in s.points.iter_mut().flatten() {
            if let Some(label) = &mut pt.label {
                label.cell = rewrite_formula_on_sheet_rename(&label.cell, old_name, new_name);
            }
        }
    }
}

fn chart_references_sheet(chart: &XlsxChart, sheet_name: &str) -> bool {
    let check_opt =
        |opt: Option<&str>| opt.is_some_and(|r| formula_references_sheet(r, sheet_name));
    if check_opt(chart.title_ref.as_ref().map(|r| r.cell.as_str()))
        || check_opt(chart.x_title_ref.as_ref().map(|r| r.cell.as_str()))
        || check_opt(chart.y_title_ref.as_ref().map(|r| r.cell.as_str()))
    {
        return true;
    }
    for ser in &chart.series {
        if formula_references_sheet(&ser.values, sheet_name)
            || check_opt(ser.categories.as_deref())
            || check_opt(ser.x_values.as_deref())
            || check_opt(ser.bubble_sizes.as_deref())
            || check_opt(ser.name_ref.as_ref().map(|r| r.cell.as_str()))
        {
            return true;
        }
        if let Some(ebs) = &ser.error_bars {
            for eb in ebs {
                if check_opt(eb.plus.as_deref()) || check_opt(eb.minus.as_deref()) {
                    return true;
                }
            }
        }
        if let Some(pts) = &ser.points {
            for pt in pts {
                if check_opt(pt.label.as_ref().map(|r| r.cell.as_str())) {
                    return true;
                }
            }
        }
    }
    false
}

fn rewrite_formula_table_names(expr: &str, renames: &[(String, String)]) -> String {
    let mut out = String::with_capacity(expr.len());
    let bytes = expr.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    let is_ident_char = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '.' || ch == '\\';

    while i < len {
        match bytes[i] {
            b'"' => {
                let start = i;
                i += 1;
                while i < len {
                    if bytes[i] == b'"' {
                        i += 1;
                        if i < len && bytes[i] == b'"' {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                out.push_str(&expr[start..i]);
            }
            b'\'' => {
                let start = i;
                i += 1;
                while i < len {
                    if bytes[i] == b'\'' {
                        i += 1;
                        if i < len && bytes[i] == b'\'' {
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                out.push_str(&expr[start..i]);
            }
            _ => {
                let ch = expr[i..].chars().next().expect("valid char");
                let prev_ch = out.chars().next_back();
                let boundary_ok = prev_ch.is_none_or(|p| !is_ident_char(p) && p != '!' && p != ']');
                if boundary_ok && (ch.is_alphabetic() || ch == '_' || ch == '\\') {
                    let start = i;
                    i += ch.len_utf8();
                    while i < len {
                        let next = expr[i..].chars().next().expect("valid char");
                        if is_ident_char(next) {
                            i += next.len_utf8();
                        } else {
                            break;
                        }
                    }
                    let ident = &expr[start..i];
                    if i < len
                        && bytes[i] == b'['
                        && let Some((_, new_name)) = renames
                            .iter()
                            .find(|(old, _)| old.eq_ignore_ascii_case(ident))
                    {
                        out.push_str(new_name);
                    } else {
                        out.push_str(ident);
                    }
                } else {
                    out.push(ch);
                    i += ch.len_utf8();
                }
            }
        }
    }
    out
}
