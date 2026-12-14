use crate::ooxml::ns::{self, ASVG, Dialect, SPREADSHEET_DRAWING};
use crate::ooxml::xml::{QName, XmlElement, XmlNode};
use crate::xlsx::address::{
    CellCoord, CellRange, MAX_COL, MAX_ROW, parse_internal_single_cell_ref,
};
use crate::xlsx::error::{XlsxError, XlsxErrorReason, XlsxResult};
use crate::xlsx::styles::normalize_color_token;
use crate::xlsx::types::{
    XlsxAnchor, XlsxAnchorSpec, XlsxFont, XlsxImage, XlsxLink, XlsxMarker, XlsxRun, XlsxStyle,
    XlsxTextBox,
};

/// EMUs per 96-DPI pixel (`914400 / 96 = 9525`).
pub const EMU_PER_PIXEL: f64 = 9525.0;

/// Minimal valid 1x1 transparent PNG used as fallback when embedding an SVG without a caller-supplied PNG.
pub const PLACEHOLDER_PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

/// Parses intrinsic `(width_px, height_px)` from PNG, JPEG, GIF, or BMP headers (at 96 DPI fallback).
pub fn intrinsic_image_dimensions(data: &[u8], media_type: &str) -> (f64, f64) {
    // PNG: signature + IHDR
    if data.len() >= 24 && &data[..8] == b"\x89PNG\r\n\x1a\n" && &data[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
        let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
        if w > 0 && h > 0 {
            return (f64::from(w), f64::from(h));
        }
    }
    // GIF: GIF87a / GIF89a
    if data.len() >= 10 && (&data[..6] == b"GIF87a" || &data[..6] == b"GIF89a") {
        let w = u16::from_le_bytes([data[6], data[7]]);
        let h = u16::from_le_bytes([data[8], data[9]]);
        if w > 0 && h > 0 {
            return (f64::from(w), f64::from(h));
        }
    }
    // BMP: BM header + DIB header
    if data.len() >= 26 && &data[..2] == b"BM" {
        let w = i32::from_le_bytes([data[18], data[19], data[20], data[21]]).unsigned_abs();
        let h = i32::from_le_bytes([data[22], data[23], data[24], data[25]]).unsigned_abs();
        if w > 0 && h > 0 {
            return (f64::from(w), f64::from(h));
        }
    }
    // JPEG: scan for SOF0..SOF3 / SOF5..SOF7 / SOF9..SOF11 / SOF13..SOF15
    if data.len() >= 4 && data[0] == 0xFF && data[1] == 0xD8 {
        let mut i = 2usize;
        while i + 4 < data.len() {
            if data[i] != 0xFF {
                break;
            }
            while i < data.len() && data[i] == 0xFF {
                i += 1;
            }
            if i >= data.len() {
                break;
            }
            let marker = data[i];
            i += 1;
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if i + 2 > data.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > data.len() {
                break;
            }
            if matches!(
                marker,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
            ) && seg_len >= 7
            {
                let h = u16::from_be_bytes([data[i + 3], data[i + 4]]);
                let w = u16::from_be_bytes([data[i + 5], data[i + 6]]);
                if w > 0 && h > 0 {
                    return (f64::from(w), f64::from(h));
                }
            }
            i += seg_len;
        }
    }
    let _ = media_type;
    (100.0, 100.0)
}

/// Returns the canonical file extension for an image MIME type.
pub fn image_extension_for_media_type(media_type: &str) -> &'static str {
    match media_type {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpeg",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        "image/x-wmf" | "image/wmf" => "wmf",
        "image/x-emf" | "image/emf" => "emf",
        _ => "bin",
    }
}

// ---------------------------------------------------------------------------
// Drawings (`xl/drawings/drawingN.xml`) — anchors, images, charts, text boxes

/// Computes marker EMU offset `(col, colOff, row, rowOff)` from an [`XlsxMarker`].
pub fn marker_to_emu(
    marker: &XlsxMarker,
    col_width_chars: Option<f64>,
    row_height_pts: Option<f64>,
) -> XlsxResult<(u32, i64, u32, i64)> {
    let coord = CellCoord::parse_a1(marker.cell.as_deref().unwrap_or("A1"))?;
    if marker.x.is_some() && marker.fraction_x.is_some() {
        return Err(XlsxError::value(
            "marker cannot specify both x and fractionX",
        ));
    }
    if marker.y.is_some() && marker.fraction_y.is_some() {
        return Err(XlsxError::value(
            "marker cannot specify both y and fractionY",
        ));
    }

    let is_exceljs = marker.fraction_metric.as_deref() == Some("exceljs");
    let col_off = if let Some(px) = marker.x {
        (px * EMU_PER_PIXEL).round() as i64
    } else if let Some(fx) = marker.fraction_x {
        let metric = if is_exceljs {
            match col_width_chars {
                Some(w) => (w * 10_000.0).floor(),
                None => 640_000.0,
            }
        } else {
            let px = col_width_chars.map_or(64.0, |w| (w * 7.0 + 5.0).round());
            px * EMU_PER_PIXEL
        };
        (fx * metric).floor() as i64
    } else {
        0
    };

    let row_off = if let Some(py) = marker.y {
        (py * EMU_PER_PIXEL).round() as i64
    } else if let Some(fy) = marker.fraction_y {
        let metric = if is_exceljs {
            match row_height_pts {
                Some(h) => (h * 10_000.0).floor(),
                None => 180_000.0,
            }
        } else {
            let pts = row_height_pts.unwrap_or(15.0);
            pts * 12_700.0
        };
        (fy * metric).floor() as i64
    } else {
        0
    };

    Ok((coord.col - 1, col_off, coord.row - 1, row_off))
}

/// Converts an anchor extent in pixels to EMUs.
///
/// `xdr:ext/@cx` and `@cy` are `ST_PositiveCoordinate` values, so a negative or NaN size is
/// invalid input.
fn extent_emu(px: f64, axis: &str) -> XlsxResult<i64> {
    if px.is_nan() || px < 0.0 {
        return Err(XlsxError::value(format!(
            "anchor {axis} must be a non-negative number of pixels, got {px}"
        )));
    }
    Ok((px * EMU_PER_PIXEL).round() as i64)
}

/// Wraps a drawing payload element (`xdr:pic`, `xdr:graphicFrame`, or `xdr:sp`) in the appropriate
/// anchor element (`xdr:twoCellAnchor`, `xdr:oneCellAnchor`, or `xdr:absoluteAnchor`).
pub fn wrap_in_anchor(
    anchor: &XlsxAnchorSpec,
    payload: XmlElement,
    default_ext_px: Option<(f64, f64)>,
    xdr_ns: &str,
) -> XlsxResult<XmlElement> {
    let build_marker_el = |tag: &str, col: u32, col_off: i64, row: u32, row_off: i64| {
        let mut m = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), tag));
        for (k, v) in [
            ("col", col.to_string()),
            ("colOff", col_off.to_string()),
            ("row", row.to_string()),
            ("rowOff", row_off.to_string()),
        ] {
            let mut c = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), k));
            c.set_text(v);
            m.children.push(XmlNode::Element(c));
        }
        m
    };

    let edit_as_attr = |pos: Option<&str>| match pos {
        Some("move") => Some("oneCell"),
        Some("fixed") => Some("absolute"),
        Some("moveAndSize") => Some("twoCell"),
        _ => None,
    };

    match anchor {
        XlsxAnchorSpec::Range(r_str) => {
            let range = CellRange::parse_a1(r_str)?;
            let mut a = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "twoCellAnchor"));
            a.children.push(XmlNode::Element(build_marker_el(
                "from",
                range.start.col - 1,
                0,
                range.start.row - 1,
                0,
            )));
            a.children.push(XmlNode::Element(build_marker_el(
                "to",
                range.end.col,
                0,
                range.end.row,
                0,
            )));
            a.children.push(XmlNode::Element(payload));
            a.children.push(XmlNode::Element(XmlElement::new(QName::new(
                Some(xdr_ns),
                Some("xdr"),
                "clientData",
            ))));
            Ok(a)
        }
        XlsxAnchorSpec::Anchor(anc) => {
            if let (Some(from), Some(to)) = (&anc.from, &anc.to) {
                let (fc, fco, fr, fro) = marker_to_emu(from, None, None)?;
                let (tc, tco, tr, tro) = marker_to_emu(to, None, None)?;
                let mut a = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "twoCellAnchor"));
                if let Some(ea) = edit_as_attr(anc.positioning.as_deref()) {
                    a.set_attr(QName::local("editAs"), ea);
                }
                a.children
                    .push(XmlNode::Element(build_marker_el("from", fc, fco, fr, fro)));
                a.children
                    .push(XmlNode::Element(build_marker_el("to", tc, tco, tr, tro)));
                a.children.push(XmlNode::Element(payload));
                a.children.push(XmlNode::Element(XmlElement::new(QName::new(
                    Some(xdr_ns),
                    Some("xdr"),
                    "clientData",
                ))));
                Ok(a)
            } else if let Some(from) = &anc.from {
                let (fc, fco, fr, fro) = marker_to_emu(from, None, None)?;
                let (dw, dh) = default_ext_px.unwrap_or((100.0, 100.0));
                let cx = extent_emu(anc.width.unwrap_or(dw), "width")?;
                let cy = extent_emu(anc.height.unwrap_or(dh), "height")?;
                let mut a = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "oneCellAnchor"));
                a.children
                    .push(XmlNode::Element(build_marker_el("from", fc, fco, fr, fro)));
                let mut ext = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "ext"));
                ext.set_attr(QName::local("cx"), cx.to_string());
                ext.set_attr(QName::local("cy"), cy.to_string());
                a.children.push(XmlNode::Element(ext));
                a.children.push(XmlNode::Element(payload));
                a.children.push(XmlNode::Element(XmlElement::new(QName::new(
                    Some(xdr_ns),
                    Some("xdr"),
                    "clientData",
                ))));
                Ok(a)
            } else {
                let x = (anc.x.unwrap_or(0.0) * EMU_PER_PIXEL).round() as i64;
                let y = (anc.y.unwrap_or(0.0) * EMU_PER_PIXEL).round() as i64;
                let (dw, dh) = default_ext_px.unwrap_or((100.0, 100.0));
                let cx = extent_emu(anc.width.unwrap_or(dw), "width")?;
                let cy = extent_emu(anc.height.unwrap_or(dh), "height")?;
                let mut a =
                    XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "absoluteAnchor"));
                let mut pos = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "pos"));
                pos.set_attr(QName::local("x"), x.to_string());
                pos.set_attr(QName::local("y"), y.to_string());
                a.children.push(XmlNode::Element(pos));
                let mut ext = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "ext"));
                ext.set_attr(QName::local("cx"), cx.to_string());
                ext.set_attr(QName::local("cy"), cy.to_string());
                a.children.push(XmlNode::Element(ext));
                a.children.push(XmlNode::Element(payload));
                a.children.push(XmlNode::Element(XmlElement::new(QName::new(
                    Some(xdr_ns),
                    Some("xdr"),
                    "clientData",
                ))));
                Ok(a)
            }
        }
    }
}

/// A drawing marker as stored in `xdr:from` / `xdr:to`, before bounds checks.
struct RawMarker {
    /// Zero-based column index.
    col: i128,
    /// Zero-based row index.
    row: i128,
    col_off: i64,
    row_off: i64,
}

impl RawMarker {
    fn read(el: &XmlElement) -> Self {
        let int = |name: &str| -> i128 {
            el.child(Some(SPREADSHEET_DRAWING), name)
                .and_then(|e| e.text_content().trim().parse::<i128>().ok())
                .unwrap_or(0)
        };
        Self {
            col: int("col"),
            row: int("row"),
            col_off: int("colOff").clamp(i64::MIN.into(), i64::MAX.into()) as i64,
            row_off: int("rowOff").clamp(i64::MIN.into(), i64::MAX.into()) as i64,
        }
    }

    /// Checks the indexes against the Excel grid. `slack` allows that many indexes past the last
    /// row and column, for the exclusive end marker of a range that ends at the grid edge.
    fn check(&self, slack: i128) -> XlsxResult<()> {
        let in_grid = |idx: i128, max: u32| (0..i128::from(max) + slack).contains(&idx);
        if in_grid(self.col, MAX_COL) && in_grid(self.row, MAX_ROW) {
            return Ok(());
        }
        Err(XlsxError::invalid(
            Some(XlsxErrorReason::InvalidXml),
            format!(
                "drawing anchor marker (column {}, row {}) is outside the Excel grid",
                self.col, self.row
            ),
        ))
    }

    /// Converts a checked marker to the public form.
    fn into_marker(self) -> XlsxResult<XlsxMarker> {
        self.check(0)?;
        let coord = CellCoord {
            row: self.row as u32 + 1,
            col: self.col as u32 + 1,
        };
        Ok(XlsxMarker {
            cell: Some(coord.to_a1()),
            x: if self.col_off != 0 {
                Some(self.col_off as f64 / EMU_PER_PIXEL)
            } else {
                None
            },
            y: if self.row_off != 0 {
                Some(self.row_off as f64 / EMU_PER_PIXEL)
            } else {
                None
            },
            fraction_x: None,
            fraction_y: None,
            fraction_metric: None,
        })
    }
}

/// Parses an anchor element (`twoCellAnchor`, `oneCellAnchor`, `absoluteAnchor`) into [`XlsxAnchorSpec`].
///
/// Returns an error when a marker lies outside the Excel grid.
pub fn parse_anchor_element(anchor_el: &XmlElement) -> XlsxResult<XlsxAnchorSpec> {
    let marker_el = |name: &str| {
        anchor_el
            .child(Some(SPREADSHEET_DRAWING), name)
            .map(RawMarker::read)
    };

    let positioning = match anchor_el.attr("editAs") {
        Some("oneCell") => Some("move".to_owned()),
        Some("absolute") => Some("fixed".to_owned()),
        Some("twoCell") => Some("moveAndSize".to_owned()),
        _ => None,
    };

    match anchor_el.name.local.as_str() {
        "twoCellAnchor" => {
            let from = marker_el("from");
            let to = marker_el("to");
            if let Some(f) = &from {
                f.check(0)?;
            }
            if let Some(t) = &to {
                t.check(1)?;
            }
            // The `to` marker is exclusive, so a range that ends at the last row or column
            // stores an index one past the grid.
            if let (Some(f), Some(t)) = (&from, &to)
                && f.col_off == 0
                && f.row_off == 0
                && t.col_off == 0
                && t.row_off == 0
                && positioning.is_none()
                && t.row > f.row
                && t.col > f.col
            {
                let start = CellCoord {
                    row: f.row as u32 + 1,
                    col: f.col as u32 + 1,
                };
                let end = CellCoord {
                    row: t.row as u32,
                    col: t.col as u32,
                };
                return Ok(XlsxAnchorSpec::Range(
                    CellRange::from_corners(start, end).to_a1(),
                ));
            }
            Ok(XlsxAnchorSpec::Anchor(Box::new(XlsxAnchor {
                from: from.map(RawMarker::into_marker).transpose()?,
                to: to.map(RawMarker::into_marker).transpose()?,
                positioning,
                ..XlsxAnchor::default()
            })))
        }
        "oneCellAnchor" => {
            let from = marker_el("from").map(RawMarker::into_marker).transpose()?;
            let ext = anchor_el.child(Some(SPREADSHEET_DRAWING), "ext");
            let width = ext
                .and_then(|e| e.attr("cx"))
                .and_then(|s| s.parse::<f64>().ok())
                .map(|v| v / EMU_PER_PIXEL);
            let height = ext
                .and_then(|e| e.attr("cy"))
                .and_then(|s| s.parse::<f64>().ok())
                .map(|v| v / EMU_PER_PIXEL);
            Ok(XlsxAnchorSpec::Anchor(Box::new(XlsxAnchor {
                from,
                width,
                height,
                positioning,
                ..XlsxAnchor::default()
            })))
        }
        _ => {
            let pos = anchor_el.child(Some(SPREADSHEET_DRAWING), "pos");
            let ext = anchor_el.child(Some(SPREADSHEET_DRAWING), "ext");
            Ok(XlsxAnchorSpec::Anchor(Box::new(XlsxAnchor {
                x: pos
                    .and_then(|p| p.attr("x"))
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v / EMU_PER_PIXEL),
                y: pos
                    .and_then(|p| p.attr("y"))
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v / EMU_PER_PIXEL),
                width: ext
                    .and_then(|e| e.attr("cx"))
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v / EMU_PER_PIXEL),
                height: ext
                    .and_then(|e| e.attr("cy"))
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v / EMU_PER_PIXEL),
                positioning,
                ..XlsxAnchor::default()
            })))
        }
    }
}

/// Builds an `<xdr:pic>` element for an embedded image (including SVG `asvg:svgBlip` and optional link).
#[allow(clippy::too_many_arguments)]
pub fn build_picture_element(
    obj_id: u32,
    image: &XlsxImage,
    blip_rid: &str,
    svg_rid: Option<&str>,
    link_rid: Option<&str>,
    xdr_ns: &str,
    a_ns: &str,
    r_ns: &str,
) -> XmlElement {
    let mut pic = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "pic"));
    let mut nv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "nvPicPr"));
    let mut cnv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "cNvPr"));
    cnv.set_attr(QName::local("id"), obj_id.to_string());
    cnv.set_attr(QName::local("name"), &image.name);
    if let Some(alt) = &image.alt {
        cnv.set_attr(QName::local("descr"), alt);
    }
    if let Some(title) = &image.title {
        cnv.set_attr(QName::local("title"), title);
    }
    if let Some(lrid) = link_rid {
        let mut hl = XmlElement::new(QName::new(Some(a_ns), Some("a"), "hlinkClick"));
        hl.set_attr(QName::new(Some(r_ns), Some("r"), "id"), lrid);
        if let Some(tt) = image.link.as_ref().and_then(|l| l.tooltip.as_deref()) {
            hl.set_attr(QName::local("tooltip"), tt);
        }
        cnv.children.push(XmlNode::Element(hl));
    }
    if image.decorative == Some(true) {
        let ext_xml = r#"<a:extLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:ext uri="{C183D7F6-B498-43B3-948B-1728B52AA6E4}"><adec:decorative xmlns:adec="http://schemas.microsoft.com/office/drawing/2017/decorative" val="1"/></a:ext></a:extLst>"#;
        if let Ok(ext_el) = XmlElement::parse_fragment(ext_xml, &[], 16) {
            cnv.children.push(XmlNode::Element(ext_el));
        }
    }
    nv.children.push(XmlNode::Element(cnv));
    nv.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(xdr_ns),
            Some("xdr"),
            "cNvPicPr",
        ))));
    pic.children.push(XmlNode::Element(nv));

    let mut bf = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "blipFill"));
    let mut blip = XmlElement::new(QName::new(Some(a_ns), Some("a"), "blip"));
    blip.set_attr(QName::new(Some(r_ns), Some("r"), "embed"), blip_rid);
    if let Some(srid) = svg_rid {
        let mut ext_lst = XmlElement::new(QName::new(Some(a_ns), Some("a"), "extLst"));
        let mut ext = XmlElement::new(QName::new(Some(a_ns), Some("a"), "ext"));
        ext.set_attr(
            QName::local("uri"),
            "{96DAC541-7B7A-43D3-8B79-37D633B846F1}",
        );
        let mut sblip = XmlElement::new(QName::new(Some(ASVG), Some("asvg"), "svgBlip"));
        sblip.ensure_ns_decl(Some("asvg"), ASVG);
        sblip.set_attr(QName::new(Some(r_ns), Some("r"), "embed"), srid);
        ext.children.push(XmlNode::Element(sblip));
        ext_lst.children.push(XmlNode::Element(ext));
        blip.children.push(XmlNode::Element(ext_lst));
    }
    bf.children.push(XmlNode::Element(blip));
    let mut stretch = XmlElement::new(QName::new(Some(a_ns), Some("a"), "stretch"));
    stretch
        .children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "fillRect",
        ))));
    bf.children.push(XmlNode::Element(stretch));
    pic.children.push(XmlNode::Element(bf));

    let mut sp = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "spPr"));
    let mut prst = XmlElement::new(QName::new(Some(a_ns), Some("a"), "prstGeom"));
    prst.set_attr(QName::local("prst"), "rect");
    prst.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "avLst",
        ))));
    sp.children.push(XmlNode::Element(prst));
    pic.children.push(XmlNode::Element(sp));

    pic
}

/// Builds an `<xdr:graphicFrame>` referencing an embedded chart `chart_rid`.
pub fn build_chart_frame_element(
    obj_id: u32,
    name: &str,
    chart_rid: &str,
    xdr_ns: &str,
    a_ns: &str,
    c_ns: &str,
    r_ns: &str,
) -> XmlElement {
    let mut gf = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "graphicFrame"));
    let mut nv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "nvGraphicFramePr"));
    let mut cnv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "cNvPr"));
    cnv.set_attr(QName::local("id"), obj_id.to_string());
    cnv.set_attr(QName::local("name"), name);
    nv.children.push(XmlNode::Element(cnv));
    nv.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(xdr_ns),
            Some("xdr"),
            "cNvGraphicFramePr",
        ))));
    gf.children.push(XmlNode::Element(nv));

    let mut xfrm = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "xfrm"));
    let mut off = XmlElement::new(QName::new(Some(a_ns), Some("a"), "off"));
    off.set_attr(QName::local("x"), "0");
    off.set_attr(QName::local("y"), "0");
    let mut ext = XmlElement::new(QName::new(Some(a_ns), Some("a"), "ext"));
    ext.set_attr(QName::local("cx"), "0");
    ext.set_attr(QName::local("cy"), "0");
    xfrm.children.push(XmlNode::Element(off));
    xfrm.children.push(XmlNode::Element(ext));
    gf.children.push(XmlNode::Element(xfrm));

    let mut graphic = XmlElement::new(QName::new(Some(a_ns), Some("a"), "graphic"));
    let mut gdata = XmlElement::new(QName::new(Some(a_ns), Some("a"), "graphicData"));
    gdata.set_attr(QName::local("uri"), c_ns);
    let mut chart_ref = XmlElement::new(QName::new(Some(c_ns), Some("c"), "chart"));
    chart_ref.ensure_ns_decl(Some("c"), c_ns);
    chart_ref.set_attr(QName::new(Some(r_ns), Some("r"), "id"), chart_rid);
    gdata.children.push(XmlNode::Element(chart_ref));
    graphic.children.push(XmlNode::Element(gdata));
    gf.children.push(XmlNode::Element(graphic));

    gf
}

/// Builds an `<xdr:sp>` element for a drawing text box (supporting `textRef`, rich runs, and click link).
#[allow(clippy::too_many_arguments)]
pub fn build_textbox_element(
    obj_id: u32,
    tb: &XlsxTextBox,
    link_rid: Option<&str>,
    xdr_ns: &str,
    a_ns: &str,
    r_ns: &str,
) -> XlsxResult<XmlElement> {
    if let Some(tref) = &tb.text_ref {
        parse_internal_single_cell_ref(tref)?;
    }

    let mut sp = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "sp"));
    if let Some(tref) = &tb.text_ref {
        sp.set_attr(QName::local("textlink"), tref);
    }

    let mut nv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "nvSpPr"));
    let mut cnv = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "cNvPr"));
    cnv.set_attr(QName::local("id"), obj_id.to_string());
    cnv.set_attr(QName::local("name"), &tb.name);
    if let Some(lrid) = link_rid {
        let mut hl = XmlElement::new(QName::new(Some(a_ns), Some("a"), "hlinkClick"));
        hl.set_attr(QName::new(Some(r_ns), Some("r"), "id"), lrid);
        if let Some(tt) = tb.link.as_ref().and_then(|l| l.tooltip.as_deref()) {
            hl.set_attr(QName::local("tooltip"), tt);
        }
        cnv.children.push(XmlNode::Element(hl));
    }
    nv.children.push(XmlNode::Element(cnv));
    let mut cnvsp = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "cNvSpPr"));
    cnvsp.set_attr(QName::local("txBox"), "1");
    nv.children.push(XmlNode::Element(cnvsp));
    sp.children.push(XmlNode::Element(nv));

    let mut sp_pr = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "spPr"));
    let mut prst = XmlElement::new(QName::new(Some(a_ns), Some("a"), "prstGeom"));
    prst.set_attr(QName::local("prst"), "rect");
    prst.children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "avLst",
        ))));
    sp_pr.children.push(XmlNode::Element(prst));
    if let Some(fill) = tb.style.as_ref().and_then(|s| s.fill.as_deref())
        && let Ok(norm) = normalize_color_token(fill)
        && let Ok(clr) = crate::xlsx::charts::build_drawingml_color(&norm, a_ns)
    {
        let mut sf = XmlElement::new(QName::new(Some(a_ns), Some("a"), "solidFill"));
        sf.children.push(XmlNode::Element(clr));
        sp_pr.children.push(XmlNode::Element(sf));
    }
    sp.children.push(XmlNode::Element(sp_pr));

    let mut tx_body = XmlElement::new(QName::new(Some(xdr_ns), Some("xdr"), "txBody"));
    tx_body
        .children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "bodyPr",
        ))));
    tx_body
        .children
        .push(XmlNode::Element(XmlElement::new(QName::new(
            Some(a_ns),
            Some("a"),
            "lstStyle",
        ))));
    let mut p = XmlElement::new(QName::new(Some(a_ns), Some("a"), "p"));
    if tb.text_ref.is_some() {
        let mut fld = XmlElement::new(QName::new(Some(a_ns), Some("a"), "fld"));
        fld.set_attr(QName::local("id"), "{00000000-0000-0000-0000-000000000001}");
        fld.set_attr(QName::local("type"), "TxLink");
        let mut t = XmlElement::new(QName::new(Some(a_ns), Some("a"), "t"));
        t.set_text(&tb.text);
        fld.children.push(XmlNode::Element(t));
        p.children.push(XmlNode::Element(fld));
    } else if let Some(runs) = &tb.runs {
        for run in runs {
            let mut r = XmlElement::new(QName::new(Some(a_ns), Some("a"), "r"));
            if let Some(font) = &run.font {
                let mut rpr = XmlElement::new(QName::new(Some(a_ns), Some("a"), "rPr"));
                if let Some(sz) = font.size {
                    rpr.set_attr(
                        QName::local("sz"),
                        ((sz * 100.0).round() as u32).to_string(),
                    );
                }
                if font.bold == Some(true) {
                    rpr.set_attr(QName::local("b"), "1");
                }
                if font.italic == Some(true) {
                    rpr.set_attr(QName::local("i"), "1");
                }
                if let Some(col) = &font.color
                    && let Ok(norm) = normalize_color_token(col)
                    && let Ok(clr) = crate::xlsx::charts::build_drawingml_color(&norm, a_ns)
                {
                    let mut sf = XmlElement::new(QName::new(Some(a_ns), Some("a"), "solidFill"));
                    sf.children.push(XmlNode::Element(clr));
                    rpr.children.push(XmlNode::Element(sf));
                }
                if let Some(name) = &font.name {
                    let mut lat = XmlElement::new(QName::new(Some(a_ns), Some("a"), "latin"));
                    lat.set_attr(QName::local("typeface"), name);
                    rpr.children.push(XmlNode::Element(lat));
                }
                r.children.push(XmlNode::Element(rpr));
            }
            let mut t = XmlElement::new(QName::new(Some(a_ns), Some("a"), "t"));
            t.set_text(&run.text);
            r.children.push(XmlNode::Element(t));
            p.children.push(XmlNode::Element(r));
        }
    } else {
        let mut r = XmlElement::new(QName::new(Some(a_ns), Some("a"), "r"));
        let mut t = XmlElement::new(QName::new(Some(a_ns), Some("a"), "t"));
        t.set_text(&tb.text);
        r.children.push(XmlNode::Element(t));
        p.children.push(XmlNode::Element(r));
    }
    tx_body.children.push(XmlNode::Element(p));
    sp.children.push(XmlNode::Element(tx_body));

    Ok(sp)
}

/// Reads the formatting that [`build_textbox_element`] writes from an `xdr:sp` text box: the
/// solid fill of the shape and, for unlinked text, the formatted runs.
///
/// Runs are returned only when at least one run has formatting, so unformatted text keeps the
/// plain `text` form.
pub fn parse_textbox_formatting(sp: &XmlElement) -> (Option<Vec<XlsxRun>>, Option<XlsxStyle>) {
    let a = Some(ns::DRAWINGML);
    let color = |el: &XmlElement| {
        el.child(a, "solidFill")
            .and_then(crate::xlsx::charts::parse_drawingml_fill_token)
    };
    let style = sp
        .child(Some(SPREADSHEET_DRAWING), "spPr")
        .and_then(color)
        .map(|fill| XlsxStyle {
            fill: Some(fill),
            ..XlsxStyle::default()
        });

    let mut runs = None;
    let paragraphs = sp
        .child(Some(SPREADSHEET_DRAWING), "txBody")
        .into_iter()
        .flat_map(|body| body.children_named(a, "p"));
    let mut parsed = Vec::new();
    let mut any_font = false;
    let mut plain = sp.attr("textlink").is_none_or(str::is_empty);
    for p in paragraphs {
        plain &= p.child(a, "fld").is_none();
        for r in p.children_named(a, "r") {
            let font = r.child(a, "rPr").map(|rpr| {
                let flag = |name: &str| match rpr.attr(name) {
                    Some("1" | "true") => Some(true),
                    _ => None,
                };
                XlsxFont {
                    name: rpr
                        .child(a, "latin")
                        .and_then(|l| l.attr("typeface"))
                        .map(str::to_owned),
                    size: rpr
                        .attr("sz")
                        .and_then(|v| v.parse::<f64>().ok())
                        .map(|v| v / 100.0),
                    bold: flag("b"),
                    italic: flag("i"),
                    color: color(rpr),
                    ..XlsxFont::default()
                }
            });
            let font = font.filter(|f| *f != XlsxFont::default());
            any_font |= font.is_some();
            let text = r
                .child(a, "t")
                .map(XmlElement::text_content)
                .unwrap_or_default();
            parsed.push(XlsxRun { text, font });
        }
    }
    if plain && any_font {
        runs = Some(parsed);
    }
    (runs, style)
}

/// Helper to attach an optional `XlsxLink` to a drawing `.rels` and return its `rId`.
pub fn register_drawing_link(
    rels: &mut crate::ooxml::Relationships,
    link: &XlsxLink,
    dialect: Dialect,
) -> Option<String> {
    let target = link.target.as_deref().or(link.location.as_deref())?;
    let is_external = link.target.is_some();
    let rel_type = ns::rel_type_for_dialect(ns::rel_type::HYPERLINK, dialect);
    let mode = if is_external {
        crate::ooxml::TargetMode::External
    } else {
        crate::ooxml::TargetMode::Internal
    };
    let final_target = if is_external {
        target.to_owned()
    } else {
        format!("#{target}")
    };
    Some(rels.add(rel_type, final_target, mode))
}
