//! Protected editable ranges of a worksheet must survive an unrelated edit and save.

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

#[test]
fn protected_ranges_survive_an_unrelated_edit() {
    let bytes = workbook_bytes_with(
        r#"<sheetProtection sheet="1" objects="1" scenarios="1"/><protectedRanges><protectedRange name="Inputs" sqref="B2:B5"/><protectedRange name="Totals" sqref="D1 F1:F3"/></protectedRanges><autoFilter ref="A1:B5"/>"#,
    );
    let xml = edit_and_save(bytes);

    assert_eq!(xml.matches("<protectedRange ").count(), 2, "{xml}");
    assert!(
        xml.contains(r#"<protectedRange name="Inputs" sqref="B2:B5"/>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<protectedRange name="Totals" sqref="D1 F1:F3"/>"#),
        "{xml}"
    );
    // The schema order is sheetProtection, protectedRanges, autoFilter.
    let protection = xml.find("<sheetProtection").unwrap();
    let ranges = xml.find("<protectedRanges").unwrap();
    let filter = xml.find("<autoFilter").unwrap();
    assert!(protection < ranges && ranges < filter, "{xml}");
}

#[test]
fn protected_range_password_attributes_survive_an_unrelated_edit() {
    let bytes = workbook_bytes_with(
        r#"<sheetProtection sheet="1"/><protectedRanges><protectedRange name="Locked" sqref="A1:A2" algorithmName="SHA-512" hashValue="aGFzaA==" saltValue="c2FsdA==" spinCount="100000"/></protectedRanges>"#,
    );
    let xml = edit_and_save(bytes);

    assert_eq!(xml.matches("<protectedRange ").count(), 1, "{xml}");
    for needle in [
        r#"name="Locked""#,
        r#"sqref="A1:A2""#,
        r#"algorithmName="SHA-512""#,
        r#"hashValue="aGFzaA==""#,
        r#"saltValue="c2FsdA==""#,
        r#"spinCount="100000""#,
    ] {
        assert!(xml.contains(needle), "missing {needle}: {xml}");
    }
}

#[test]
fn protected_ranges_without_sheet_protection_survive_an_unrelated_edit() {
    let bytes = workbook_bytes_with(
        r#"<protectedRanges><protectedRange name="Inputs" sqref="B2"/></protectedRanges>"#,
    );
    let xml = edit_and_save(bytes);

    assert_eq!(xml.matches("<protectedRange ").count(), 1, "{xml}");
    assert!(!xml.contains("<sheetProtection"), "{xml}");
}

#[test]
fn protected_ranges_are_exposed_on_the_loaded_model() {
    let bytes = workbook_bytes_with(
        r#"<sheetProtection sheet="1"/><protectedRanges><protectedRange name="Inputs" sqref="B2:B5"/></protectedRanges>"#,
    );
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let prot = wb
        .worksheet_at(0)
        .unwrap()
        .layout
        .protection
        .clone()
        .flatten()
        .unwrap();
    let ranges = prot.editable_ranges.unwrap();
    assert_eq!(ranges.len(), 1);
    assert_eq!(ranges[0].name, "Inputs");
    assert_eq!(ranges[0].range, "B2:B5");
}

#[test]
fn protection_without_protected_ranges_adds_none() {
    let bytes = workbook_bytes_with(r#"<sheetProtection sheet="1"/>"#);
    let xml = edit_and_save(bytes);

    assert!(xml.contains("<sheetProtection"), "{xml}");
    assert!(!xml.contains("protectedRange"), "{xml}");
}

#[test]
fn unprotected_sheet_stays_unprotected() {
    let xml = edit_and_save(workbook_bytes_with(""));

    assert!(!xml.contains("sheetProtection"), "{xml}");
    assert!(!xml.contains("protectedRange"), "{xml}");
}

#[test]
fn password_attributes_survive_a_changed_range_reference() {
    let bytes = workbook_bytes_with(
        r#"<sheetProtection sheet="1"/><protectedRanges><protectedRange name="Locked" sqref="A1:A2" algorithmName="SHA-512" hashValue="aGFzaA==" saltValue="c2FsdA==" spinCount="100000"/></protectedRanges>"#,
    );
    let mut wb =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let ws = wb.worksheet_at_mut(0).unwrap();
    let prot = ws.layout.protection.as_mut().unwrap().as_mut().unwrap();
    prot.editable_ranges.as_mut().unwrap()[0].range = "C3:C9".to_owned();
    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let pkg = Package::open(ZipSource::from_bytes(saved), Limits::default()).unwrap();
    let part = PartName::parse(SHEET_PART).unwrap();
    let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();

    assert!(xml.contains(r#"sqref="C3:C9""#), "{xml}");
    assert!(!xml.contains("A1:A2"), "{xml}");
    for needle in [
        r#"name="Locked""#,
        r#"algorithmName="SHA-512""#,
        r#"hashValue="aGFzaA==""#,
        r#"saltValue="c2FsdA==""#,
        r#"spinCount="100000""#,
    ] {
        assert!(xml.contains(needle), "missing {needle}: {xml}");
    }
}

#[test]
fn prefix_bindings_of_the_source_container_survive_an_unrelated_edit() {
    let bytes = workbook_bytes_with(
        r#"<protectedRanges xmlns:s="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><s:protectedRange name="Inputs" sqref="B2"/></protectedRanges>"#,
    );
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let pkg = Package::open(ZipSource::from_bytes(saved.clone()), Limits::default()).unwrap();
    let part = PartName::parse(SHEET_PART).unwrap();
    let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();

    assert!(
        xml.contains(r#"xmlns:s="http://schemas.openxmlformats.org/spreadsheetml/2006/main""#),
        "{xml}"
    );
    // The saved worksheet stays well-formed and loads again with its range.
    let reloaded =
        XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    let prot = reloaded
        .worksheet_at(0)
        .unwrap()
        .layout
        .protection
        .clone()
        .flatten();
    assert!(prot.is_none(), "no sheetProtection expected");
    assert!(xml.contains(r#"name="Inputs""#), "{xml}");
}

#[test]
fn a_locally_rebound_r_prefix_of_the_source_container_survives_save_and_reload() {
    let bytes = workbook_bytes_with(
        r#"<protectedRanges xmlns:r="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><r:protectedRange name="Inputs" sqref="B2"/></protectedRanges>"#,
    );
    let part = PartName::parse(SHEET_PART).unwrap();
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    // The first save only keeps the element when its `r` binding stays on it, because the
    // second load drops a protected range that is not in the SpreadsheetML namespace.
    let reloaded =
        XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    let resaved = reloaded
        .save_to_bytes(&XlsxWriteOptions::default())
        .unwrap();
    let pkg = Package::open(ZipSource::from_bytes(resaved), Limits::default()).unwrap();
    let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();
    assert!(xml.contains(r#"name="Inputs""#), "{xml}");
    assert!(xml.contains(r#"sqref="B2""#), "{xml}");
}
