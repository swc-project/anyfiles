//! SpreadsheetML styles (`xl/styles.xml`): fonts, fills, borders, number formats,
//! cellXfs, cellStyleXfs, named styles, dxfs, indexed color palette, and Office 2023 theme.

mod elements;
mod normalize;
#[cfg(test)]
mod tests;
mod xml;

use std::collections::BTreeMap;

use elements::reconcile_checkbox_raw_ext;
use normalize::{normalize_border, normalize_fill, patch_font, validate_style_patch};

use crate::ooxml::ns::SPREADSHEETML;
use crate::ooxml::xml::{XmlElement, XmlNode};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::numfmt::builtin_number_format;
use crate::xlsx::types::{XlsxBorders, XlsxFill, XlsxFont, XlsxStyle};

pub use elements::{
    build_color_element, build_font_element_tagged, parse_color_element, parse_font_element,
};
pub use normalize::normalize_color_token;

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
        // Reject a dangling style reference before any change.
        for (name, st) in styles {
            validate_style_patch(st)?;
            if let Some(existing) = self.cell_styles.iter().find(|cs| cs.name == *name)
                && existing.xf_id as usize >= self.cell_style_xfs.len()
            {
                return Err(XlsxError::invalid(
                    None,
                    format!(
                        "named style {name:?} refers to missing style record {}",
                        existing.xf_id
                    ),
                ));
            }
        }
        for (name, st) in styles {
            let xf_idx = self.patch_xf(Some(0), st)?;
            let mut master = self.cell_xfs[xf_idx as usize].clone();
            master.xf_id = None;
            if let Some(existing) = self.cell_styles.iter().find(|cs| cs.name == *name) {
                let id = existing.xf_id as usize;
                self.cell_style_xfs[id] = master;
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

    /// Returns `true` if any cell style uses Excel in-cell checkbox formatting.
    pub fn has_checkbox_styles(&self) -> bool {
        self.cell_xfs.iter().any(|xf| xf.checkbox)
    }
}
