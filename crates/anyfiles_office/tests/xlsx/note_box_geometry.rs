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

mod round_trip {
    use anyfiles_office::ooxml::ns::content_type;
    use anyfiles_office::ooxml::{Limits, Package, PartName, ZipSource, ZipWriteOptions};
    use anyfiles_office::xlsx::bridge::BridgeWorkbook;
    use serde_json::{Value, json};

    use super::vml;

    fn set(bw: &mut BridgeWorkbook, sid: u32, addr: &str, note: Value) {
        bw.sheet_set_note(sid, &format!("\"{addr}\""), Some(&note.to_string()))
            .unwrap();
    }

    fn get(bw: &BridgeWorkbook, sid: u32, addr: &str) -> Value {
        let raw = bw.sheet_get_note(sid, &format!("\"{addr}\"")).unwrap();
        serde_json::from_str(&raw.expect("note")).unwrap()
    }

    /// Saves the notes, opens the file for editing, makes an unrelated edit, and saves again.
    fn edit_round_trip(bytes: Vec<u8>) -> (Vec<u8>, BridgeWorkbook, u32) {
        let mut bw = BridgeWorkbook::open_bytes(bytes, None).unwrap();
        let sid = bw.add_sheet("Other", None).unwrap();
        bw.sheet_write_rows(sid, r#""A1""#, "[[1]]", None).unwrap();
        let saved = bw.save_to_bytes(None).unwrap();
        let reopened = BridgeWorkbook::open_bytes(saved.clone(), None).unwrap();
        let first = reopened.resolve_sheet(r#""S""#, true).unwrap();
        (saved, reopened, first)
    }

    #[test]
    fn visibility_and_size_survive_an_unrelated_edit() {
        let mut bw = BridgeWorkbook::new();
        let sid = bw.add_sheet("S", None).unwrap();
        set(
            &mut bw,
            sid,
            "A1",
            json!({"author": "T", "text": "shown", "visible": true,
                   "box": {"width": 300, "height": 120}}),
        );
        set(
            &mut bw,
            sid,
            "B2",
            json!({"author": "T", "text": "hidden", "box": {"width": 200, "height": 100}}),
        );
        set(
            &mut bw,
            sid,
            "C3",
            json!({"author": "T", "text": "default"}),
        );
        let original = vml(bw.save_to_bytes(None).unwrap());

        let (saved, reopened, sid) = edit_round_trip(bw.save_to_bytes(None).unwrap());
        let a1 = get(&reopened, sid, "A1");
        assert_eq!(a1["visible"], json!(true));
        assert_eq!(a1["box"]["width"], json!(300.0));
        assert_eq!(a1["box"]["height"], json!(120.0));
        let b2 = get(&reopened, sid, "B2");
        assert!(b2.get("visible").is_none());
        assert_eq!(b2["box"]["width"], json!(200.0));
        assert_eq!(b2["box"]["height"], json!(100.0));
        let c3 = get(&reopened, sid, "C3");
        assert!(c3.get("visible").is_none());
        assert!(c3.get("box").is_none());

        // The saved VML keeps the same visibility and size for each note.
        let after = vml(saved);
        for needle in [
            "width:225pt;height:90pt;visibility:visible",
            "width:150pt;height:75pt;visibility:hidden",
            "width:144pt;height:72pt;visibility:hidden",
            "<x:Visible/>",
        ] {
            assert!(original.contains(needle), "{needle}\n{original}");
            assert!(after.contains(needle), "{needle}\n{after}");
        }
        assert_eq!(after.matches("<x:Visible/>").count(), 1);
    }

    #[test]
    fn reads_excel_style_vml_geometry() {
        // A workbook with two notes, then replace the VML with Excel-style shapes.
        let mut bw = BridgeWorkbook::new();
        let sid = bw.add_sheet("S", None).unwrap();
        set(&mut bw, sid, "A1", json!({"author": "T", "text": "one"}));
        set(&mut bw, sid, "B2", json!({"author": "T", "text": "two"}));
        let part = PartName::parse("/xl/drawings/vmlDrawing1.vml").unwrap();
        let mut pkg = Package::open(
            ZipSource::from_bytes(bw.save_to_bytes(None).unwrap()),
            Limits::default(),
        )
        .unwrap();
        let shape = |row: u32, col: u32, style: &str, visible: bool| {
            format!(
                r##"<v:shape id="_x0000_s10{row}{col}" type="#_x0000_t202" style="position:absolute;margin-left:59.25pt;{style}" fillcolor="#ffffe1"><x:ClientData ObjectType="Note"><x:Anchor>1, 15, 0, 2, 3, 15, 4, 10</x:Anchor><x:Row>{row}</x:Row><x:Column>{col}</x:Column>{}</x:ClientData></v:shape>"##,
                if visible { "<x:Visible/>" } else { "" }
            )
        };
        let xml = format!(
            r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel">{}{}</xml>"#,
            shape(
                0,
                0,
                "width:108pt;height:59.25pt;z-index:1;visibility:visible",
                true
            ),
            shape(
                1,
                1,
                "width:3in;height:120px;z-index:2;visibility:hidden",
                false
            ),
        );
        pkg.set_part_bytes(part, content_type::VML_DRAWING, xml.into_bytes())
            .unwrap();
        let bytes = pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap();

        let (_, reopened, sid) = edit_round_trip(bytes);
        let a1 = get(&reopened, sid, "A1");
        assert_eq!(a1["visible"], json!(true));
        assert_eq!(a1["box"]["width"], json!(144.0));
        assert_eq!(a1["box"]["height"], json!(79.0));
        let b2 = get(&reopened, sid, "B2");
        assert!(b2.get("visible").is_none());
        assert_eq!(b2["box"]["width"], json!(288.0));
        assert_eq!(b2["box"]["height"], json!(120.0));
    }

    #[test]
    fn vml_false_values_keep_a_note_hidden() {
        let mut bw = BridgeWorkbook::new();
        let sid = bw.add_sheet("S", None).unwrap();
        for (i, cell) in ["A1", "A2", "A3", "A4"].into_iter().enumerate() {
            set(
                &mut bw,
                sid,
                cell,
                json!({"author": "T", "text": format!("n{i}")}),
            );
        }
        let part = PartName::parse("/xl/drawings/vmlDrawing1.vml").unwrap();
        let mut pkg = Package::open(
            ZipSource::from_bytes(bw.save_to_bytes(None).unwrap()),
            Limits::default(),
        )
        .unwrap();
        let shape = |row: u32, visible: &str| {
            format!(
                r##"<v:shape id="_x0000_s10{row}" type="#_x0000_t202" style="position:absolute;width:108pt;height:59.25pt;visibility:hidden" fillcolor="#ffffe1"><x:ClientData ObjectType="Note"><x:Anchor>1, 15, 0, 2, 3, 15, 4, 10</x:Anchor><x:Row>{row}</x:Row><x:Column>0</x:Column><x:Visible>{visible}</x:Visible></x:ClientData></v:shape>"##
            )
        };
        let xml = format!(
            r#"<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel">{}{}{}{}</xml>"#,
            shape(0, "f"),
            shape(1, "false"),
            shape(2, "0"),
            shape(3, "t"),
        );
        pkg.set_part_bytes(part, content_type::VML_DRAWING, xml.into_bytes())
            .unwrap();
        let bytes = pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap();

        let (saved, reopened, sid) = edit_round_trip(bytes);
        for cell in ["A1", "A2", "A3"] {
            assert!(get(&reopened, sid, cell).get("visible").is_none(), "{cell}");
        }
        assert_eq!(get(&reopened, sid, "A4")["visible"], json!(true));
        let after = vml(saved);
        assert_eq!(after.matches("visibility:hidden").count(), 3, "{after}");
        assert_eq!(after.matches("<x:Visible/>").count(), 1, "{after}");
    }

    #[test]
    fn malformed_vml_does_not_block_opening() {
        let mut bw = BridgeWorkbook::new();
        let sid = bw.add_sheet("S", None).unwrap();
        set(&mut bw, sid, "A1", json!({"author": "T", "text": "one"}));
        let part = PartName::parse("/xl/drawings/vmlDrawing1.vml").unwrap();
        let mut pkg = Package::open(
            ZipSource::from_bytes(bw.save_to_bytes(None).unwrap()),
            Limits::default(),
        )
        .unwrap();
        pkg.set_part_bytes(part, content_type::VML_DRAWING, b"<xml><v:shape".to_vec())
            .unwrap();
        let bytes = pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap();
        let (_, reopened, sid) = edit_round_trip(bytes);
        assert_eq!(get(&reopened, sid, "A1")["text"], json!("one"));
    }
}
