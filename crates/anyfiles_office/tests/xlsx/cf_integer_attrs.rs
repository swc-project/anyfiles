use anyfiles_office::ooxml::{Limits, Package, PartName, ZipSource};
use anyfiles_office::xlsx::address::SheetCollision;
use anyfiles_office::xlsx::error::XlsxErrorCode;
use anyfiles_office::xlsx::stream::StreamWorkbookBuilder;
use anyfiles_office::xlsx::types::{
    SheetVisibility, XlsxCondition, XlsxObject, XlsxReadOptions, XlsxRule, XlsxStreamSheet,
    XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

fn rule(rule_type: &str, condition: XlsxCondition) -> XlsxRule {
    XlsxRule {
        kind: "conditionalFormat".to_owned(),
        name: "cf".to_owned(),
        range: "A1:A5".to_owned(),
        rule_type: rule_type.to_owned(),
        operator: None,
        formulas: Vec::new(),
        style: None,
        allow_blank: None,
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
        condition: Some(condition),
    }
}

fn data_bar(min: Option<f64>, max: Option<f64>) -> XlsxRule {
    rule(
        "dataBar",
        XlsxCondition {
            min_length: min,
            max_length: max,
            ..Default::default()
        },
    )
}

fn top10(rank: f64) -> XlsxRule {
    rule(
        "top10",
        XlsxCondition {
            rank: Some(rank),
            ..Default::default()
        },
    )
}

fn above_average(std_dev: f64) -> XlsxRule {
    rule(
        "aboveAverage",
        XlsxCondition {
            above_average: Some(true),
            std_dev: Some(std_dev),
            ..Default::default()
        },
    )
}

fn save_editable(rule: XlsxRule) -> Result<Vec<u8>, anyfiles_office::xlsx::XlsxError> {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(0)
        .unwrap()
        .put_object(XlsxObject::Rule(rule), &mut styles)
        .unwrap();
    wb.styles = styles;
    wb.save_to_bytes(&XlsxWriteOptions::default())
}

fn save_streaming(rule: XlsxRule) -> Result<Vec<u8>, anyfiles_office::xlsx::XlsxError> {
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    w.declare_sheet(XlsxStreamSheet {
        name: "Data".to_owned(),
        visibility: SheetVisibility::Visible,
        objects: vec![XlsxObject::Rule(rule)],
        ..Default::default()
    })?;
    w.finish_into_writer(Vec::new())
}

fn sheet_xml(bytes: Vec<u8>) -> String {
    let pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse("/xl/worksheets/sheet1.xml").unwrap();
    String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap()
}

fn invalid_rules() -> Vec<(&'static str, XlsxRule)> {
    vec![
        ("min fraction", data_bar(Some(12.5), None)),
        ("max fraction", data_bar(None, Some(87.5))),
        ("min above u32", data_bar(Some(4_294_967_296.0), None)),
        ("min negative", data_bar(Some(-1.0), None)),
        ("max nan", data_bar(None, Some(f64::NAN))),
        ("rank fraction", top10(2.5)),
        ("rank negative", top10(-1.0)),
        ("rank infinite", top10(f64::INFINITY)),
        ("std fraction", above_average(1.5)),
        ("std above i32", above_average(2_147_483_648.0)),
        ("std below i32", above_average(-2_147_483_649.0)),
    ]
}

#[test]
fn integer_condition_attributes_reject_values_outside_their_type_when_saving() {
    for (label, r) in invalid_rules() {
        let err = save_editable(r.clone()).unwrap_err();
        assert_eq!(err.code, XlsxErrorCode::Value, "editable: {label}");
        let err = save_streaming(r).unwrap_err();
        assert_eq!(err.code, XlsxErrorCode::Value, "streaming: {label}");
    }
}

#[test]
fn integer_condition_attributes_keep_valid_integer_values() {
    let valid = [
        (data_bar(Some(10.0), Some(90.0)), r#"minLength="10""#),
        (data_bar(Some(10.0), Some(90.0)), r#"maxLength="90""#),
        (
            data_bar(Some(0.0), Some(4_294_967_295.0)),
            r#"minLength="0""#,
        ),
        (
            data_bar(Some(0.0), Some(4_294_967_295.0)),
            r#"maxLength="4294967295""#,
        ),
        (top10(1.0), r#"rank="1""#),
        (above_average(2.0), r#"stdDev="2""#),
        (above_average(-2_147_483_648.0), r#"stdDev="-2147483648""#),
    ];
    for (r, expected) in valid {
        for xml in [
            sheet_xml(save_editable(r.clone()).unwrap()),
            sheet_xml(save_streaming(r.clone()).unwrap()),
        ] {
            assert!(xml.contains(expected), "{expected} missing from {xml}");
        }
    }
}

#[test]
fn integer_condition_attributes_in_existing_files_are_not_kept_when_invalid() {
    let bytes = save_editable(data_bar(Some(10.0), Some(90.0))).unwrap();
    let mut pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse("/xl/worksheets/sheet1.xml").unwrap();
    let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap())
        .unwrap()
        .replace(r#"minLength="10""#, r#"minLength="12.5""#);
    pkg.set_part_bytes(
        part,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
        xml.into_bytes(),
    )
    .unwrap();
    let crafted = pkg
        .save_to_bytes(&anyfiles_office::ooxml::ZipWriteOptions::default())
        .unwrap();

    let wb =
        XlsxWorkbook::open(ZipSource::from_bytes(crafted), &XlsxReadOptions::default()).unwrap();
    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let xml = sheet_xml(saved);
    assert!(!xml.contains("minLength"), "{xml}");
    assert!(xml.contains(r#"maxLength="90""#), "{xml}");
}
