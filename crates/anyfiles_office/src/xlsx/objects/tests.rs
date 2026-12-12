use super::*;
use crate::ooxml::ns::{self, Dialect, SPREADSHEETML};
use crate::ooxml::xml::{QName, XmlDocument, XmlElement, XmlNode};
use crate::xlsx::address::CellCoord;
use crate::xlsx::styles::StyleSheet;
use crate::xlsx::types::{
    XlsxAnchorSpec, XlsxCondition, XlsxNote, XlsxRule, XlsxRun, XlsxSparkline, XlsxTextBox,
};

#[test]
fn sparklines_serialize_theme_and_indexed_colors_with_token_helper() {
    let sp = XlsxSparkline {
        name: "Sp1".to_owned(),
        targets: vec!["B1".to_owned()],
        sources: vec!["A1:A5".to_owned()],
        range: None,
        sparkline_type: Some("column".to_owned()),
        color: Some("theme:4:0.25".to_owned()),
        highlight_negative: Some(true),
        negative_color: Some("indexed:10".to_owned()),
    };
    let ext = build_sparklines_ext(&[&sp], SPREADSHEETML).unwrap();
    let xml = ext.to_self_contained_xml(&[]).unwrap();
    assert!(xml.contains(r#"theme="4""#));
    assert!(xml.contains(r#"tint="0.25""#));
    assert!(xml.contains(r#"indexed="10""#));
    assert!(!xml.contains(r#"rgb="theme:"#));
    assert!(!xml.contains(r#"rgb="indexed:"#));

    let mut ext_lst = XmlElement::new(QName::new(Some(SPREADSHEETML), None::<&str>, "extLst"));
    ext_lst.children.push(XmlNode::Element(ext));
    let parsed = parse_sparklines_ext(&ext_lst);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].color.as_deref(), Some("theme:4:0.25"));
    assert_eq!(parsed[0].negative_color.as_deref(), Some("indexed:10"));
}

#[test]
fn comments_escape_and_unescape_excel_xstrings() {
    let plain_text = "ctrl\u{0001}and_x0041_lit";
    let rich_text = "rich\u{0002}_x0042_";
    let plain_note = XlsxNote {
        author: "Auth\u{0001}".to_owned(),
        text: plain_text.to_owned(),
        runs: None,
        visible: None,
        box_geom: None,
        entries: None,
    };
    let rich_note = XlsxNote {
        author: "Bob".to_owned(),
        text: rich_text.to_owned(),
        runs: Some(vec![XlsxRun {
            text: rich_text.to_owned(),
            font: None,
        }]),
        visible: None,
        box_geom: None,
        entries: None,
    };
    let doc = build_comments_xml(
        &[
            (CellCoord { row: 1, col: 1 }, &plain_note),
            (CellCoord { row: 2, col: 1 }, &rich_note),
        ],
        Dialect::Transitional,
    );
    let xml = doc.to_xml_string().unwrap();
    assert!(xml.contains("_x0001_"));
    assert!(xml.contains("_x005F_x0041_"));
    assert!(xml.contains("_x0002_"));
    assert!(xml.contains("_x005F_x0042_"));

    let reparsed_doc = XmlDocument::parse_slice(xml.as_bytes()).unwrap();
    let parsed = parse_comments_xml(&reparsed_doc).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].1.author, "Auth\u{0001}");
    assert_eq!(parsed[0].1.text, plain_text);
    assert_eq!(parsed[1].1.text, rich_text);
    assert_eq!(parsed[1].1.runs.as_ref().unwrap()[0].text, rich_text);
}

#[test]
fn text_box_serializes_theme_and_indexed_colors_cleanly() {
    use crate::xlsx::{XlsxFont, XlsxStyle};

    let tb = XlsxTextBox {
        name: "Callout".to_owned(),
        anchor: XlsxAnchorSpec::Range("A1:B2".to_owned()),
        text: "Hello".to_owned(),
        text_ref: None,
        link: None,
        runs: Some(vec![XlsxRun {
            text: "Hello".to_owned(),
            font: Some(XlsxFont {
                color: Some("indexed:10".to_owned()),
                ..XlsxFont::default()
            }),
        }]),
        style: Some(XlsxStyle {
            fill: Some("theme:4".to_owned()),
            ..XlsxStyle::default()
        }),
    };
    let sp = build_textbox_element(
        1,
        &tb,
        None,
        ns::SPREADSHEET_DRAWING,
        ns::DRAWINGML,
        ns::OFFICE_RELS,
    )
    .unwrap();
    let xml = sp.to_self_contained_xml(&[]).unwrap();
    assert!(xml.contains(r#"<a:schemeClr val="accent1""#));
    assert!(xml.contains(r#"<a:srgbClr val="FF0000""#));
    assert!(!xml.contains("heme:4"));
    assert!(!xml.contains("xed:10"));
}

#[test]
fn extended_databar_links_base_and_x14_rules_with_matching_guid() {
    let mut styles = StyleSheet::new_default();
    let rule = XlsxRule {
        kind: "conditionalFormat".to_owned(),
        name: "Bars".to_owned(),
        range: "A1:A10".to_owned(),
        rule_type: "dataBar".to_owned(),
        operator: None,
        formulas: Vec::new(),
        style: None,
        allow_blank: Some(false),
        message: None,
        prompt_title: None,
        prompt: None,
        error_title: None,
        error_text: None,
        show_prompt: None,
        show_error: None,
        show_dropdown: None,
        error_style: None,
        priority: Some(1),
        stop_if_true: None,
        condition: Some(XlsxCondition {
            direction: Some("rightToLeft".to_owned()),
            gradient: Some(false),
            negative_color: Some("#FF0000".to_owned()),
            ..XlsxCondition::default()
        }),
    };
    let (cfs, x14_ext) =
        build_conditional_formattings(&[&rule], &mut styles, SPREADSHEETML).unwrap();
    let base_xml = cfs[0].to_self_contained_xml(&[]).unwrap();
    let ext_xml = x14_ext
        .expect("x14 extension")
        .to_self_contained_xml(&[])
        .unwrap();
    let expected_guid = "{A1B2C3D4-0001-4000-8000-000000000001}";
    assert!(base_xml.contains("{B025F937-C7B1-47D3-B67F-A62EFF666E3E}"));
    assert!(base_xml.contains(&format!("<x14:id>{expected_guid}</x14:id>")));
    assert!(ext_xml.contains(&format!(r#"id="{expected_guid}""#)));
}
