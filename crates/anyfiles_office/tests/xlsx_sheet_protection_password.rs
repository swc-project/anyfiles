//! The password verifiers of a worksheet protection must survive an unrelated edit and save.

use anyfiles_office::ooxml::{Limits, Package, PartName, ZipSource, ZipWriteOptions};
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::types::{
    XlsxCoercion, XlsxInputCell, XlsxReadOptions, XlsxRowWrite, XlsxScalar, XlsxValue,
    XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

const SHEET_PART: &str = "/xl/worksheets/sheet1.xml";
const WORKSHEET_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";

/// Builds a package whose first worksheet has `after_data` inserted after `</sheetData>`.
fn workbook_bytes_with(after_data: &str) -> Vec<u8> {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("S", SheetCollision::Error).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(0)
        .unwrap()
        .write_rows(
            CellCoord::parse_a1("A1").unwrap(),
            &[row("seed")],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse(SHEET_PART).unwrap();
    let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();
    assert!(xml.contains("</sheetData>"), "{xml}");
    let xml = xml.replace("</sheetData>", &format!("</sheetData>{after_data}"));
    pkg.set_part_bytes(part, WORKSHEET_CT, xml.into_bytes())
        .unwrap();
    pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap()
}

fn row(text: &str) -> XlsxRowWrite {
    XlsxRowWrite {
        index: None,
        layout: None,
        values: vec![XlsxInputCell::Value(XlsxValue::Scalar(XlsxScalar::String(
            text.to_owned(),
        )))],
    }
}

/// Opens `bytes`, edits an unrelated cell, saves, and returns the saved worksheet XML.
fn edit_and_save(bytes: Vec<u8>) -> String {
    let mut wb =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(0)
        .unwrap()
        .write_rows(
            CellCoord::parse_a1("D9").unwrap(),
            &[row("edited")],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let pkg = Package::open(ZipSource::from_bytes(saved), Limits::default()).unwrap();
    let part = PartName::parse(SHEET_PART).unwrap();
    String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap()
}

fn sheet_protection_tag(xml: &str) -> &str {
    let start = xml.find("<sheetProtection").expect("sheetProtection");
    let end = xml[start..].find("/>").expect("end of sheetProtection") + start + 2;
    &xml[start..end]
}

#[test]
fn legacy_protection_password_survives_an_unrelated_edit() {
    let bytes = workbook_bytes_with(
        r#"<sheetProtection password="CC1A" sheet="1" objects="1" scenarios="1"/>"#,
    );
    let xml = edit_and_save(bytes);

    let tag = sheet_protection_tag(&xml);
    assert!(tag.contains(r#"password="CC1A""#), "{tag}");
}

#[test]
fn modern_protection_hash_survives_an_unrelated_edit() {
    let bytes = workbook_bytes_with(
        r#"<sheetProtection algorithmName="SHA-512" hashValue="aGFzaA==" saltValue="c2FsdA==" spinCount="50000" sheet="1" objects="1" scenarios="1"/>"#,
    );
    let xml = edit_and_save(bytes);

    let tag = sheet_protection_tag(&xml);
    for needle in [
        r#"algorithmName="SHA-512""#,
        r#"hashValue="aGFzaA==""#,
        r#"saltValue="c2FsdA==""#,
        r#"spinCount="50000""#,
    ] {
        assert!(tag.contains(needle), "missing {needle}: {tag}");
    }
    assert!(!tag.contains("password="), "{tag}");
}

#[test]
fn legacy_and_modern_protection_hashes_both_survive() {
    let bytes = workbook_bytes_with(
        r#"<sheetProtection password="CC1A" algorithmName="SHA-512" hashValue="aGFzaA==" saltValue="c2FsdA==" spinCount="50000" sheet="1" objects="1" scenarios="1"/>"#,
    );
    let xml = edit_and_save(bytes);

    let tag = sheet_protection_tag(&xml);
    assert!(tag.contains(r#"password="CC1A""#), "{tag}");
    assert!(tag.contains(r#"hashValue="aGFzaA==""#), "{tag}");
}
