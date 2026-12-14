//! Legacy note box size and visibility in the saved VML.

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

#[test]
fn pixel_box_size_is_written_in_points() {
    let note = json!({"author": "T", "text": "N", "box": {"width": 200, "height": 100}});
    for vml in [workbook_vml(&note), stream_vml(&note)] {
        assert!(vml.contains("width:150pt;height:75pt;"), "{vml}");
    }
    // A 96-pixel box is 72 points: a size in pixels must not be read as points.
    let small = json!({"author": "T", "text": "N", "box": {"width": 96, "height": 48}});
    assert!(workbook_vml(&small).contains("width:72pt;height:36pt;"));
}

#[test]
fn note_without_a_box_size_keeps_the_default_size() {
    for note in [
        json!({"author": "T", "text": "N"}),
        json!({"author": "T", "text": "N", "box": {"locked": true}}),
    ] {
        for vml in [workbook_vml(&note), stream_vml(&note)] {
            assert!(vml.contains("width:144pt;height:72pt;"), "{vml}");
        }
    }
    // One explicit side keeps the default for the other.
    let width_only = json!({"author": "T", "text": "N", "box": {"width": 200}});
    assert!(workbook_vml(&width_only).contains("width:150pt;height:72pt;"));
}
