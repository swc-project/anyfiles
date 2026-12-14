//! Note box margins survive the bridge setter and getter.

use anyfiles_office::xlsx::bridge::BridgeWorkbook;
use serde_json::{Value, json};

#[test]
fn bridge_note_getter_returns_box_margins() {
    let mut bw = BridgeWorkbook::new();
    let sid = bw.add_sheet("Notes", None).unwrap();
    let note = json!({
        "author": "Tester",
        "text": "Note",
        "box": {
            "width": 200,
            "margins": {
                "left": 0.1,
                "right": 0.2,
                "top": 0.3,
                "bottom": 0.4,
                "header": 0.5,
                "footer": 0.6
            }
        }
    });
    bw.sheet_set_note(sid, r#""A1""#, Some(&note.to_string()))
        .unwrap();
    let got: Value =
        serde_json::from_str(&bw.sheet_get_note(sid, r#""A1""#).unwrap().unwrap()).unwrap();
    assert_eq!(got["box"]["margins"], note["box"]["margins"]);
    assert_eq!(got["box"]["width"], json!(200.0));
}

#[test]
fn bridge_note_getter_keeps_absent_margins_absent() {
    let mut bw = BridgeWorkbook::new();
    let sid = bw.add_sheet("Notes", None).unwrap();
    let note = json!({"author": "Tester", "text": "Note", "box": {"width": 200}});
    bw.sheet_set_note(sid, r#""A1""#, Some(&note.to_string()))
        .unwrap();
    let got: Value =
        serde_json::from_str(&bw.sheet_get_note(sid, r#""A1""#).unwrap().unwrap()).unwrap();
    assert!(got["box"].get("margins").is_none());
}

#[test]
fn bridge_note_getter_returns_partial_margins() {
    let mut bw = BridgeWorkbook::new();
    let sid = bw.add_sheet("Notes", None).unwrap();
    let note = json!({"author": "T", "text": "N", "box": {"margins": {"left": 0.25}}});
    bw.sheet_set_note(sid, r#""B2""#, Some(&note.to_string()))
        .unwrap();
    let got: Value =
        serde_json::from_str(&bw.sheet_get_note(sid, r#""B2""#).unwrap().unwrap()).unwrap();
    assert_eq!(got["box"]["margins"], json!({"left": 0.25}));
}
