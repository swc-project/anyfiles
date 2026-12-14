//! Structured one-cell and absolute anchors reject negative extents.

use anyfiles_office::ooxml::{Limits, PackageReader, PartName, ZipSource};
use anyfiles_office::xlsx::XlsxErrorCode;
use anyfiles_office::xlsx::address::SheetCollision;
use anyfiles_office::xlsx::stream::StreamWorkbookBuilder;
use anyfiles_office::xlsx::types::{
    SheetVisibility, XlsxAnchor, XlsxAnchorSpec, XlsxMarker, XlsxObject, XlsxSheetEnd,
    XlsxStreamSheet, XlsxTextBox, XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

fn from_a1() -> Option<XlsxMarker> {
    Some(XlsxMarker {
        cell: Some("A1".to_owned()),
        ..Default::default()
    })
}

fn one_cell(width: f64, height: f64) -> XlsxAnchor {
    XlsxAnchor {
        from: from_a1(),
        width: Some(width),
        height: Some(height),
        ..Default::default()
    }
}

fn absolute(width: f64, height: f64) -> XlsxAnchor {
    XlsxAnchor {
        x: Some(0.0),
        y: Some(0.0),
        width: Some(width),
        height: Some(height),
        ..Default::default()
    }
}

fn two_cell() -> XlsxAnchor {
    XlsxAnchor {
        from: from_a1(),
        to: Some(XlsxMarker {
            cell: Some("C3".to_owned()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn text_box(anchor: XlsxAnchor) -> XlsxObject {
    XlsxObject::TextBox(XlsxTextBox {
        name: "Box".to_owned(),
        anchor: XlsxAnchorSpec::Anchor(Box::new(anchor)),
        text: "Hello".to_owned(),
        text_ref: None,
        link: None,
        runs: None,
        style: None,
    })
}

fn save_workbook(anchor: XlsxAnchor) -> Result<Vec<u8>, anyfiles_office::xlsx::XlsxError> {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .put_object(text_box(anchor), &mut styles)
        .unwrap();
    wb.styles = styles;
    wb.save_to_bytes(&XlsxWriteOptions::default())
}

fn save_stream(anchor: XlsxAnchor) -> Result<Vec<u8>, anyfiles_office::xlsx::XlsxError> {
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    w.declare_sheet(XlsxStreamSheet {
        name: "S".to_owned(),
        visibility: SheetVisibility::Visible,
        ..Default::default()
    })
    .unwrap();
    w.finish_sheet(
        "S",
        XlsxSheetEnd {
            objects: Some(vec![text_box(anchor)]),
            ..Default::default()
        },
    )
    .unwrap();
    w.finish_into_writer(Vec::new())
}

fn drawing_xml(bytes: Vec<u8>) -> String {
    let reader = PackageReader::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse("/xl/drawings/drawing1.xml").unwrap();
    String::from_utf8(reader.read_part_bytes(&part).unwrap()).unwrap()
}

type Saver = fn(XlsxAnchor) -> Result<Vec<u8>, anyfiles_office::xlsx::XlsxError>;

#[test]
fn negative_structured_extents_are_invalid_input() {
    let savers: [(&str, Saver); 2] = [("workbook", save_workbook), ("stream", save_stream)];
    for (name, save) in savers {
        for anchor in [
            one_cell(-1.0, 24.0),
            one_cell(24.0, -1.0),
            absolute(-1.0, 24.0),
            absolute(24.0, -1.0),
        ] {
            let err =
                save(anchor.clone()).expect_err(&format!("{name} save accepted anchor {anchor:?}"));
            assert_eq!(err.code, XlsxErrorCode::Value, "{name}: {err:?}");
        }
    }
}

#[test]
fn zero_and_positive_structured_extents_keep_their_emu_values() {
    let savers: [(&str, Saver); 2] = [("workbook", save_workbook), ("stream", save_stream)];
    for (name, save) in savers {
        let xml = drawing_xml(save(one_cell(0.0, 24.0)).unwrap());
        assert!(
            xml.contains(r#"cx="0""#) && xml.contains(r#"cy="228600""#),
            "{name}: {xml}"
        );
        let xml = drawing_xml(save(absolute(24.0, 10.0)).unwrap());
        assert!(
            xml.contains(r#"cx="228600""#) && xml.contains(r#"cy="95250""#),
            "{name}: {xml}"
        );
    }
}

#[test]
fn two_cell_anchors_are_unchanged() {
    let savers: [(&str, Saver); 2] = [("workbook", save_workbook), ("stream", save_stream)];
    for (name, save) in savers {
        let xml = drawing_xml(save(two_cell()).unwrap());
        assert!(xml.contains("twoCellAnchor"), "{name}: {xml}");
        assert!(!xml.contains("<xdr:ext"), "{name}: {xml}");
    }
}
