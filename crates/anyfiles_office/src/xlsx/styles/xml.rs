use std::collections::BTreeMap;

use super::elements::{
    build_border_element, build_dxf_element, build_fill_element, build_font_element,
    build_xf_element, parse_border_element, parse_dxf_element, parse_fill_element,
    parse_font_element, parse_xf_element,
};
use super::{BorderRecord, CellXf, NamedCellStyle, StyleSheet};
use crate::ooxml::ns::{self, Dialect, SPREADSHEETML};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::error::{XlsxError, XlsxResult};
use crate::xlsx::types::{XlsxFill, XlsxFont};

impl StyleSheet {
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
}
