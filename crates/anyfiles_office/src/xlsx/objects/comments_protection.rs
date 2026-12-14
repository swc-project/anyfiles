use sha2::{Digest, Sha512};

use crate::ooxml::ns::{self, Dialect, SPREADSHEETML};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::address::{CellCoord, CellRange};
use crate::xlsx::error::XlsxResult;
use crate::xlsx::objects::{EMU_PER_PIXEL, marker_to_emu};
use crate::xlsx::types::{XlsxNote, XlsxNoteBox, XlsxNoteEntry, XlsxProtection, XlsxRun};

// ---------------------------------------------------------------------------
// Legacy Notes / Comments (`xl/commentsN.xml` + VML)

/// Parses `xl/commentsN.xml` into a list of `(CellCoord, XlsxNote)`.
pub fn parse_comments_xml(doc: &XmlDocument) -> XlsxResult<Vec<(CellCoord, XlsxNote)>> {
    let root = &doc.root;
    let mut authors = Vec::new();
    if let Some(auths) = root.child(Some(SPREADSHEETML), "authors") {
        for a in auths.children_named(Some(SPREADSHEETML), "author") {
            authors.push(crate::ooxml::xml::chars::unescape_excel_xstring(
                &a.text_content(),
            ));
        }
    }
    let mut by_cell: Vec<(CellCoord, XlsxNote)> = Vec::new();
    if let Some(list) = root.child(Some(SPREADSHEETML), "commentList") {
        for cm in list.children_named(Some(SPREADSHEETML), "comment") {
            let Some(ref_s) = cm.attr("ref") else {
                continue;
            };
            let Ok(coord) = CellCoord::parse_a1(ref_s) else {
                continue;
            };
            let author_id = cm
                .attr("authorId")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let author = authors.get(author_id).cloned().unwrap_or_default();
            let mut text = String::new();
            let mut runs = Vec::new();
            if let Some(txt_el) = cm.child(Some(SPREADSHEETML), "text") {
                let mut is_rich = false;
                for ch in txt_el.child_elements() {
                    if ch.name.matches(Some(SPREADSHEETML), "r") {
                        is_rich = true;
                        let font = ch
                            .child(Some(SPREADSHEETML), "rPr")
                            .map(crate::xlsx::styles::parse_font_element);
                        let t = ch
                            .child(Some(SPREADSHEETML), "t")
                            .map(|el| {
                                crate::ooxml::xml::chars::unescape_excel_xstring(&el.text_content())
                            })
                            .unwrap_or_default();
                        text.push_str(&t);
                        runs.push(XlsxRun { text: t, font });
                    } else if ch.name.matches(Some(SPREADSHEETML), "t") {
                        text.push_str(&crate::ooxml::xml::chars::unescape_excel_xstring(
                            &ch.text_content(),
                        ));
                    }
                }
                if !is_rich {
                    runs.clear();
                }
            }
            let runs_opt = if runs.is_empty() { None } else { Some(runs) };

            if let Some((_, existing)) = by_cell.iter_mut().find(|(c, _)| *c == coord) {
                let entries = existing.entries.get_or_insert_with(|| {
                    vec![XlsxNoteEntry {
                        author: existing.author.clone(),
                        text: existing.text.clone(),
                        runs: existing.runs.clone(),
                    }]
                });
                entries.push(XlsxNoteEntry {
                    author,
                    text,
                    runs: runs_opt,
                });
            } else {
                by_cell.push((
                    coord,
                    XlsxNote {
                        author,
                        text,
                        runs: runs_opt,
                        visible: None,
                        box_geom: None,
                        entries: None,
                    },
                ));
            }
        }
    }
    Ok(by_cell)
}

/// Builds `xl/commentsN.xml` from `(CellCoord, &XlsxNote)` pairs.
pub fn build_comments_xml(notes: &[(CellCoord, &XlsxNote)], dialect: Dialect) -> XmlDocument {
    let s_ns = ns::uri_for_dialect(SPREADSHEETML, dialect);
    let mut root = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "comments"));
    root.ensure_ns_decl(None, s_ns);

    let mut authors: Vec<String> = Vec::new();
    let mut intern_author = |name: &str| -> usize {
        if let Some(pos) = authors.iter().position(|a| a == name) {
            pos
        } else {
            authors.push(name.to_owned());
            authors.len() - 1
        }
    };

    let mut comment_els = Vec::new();
    for &(coord, note) in notes {
        let emit_one = |text: &str, runs: Option<&[XlsxRun]>, aid: usize| -> XmlElement {
            let mut cm = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "comment"));
            cm.set_attr(QName::local("ref"), coord.to_a1());
            cm.set_attr(QName::local("authorId"), aid.to_string());
            let mut txt = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "text"));
            if let Some(rs) = runs {
                for run in rs {
                    let mut r = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "r"));
                    if let Some(f) = &run.font {
                        r.children.push(XmlNode::Element(
                            crate::xlsx::styles::build_font_element_tagged(f, s_ns, true),
                        ));
                    }
                    let mut t = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "t"));
                    t.set_attr(QName::new(Some(ns::XML), Some("xml"), "space"), "preserve");
                    t.set_text(crate::ooxml::xml::chars::escape_excel_xstring(&run.text));
                    r.children.push(XmlNode::Element(t));
                    txt.children.push(XmlNode::Element(r));
                }
            } else {
                let mut t = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "t"));
                t.set_attr(QName::new(Some(ns::XML), Some("xml"), "space"), "preserve");
                t.set_text(crate::ooxml::xml::chars::escape_excel_xstring(text));
                txt.children.push(XmlNode::Element(t));
            }
            cm.children.push(XmlNode::Element(txt));
            cm
        };

        if let Some(entries) = &note.entries
            && !entries.is_empty()
        {
            for entry in entries {
                let aid = intern_author(&entry.author);
                let txt = if let Some(rs) = &entry.runs {
                    rs.iter().map(|r| r.text.as_str()).collect::<String>()
                } else {
                    entry.text.clone()
                };
                comment_els.push(emit_one(&txt, entry.runs.as_deref(), aid));
            }
        } else {
            let aid = intern_author(&note.author);
            let txt = if let Some(rs) = &note.runs {
                rs.iter().map(|r| r.text.as_str()).collect::<String>()
            } else {
                note.text.clone()
            };
            comment_els.push(emit_one(&txt, note.runs.as_deref(), aid));
        }
    }

    let mut auths_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "authors"));
    for a in &authors {
        let mut a_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "author"));
        a_el.set_text(crate::ooxml::xml::chars::escape_excel_xstring(a));
        auths_el.children.push(XmlNode::Element(a_el));
    }
    root.children.push(XmlNode::Element(auths_el));

    let mut list_el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "commentList"));
    for cm in comment_els {
        list_el.children.push(XmlNode::Element(cm));
    }
    root.children.push(XmlNode::Element(list_el));

    XmlDocument::new(root)
}

/// Reads the note boxes of a legacy VML drawing and applies their visibility and size to the
/// parsed notes of the same worksheet.
///
/// A shape with `ObjectType="Note"` belongs to the note at its `x:Row` and `x:Column`. A shown
/// note gets `visible = Some(true)`. A width or height in the shape style is stored in 96-DPI
/// pixels, as the note box API uses them. A size that equals the default of the VML writer, and
/// a note without a shape, stay as parsed.
pub fn apply_comments_vml(doc: &XmlDocument, notes: &mut [(CellCoord, XlsxNote)]) {
    fn shapes<'a>(el: &'a XmlElement, out: &mut Vec<&'a XmlElement>) {
        for ch in el.child_elements() {
            if ch.name.matches_local("shape") {
                out.push(ch);
            } else {
                shapes(ch, out);
            }
        }
    }
    let mut found = Vec::new();
    shapes(&doc.root, &mut found);
    for shape in found {
        let Some(data) = shape
            .child_elements()
            .find(|c| c.name.matches_local("ClientData") && c.attr("ObjectType") == Some("Note"))
        else {
            continue;
        };
        let index = |name: &str| {
            data.child_elements()
                .find(|c| c.name.matches_local(name))
                .and_then(|c| c.text_content().trim().parse::<u32>().ok())
        };
        let (Some(row0), Some(col0)) = (index("Row"), index("Column")) else {
            continue;
        };
        let Ok(coord) = CellCoord::new(row0.saturating_add(1), col0.saturating_add(1)) else {
            continue;
        };
        let Some((_, note)) = notes.iter_mut().find(|(c, _)| *c == coord) else {
            continue;
        };
        let style = shape.attr("style").unwrap_or_default();
        let shown = data.child_elements().any(|c| {
            c.name.matches_local("Visible")
                && !matches!(
                    c.text_content().trim().to_ascii_lowercase().as_str(),
                    "false" | "f" | "0"
                )
        }) || style_property(style, "visibility") == Some("visible");
        if shown {
            note.visible = Some(true);
        }
        let width = style_property(style, "width").and_then(vml_length_pt);
        let height = style_property(style, "height").and_then(vml_length_pt);
        let is_default =
            |v: Option<f64>, default: f64| v.is_none_or(|v| (v - default).abs() < 1e-6);
        if is_default(width, DEFAULT_NOTE_WIDTH_PT) && is_default(height, DEFAULT_NOTE_HEIGHT_PT) {
            continue;
        }
        let geom = note.box_geom.get_or_insert_with(XlsxNoteBox::default);
        geom.width = width.map(pt_to_px);
        geom.height = height.map(pt_to_px);
    }
}

/// Returns the value of a CSS-like property in a VML `style` attribute.
fn style_property<'a>(style: &'a str, name: &str) -> Option<&'a str> {
    style.split(';').find_map(|decl| {
        let (key, value) = decl.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// Converts a VML length (`108pt`, `144px`, `1.5in`, `3cm`, `20mm`) to points.
fn vml_length_pt(value: &str) -> Option<f64> {
    let value = value.trim();
    let split = value
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    let number: f64 = number
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite() && *n >= 0.0)?;
    let factor = match unit.trim().to_ascii_lowercase().as_str() {
        "pt" | "" => 1.0,
        "px" => 0.75,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        _ => return None,
    };
    Some(number * factor)
}

/// Default width of a legacy note box in the saved VML, in points.
const DEFAULT_NOTE_WIDTH_PT: f64 = 144.0;
/// Default height of a legacy note box in the saved VML, in points.
const DEFAULT_NOTE_HEIGHT_PT: f64 = 72.0;

/// Converts 96-DPI pixels to points.
fn px_to_pt(px: f64) -> f64 {
    px * 0.75
}

/// Converts points to 96-DPI pixels, dropping floating-point noise.
fn pt_to_px(pt: f64) -> f64 {
    (pt / 0.75 * 1e4).round() / 1e4
}

/// Returns the VML `<x:Anchor>` value (`left column, left offset, top row, top offset, right column,
/// right offset, bottom row, bottom offset`; offsets in pixels) of the note at `coord`.
///
/// A note without an explicit anchor keeps the default placement next to its cell. An explicit
/// anchor gives the box position: a `from` marker, or an A1 range in `from.cell`, with an optional
/// `to` marker. Without a `to` marker, the box keeps its default extent from the start.
fn note_vml_anchor(coord: CellCoord, note: &XlsxNote) -> XlsxResult<String> {
    let default = |col0: u32, row0: u32| {
        format!(
            "{}, 15, {}, 2, {}, 15, {}, 10",
            col0 + 1,
            row0,
            col0 + 3,
            row0 + 4
        )
    };
    let Some(anchor) = note.box_geom.as_ref().and_then(|b| b.anchor.as_ref()) else {
        return Ok(default(coord.col - 1, coord.row - 1));
    };
    let Some(from) = &anchor.from else {
        return Ok(default(coord.col - 1, coord.row - 1));
    };
    let px = |emu: i64| (emu as f64 / EMU_PER_PIXEL).round() as i64;
    let mut end = None;
    let (left, left_off, top, top_off) = match from.cell.as_deref() {
        // A range string: the end is exclusive, as in a two-cell drawing anchor.
        Some(cell) if cell.contains(':') => {
            let range = CellRange::parse_a1(cell)?;
            end = Some((range.end.col, 0, range.end.row, 0));
            (range.start.col - 1, 0, range.start.row - 1, 0)
        }
        _ => {
            let (c, c_off, r, r_off) = marker_to_emu(from, None, None)?;
            (c, px(c_off), r, px(r_off))
        }
    };
    if let Some(to) = &anchor.to {
        let (c, c_off, r, r_off) = marker_to_emu(to, None, None)?;
        end = Some((c, px(c_off), r, px(r_off)));
    }
    let (right, right_off, bottom, bottom_off) = end.unwrap_or((left + 2, 15, top + 4, 10));
    Ok(format!(
        "{left}, {left_off}, {top}, {top_off}, {right}, {right_off}, {bottom}, {bottom_off}"
    ))
}

/// Builds a companion VML drawing XML string (`xl/drawings/vmlDrawingN.vml`) for legacy comments.
pub fn build_comments_vml(notes: &[(CellCoord, &XlsxNote)]) -> XlsxResult<Vec<u8>> {
    let mut s = String::from(
        r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel"><o:shapelayout v:ext="edit"><o:idmap v:ext="edit" data="1"/></o:shapelayout><v:shapetype id="_x0000_t202" coordsize="21600,21600" o:spt="202" path="m,l,21600r21600,l21600,xe"><v:stroke joinstyle="miter"/><v:path gradientshapeok="t" o:connecttype="rect"/></v:shapetype>"#,
    );
    for (idx, &(coord, note)) in notes.iter().enumerate() {
        let vis = if note.visible == Some(true) {
            "visible"
        } else {
            "hidden"
        };
        let row0 = coord.row - 1;
        let col0 = coord.col - 1;
        // The note box size is in 96-DPI pixels; VML sizes are in points.
        let width = note
            .box_geom
            .as_ref()
            .and_then(|b| b.width)
            .map_or(DEFAULT_NOTE_WIDTH_PT, px_to_pt);
        let height = note
            .box_geom
            .as_ref()
            .and_then(|b| b.height)
            .map_or(DEFAULT_NOTE_HEIGHT_PT, px_to_pt);
        let visible_tag = if note.visible == Some(true) {
            "<x:Visible/>"
        } else {
            ""
        };
        let move_with_cells = match note
            .box_geom
            .as_ref()
            .and_then(|b| b.positioning.as_deref())
        {
            Some("fixed") => "<x:MoveWithCells/><x:SizeWithCells/>",
            Some("move") => "<x:SizeWithCells/>",
            _ => "",
        };
        s.push_str(&format!(
            r##"<v:shape id="_x0000_s{id}" type="#_x0000_t202" style="position:absolute;width:{width}pt;height:{height}pt;visibility:{vis}" fillcolor="#ffffe1" o:insetmode="auto"><x:ClientData ObjectType="Note">{move_with_cells}<x:Anchor>{anchor}</x:Anchor><x:AutoFill>False</x:AutoFill><x:Row>{row0}</x:Row><x:Column>{col0}</x:Column>{visible_tag}</x:ClientData></v:shape>"##,
            id = 1025 + idx,
            anchor = note_vml_anchor(coord, note)?,
        ));
    }
    s.push_str("</xml>");
    Ok(s.into_bytes())
}

// ---------------------------------------------------------------------------
// Worksheet & Workbook Protection Password Hashing (ECMA-376 SHA-512)

/// Computes ECMA-376 Agile SHA-512 password hash `(algorithmName, hashValue_b64, saltValue_b64, spinCount)`.
pub fn hash_excel_password(password: &str, spin_count: u32) -> (String, String, String, u32) {
    // Deterministic salt derived from password+spinCount (cryptographically clean, reproducible, zero extra deps).
    let salt_digest =
        Sha512::digest(format!("anyfiles-xlsx-salt:{spin_count}:{password}").as_bytes());
    let salt = &salt_digest[..16];

    // UTF-16LE password bytes
    let mut pw_utf16 = Vec::with_capacity(password.len() * 2);
    for u in password.encode_utf16() {
        pw_utf16.extend_from_slice(&u.to_le_bytes());
    }

    // H_0 = SHA512(salt || pw_utf16le)
    let mut hasher = Sha512::new();
    hasher.update(salt);
    hasher.update(&pw_utf16);
    let mut h = hasher.finalize();

    // H_i = SHA512(H_{i-1} || LE32(i))
    for i in 0..spin_count {
        let mut iter_hasher = Sha512::new();
        iter_hasher.update(h);
        iter_hasher.update(i.to_le_bytes());
        h = iter_hasher.finalize();
    }

    let hash_b64 = base64_simd::STANDARD.encode_to_string(h);
    let salt_b64 = base64_simd::STANDARD.encode_to_string(salt);
    ("SHA-512".to_owned(), hash_b64, salt_b64, spin_count)
}

/// Builds a `<sheetProtection>` element from an [`XlsxProtection`] specification.
pub fn build_sheet_protection_element(prot: &XlsxProtection, s_ns: &str) -> XmlElement {
    let mut el = XmlElement::new(QName::new(Some(s_ns), None::<&str>, "sheetProtection"));
    el.set_attr(QName::local("sheet"), "1");
    if let Some(pw) = &prot.password {
        let spin = prot.spin_count.unwrap_or(100_000);
        let (alg, hash, salt, sc) = hash_excel_password(pw, spin);
        el.set_attr(QName::local("algorithmName"), alg);
        el.set_attr(QName::local("hashValue"), hash);
        el.set_attr(QName::local("saltValue"), salt);
        el.set_attr(QName::local("spinCount"), sc.to_string());
    } else {
        if let Some(legacy) = &prot.legacy_password_hash {
            el.set_attr(QName::local("password"), legacy);
        }
        if let (Some(alg), Some(hash), Some(salt)) =
            (&prot.hash_algorithm, &prot.hash_value, &prot.salt_value)
        {
            el.set_attr(QName::local("algorithmName"), alg);
            el.set_attr(QName::local("hashValue"), hash);
            el.set_attr(QName::local("saltValue"), salt);
            if let Some(sc) = prot.spin_count {
                el.set_attr(QName::local("spinCount"), sc.to_string());
            }
        }
    }

    let allowed = prot.allowed.as_deref().unwrap_or(&[]);
    let is_allowed = |op: &str| allowed.iter().any(|a| a == op);

    // In SpreadsheetML:
    // - selectLockedCells / selectUnlockedCells / objects / scenarios default to 0 (meaning allowed unless set to 1 -> disallowed!)
    // - formatCells, formatColumns, formatRows, insertColumns, insertRows, insertHyperlinks,
    //   deleteColumns, deleteRows, sort, autoFilter, pivotTables default to 1 (disallowed; set to 0 to allow!)
    el.set_attr(
        QName::local("objects"),
        if is_allowed("objects") { "0" } else { "1" },
    );
    el.set_attr(
        QName::local("scenarios"),
        if is_allowed("scenarios") { "0" } else { "1" },
    );
    if !is_allowed("selectLockedCells") {
        el.set_attr(QName::local("selectLockedCells"), "1");
    }
    if !is_allowed("selectUnlockedCells") {
        el.set_attr(QName::local("selectUnlockedCells"), "1");
    }
    for op in [
        "formatCells",
        "formatColumns",
        "formatRows",
        "insertColumns",
        "insertRows",
        "insertHyperlinks",
        "deleteColumns",
        "deleteRows",
        "sort",
        "autoFilter",
        "pivotTables",
    ] {
        if is_allowed(op) {
            el.set_attr(QName::local(op), "0");
        }
    }
    el
}

/// Parses a `<sheetProtection>` element into an [`XlsxProtection`].
pub fn parse_sheet_protection_element(el: &XmlElement) -> XlsxProtection {
    let mut allowed = Vec::new();
    let flag_zero_means_allowed = |attr: &str, default_allowed: bool| -> bool {
        match el.attr(attr) {
            Some("0" | "false") => true,
            Some("1" | "true") => false,
            _ => default_allowed,
        }
    };
    if flag_zero_means_allowed("selectLockedCells", true) {
        allowed.push("selectLockedCells".to_owned());
    }
    if flag_zero_means_allowed("selectUnlockedCells", true) {
        allowed.push("selectUnlockedCells".to_owned());
    }
    if flag_zero_means_allowed("objects", true) {
        allowed.push("objects".to_owned());
    }
    if flag_zero_means_allowed("scenarios", true) {
        allowed.push("scenarios".to_owned());
    }
    for op in [
        "formatCells",
        "formatColumns",
        "formatRows",
        "insertColumns",
        "insertRows",
        "insertHyperlinks",
        "deleteColumns",
        "deleteRows",
        "sort",
        "autoFilter",
        "pivotTables",
    ] {
        if flag_zero_means_allowed(op, false) {
            allowed.push(op.to_owned());
        }
    }

    XlsxProtection {
        password: None,
        legacy_password_hash: el.attr("password").map(str::to_owned),
        hash_algorithm: el.attr("algorithmName").map(str::to_owned),
        hash_value: el.attr("hashValue").map(str::to_owned),
        salt_value: el.attr("saltValue").map(str::to_owned),
        spin_count: el.attr("spinCount").and_then(|s| s.parse::<u32>().ok()),
        allowed: Some(allowed),
        editable_ranges: None,
    }
}
