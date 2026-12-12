//! SpreadsheetML styles (`xl/styles.xml`): fonts, fills, borders, number formats,
//! cellXfs, cellStyleXfs, named styles, dxfs, indexed color palette, and Office 2023 theme.

use std::collections::BTreeMap;

use crate::ooxml::ns::{self, Dialect, SPREADSHEETML};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::numfmt::builtin_number_format;
use crate::xlsx::types::{XlsxBorder, XlsxBorders, XlsxFill, XlsxFont, XlsxStop, XlsxStyle};

/// Standard 64-entry ECMA-376 Part 1 §18.8.27 indexed color palette (8-digit ARGB hex, no `#`).
pub const DEFAULT_INDEXED_COLORS: [&str; 64] = [
    "00000000", "00FFFFFF", "00FF0000", "0000FF00", "000000FF", "00FFFF00", "00FF00FF", "0000FFFF",
    "00000000", "00FFFFFF", "00FF0000", "0000FF00", "000000FF", "00FFFF00", "00FF00FF", "0000FFFF",
    "00800000", "00008000", "00000080", "00808000", "00800080", "00008080", "00C0C0C0", "00808080",
    "009999FF", "00993366", "00FFFFCC", "00CCFFFF", "00660066", "00FF8080", "000066CC", "00CCCCFF",
    "00000080", "00FF00FF", "00FFFF00", "0000FFFF", "00800080", "00800000", "00008080", "000000FF",
    "0000CCFF", "00CCFFFF", "00CCFFCC", "00FFFF99", "0099CCFF", "00FF99CC", "00CC99FF", "00FFCC99",
    "003366FF", "0033CCCC", "0099CC00", "00FFCC00", "00FF9900", "00FF6600", "00666699", "00969696",
    "00003366", "00339966", "00003300", "00333300", "00993300", "00993366", "00333399", "00333333",
];

/// Office 2023 DrawingML theme XML (`xl/theme/theme1.xml`) with Aptos Narrow / Aptos typography.
pub const OFFICE_2023_THEME_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office Theme">
  <a:themeElements>
    <a:clrScheme name="Office 2023">
      <a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1>
      <a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1>
      <a:dk2><a:srgbClr val="0E2841"/></a:dk2>
      <a:lt2><a:srgbClr val="E8E8E8"/></a:lt2>
      <a:accent1><a:srgbClr val="156082"/></a:accent1>
      <a:accent2><a:srgbClr val="E97132"/></a:accent2>
      <a:accent3><a:srgbClr val="196B24"/></a:accent3>
      <a:accent4><a:srgbClr val="0F9ED5"/></a:accent4>
      <a:accent5><a:srgbClr val="A02B93"/></a:accent5>
      <a:accent6><a:srgbClr val="4EA72E"/></a:accent6>
      <a:hlink><a:srgbClr val="467886"/></a:hlink>
      <a:folHlink><a:srgbClr val="96607D"/></a:folHlink>
    </a:clrScheme>
    <a:fontScheme name="Office 2023">
      <a:majorFont>
        <a:latin typeface="Aptos Display" panose="020F0502020204030204"/>
        <a:ea typeface=""/>
        <a:cs typeface=""/>
      </a:majorFont>
      <a:minorFont>
        <a:latin typeface="Aptos Narrow" panose="020F0502020204030204"/>
        <a:ea typeface=""/>
        <a:cs typeface=""/>
      </a:minorFont>
    </a:fontScheme>
    <a:fmtScheme name="Office">
      <a:fillStyleLst>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
      </a:fillStyleLst>
      <a:lnStyleLst>
        <a:ln w="6350" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln>
        <a:ln w="12700" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln>
        <a:ln w="19050" cap="flat" cmpd="sng" algn="ctr"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln>
      </a:lnStyleLst>
      <a:effectStyleLst>
        <a:effectStyle><a:effectLst/></a:effectStyle>
        <a:effectStyle><a:effectLst/></a:effectStyle>
        <a:effectStyle><a:effectLst/></a:effectStyle>
      </a:effectStyleLst>
      <a:bgFillStyleLst>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
        <a:solidFill><a:schemeClr val="phClr"/></a:solidFill>
      </a:bgFillStyleLst>
    </a:fmtScheme>
  </a:themeElements>
</a:theme>"#;

/// Parsed cell style reference record (`<xf>`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellXf {
    /// Number format ID (`numFmtId`).
    pub num_fmt_id: u32,
    /// Font index (`fontId`).
    pub font_id: u32,
    /// Fill index (`fillId`).
    pub fill_id: u32,
    /// Border index (`borderId`).
    pub border_id: u32,
    /// Base named style `cellStyleXfs` index (`xfId`).
    pub xf_id: Option<u32>,
    /// Apply number format flag.
    pub apply_number_format: Option<bool>,
    /// Apply font flag.
    pub apply_font: Option<bool>,
    /// Apply fill flag.
    pub apply_fill: Option<bool>,
    /// Apply border flag.
    pub apply_border: Option<bool>,
    /// Apply alignment flag.
    pub apply_alignment: Option<bool>,
    /// Apply protection flag.
    pub apply_protection: Option<bool>,
    /// Quote prefix flag (`quotePrefix`).
    pub quote_prefix: bool,
    /// Horizontal alignment.
    pub horizontal: Option<String>,
    /// Vertical alignment.
    pub vertical: Option<String>,
    /// Wrap text.
    pub wrap: Option<bool>,
    /// Shrink to fit.
    pub shrink_to_fit: Option<bool>,
    /// Signed text rotation (`-90..=90` or `255`).
    pub rotation: Option<i32>,
    /// Indent level.
    pub indent: Option<u32>,
    /// Reading order (`0`, `1`, `2`).
    pub reading_order: Option<u32>,
    /// Protection locked flag.
    pub locked: Option<bool>,
    /// Protection hidden flag.
    pub hidden: Option<bool>,
    /// In-cell checkbox marker.
    pub checkbox: bool,
    /// Preserved unmodeled `<xf>` attributes/children.
    pub raw_ext: Vec<XmlNode>,
}

/// Named cell style entry (`<cellStyle>`).
#[derive(Clone, Debug, PartialEq)]
pub struct NamedCellStyle {
    /// Style display name (e.g. `"Normal"`, `"Heading 1"`).
    pub name: String,
    /// Index into `cell_style_xfs`.
    pub xf_id: u32,
    /// Optional built-in style ID.
    pub builtin_id: Option<u32>,
}

/// Border record stored in `<borders>`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BorderRecord {
    /// Edge styles.
    pub borders: XlsxBorders,
    /// Diagonal up flag.
    pub diagonal_up: bool,
    /// Diagonal down flag.
    pub diagonal_down: bool,
}

/// Complete editable SpreadsheetML style sheet (`xl/styles.xml`).
#[derive(Clone, Debug)]
pub struct StyleSheet {
    /// Custom number formats keyed by `numFmtId` (preserves unused definitions).
    pub custom_num_fmts: BTreeMap<u32, String>,
    /// Fonts table (`<fonts>`).
    pub fonts: Vec<XlsxFont>,
    /// Fills table (`<fills>`). Index 0 is `none`, index 1 is `gray125`.
    pub fills: Vec<XlsxFill>,
    /// Borders table (`<borders>`). Index 0 is empty border.
    pub borders: Vec<BorderRecord>,
    /// Style master XFs (`<cellStyleXfs>`).
    pub cell_style_xfs: Vec<CellXf>,
    /// Cell XFs (`<cellXfs>`). Index 0 is default style.
    pub cell_xfs: Vec<CellXf>,
    /// Named styles (`<cellStyles>`).
    pub cell_styles: Vec<NamedCellStyle>,
    /// Differential formatting entries (`<dxfs>`) for conditional formats and table bodyStyle.
    pub dxfs: Vec<XlsxStyle>,
    /// Custom indexed color palette (`<colors><indexedColors>`), if explicitly present.
    pub custom_indexed_colors: Option<Vec<String>>,
    /// Preserved unmodeled top-level children (e.g. `tableStyles`, `colors/mruColors`, `extLst`).
    pub extra_elements: Vec<XmlElement>,
    /// Original parsed XML document for untouched preservation when `dirty == false`.
    pub dirty: bool,
}

impl Default for StyleSheet {
    fn default() -> Self {
        Self::new_default()
    }
}

impl StyleSheet {
    /// Creates a standard minimal Excel stylesheet (`Calibri 11pt`, fills `none`/`gray125`, empty border, `Normal` style).
    pub fn new_default() -> Self {
        let default_font = XlsxFont {
            name: Some("Calibri".to_owned()),
            size: Some(11.0),
            family: Some(2),
            scheme: Some("minor".to_owned()),
            ..XlsxFont::default()
        };
        let fill_none = XlsxFill {
            fill_type: Some("pattern".to_owned()),
            pattern: Some("none".to_owned()),
            ..XlsxFill::default()
        };
        let fill_gray = XlsxFill {
            fill_type: Some("pattern".to_owned()),
            pattern: Some("gray125".to_owned()),
            ..XlsxFill::default()
        };
        let base_xf = CellXf {
            num_fmt_id: 0,
            font_id: 0,
            fill_id: 0,
            border_id: 0,
            xf_id: Some(0),
            ..CellXf::default()
        };
        Self {
            custom_num_fmts: BTreeMap::new(),
            fonts: vec![default_font],
            fills: vec![fill_none, fill_gray],
            borders: vec![BorderRecord::default()],
            cell_style_xfs: vec![CellXf {
                xf_id: None,
                ..CellXf::default()
            }],
            cell_xfs: vec![base_xf],
            cell_styles: vec![NamedCellStyle {
                name: "Normal".to_owned(),
                xf_id: 0,
                builtin_id: Some(0),
            }],
            dxfs: Vec::new(),
            custom_indexed_colors: None,
            extra_elements: Vec::new(),
            dirty: false,
        }
    }

    /// Returns the effective indexed color palette (custom palette if stored, else standard 64-entry palette).
    pub fn indexed_colors(&self) -> Vec<String> {
        if let Some(custom) = &self.custom_indexed_colors {
            custom.clone()
        } else {
            DEFAULT_INDEXED_COLORS
                .iter()
                .map(|s| (*s).to_owned())
                .collect()
        }
    }

    /// Looks up the effective number format code string for a `numFmtId`.
    pub fn format_code_for_id(&self, id: u32) -> Option<&str> {
        if let Some(custom) = self.custom_num_fmts.get(&id) {
            return Some(custom.as_str());
        }
        builtin_number_format(id)
    }

    /// Returns the number format ID and optional explicit custom format code for `xf_index`.
    pub fn num_fmt_of_xf(&self, xf_index: u32) -> (u32, Option<&str>) {
        let Some(xf) = self.cell_xfs.get(xf_index as usize) else {
            return (0, None);
        };
        let id = xf.num_fmt_id;
        let custom = self.custom_num_fmts.get(&id).map(String::as_str);
        (id, custom)
    }

    /// Returns the assigned named style name for `xf_index`, if any.
    pub fn style_name_of_xf(&self, xf_index: u32) -> Option<String> {
        let xf = self.cell_xfs.get(xf_index as usize)?;
        let xf_id = xf.xf_id?;
        self.cell_styles
            .iter()
            .find(|cs| cs.xf_id == xf_id)
            .map(|cs| cs.name.clone())
    }

    /// Returns the border ID of `xf_index`.
    pub fn border_id_of_xf(&self, xf_index: u32) -> u32 {
        self.cell_xfs
            .get(xf_index as usize)
            .map_or(0, |xf| xf.border_id)
    }

    /// Resolves `xf_index` into a user-facing [`XlsxStyle`].
    pub fn resolve_xf(&self, xf_index: u32) -> XlsxStyle {
        let Some(xf) = self.cell_xfs.get(xf_index as usize) else {
            return XlsxStyle::default();
        };
        self.xf_to_style(xf)
    }

    /// Resolves a [`CellXf`] to an [`XlsxStyle`].
    pub fn xf_to_style(&self, xf: &CellXf) -> XlsxStyle {
        let mut style = XlsxStyle::default();

        if xf.num_fmt_id != 0 {
            if let Some(code) = self.custom_num_fmts.get(&xf.num_fmt_id) {
                style.number_format = Some(code.clone());
            } else {
                style.number_format_id = Some(xf.num_fmt_id);
                if let Some(code) = builtin_number_format(xf.num_fmt_id) {
                    style.number_format = Some(code.to_owned());
                }
            }
        }

        if let Some(font) = self.fonts.get(xf.font_id as usize)
            && *font != XlsxFont::default()
        {
            style.font = Some(font.clone());
        }

        if let Some(fill) = self.fills.get(xf.fill_id as usize) {
            if fill.fill_type.as_deref() == Some("gradient") {
                style.fill_pattern = Some(fill.clone());
            } else if let Some(pat) = fill.pattern.as_deref()
                && pat != "none"
                && pat != "gray125"
            {
                if pat == "solid"
                    && fill.background.is_none()
                    && let Some(fg) = &fill.foreground
                {
                    style.fill = Some(fg.clone());
                } else {
                    style.fill_pattern = Some(fill.clone());
                }
            }
        }

        if let Some(border_rec) = self.borders.get(xf.border_id as usize) {
            let b = &border_rec.borders;
            if b.top.is_some()
                || b.bottom.is_some()
                || b.left.is_some()
                || b.right.is_some()
                || b.diagonal.is_some()
            {
                style.borders = Some(b.clone());
            }
            if border_rec.diagonal_up {
                style.diagonal_up = Some(true);
            }
            if border_rec.diagonal_down {
                style.diagonal_down = Some(true);
            }
        }

        style.horizontal = xf.horizontal.clone();
        style.vertical = xf.vertical.clone();
        style.wrap = xf.wrap;
        style.shrink_to_fit = xf.shrink_to_fit;
        style.rotation = xf.rotation;
        style.indent = xf.indent;
        style.reading_order = xf.reading_order;
        style.locked = xf.locked;
        style.hidden = xf.hidden;
        if xf.quote_prefix {
            style.quote_prefix = Some(true);
        }
        if xf.checkbox {
            style.checkbox = Some(true);
        }
        style
    }

    /// Patches an existing `xf_index` with `patch` and returns the new (or deduplicated) `xf_index`.
    pub fn patch_xf(&mut self, base_xf_index: Option<u32>, patch: &XlsxStyle) -> XlsxResult<u32> {
        validate_style_patch(patch)?;
        let base_idx = base_xf_index.unwrap_or(0) as usize;
        let mut xf = self
            .cell_xfs
            .get(base_idx)
            .cloned()
            .unwrap_or_else(|| self.cell_xfs[0].clone());

        // Number format
        if patch.number_format.is_some() || patch.number_format_id.is_some() {
            let num_fmt_id =
                self.intern_number_format(patch.number_format_id, patch.number_format.as_deref())?;
            xf.num_fmt_id = num_fmt_id;
            xf.apply_number_format = Some(true);
        }

        // Font (recursive patch onto base font)
        if let Some(font_patch) = &patch.font {
            let mut merged = self
                .fonts
                .get(xf.font_id as usize)
                .cloned()
                .unwrap_or_default();
            patch_font(&mut merged, font_patch)?;
            xf.font_id = self.intern_font(merged);
            xf.apply_font = Some(true);
        }

        // Fill
        if let Some(fp) = &patch.fill_pattern {
            let normalized = normalize_fill(fp)?;
            xf.fill_id = self.intern_fill(normalized);
            xf.apply_fill = Some(true);
        } else if let Some(solid) = &patch.fill {
            let color = normalize_color_token(solid)?;
            let fill = XlsxFill {
                fill_type: Some("pattern".to_owned()),
                pattern: Some("solid".to_owned()),
                foreground: Some(color),
                ..XlsxFill::default()
            };
            xf.fill_id = self.intern_fill(fill);
            xf.apply_fill = Some(true);
        }

        // Borders (recursive per-side patch)
        if patch.borders.is_some() || patch.diagonal_up.is_some() || patch.diagonal_down.is_some() {
            let mut rec = self
                .borders
                .get(xf.border_id as usize)
                .cloned()
                .unwrap_or_default();
            if let Some(bp) = &patch.borders {
                if let Some(t) = &bp.top {
                    rec.borders.top = normalize_border(t)?;
                }
                if let Some(b) = &bp.bottom {
                    rec.borders.bottom = normalize_border(b)?;
                }
                if let Some(l) = &bp.left {
                    rec.borders.left = normalize_border(l)?;
                }
                if let Some(r) = &bp.right {
                    rec.borders.right = normalize_border(r)?;
                }
                if let Some(d) = &bp.diagonal {
                    rec.borders.diagonal = normalize_border(d)?;
                }
            }
            if let Some(du) = patch.diagonal_up {
                rec.diagonal_up = du;
            }
            if let Some(dd) = patch.diagonal_down {
                rec.diagonal_down = dd;
            }
            xf.border_id = self.intern_border(rec);
            xf.apply_border = Some(true);
        }

        // Alignment
        let mut touched_align = false;
        if let Some(h) = &patch.horizontal {
            xf.horizontal = Some(h.clone());
            touched_align = true;
        }
        if let Some(v) = &patch.vertical {
            xf.vertical = Some(v.clone());
            touched_align = true;
        }
        if let Some(w) = patch.wrap {
            xf.wrap = Some(w);
            touched_align = true;
        }
        if let Some(s) = patch.shrink_to_fit {
            xf.shrink_to_fit = Some(s);
            touched_align = true;
        }
        if let Some(rot) = patch.rotation {
            if !((-90..=90).contains(&rot) || rot == 255) {
                return Err(XlsxError::value(format!(
                    "style rotation {rot} must be in -90..=90 or 255"
                )));
            }
            xf.rotation = Some(rot);
            touched_align = true;
        }
        if let Some(ind) = patch.indent {
            xf.indent = Some(ind);
            touched_align = true;
        }
        if let Some(ro) = patch.reading_order {
            if ro > 2 {
                return Err(XlsxError::value(format!(
                    "readingOrder {ro} must be 0, 1, or 2"
                )));
            }
            xf.reading_order = Some(ro);
            touched_align = true;
        }
        if touched_align {
            xf.apply_alignment = Some(true);
        }

        // Protection
        if let Some(locked) = patch.locked {
            xf.locked = Some(locked);
            xf.apply_protection = Some(true);
        }
        if let Some(hidden) = patch.hidden {
            xf.hidden = Some(hidden);
            xf.apply_protection = Some(true);
        }
        if let Some(qp) = patch.quote_prefix {
            xf.quote_prefix = qp;
        }
        if let Some(cb) = patch.checkbox {
            xf.checkbox = cb;
            reconcile_checkbox_raw_ext(&mut xf.raw_ext, cb, SPREADSHEETML);
        }

        self.dirty = true;
        Ok(self.intern_cell_xf(xf))
    }

    /// Creates a `cellXf` referencing the exact border ID `border_id` (used for `spanBorders: 'copy'`).
    pub fn apply_border_id(&mut self, base_xf_index: Option<u32>, border_id: u32) -> u32 {
        let base_idx = base_xf_index.unwrap_or(0) as usize;
        let mut xf = self
            .cell_xfs
            .get(base_idx)
            .cloned()
            .unwrap_or_else(|| self.cell_xfs[0].clone());
        xf.border_id = border_id;
        xf.apply_border = Some(true);
        self.dirty = true;
        self.intern_cell_xf(xf)
    }

    /// Returns a `cellXf` index referencing the named style `name`.
    pub fn xf_for_named_style(&mut self, name: &str) -> XlsxResult<u32> {
        let Some(cs) = self.cell_styles.iter().find(|cs| cs.name == name).cloned() else {
            return Err(XlsxError::lookup(
                crate::xlsx::error::RequestedKey::Name(name.to_owned()),
                self.cell_styles.iter().map(|s| s.name.clone()).collect(),
                format!("named style {name:?} does not exist"),
            ));
        };
        let master = self
            .cell_style_xfs
            .get(cs.xf_id as usize)
            .cloned()
            .unwrap_or_default();
        let mut xf = master;
        xf.xf_id = Some(cs.xf_id);
        self.dirty = true;
        Ok(self.intern_cell_xf(xf))
    }

    /// Gets the workbook's `Normal` default style.
    pub fn default_style(&self) -> XlsxStyle {
        self.cell_style_xfs
            .first()
            .or_else(|| self.cell_xfs.first())
            .map(|xf| self.xf_to_style(xf))
            .unwrap_or_default()
    }

    /// Sets the workbook's `Normal` default style.
    pub fn set_default_style(&mut self, style: &XlsxStyle) -> XlsxResult<()> {
        validate_style_patch(style)?;
        let new_xf_idx = self.patch_xf(Some(0), style)?;
        let new_xf = self.cell_xfs[new_xf_idx as usize].clone();
        if let Some(first) = self.cell_xfs.first_mut() {
            *first = new_xf.clone();
        }
        if let Some(style_xf) = self.cell_style_xfs.first_mut() {
            let mut m = new_xf;
            m.xf_id = None;
            *style_xf = m;
        }
        self.dirty = true;
        Ok(())
    }

    /// Returns all named styles as a name -> [`XlsxStyle`] map.
    pub fn named_styles(&self) -> BTreeMap<String, XlsxStyle> {
        let mut out = BTreeMap::new();
        for cs in &self.cell_styles {
            if let Some(xf) = self.cell_style_xfs.get(cs.xf_id as usize) {
                out.insert(cs.name.clone(), self.xf_to_style(xf));
            }
        }
        out
    }

    /// Replaces or updates the workbook named styles map (always keeping `Normal`).
    pub fn set_named_styles(&mut self, styles: &BTreeMap<String, XlsxStyle>) -> XlsxResult<()> {
        for (name, st) in styles {
            validate_style_patch(st)?;
            let xf_idx = self.patch_xf(Some(0), st)?;
            let mut master = self.cell_xfs[xf_idx as usize].clone();
            master.xf_id = None;
            if let Some(existing) = self.cell_styles.iter().find(|cs| cs.name == *name) {
                let id = existing.xf_id as usize;
                if id < self.cell_style_xfs.len() {
                    self.cell_style_xfs[id] = master;
                }
                if name == "Normal"
                    && let Some(first) = self.cell_xfs.first_mut()
                {
                    let mut c = self.cell_style_xfs[id].clone();
                    c.xf_id = Some(existing.xf_id);
                    *first = c;
                }
            } else {
                let new_id = self.cell_style_xfs.len() as u32;
                self.cell_style_xfs.push(master);
                self.cell_styles.push(NamedCellStyle {
                    name: name.clone(),
                    xf_id: new_id,
                    builtin_id: None,
                });
            }
        }
        self.dirty = true;
        Ok(())
    }

    /// Interns a differential format (`<dxf>`) and returns its zero-based index.
    pub fn intern_dxf(&mut self, mut style: XlsxStyle) -> XlsxResult<u32> {
        validate_style_patch(&style)?;
        if style.number_format.is_none()
            && let Some(id) = style.number_format_id
            && let Some(code) = self
                .custom_num_fmts
                .get(&id)
                .map(String::as_str)
                .or_else(|| crate::xlsx::numfmt::builtin_number_format(id))
        {
            style.number_format = Some(code.to_owned());
        }
        if let Some(pos) = self.dxfs.iter().position(|d| d == &style) {
            return Ok(pos as u32);
        }
        let idx = self.dxfs.len() as u32;
        self.dxfs.push(style);
        self.dirty = true;
        Ok(idx)
    }

    /// Applies the Office 2023 theme font preset (`Aptos Narrow`, 11pt, minor scheme) to `Normal`.
    pub fn apply_office_2023_preset(&mut self) {
        if let Some(f0) = self.fonts.first_mut() {
            f0.name = Some("Aptos Narrow".to_owned());
            f0.size = Some(11.0);
            f0.scheme = Some("minor".to_owned());
            f0.family = Some(2);
        }
        self.dirty = true;
    }

    fn intern_number_format(&mut self, id: Option<u32>, code: Option<&str>) -> XlsxResult<u32> {
        match (id, code) {
            (Some(req_id), Some(req_code)) => {
                // Reject conflicting ID and mask.
                if let Some(existing) = self.format_code_for_id(req_id)
                    && existing != req_code
                {
                    return Err(XlsxError::value(format!(
                        "conflicting numberFormatId {req_id} ({existing:?}) and numberFormat {req_code:?}"
                    )));
                }
                if builtin_number_format(req_id).is_none() {
                    self.custom_num_fmts.insert(req_id, req_code.to_owned());
                }
                Ok(req_id)
            }
            (Some(req_id), None) => Ok(req_id),
            (None, Some(req_code)) => {
                if req_code.eq_ignore_ascii_case("general") {
                    return Ok(0);
                }
                // Check existing custom formats first.
                if let Some((&existing_id, _)) =
                    self.custom_num_fmts.iter().find(|(_, c)| c == &req_code)
                {
                    return Ok(existing_id);
                }
                // Allocate next custom ID >= 164.
                let next_id = self
                    .custom_num_fmts
                    .keys()
                    .next_back()
                    .copied()
                    .unwrap_or(163)
                    .max(163)
                    .saturating_add(1);
                self.custom_num_fmts.insert(next_id, req_code.to_owned());
                Ok(next_id)
            }
            (None, None) => Ok(0),
        }
    }

    fn intern_font(&mut self, font: XlsxFont) -> u32 {
        if let Some(pos) = self.fonts.iter().position(|f| f == &font) {
            return pos as u32;
        }
        let idx = self.fonts.len() as u32;
        self.fonts.push(font);
        idx
    }

    fn intern_fill(&mut self, fill: XlsxFill) -> u32 {
        if let Some(pos) = self.fills.iter().position(|f| f == &fill) {
            return pos as u32;
        }
        let idx = self.fills.len() as u32;
        self.fills.push(fill);
        idx
    }

    fn intern_border(&mut self, border: BorderRecord) -> u32 {
        if let Some(pos) = self.borders.iter().position(|b| b == &border) {
            return pos as u32;
        }
        let idx = self.borders.len() as u32;
        self.borders.push(border);
        idx
    }

    fn intern_cell_xf(&mut self, xf: CellXf) -> u32 {
        if let Some(pos) = self.cell_xfs.iter().position(|x| x == &xf) {
            return pos as u32;
        }
        let idx = self.cell_xfs.len() as u32;
        self.cell_xfs.push(xf);
        idx
    }

    /// Parses `xl/styles.xml` from an [`XmlDocument`].
    pub fn parse_xml(doc: &XmlDocument) -> XlsxResult<Self> {
        let root = &doc.root;
        if !root.name.matches(Some(SPREADSHEETML), "styleSheet") {
            return Err(XlsxError::invalid(
                Some(crate::xlsx::error::XlsxErrorReason::InvalidXml),
                format!(
                    "unexpected styles root element <{}>",
                    root.name.lexical_name()
                ),
            ));
        }

        let mut sheet = Self {
            custom_num_fmts: BTreeMap::new(),
            fonts: Vec::new(),
            fills: Vec::new(),
            borders: Vec::new(),
            cell_style_xfs: Vec::new(),
            cell_xfs: Vec::new(),
            cell_styles: Vec::new(),
            dxfs: Vec::new(),
            custom_indexed_colors: None,
            extra_elements: Vec::new(),
            dirty: false,
        };

        for child in root.child_elements() {
            if !ns::ns_eq(child.name.namespace.as_deref(), Some(SPREADSHEETML)) {
                sheet.extra_elements.push(child.clone());
                continue;
            }
            match child.name.local.as_str() {
                "numFmts" => {
                    for nf in child.children_named(Some(SPREADSHEETML), "numFmt") {
                        if let (Some(id_s), Some(code)) =
                            (nf.attr("numFmtId"), nf.attr("formatCode"))
                            && let Ok(id) = id_s.parse::<u32>()
                        {
                            sheet.custom_num_fmts.insert(id, code.to_owned());
                        }
                    }
                }
                "fonts" => {
                    for f in child.children_named(Some(SPREADSHEETML), "font") {
                        sheet.fonts.push(parse_font_element(f));
                    }
                }
                "fills" => {
                    for f in child.children_named(Some(SPREADSHEETML), "fill") {
                        sheet.fills.push(parse_fill_element(f));
                    }
                }
                "borders" => {
                    for b in child.children_named(Some(SPREADSHEETML), "border") {
                        sheet.borders.push(parse_border_element(b));
                    }
                }
                "cellStyleXfs" => {
                    for xf in child.children_named(Some(SPREADSHEETML), "xf") {
                        sheet.cell_style_xfs.push(parse_xf_element(xf));
                    }
                }
                "cellXfs" => {
                    for xf in child.children_named(Some(SPREADSHEETML), "xf") {
                        sheet.cell_xfs.push(parse_xf_element(xf));
                    }
                }
                "cellStyles" => {
                    for cs in child.children_named(Some(SPREADSHEETML), "cellStyle") {
                        if let (Some(name), Some(xf_s)) = (cs.attr("name"), cs.attr("xfId"))
                            && let Ok(xf_id) = xf_s.parse::<u32>()
                        {
                            let builtin_id =
                                cs.attr("builtinId").and_then(|s| s.parse::<u32>().ok());
                            sheet.cell_styles.push(NamedCellStyle {
                                name: name.to_owned(),
                                xf_id,
                                builtin_id,
                            });
                        }
                    }
                }
                "dxfs" => {
                    for dxf in child.children_named(Some(SPREADSHEETML), "dxf") {
                        sheet.dxfs.push(parse_dxf_element(dxf));
                    }
                }
                "colors" => {
                    if let Some(ic) = child.child(Some(SPREADSHEETML), "indexedColors") {
                        let mut palette = Vec::new();
                        for rgb in ic.children_named(Some(SPREADSHEETML), "rgbColor") {
                            if let Some(hex) = rgb.attr("rgb") {
                                palette.push(hex.to_ascii_uppercase());
                            }
                        }
                        if !palette.is_empty() {
                            sheet.custom_indexed_colors = Some(palette);
                        }
                    }
                    // Preserve any other children of <colors> (like mruColors)
                    if child.child(Some(SPREADSHEETML), "mruColors").is_some() {
                        sheet.extra_elements.push(child.clone());
                    }
                }
                _ => {
                    sheet.extra_elements.push(child.clone());
                }
            }
        }

        // Ensure minimal required base entries exist for safe indexing.
        if sheet.fonts.is_empty() {
            sheet.fonts.push(XlsxFont::default());
        }
        if sheet.fills.is_empty() {
            sheet.fills.push(XlsxFill {
                fill_type: Some("pattern".to_owned()),
                pattern: Some("none".to_owned()),
                ..XlsxFill::default()
            });
        }
        if sheet.borders.is_empty() {
            sheet.borders.push(BorderRecord::default());
        }
        if sheet.cell_xfs.is_empty() {
            sheet.cell_xfs.push(CellXf::default());
        }
        Ok(sheet)
    }

    /// Serializes this stylesheet to an [`XmlDocument`] in `dialect`.
    pub fn to_xml_document(&self, dialect: Dialect) -> XmlDocument {
        let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
        let mut root = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "styleSheet"));
        root.ensure_ns_decl(None, s_ns);

        if !self.custom_num_fmts.is_empty() {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "numFmts"));
            el.set_attr(
                QName::local("count"),
                self.custom_num_fmts.len().to_string(),
            );
            for (&id, code) in &self.custom_num_fmts {
                let mut nf = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "numFmt"));
                nf.set_attr(QName::local("numFmtId"), id.to_string());
                nf.set_attr(QName::local("formatCode"), code);
                el.children.push(XmlNode::Element(nf));
            }
            root.children.push(XmlNode::Element(el));
        }

        // <fonts>
        {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "fonts"));
            el.set_attr(QName::local("count"), self.fonts.len().to_string());
            for font in &self.fonts {
                el.children
                    .push(XmlNode::Element(build_font_element(font, s_ns)));
            }
            root.children.push(XmlNode::Element(el));
        }

        // <fills>
        {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "fills"));
            el.set_attr(QName::local("count"), self.fills.len().to_string());
            for fill in &self.fills {
                el.children
                    .push(XmlNode::Element(build_fill_element(fill, s_ns)));
            }
            root.children.push(XmlNode::Element(el));
        }

        // <borders>
        {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "borders"));
            el.set_attr(QName::local("count"), self.borders.len().to_string());
            for border in &self.borders {
                el.children
                    .push(XmlNode::Element(build_border_element(border, s_ns)));
            }
            root.children.push(XmlNode::Element(el));
        }

        // <cellStyleXfs>
        if !self.cell_style_xfs.is_empty() {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "cellStyleXfs"));
            el.set_attr(QName::local("count"), self.cell_style_xfs.len().to_string());
            for xf in &self.cell_style_xfs {
                el.children
                    .push(XmlNode::Element(build_xf_element(xf, s_ns, false)));
            }
            root.children.push(XmlNode::Element(el));
        }

        // <cellXfs>
        {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "cellXfs"));
            el.set_attr(QName::local("count"), self.cell_xfs.len().to_string());
            for xf in &self.cell_xfs {
                el.children
                    .push(XmlNode::Element(build_xf_element(xf, s_ns, true)));
            }
            root.children.push(XmlNode::Element(el));
        }

        // <cellStyles>
        if !self.cell_styles.is_empty() {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "cellStyles"));
            el.set_attr(QName::local("count"), self.cell_styles.len().to_string());
            for cs in &self.cell_styles {
                let mut item = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "cellStyle"));
                item.set_attr(QName::local("name"), &cs.name);
                item.set_attr(QName::local("xfId"), cs.xf_id.to_string());
                if let Some(bid) = cs.builtin_id {
                    item.set_attr(QName::local("builtinId"), bid.to_string());
                }
                el.children.push(XmlNode::Element(item));
            }
            root.children.push(XmlNode::Element(el));
        }

        // <dxfs>
        if !self.dxfs.is_empty() {
            let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "dxfs"));
            el.set_attr(QName::local("count"), self.dxfs.len().to_string());
            for dxf in &self.dxfs {
                el.children
                    .push(XmlNode::Element(build_dxf_element(dxf, s_ns)));
            }
            root.children.push(XmlNode::Element(el));
        }

        // <colors> (custom indexedColors)
        if let Some(palette) = &self.custom_indexed_colors {
            let mut colors_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "colors"));
            let mut ic_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "indexedColors"));
            for hex in palette {
                let mut rgb = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "rgbColor"));
                rgb.set_attr(QName::local("rgb"), hex);
                ic_el.children.push(XmlNode::Element(rgb));
            }
            colors_el.children.push(XmlNode::Element(ic_el));
            // Merge mruColors if preserved in extra_elements
            for extra in &self.extra_elements {
                if extra.name.matches(Some(SPREADSHEETML), "colors")
                    && let Some(mru) = extra.child(Some(SPREADSHEETML), "mruColors")
                {
                    colors_el.children.push(XmlNode::Element(mru.clone()));
                }
            }
            root.children.push(XmlNode::Element(colors_el));
        }

        // Preserved extra elements (tableStyles, extLst, etc.)
        for extra in &self.extra_elements {
            if extra.name.matches(Some(SPREADSHEETML), "colors")
                && self.custom_indexed_colors.is_some()
            {
                continue;
            }
            root.children.push(XmlNode::Element(extra.clone()));
        }

        XmlDocument::new(root)
    }

    /// Returns `true` if any cell style uses Excel in-cell checkbox formatting.
    pub fn has_checkbox_styles(&self) -> bool {
        self.cell_xfs.iter().any(|xf| xf.checkbox)
    }
}

/// Validates and normalizes an Excel color token (`RRGGBB`, `AARRGGBB`, `#...`, `theme:N[:tint]`, `indexed:N`).
pub fn normalize_color_token(raw: &str) -> XlsxResult<String> {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("theme:") {
        let mut parts = rest.split(':');
        let idx_s = parts
            .next()
            .ok_or_else(|| XlsxError::value(format!("invalid theme color {raw:?}")))?;
        let idx: u32 = idx_s
            .parse()
            .map_err(|_| XlsxError::value(format!("invalid theme index in {raw:?}")))?;
        if let Some(tint_s) = parts.next() {
            let tint: f64 = tint_s
                .parse()
                .ok()
                .filter(|v: &f64| v.is_finite() && (-1.0..=1.0).contains(v))
                .ok_or_else(|| XlsxError::value(format!("invalid theme tint in {raw:?}")))?;
            if parts.next().is_some() {
                return Err(XlsxError::value(format!("invalid theme color {raw:?}")));
            }
            return Ok(format!("theme:{idx}:{tint}"));
        }
        return Ok(format!("theme:{idx}"));
    }
    if let Some(rest) = trimmed.strip_prefix("indexed:") {
        let idx: u32 = rest
            .parse()
            .map_err(|_| XlsxError::value(format!("invalid indexed color {raw:?}")))?;
        return Ok(format!("indexed:{idx}"));
    }
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if (hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        if hex.len() == 6 {
            return Ok(format!("FF{}", hex.to_ascii_uppercase()));
        }
        return Ok(hex.to_ascii_uppercase());
    }
    Err(XlsxError::value(format!(
        "invalid color {raw:?}; expected 6/8 hex digits, theme:N[:tint], or indexed:N"
    )))
}

fn validate_style_patch(style: &XlsxStyle) -> XlsxResult<()> {
    if let Some(rot) = style.rotation
        && !((-90..=90).contains(&rot) || rot == 255)
    {
        return Err(XlsxError::value(format!(
            "rotation {rot} must be in -90..=90 or 255"
        )));
    }
    if let Some(ro) = style.reading_order
        && ro > 2
    {
        return Err(XlsxError::value(format!(
            "readingOrder {ro} must be 0, 1, or 2"
        )));
    }
    Ok(())
}

fn patch_font(target: &mut XlsxFont, patch: &XlsxFont) -> XlsxResult<()> {
    if let Some(v) = &patch.name {
        target.name = Some(v.clone());
    }
    if let Some(v) = patch.size {
        if !v.is_finite() || v <= 0.0 {
            return Err(XlsxError::value(format!("invalid font size {v}")));
        }
        target.size = Some(v);
    }
    if let Some(v) = patch.bold {
        target.bold = Some(v);
    }
    if let Some(v) = patch.italic {
        target.italic = Some(v);
    }
    if let Some(v) = patch.underline {
        target.underline = Some(v);
        if !v {
            target.underline_style = None;
        }
    }
    if let Some(v) = &patch.underline_style {
        target.underline_style = Some(v.clone());
        target.underline = Some(v != "none");
    }
    if let Some(v) = &patch.color {
        target.color = Some(normalize_color_token(v)?);
    }
    if let Some(v) = patch.strike {
        target.strike = Some(v);
    }
    if let Some(v) = &patch.script {
        target.script = Some(v.clone());
    }
    if let Some(v) = &patch.scheme {
        target.scheme = Some(v.clone());
    }
    if let Some(v) = patch.family {
        target.family = Some(v);
    }
    if let Some(v) = patch.charset {
        target.charset = Some(v);
    }
    if let Some(v) = patch.outline {
        target.outline = Some(v);
    }
    if let Some(v) = patch.shadow {
        target.shadow = Some(v);
    }
    Ok(())
}

fn normalize_border(b: &XlsxBorder) -> XlsxResult<Option<XlsxBorder>> {
    if b.style.is_empty() || b.style == "none" {
        return Ok(None);
    }
    let color = match &b.color {
        Some(c) => Some(normalize_color_token(c)?),
        None => None,
    };
    Ok(Some(XlsxBorder {
        style: b.style.clone(),
        color,
    }))
}

fn normalize_fill(fill: &XlsxFill) -> XlsxResult<XlsxFill> {
    let mut out = fill.clone();
    if out.fill_type.is_none() {
        out.fill_type = Some(
            if out.gradient.is_some() || out.stops.is_some() {
                "gradient"
            } else {
                "pattern"
            }
            .to_owned(),
        );
    }
    if let Some(fg) = &out.foreground {
        out.foreground = Some(normalize_color_token(fg)?);
    }
    if let Some(bg) = &out.background {
        out.background = Some(normalize_color_token(bg)?);
    }
    if let Some(stops) = &mut out.stops {
        for s in stops.iter_mut() {
            if !s.position.is_finite() || !(0.0..=1.0).contains(&s.position) {
                return Err(XlsxError::value(format!(
                    "gradient stop position {} must be in [0, 1]",
                    s.position
                )));
            }
            s.color = normalize_color_token(&s.color)?;
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// XML parsing helpers for styles.xml (and shared string <rPr>)

/// Parses a `<font>` or `<rPr>` XML element into an [`XlsxFont`].
pub fn parse_font_element(el: &XmlElement) -> XlsxFont {
    let mut font = XlsxFont::default();
    for ch in el.child_elements() {
        match ch.name.local.as_str() {
            "name" | "rFont" => {
                font.name = ch.attr("val").map(str::to_owned);
            }
            "sz" => {
                font.size = ch.attr("val").and_then(|s| s.parse::<f64>().ok());
            }
            "b" => {
                font.bold = Some(parse_flag_attr(ch, true));
            }
            "i" => {
                font.italic = Some(parse_flag_attr(ch, true));
            }
            "strike" => {
                font.strike = Some(parse_flag_attr(ch, true));
            }
            "outline" => {
                font.outline = Some(parse_flag_attr(ch, true));
            }
            "shadow" => {
                font.shadow = Some(parse_flag_attr(ch, true));
            }
            "u" => {
                let val = ch.attr("val").unwrap_or("single");
                if val == "none" {
                    font.underline = Some(false);
                } else {
                    font.underline = Some(true);
                    font.underline_style = Some(val.to_owned());
                }
            }
            "vertAlign" => {
                font.script = ch.attr("val").map(str::to_owned);
            }
            "scheme" => {
                font.scheme = ch.attr("val").map(str::to_owned);
            }
            "family" => {
                font.family = ch.attr("val").and_then(|s| s.parse::<u32>().ok());
            }
            "charset" => {
                font.charset = ch.attr("val").and_then(|s| s.parse::<u32>().ok());
            }
            "color" => {
                font.color = parse_color_element(ch);
            }
            _ => {}
        }
    }
    font
}

/// Parses an OOXML color element (`rgb`, `theme`+`tint`, or `indexed`).
pub fn parse_color_element(el: &XmlElement) -> Option<String> {
    if let Some(rgb) = el.attr("rgb") {
        return Some(rgb.to_ascii_uppercase());
    }
    if let Some(theme) = el.attr("theme") {
        if let Some(tint) = el.attr("tint") {
            return Some(format!("theme:{theme}:{tint}"));
        }
        return Some(format!("theme:{theme}"));
    }
    if let Some(idx) = el.attr("indexed") {
        return Some(format!("indexed:{idx}"));
    }
    None
}

/// Builds an OOXML color element (`<color>`, `<fgColor>`, `<bgColor>`) from a normalized color token.
pub fn build_color_element(tag: &str, ns_uri: &str, token: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(ns_uri), None::<&str>, tag));
    if let Some(rest) = token.strip_prefix("theme:") {
        let mut parts = rest.split(':');
        if let Some(idx) = parts.next() {
            el.set_attr(QName::local("theme"), idx);
        }
        if let Some(tint) = parts.next() {
            el.set_attr(QName::local("tint"), tint);
        }
    } else if let Some(rest) = token.strip_prefix("indexed:") {
        el.set_attr(QName::local("indexed"), rest);
    } else {
        let hex = token.strip_prefix('#').unwrap_or(token);
        let argb = if hex.len() == 6 {
            format!("FF{}", hex.to_ascii_uppercase())
        } else {
            hex.to_ascii_uppercase()
        };
        el.set_attr(QName::local("rgb"), argb);
    }
    el
}

/// Builds a `<font>` (for `styles.xml`) or `<rPr>` (for rich text runs when `is_run == true`).
pub fn build_font_element_tagged(font: &XlsxFont, s_ns: &str, is_run: bool) -> XmlElement {
    build_font_element_inner(font, s_ns, is_run, false)
}

fn build_font_element_inner(
    font: &XlsxFont,
    s_ns: &str,
    is_run: bool,
    emit_false_flags: bool,
) -> XmlElement {
    let tag = if is_run { "rPr" } else { "font" };
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, tag));

    let push_bool_flag = |el: &mut XmlElement, flag: Option<bool>, name: &str| {
        if flag == Some(true) {
            el.children
                .push(XmlNode::Element(XmlElement::new(QName::new(
                    Some(s_ns),
                    None::<&str>,
                    name,
                ))));
        } else if emit_false_flags && flag == Some(false) {
            let mut child = XmlElement::new(QName::new(Some(s_ns), None::<&str>, name));
            child.set_attr(QName::local("val"), "0");
            el.children.push(XmlNode::Element(child));
        }
    };

    push_bool_flag(&mut el, font.bold, "b");
    push_bool_flag(&mut el, font.italic, "i");
    push_bool_flag(&mut el, font.strike, "strike");
    push_bool_flag(&mut el, font.outline, "outline");
    push_bool_flag(&mut el, font.shadow, "shadow");

    if let Some(us) = &font.underline_style {
        if us != "none" || emit_false_flags {
            let mut u = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "u"));
            if us != "single" {
                u.set_attr(QName::local("val"), us);
            }
            el.children.push(XmlNode::Element(u));
        }
    } else if font.underline == Some(true) {
        el.children
            .push(XmlNode::Element(XmlElement::new(QName::new(
                Some(s_ns),
                None::<&str>,
                "u",
            ))));
    } else if emit_false_flags && font.underline == Some(false) {
        let mut u = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "u"));
        u.set_attr(QName::local("val"), "none");
        el.children.push(XmlNode::Element(u));
    }
    if let Some(script) = &font.script {
        let mut va = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "vertAlign"));
        va.set_attr(QName::local("val"), script);
        el.children.push(XmlNode::Element(va));
    }
    if let Some(sz) = font.size {
        let mut s = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sz"));
        s.set_attr(QName::local("val"), sz.to_string());
        el.children.push(XmlNode::Element(s));
    }
    if let Some(color) = &font.color {
        el.children
            .push(XmlNode::Element(build_color_element("color", s_ns, color)));
    }
    if let Some(name) = &font.name {
        let name_tag = if is_run { "rFont" } else { "name" };
        let mut n = XmlElement::new(QName::new(Some(s_ns), None::<&str>, name_tag));
        n.set_attr(QName::local("val"), name);
        el.children.push(XmlNode::Element(n));
    }
    if let Some(family) = font.family {
        let mut fam = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "family"));
        fam.set_attr(QName::local("val"), family.to_string());
        el.children.push(XmlNode::Element(fam));
    }
    if let Some(charset) = font.charset {
        let mut cs = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "charset"));
        cs.set_attr(QName::local("val"), charset.to_string());
        el.children.push(XmlNode::Element(cs));
    }
    if let Some(scheme) = &font.scheme {
        let mut sc = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "scheme"));
        sc.set_attr(QName::local("val"), scheme);
        el.children.push(XmlNode::Element(sc));
    }
    el
}

fn build_font_element(font: &XlsxFont, s_ns: &str) -> XmlElement {
    build_font_element_tagged(font, s_ns, false)
}

fn parse_fill_element(el: &XmlElement) -> XlsxFill {
    if let Some(pf) = el.child(Some(SPREADSHEETML), "patternFill") {
        let mut fill = XlsxFill {
            fill_type: Some("pattern".to_owned()),
            pattern: pf.attr("patternType").map(str::to_owned),
            ..XlsxFill::default()
        };
        if let Some(fg) = pf.child(Some(SPREADSHEETML), "fgColor") {
            fill.foreground = parse_color_element(fg);
        }
        if let Some(bg) = pf.child(Some(SPREADSHEETML), "bgColor") {
            fill.background = parse_color_element(bg);
        }
        return fill;
    }
    if let Some(gf) = el.child(Some(SPREADSHEETML), "gradientFill") {
        let mut fill = XlsxFill {
            fill_type: Some("gradient".to_owned()),
            gradient: Some(gf.attr("type").unwrap_or("linear").to_owned()),
            degree: gf.attr("degree").and_then(|s| s.parse::<f64>().ok()),
            left: gf.attr("left").and_then(|s| s.parse::<f64>().ok()),
            top: gf.attr("top").and_then(|s| s.parse::<f64>().ok()),
            right: gf.attr("right").and_then(|s| s.parse::<f64>().ok()),
            bottom: gf.attr("bottom").and_then(|s| s.parse::<f64>().ok()),
            ..XlsxFill::default()
        };
        let mut stops = Vec::new();
        for st in gf.children_named(Some(SPREADSHEETML), "stop") {
            if let Some(pos) = st.attr("position").and_then(|s| s.parse::<f64>().ok())
                && let Some(c_el) = st.child(Some(SPREADSHEETML), "color")
                && let Some(color) = parse_color_element(c_el)
            {
                stops.push(XlsxStop {
                    position: pos,
                    color,
                });
            }
        }
        if !stops.is_empty() {
            fill.stops = Some(stops);
        }
        return fill;
    }
    XlsxFill::default()
}

fn build_fill_element(fill: &XlsxFill, s_ns: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "fill"));
    if fill.fill_type.as_deref() == Some("gradient") {
        let mut gf = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "gradientFill"));
        if let Some(g) = &fill.gradient
            && g != "linear"
        {
            gf.set_attr(QName::local("type"), g);
        }
        if let Some(deg) = fill.degree {
            gf.set_attr(QName::local("degree"), deg.to_string());
        }
        if let Some(v) = fill.left {
            gf.set_attr(QName::local("left"), v.to_string());
        }
        if let Some(v) = fill.right {
            gf.set_attr(QName::local("right"), v.to_string());
        }
        if let Some(v) = fill.top {
            gf.set_attr(QName::local("top"), v.to_string());
        }
        if let Some(v) = fill.bottom {
            gf.set_attr(QName::local("bottom"), v.to_string());
        }
        if let Some(stops) = &fill.stops {
            for s in stops {
                let mut st = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "stop"));
                st.set_attr(QName::local("position"), s.position.to_string());
                st.children.push(XmlNode::Element(build_color_element(
                    "color", s_ns, &s.color,
                )));
                gf.children.push(XmlNode::Element(st));
            }
        }
        el.children.push(XmlNode::Element(gf));
    } else {
        let mut pf = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "patternFill"));
        pf.set_attr(
            QName::local("patternType"),
            fill.pattern.as_deref().unwrap_or("none"),
        );
        if let Some(fg) = &fill.foreground {
            pf.children
                .push(XmlNode::Element(build_color_element("fgColor", s_ns, fg)));
        }
        if let Some(bg) = &fill.background {
            pf.children
                .push(XmlNode::Element(build_color_element("bgColor", s_ns, bg)));
        }
        el.children.push(XmlNode::Element(pf));
    }
    el
}

fn parse_border_element(el: &XmlElement) -> BorderRecord {
    let parse_side = |name: &str| -> Option<XlsxBorder> {
        let side = el.child(Some(SPREADSHEETML), name)?;
        let style = side.attr("style")?.to_owned();
        if style == "none" {
            return None;
        }
        let color = side
            .child(Some(SPREADSHEETML), "color")
            .and_then(parse_color_element);
        Some(XlsxBorder { style, color })
    };
    BorderRecord {
        borders: XlsxBorders {
            left: parse_side("left"),
            right: parse_side("right"),
            top: parse_side("top"),
            bottom: parse_side("bottom"),
            diagonal: parse_side("diagonal"),
        },
        diagonal_up: parse_opt_bool(el.attr("diagonalUp")).unwrap_or(false),
        diagonal_down: parse_opt_bool(el.attr("diagonalDown")).unwrap_or(false),
    }
}

fn build_border_element(rec: &BorderRecord, s_ns: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "border"));
    if rec.diagonal_up {
        el.set_attr(QName::local("diagonalUp"), "1");
    }
    if rec.diagonal_down {
        el.set_attr(QName::local("diagonalDown"), "1");
    }
    let build_side = |name: &str, b: Option<&XlsxBorder>| -> XmlElement {
        let mut side = XmlElement::new(QName::new(Some(s_ns), None::<&str>, name));
        if let Some(border) = b {
            side.set_attr(QName::local("style"), &border.style);
            if let Some(c) = &border.color {
                side.children
                    .push(XmlNode::Element(build_color_element("color", s_ns, c)));
            }
        }
        side
    };
    el.children.push(XmlNode::Element(build_side(
        "left",
        rec.borders.left.as_ref(),
    )));
    el.children.push(XmlNode::Element(build_side(
        "right",
        rec.borders.right.as_ref(),
    )));
    el.children.push(XmlNode::Element(build_side(
        "top",
        rec.borders.top.as_ref(),
    )));
    el.children.push(XmlNode::Element(build_side(
        "bottom",
        rec.borders.bottom.as_ref(),
    )));
    el.children.push(XmlNode::Element(build_side(
        "diagonal",
        rec.borders.diagonal.as_ref(),
    )));
    el
}

fn parse_xf_element(el: &XmlElement) -> CellXf {
    let mut xf = CellXf {
        num_fmt_id: el
            .attr("numFmtId")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        font_id: el
            .attr("fontId")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        fill_id: el
            .attr("fillId")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        border_id: el
            .attr("borderId")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        xf_id: el.attr("xfId").and_then(|s| s.parse::<u32>().ok()),
        apply_number_format: parse_opt_bool(el.attr("applyNumberFormat")),
        apply_font: parse_opt_bool(el.attr("applyFont")),
        apply_fill: parse_opt_bool(el.attr("applyFill")),
        apply_border: parse_opt_bool(el.attr("applyBorder")),
        apply_alignment: parse_opt_bool(el.attr("applyAlignment")),
        apply_protection: parse_opt_bool(el.attr("applyProtection")),
        quote_prefix: parse_opt_bool(el.attr("quotePrefix")).unwrap_or(false),
        ..CellXf::default()
    };

    if let Some(al) = el.child(Some(SPREADSHEETML), "alignment") {
        xf.horizontal = al.attr("horizontal").map(str::to_owned);
        xf.vertical = al.attr("vertical").map(str::to_owned);
        xf.wrap = parse_opt_bool(al.attr("wrapText"));
        xf.shrink_to_fit = parse_opt_bool(al.attr("shrinkToFit"));
        xf.indent = al.attr("indent").and_then(|s| s.parse::<u32>().ok());
        xf.reading_order = al.attr("readingOrder").and_then(|s| s.parse::<u32>().ok());
        xf.rotation = al
            .attr("textRotation")
            .and_then(|s| s.parse::<u32>().ok())
            .map(ooxml_to_signed_rotation);
    }

    if let Some(pr) = el.child(Some(SPREADSHEETML), "protection") {
        xf.locked = parse_opt_bool(pr.attr("locked"));
        xf.hidden = parse_opt_bool(pr.attr("hidden"));
    }

    // Preserve extension lists (including checkbox featurePropertyBag extensions)
    for ch in el.child_elements() {
        if ch.name.local == "extLst" {
            let xml_str = ch.to_self_contained_xml(&[]).unwrap_or_default();
            if xml_str.contains("Checkbox") || xml_str.contains("xfComplement") {
                xf.checkbox = true;
            }
            xf.raw_ext.push(XmlNode::Element(ch.clone()));
        }
    }

    xf
}

fn build_xf_element(xf: &CellXf, s_ns: &str, include_xf_id: bool) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "xf"));
    el.set_attr(QName::local("numFmtId"), xf.num_fmt_id.to_string());
    el.set_attr(QName::local("fontId"), xf.font_id.to_string());
    el.set_attr(QName::local("fillId"), xf.fill_id.to_string());
    el.set_attr(QName::local("borderId"), xf.border_id.to_string());
    if include_xf_id {
        el.set_attr(QName::local("xfId"), xf.xf_id.unwrap_or(0).to_string());
    }
    if xf.quote_prefix {
        el.set_attr(QName::local("quotePrefix"), "1");
    }
    if let Some(v) = xf.apply_number_format {
        el.set_attr(QName::local("applyNumberFormat"), if v { "1" } else { "0" });
    }
    if let Some(v) = xf.apply_font {
        el.set_attr(QName::local("applyFont"), if v { "1" } else { "0" });
    }
    if let Some(v) = xf.apply_fill {
        el.set_attr(QName::local("applyFill"), if v { "1" } else { "0" });
    }
    if let Some(v) = xf.apply_border {
        el.set_attr(QName::local("applyBorder"), if v { "1" } else { "0" });
    }
    if let Some(v) = xf.apply_alignment {
        el.set_attr(QName::local("applyAlignment"), if v { "1" } else { "0" });
    }
    if let Some(v) = xf.apply_protection {
        el.set_attr(QName::local("applyProtection"), if v { "1" } else { "0" });
    }

    if xf.horizontal.is_some()
        || xf.vertical.is_some()
        || xf.wrap.is_some()
        || xf.shrink_to_fit.is_some()
        || xf.rotation.is_some()
        || xf.indent.is_some()
        || xf.reading_order.is_some()
    {
        let mut al = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "alignment"));
        if let Some(h) = &xf.horizontal {
            al.set_attr(QName::local("horizontal"), h);
        }
        if let Some(v) = &xf.vertical {
            al.set_attr(QName::local("vertical"), v);
        }
        if let Some(rot) = xf.rotation {
            al.set_attr(
                QName::local("textRotation"),
                signed_to_ooxml_rotation(rot).to_string(),
            );
        }
        if let Some(w) = xf.wrap {
            al.set_attr(QName::local("wrapText"), if w { "1" } else { "0" });
        }
        if let Some(ind) = xf.indent {
            al.set_attr(QName::local("indent"), ind.to_string());
        }
        if let Some(stf) = xf.shrink_to_fit {
            al.set_attr(QName::local("shrinkToFit"), if stf { "1" } else { "0" });
        }
        if let Some(ro) = xf.reading_order {
            al.set_attr(QName::local("readingOrder"), ro.to_string());
        }
        el.children.push(XmlNode::Element(al));
    }

    if xf.locked.is_some() || xf.hidden.is_some() {
        let mut pr = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "protection"));
        if let Some(l) = xf.locked {
            pr.set_attr(QName::local("locked"), if l { "1" } else { "0" });
        }
        if let Some(h) = xf.hidden {
            pr.set_attr(QName::local("hidden"), if h { "1" } else { "0" });
        }
        el.children.push(XmlNode::Element(pr));
    }

    let mut reconciled_ext = xf.raw_ext.clone();
    reconcile_checkbox_raw_ext(&mut reconciled_ext, xf.checkbox, s_ns);
    if !reconciled_ext.is_empty() {
        el.children.extend(reconciled_ext);
    }

    el
}

fn is_checkbox_ext(ext: &XmlElement) -> bool {
    if ext
        .attr("uri")
        .is_some_and(|u| u.eq_ignore_ascii_case("{C7286773-470A-42A8-94C5-96B5CB345126}"))
    {
        return true;
    }
    let xml_str = ext.to_self_contained_xml(&[]).unwrap_or_default();
    xml_str.contains("Checkbox") || xml_str.contains("xfComplement")
}

fn build_checkbox_ext_element() -> Option<XmlElement> {
    let ext_xml = r#"<ext xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" uri="{C7286773-470A-42A8-94C5-96B5CB345126}" xmlns:xfpb="http://schemas.microsoft.com/office/spreadsheetml/2022/featurepropertybag"><xfpb:xfComplement i="0"/></ext>"#;
    XmlElement::parse_fragment(ext_xml, &[], 32).ok()
}

fn reconcile_checkbox_raw_ext(raw_ext: &mut Vec<XmlNode>, checkbox: bool, s_ns: &str) {
    if !checkbox {
        for node in raw_ext.iter_mut() {
            if let XmlNode::Element(ext_lst) = node
                && ext_lst.name.local == "extLst"
            {
                ext_lst.children.retain(|ch| {
                    !matches!(ch, XmlNode::Element(ext) if ext.name.local == "ext" && is_checkbox_ext(ext))
                });
            }
        }
        raw_ext.retain(|node| {
            !matches!(
                node,
                XmlNode::Element(ext_lst)
                    if ext_lst.name.local == "extLst" && ext_lst.child_elements().next().is_none()
            )
        });
        return;
    }

    let has_checkbox_ext = raw_ext.iter().any(|node| {
        matches!(
            node,
            XmlNode::Element(ext_lst)
                if ext_lst.name.local == "extLst"
                    && ext_lst
                        .child_elements()
                        .any(|ext| ext.name.local == "ext" && is_checkbox_ext(ext))
        )
    });
    if has_checkbox_ext {
        return;
    }

    let Some(cb_ext) = build_checkbox_ext_element() else {
        return;
    };
    if let Some(XmlNode::Element(ext_lst)) = raw_ext
        .iter_mut()
        .find(|node| matches!(node, XmlNode::Element(e) if e.name.local == "extLst"))
    {
        ext_lst.children.push(XmlNode::Element(cb_ext));
    } else {
        let mut ext_lst = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "extLst"));
        ext_lst.children.push(XmlNode::Element(cb_ext));
        raw_ext.push(XmlNode::Element(ext_lst));
    }
}

fn parse_dxf_element(el: &XmlElement) -> XlsxStyle {
    let mut style = XlsxStyle::default();
    if let Some(f) = el.child(Some(SPREADSHEETML), "font") {
        style.font = Some(parse_font_element(f));
    }
    if let Some(nf) = el.child(Some(SPREADSHEETML), "numFmt") {
        style.number_format = nf.attr("formatCode").map(str::to_owned);
        style.number_format_id = nf.attr("numFmtId").and_then(|s| s.parse::<u32>().ok());
    }
    if let Some(fl) = el.child(Some(SPREADSHEETML), "fill") {
        let fill = parse_fill_element(fl);
        if fill.pattern.as_deref() == Some("solid") && fill.background.is_none() {
            style.fill = fill.foreground.or(fill.background);
        } else if fill.fill_type.is_some() {
            style.fill_pattern = Some(fill);
        }
    }
    if let Some(b) = el.child(Some(SPREADSHEETML), "border") {
        let rec = parse_border_element(b);
        style.borders = Some(rec.borders);
        if rec.diagonal_up {
            style.diagonal_up = Some(true);
        }
        if rec.diagonal_down {
            style.diagonal_down = Some(true);
        }
    }
    if let Some(al) = el.child(Some(SPREADSHEETML), "alignment") {
        style.horizontal = al.attr("horizontal").map(str::to_owned);
        style.vertical = al.attr("vertical").map(str::to_owned);
        style.wrap = parse_opt_bool(al.attr("wrapText"));
        style.shrink_to_fit = parse_opt_bool(al.attr("shrinkToFit"));
        style.indent = al.attr("indent").and_then(|s| s.parse::<u32>().ok());
        style.reading_order = al.attr("readingOrder").and_then(|s| s.parse::<u32>().ok());
        style.rotation = al
            .attr("textRotation")
            .and_then(|s| s.parse::<u32>().ok())
            .map(ooxml_to_signed_rotation);
    }
    if let Some(pr) = el.child(Some(SPREADSHEETML), "protection") {
        style.locked = parse_opt_bool(pr.attr("locked"));
        style.hidden = parse_opt_bool(pr.attr("hidden"));
    }
    style
}

fn build_dxf_element(style: &XlsxStyle, s_ns: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "dxf"));
    if let Some(font) = &style.font {
        el.children.push(XmlNode::Element(build_font_element_inner(
            font, s_ns, false, true,
        )));
    }
    if let Some(code) = style.number_format.as_deref().or_else(|| {
        style
            .number_format_id
            .and_then(crate::xlsx::numfmt::builtin_number_format)
    }) {
        let mut nf = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "numFmt"));
        nf.set_attr(
            QName::local("numFmtId"),
            style.number_format_id.unwrap_or(164).to_string(),
        );
        nf.set_attr(QName::local("formatCode"), code);
        el.children.push(XmlNode::Element(nf));
    }
    if let Some(fp) = &style.fill_pattern {
        el.children
            .push(XmlNode::Element(build_fill_element(fp, s_ns)));
    } else if let Some(solid) = &style.fill {
        let fill = XlsxFill {
            fill_type: Some("pattern".to_owned()),
            pattern: Some("solid".to_owned()),
            foreground: Some(solid.clone()),
            ..XlsxFill::default()
        };
        el.children
            .push(XmlNode::Element(build_fill_element(&fill, s_ns)));
    }
    if style.horizontal.is_some()
        || style.vertical.is_some()
        || style.wrap.is_some()
        || style.shrink_to_fit.is_some()
        || style.rotation.is_some()
        || style.indent.is_some()
        || style.reading_order.is_some()
    {
        let mut al = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "alignment"));
        if let Some(h) = &style.horizontal {
            al.set_attr(QName::local("horizontal"), h);
        }
        if let Some(v) = &style.vertical {
            al.set_attr(QName::local("vertical"), v);
        }
        if let Some(rot) = style.rotation {
            al.set_attr(
                QName::local("textRotation"),
                signed_to_ooxml_rotation(rot).to_string(),
            );
        }
        if let Some(w) = style.wrap {
            al.set_attr(QName::local("wrapText"), if w { "1" } else { "0" });
        }
        if let Some(ind) = style.indent {
            al.set_attr(QName::local("indent"), ind.to_string());
        }
        if let Some(stf) = style.shrink_to_fit {
            al.set_attr(QName::local("shrinkToFit"), if stf { "1" } else { "0" });
        }
        if let Some(ro) = style.reading_order {
            al.set_attr(QName::local("readingOrder"), ro.to_string());
        }
        el.children.push(XmlNode::Element(al));
    }
    if let Some(borders) = &style.borders {
        let rec = BorderRecord {
            borders: borders.clone(),
            diagonal_up: style.diagonal_up.unwrap_or(false),
            diagonal_down: style.diagonal_down.unwrap_or(false),
        };
        el.children
            .push(XmlNode::Element(build_border_element(&rec, s_ns)));
    }
    if style.locked.is_some() || style.hidden.is_some() {
        let mut pr = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "protection"));
        if let Some(l) = style.locked {
            pr.set_attr(QName::local("locked"), if l { "1" } else { "0" });
        }
        if let Some(h) = style.hidden {
            pr.set_attr(QName::local("hidden"), if h { "1" } else { "0" });
        }
        el.children.push(XmlNode::Element(pr));
    }
    el
}

fn ooxml_to_signed_rotation(v: u32) -> i32 {
    if v == 255 {
        255
    } else if v > 90 && v <= 180 {
        -(v as i32 - 90)
    } else {
        v as i32
    }
}

fn signed_to_ooxml_rotation(v: i32) -> u32 {
    if v == 255 {
        255
    } else if v < 0 {
        (90 - v) as u32
    } else {
        v as u32
    }
}

fn parse_flag_attr(el: &XmlElement, default_if_absent: bool) -> bool {
    match el.attr("val") {
        None => default_if_absent,
        Some("1" | "true" | "TRUE") => true,
        Some("0" | "false" | "FALSE") => false,
        _ => default_if_absent,
    }
}

fn parse_opt_bool(s: Option<&str>) -> Option<bool> {
    match s? {
        "1" | "true" | "TRUE" => Some(true),
        "0" | "false" | "FALSE" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dxf_roundtrips_alignment_and_protection() {
        let style = XlsxStyle {
            horizontal: Some("center".to_owned()),
            vertical: Some("top".to_owned()),
            wrap: Some(true),
            shrink_to_fit: Some(false),
            rotation: Some(-45),
            indent: Some(2),
            reading_order: Some(1),
            locked: Some(false),
            hidden: Some(true),
            ..XlsxStyle::default()
        };
        let dxf = build_dxf_element(&style, SPREADSHEETML);
        let parsed = parse_dxf_element(&dxf);
        assert_eq!(parsed.horizontal.as_deref(), Some("center"));
        assert_eq!(parsed.vertical.as_deref(), Some("top"));
        assert_eq!(parsed.wrap, Some(true));
        assert_eq!(parsed.shrink_to_fit, Some(false));
        assert_eq!(parsed.rotation, Some(-45));
        assert_eq!(parsed.indent, Some(2));
        assert_eq!(parsed.reading_order, Some(1));
        assert_eq!(parsed.locked, Some(false));
        assert_eq!(parsed.hidden, Some(true));
    }

    #[test]
    fn checkbox_patch_reconciles_preserved_extensions() {
        let xf_xml = r#"<xf xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"><extLst><ext uri="{11111111-1111-1111-1111-111111111111}"><custom/></ext><ext uri="{C7286773-470A-42A8-94C5-96B5CB345126}" xmlns:xfpb="http://schemas.microsoft.com/office/spreadsheetml/2022/featurepropertybag"><xfpb:xfComplement i="0"/></ext></extLst></xf>"#;
        let parsed = parse_xf_element(&XmlElement::parse_fragment(xf_xml, &[], 32).unwrap());
        assert!(parsed.checkbox);

        let mut sheet = StyleSheet::new_default();
        let idx = sheet.intern_cell_xf(parsed);

        // Disable checkbox: checkbox ext is removed while unrelated ext stays.
        let disabled_idx = sheet
            .patch_xf(
                Some(idx),
                &XlsxStyle {
                    checkbox: Some(false),
                    ..XlsxStyle::default()
                },
            )
            .unwrap();
        let disabled_el =
            build_xf_element(&sheet.cell_xfs[disabled_idx as usize], SPREADSHEETML, true);
        let disabled_xml = disabled_el.to_self_contained_xml(&[]).unwrap();
        assert!(disabled_xml.contains("{11111111-1111-1111-1111-111111111111}"));
        assert!(!disabled_xml.contains("xfComplement"));
        let reparsed_disabled = parse_xf_element(&disabled_el);
        assert!(!reparsed_disabled.checkbox);

        // Re-enable checkbox on a style with an unrelated ext: both are present.
        let reenabled_idx = sheet
            .patch_xf(
                Some(disabled_idx),
                &XlsxStyle {
                    checkbox: Some(true),
                    ..XlsxStyle::default()
                },
            )
            .unwrap();
        let reenabled_el =
            build_xf_element(&sheet.cell_xfs[reenabled_idx as usize], SPREADSHEETML, true);
        let reenabled_xml = reenabled_el.to_self_contained_xml(&[]).unwrap();
        assert!(reenabled_xml.contains("{11111111-1111-1111-1111-111111111111}"));
        assert!(reenabled_xml.contains("xfComplement"));
        let reparsed_reenabled = parse_xf_element(&reenabled_el);
        assert!(reparsed_reenabled.checkbox);
    }

    #[test]
    fn dxf_serializes_explicit_false_font_flags() {
        let style = XlsxStyle {
            font: Some(XlsxFont {
                bold: Some(false),
                italic: Some(false),
                strike: Some(false),
                outline: Some(false),
                shadow: Some(false),
                underline: Some(false),
                ..XlsxFont::default()
            }),
            ..XlsxStyle::default()
        };
        let dxf = build_dxf_element(&style, SPREADSHEETML);
        let xml = dxf.to_self_contained_xml(&[]).unwrap();
        assert!(xml.contains(r#"<b val="0""#));
        assert!(xml.contains(r#"<i val="0""#));
        assert!(xml.contains(r#"<strike val="0""#));
        assert!(xml.contains(r#"<outline val="0""#));
        assert!(xml.contains(r#"<shadow val="0""#));
        assert!(xml.contains(r#"<u val="none""#));

        let parsed = parse_dxf_element(&dxf);
        let font = parsed.font.expect("parsed dxf font");
        assert_eq!(font.bold, Some(false));
        assert_eq!(font.italic, Some(false));
        assert_eq!(font.strike, Some(false));
        assert_eq!(font.outline, Some(false));
        assert_eq!(font.shadow, Some(false));
        assert_eq!(font.underline, Some(false));
    }

    #[test]
    fn dxf_serializes_builtin_number_format_id() {
        let mut sheet = StyleSheet::new_default();
        let idx = sheet
            .intern_dxf(XlsxStyle {
                number_format_id: Some(10),
                ..XlsxStyle::default()
            })
            .unwrap();
        let dxf = build_dxf_element(&sheet.dxfs[idx as usize], SPREADSHEETML);
        let xml = dxf.to_self_contained_xml(&[]).unwrap();
        assert!(xml.contains(r#"numFmtId="10""#));
        assert!(xml.contains(r#"formatCode="0.00%""#));

        // Direct build_dxf_element with only number_format_id also resolves built-in format.
        let direct = build_dxf_element(
            &XlsxStyle {
                number_format_id: Some(10),
                ..XlsxStyle::default()
            },
            SPREADSHEETML,
        );
        let parsed = parse_dxf_element(&direct);
        assert_eq!(parsed.number_format_id, Some(10));
        assert_eq!(parsed.number_format.as_deref(), Some("0.00%"));
    }
}
