//! Drawing anchor markers outside the Excel grid are errors, not panics.

use anyfiles_office::ooxml::ns::content_type;
use anyfiles_office::ooxml::{Limits, Package, PartName, ZipSource, ZipWriteOptions};
use anyfiles_office::xlsx::XlsxErrorCode;
use anyfiles_office::xlsx::address::SheetCollision;
use anyfiles_office::xlsx::types::{
    XlsxAnchorSpec, XlsxObject, XlsxReadOptions, XlsxTextBox, XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

fn workbook_with_text_box(anchor: &str) -> Vec<u8> {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .put_object(
            XlsxObject::TextBox(XlsxTextBox {
                name: "Box".to_owned(),
                anchor: XlsxAnchorSpec::Range(anchor.to_owned()),
                text: "Hello".to_owned(),
                text_ref: None,
                link: None,
                runs: None,
                style: None,
            }),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap()
}

/// Replaces the `xdr:from` and `xdr:to` markers of the first anchor in `drawing1.xml`.
fn with_markers(bytes: Vec<u8>, from: (i64, i64), to: (i64, i64)) -> Vec<u8> {
    let part = PartName::parse("/xl/drawings/drawing1.xml").unwrap();
    let mut pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let mut xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();
    for (tag, (col, row)) in [("from", from), ("to", to)] {
        let marker = format!(
            "<xdr:{tag}><xdr:col>{col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:{tag}>"
        );
        let start = xml.find(&format!("<xdr:{tag}>")).unwrap();
        let end = start + xml[start..].find(&format!("</xdr:{tag}>")).unwrap() + tag.len() + 7;
        xml.replace_range(start..end, &marker);
    }
    pkg.set_part_bytes(part, content_type::DRAWING, xml.into_bytes())
        .unwrap();
    pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap()
}

fn open(bytes: Vec<u8>) -> Result<XlsxWorkbook, anyfiles_office::xlsx::XlsxError> {
    XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default())
}

fn text_box_anchor(wb: &XlsxWorkbook) -> XlsxAnchorSpec {
    wb.worksheet_at(0)
        .unwrap()
        .objects
        .iter()
        .find_map(|o| match o {
            XlsxObject::TextBox(t) => Some(t.anchor.clone()),
            _ => None,
        })
        .expect("text box")
}

#[test]
fn out_of_grid_markers_fail_to_open_without_panicking() {
    let base = workbook_with_text_box("A1:B2");
    for (from, to) in [
        ((0, 0), (16_385, 2)),
        ((0, 0), (2, 1_048_577)),
        ((16_384, 0), (16_384, 2)),
        ((0, 1_048_576), (2, 1_048_577)),
        ((4_294_967_295, 0), (2, 2)),
        ((0, 0), (99_999_999_999, 2)),
        ((-1, 0), (2, 2)),
        ((0, 0), (2, -5)),
    ] {
        let err = open(with_markers(base.clone(), from, to))
            .err()
            .unwrap_or_else(|| panic!("opened markers {from:?} {to:?}"));
        assert_eq!(err.code, XlsxErrorCode::Invalid, "{from:?} {to:?}: {err:?}");
    }
}

#[test]
fn markers_at_the_grid_edge_keep_their_coordinates() {
    let base = workbook_with_text_box("A1:B2");
    // Last cell as a single-cell range: the exclusive end marker is one past the grid.
    let wb = open(with_markers(
        base.clone(),
        (16_383, 1_048_575),
        (16_384, 1_048_576),
    ))
    .unwrap();
    assert_eq!(
        text_box_anchor(&wb),
        XlsxAnchorSpec::Range("XFD1048576".to_owned())
    );
    // A range that spans the whole grid.
    let wb = open(with_markers(base.clone(), (0, 0), (16_384, 1_048_576))).unwrap();
    assert_eq!(
        text_box_anchor(&wb),
        XlsxAnchorSpec::Range("A1:XFD1048576".to_owned())
    );
    // The last row and column as an in-grid end marker.
    let wb = open(with_markers(base, (16_382, 1_048_574), (16_383, 1_048_575))).unwrap();
    assert_eq!(
        text_box_anchor(&wb),
        XlsxAnchorSpec::Range("XFC1048575".to_owned())
    );
}
