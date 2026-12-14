//! An explicit note box anchor decides the placement in the saved legacy note VML.

use anyfiles_office::ooxml::{Limits, PackageReader, PartName, ZipSource};
use anyfiles_office::xlsx::bridge::BridgeWorkbook;
use anyfiles_office::xlsx::bridge_codec::decode_note;
use anyfiles_office::xlsx::stream::StreamWorkbookBuilder;
use anyfiles_office::xlsx::types::{
    SheetVisibility, XlsxCellWrite, XlsxInputCell, XlsxRowWrite, XlsxScalar, XlsxStreamSheet,
    XlsxValue, XlsxWriteOptions,
};
use serde_json::{Value, json};

fn vml(bytes: Vec<u8>) -> String {
    let reader = PackageReader::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse("/xl/drawings/vmlDrawing1.vml").unwrap();
    String::from_utf8(reader.read_part_bytes(&part).unwrap()).unwrap()
}

fn workbook_vml(note: &Value) -> String {
    let mut bw = BridgeWorkbook::new();
    let sid = bw.add_sheet("S", None).unwrap();
    bw.sheet_set_note(sid, r#""A1""#, Some(&note.to_string()))
        .unwrap();
    vml(bw.save_to_bytes(None).unwrap())
}

fn stream_vml(note: &Value) -> String {
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    w.declare_sheet(XlsxStreamSheet {
        name: "S".to_owned(),
        visibility: SheetVisibility::Visible,
        ..Default::default()
    })
    .unwrap();
    w.push_row(
        "S",
        XlsxRowWrite {
            index: None,
            layout: None,
            values: vec![XlsxInputCell::Write(Box::new(XlsxCellWrite {
                value: Some(XlsxValue::Scalar(XlsxScalar::String("a".to_owned()))),
                note: Some(decode_note(note).unwrap()),
                ..Default::default()
            }))],
        },
    )
    .unwrap();
    vml(w.finish_into_writer(Vec::new()).unwrap())
}

fn anchor_of(vml: &str) -> &str {
    let start = vml.find("<x:Anchor>").expect("anchor") + "<x:Anchor>".len();
    &vml[start..start + vml[start..].find("</x:Anchor>").unwrap()]
}

#[test]
fn explicit_anchor_places_the_note_in_workbook_and_stream_saves() {
    let note = json!({
        "author": "Tester",
        "text": "Note",
        "box": {"anchor": {"from": {"cell": "C3"}, "to": {"cell": "F6"}}}
    });
    assert_eq!(anchor_of(&workbook_vml(&note)), "2, 0, 2, 0, 5, 0, 5, 0");
    assert_eq!(anchor_of(&stream_vml(&note)), "2, 0, 2, 0, 5, 0, 5, 0");
}

#[test]
fn marker_offsets_and_range_anchors_are_honored() {
    let with_offsets = json!({
        "author": "T", "text": "N",
        "box": {"anchor": {
            "from": {"cell": "B2", "x": 10, "y": 4},
            "to": {"cell": "D5", "x": 20, "y": 8}
        }}
    });
    assert_eq!(
        anchor_of(&workbook_vml(&with_offsets)),
        "1, 10, 1, 4, 3, 20, 4, 8"
    );
    let range = json!({"author": "T", "text": "N", "box": {"anchor": "C3:F6"}});
    assert_eq!(anchor_of(&workbook_vml(&range)), "2, 0, 2, 0, 6, 0, 6, 0");
    let from_only = json!({
        "author": "T", "text": "N", "box": {"anchor": {"from": {"cell": "C3"}}}
    });
    assert_eq!(
        anchor_of(&workbook_vml(&from_only)),
        "2, 0, 2, 0, 4, 15, 6, 10"
    );
}

#[test]
fn note_without_an_explicit_anchor_keeps_the_default_placement() {
    let plain = json!({"author": "T", "text": "N"});
    assert_eq!(
        anchor_of(&workbook_vml(&plain)),
        "1, 15, 0, 2, 3, 15, 4, 10"
    );
    assert_eq!(anchor_of(&stream_vml(&plain)), "1, 15, 0, 2, 3, 15, 4, 10");
    let sized = json!({"author": "T", "text": "N", "box": {"width": 200, "height": 100}});
    assert_eq!(
        anchor_of(&workbook_vml(&sized)),
        "1, 15, 0, 2, 3, 15, 4, 10"
    );
}

#[test]
fn invalid_explicit_anchor_is_a_save_error() {
    let mut bw = BridgeWorkbook::new();
    let sid = bw.add_sheet("S", None).unwrap();
    let note = json!({
        "author": "T", "text": "N",
        "box": {"anchor": {"from": {"cell": "not a cell"}, "to": {"cell": "F6"}}}
    });
    bw.sheet_set_note(sid, r#""A1""#, Some(&note.to_string()))
        .unwrap();
    assert!(bw.save_to_bytes(None).is_err());
}
