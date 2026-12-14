use anyfiles_office::ooxml::{Limits, Package, PartName, ZipSource, ZipWriteOptions};
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::types::{
    XlsxCondition, XlsxObject, XlsxReadOptions, XlsxRule, XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

use crate::num;

const GUID: &str = "{11111111-2222-4333-8444-555555555555}";
const SHEET_PART: &str = "/xl/worksheets/sheet1.xml";
const WORKSHEET_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";

fn data_bar_rule(name: &str, range: &str, priority: u32, condition: XlsxCondition) -> XlsxRule {
    XlsxRule {
        kind: "conditionalFormat".to_owned(),
        name: name.to_owned(),
        range: range.to_owned(),
        rule_type: "dataBar".to_owned(),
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
        priority: Some(priority),
        stop_if_true: None,
        condition: Some(condition),
    }
}

fn sheet_xml(bytes: Vec<u8>) -> String {
    let pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse(SHEET_PART).unwrap();
    String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap()
}

/// Builds a worksheet with a plain data bar on `A1:A10` and a plain data bar on `C1:C10`, then
/// links the first one to an x14 data bar the way Excel writes it. The worksheet also has an
/// unrelated extension.
fn workbook_with_linked_x14_data_bar() -> Vec<u8> {
    let x14 = format!(
        "<extLst><ext uri=\"{{78C0D931-6437-407d-A8EE-F3AAD75D9E15}}\" \
         xmlns:x14=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\" \
         xmlns:xm=\"http://schemas.microsoft.com/office/excel/2006/main\">\
         <x14:conditionalFormattings><x14:conditionalFormatting>\
         <x14:cfRule type=\"dataBar\" id=\"{GUID}\"><x14:dataBar direction=\"rightToLeft\"/>\
         </x14:cfRule><xm:sqref>A1:A10</xm:sqref></x14:conditionalFormatting>\
         </x14:conditionalFormattings></ext>\
         <ext uri=\"{{DEADBEEF-0000-4000-8000-000000000000}}\" \
         xmlns:foo=\"urn:example:foo\"><foo:keep/></ext></extLst>"
    );
    workbook_with_x14_extensions(&x14)
}

/// Same as [`workbook_with_linked_x14_data_bar`], with the given worksheet `<extLst>`.
fn workbook_with_x14_extensions(x14: &str) -> Vec<u8> {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    let ws = wb.worksheet_at_mut(0).unwrap();
    ws.set(CellCoord::new(1, 12).unwrap(), num(1.0), &mut styles)
        .unwrap();
    ws.put_object(
        XlsxObject::Rule(data_bar_rule(
            "linked",
            "A1:A10",
            1,
            XlsxCondition::default(),
        )),
        &mut styles,
    )
    .unwrap();
    ws.put_object(
        XlsxObject::Rule(data_bar_rule(
            "plain",
            "C1:C10",
            2,
            XlsxCondition::default(),
        )),
        &mut styles,
    )
    .unwrap();
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse(SHEET_PART).unwrap();
    let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();
    let link = format!(
        "<extLst><ext uri=\"{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}\" \
         xmlns:x14=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\">\
         <x14:id>{GUID}</x14:id></ext></extLst></cfRule>"
    );
    // Link only the first `<cfRule>`, which is the one on A1:A10.
    let first_end = xml.find("</cfRule>").unwrap();
    let mut xml = format!(
        "{}{}{}",
        &xml[..first_end],
        link,
        &xml[first_end + "</cfRule>".len()..]
    );
    xml = xml.replace("</worksheet>", &format!("{x14}</worksheet>"));
    pkg.set_part_bytes(part, WORKSHEET_CT, xml.into_bytes())
        .unwrap();
    pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap()
}

fn open(bytes: Vec<u8>) -> XlsxWorkbook {
    XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap()
}

fn assert_link_preserved(xml: &str) {
    assert_eq!(xml.matches(GUID).count(), 2, "{xml}");
    assert!(
        xml.contains(&format!("<x14:id>{GUID}</x14:id>")),
        "base rule lost its x14:id: {xml}"
    );
    assert!(xml.contains(&format!(r#"id="{GUID}""#)), "{xml}");
    assert!(xml.contains(r#"direction="rightToLeft""#), "{xml}");
    assert!(xml.contains("<xm:sqref>A1:A10</xm:sqref>"), "{xml}");
    assert!(xml.contains("<foo:keep"), "unrelated extension lost: {xml}");
    // The ordinary rule on C1:C10 is not linked.
    assert_eq!(xml.matches("B025F937").count(), 1, "{xml}");
}

#[test]
fn editable_round_trip_keeps_the_link_between_base_and_x14_data_bars() {
    let mut wb = open(workbook_with_linked_x14_data_bar());
    let mut styles = std::mem::take(&mut wb.styles);
    // An edit outside the formatted range.
    wb.worksheet_at_mut(0)
        .unwrap()
        .set(CellCoord::new(1, 20).unwrap(), num(7.0), &mut styles)
        .unwrap();
    wb.styles = styles;
    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    assert_link_preserved(&sheet_xml(saved.clone()));

    // A second round trip keeps it as well.
    let again = open(saved)
        .save_to_bytes(&XlsxWriteOptions::default())
        .unwrap();
    assert_link_preserved(&sheet_xml(again));
}

#[test]
fn adding_an_extended_data_bar_keeps_the_rules_that_were_read() {
    let mut wb = open(workbook_with_linked_x14_data_bar());
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(0)
        .unwrap()
        .put_object(
            XlsxObject::Rule(data_bar_rule(
                "added",
                "E1:E10",
                3,
                XlsxCondition {
                    direction: Some("leftToRight".to_owned()),
                    ..Default::default()
                },
            )),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let xml = sheet_xml(wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap());
    // The read rule and the new rule both have a base link and a matching x14 rule.
    assert_eq!(xml.matches(GUID).count(), 2, "{xml}");
    assert!(xml.contains(r#"direction="rightToLeft""#), "{xml}");
    assert!(xml.contains(r#"direction="leftToRight""#), "{xml}");
    assert_eq!(xml.matches("B025F937").count(), 2, "{xml}");
    assert_eq!(xml.matches("78C0D931").count(), 1, "{xml}");
    assert!(xml.contains("<foo:keep"), "{xml}");
}

#[test]
fn preserved_extended_rules_with_declared_prefixes_stay_readable_after_adding_a_rule() {
    // The extension declares its own prefixes, on `<ext>` and on `<x14:conditionalFormattings>`.
    let x14 = format!(
        "<extLst><ext uri=\"{{78C0D931-6437-407d-A8EE-F3AAD75D9E15}}\" \
         xmlns:q=\"http://schemas.microsoft.com/office/spreadsheetml/2009/9/main\">\
         <q:conditionalFormattings xmlns:r=\"http://schemas.microsoft.com/office/excel/2006/main\">\
         <q:conditionalFormatting>\
         <q:cfRule type=\"dataBar\" id=\"{GUID}\"><q:dataBar direction=\"rightToLeft\"/>\
         </q:cfRule><r:sqref>A1:A10</r:sqref></q:conditionalFormatting>\
         </q:conditionalFormattings></ext></extLst>"
    );
    let mut wb = open(workbook_with_x14_extensions(&x14));
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(0)
        .unwrap()
        .put_object(
            XlsxObject::Rule(data_bar_rule(
                "added",
                "E1:E10",
                3,
                XlsxCondition {
                    direction: Some("leftToRight".to_owned()),
                    ..Default::default()
                },
            )),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let xml = sheet_xml(saved.clone());
    assert!(xml.contains(r#"direction="rightToLeft""#), "{xml}");
    assert!(xml.contains(r#"direction="leftToRight""#), "{xml}");
    // The saved worksheet is well-formed with respect to namespaces and opens again.
    let reopened = open(saved);
    let again = sheet_xml(
        reopened
            .save_to_bytes(&XlsxWriteOptions::default())
            .unwrap(),
    );
    assert!(again.contains(r#"direction="rightToLeft""#), "{again}");
}

#[test]
fn a_generated_x14_id_never_repeats_the_id_of_a_rule_that_was_read() {
    let extended = |name: &str, range: &str, priority: u32| {
        data_bar_rule(
            name,
            range,
            priority,
            XlsxCondition {
                direction: Some("rightToLeft".to_owned()),
                ..Default::default()
            },
        )
    };
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("Data", SheetCollision::Error).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(0)
        .unwrap()
        .put_object(
            XlsxObject::Rule(extended("first", "A1:A10", 1)),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    // The library saved the first id. Opening the file and adding another extended rule must
    // not give the new rule the same id.
    let mut wb = open(saved);
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(0)
        .unwrap()
        .put_object(
            XlsxObject::Rule(extended("second", "C1:C10", 2)),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let xml = sheet_xml(wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap());
    let ids: Vec<&str> = xml
        .match_indices(r#"<x14:cfRule type="dataBar" id=""#)
        .map(|(at, m)| {
            let rest = &xml[at + m.len()..];
            &rest[..rest.find('"').unwrap()]
        })
        .collect();
    assert_eq!(ids.len(), 2, "{xml}");
    assert_ne!(ids[0], ids[1], "{xml}");
    for id in ids {
        assert_eq!(
            xml.matches(&format!("<x14:id>{id}</x14:id>")).count(),
            1,
            "{xml}"
        );
    }
}
