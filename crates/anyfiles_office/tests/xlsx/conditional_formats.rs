use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::SheetCollision;
use anyfiles_office::xlsx::error::XlsxErrorCode;
use anyfiles_office::xlsx::types::{XlsxObject, XlsxReadOptions, XlsxRule, XlsxWriteOptions};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

fn cf_rule(name: &str, priority: Option<u32>) -> XlsxRule {
    XlsxRule {
        kind: "conditionalFormat".to_owned(),
        name: name.to_owned(),
        range: "A1".to_owned(),
        rule_type: "expression".to_owned(),
        operator: None,
        formulas: vec!["1".to_owned()],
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
        priority,
        stop_if_true: None,
        condition: None,
    }
}

/// Returns the priorities of the conditional-format rules of sheet 0 by rule name.
fn priorities(wb: &XlsxWorkbook) -> Vec<(String, Option<u32>)> {
    wb.worksheet_at(0)
        .unwrap()
        .objects
        .iter()
        .filter_map(|o| match o {
            XlsxObject::Rule(r) if r.kind == "conditionalFormat" => {
                Some((r.name.clone(), r.priority))
            }
            _ => None,
        })
        .collect()
}

fn workbook_with_max_priority_rule() -> XlsxWorkbook {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(0)
        .unwrap()
        .put_object(
            XlsxObject::Rule(cf_rule("existing", Some(u32::MAX))),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap()
}

#[test]
fn cf_priority_without_room_to_increment_is_rejected_without_changes() {
    for requested in [None, Some(1), Some(u32::MAX)] {
        let mut wb = workbook_with_max_priority_rule();
        assert_eq!(priorities(&wb), vec![("cf_1".to_owned(), Some(u32::MAX))]);
        let mut styles = std::mem::take(&mut wb.styles);
        let err = wb
            .worksheet_at_mut(0)
            .unwrap()
            .put_object(XlsxObject::Rule(cf_rule("added", requested)), &mut styles)
            .unwrap_err();
        wb.styles = styles;
        assert_eq!(err.code, XlsxErrorCode::Value, "requested {requested:?}");
        // The existing rule keeps its priority and no rule is added.
        assert_eq!(priorities(&wb), vec![("cf_1".to_owned(), Some(u32::MAX))]);
        let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
        let wb2 =
            XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
        assert_eq!(priorities(&wb2), vec![("cf_1".to_owned(), Some(u32::MAX))]);
    }
}

#[test]
fn cf_priority_with_room_to_increment_keeps_ordering() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(0).unwrap();
    ws.put_object(XlsxObject::Rule(cf_rule("a", None)), &mut styles)
        .unwrap();
    ws.put_object(XlsxObject::Rule(cf_rule("b", None)), &mut styles)
        .unwrap();
    ws.put_object(XlsxObject::Rule(cf_rule("c", Some(1))), &mut styles)
        .unwrap();
    // Replacing a rule by name does not add a rule or shift other priorities.
    ws.put_object(XlsxObject::Rule(cf_rule("a", Some(2))), &mut styles)
        .unwrap();
    wb.styles = styles;
    assert_eq!(
        priorities(&wb),
        vec![
            ("a".to_owned(), Some(2)),
            ("b".to_owned(), Some(3)),
            ("c".to_owned(), Some(1)),
        ]
    );
}
