//! Named style updates must not panic on a stylesheet with a broken style reference.

use std::collections::BTreeMap;

use anyfiles_office::ooxml::{Limits, Package, PartName, ZipSource, ZipWriteOptions};
use anyfiles_office::xlsx::address::SheetCollision;
use anyfiles_office::xlsx::types::{XlsxReadOptions, XlsxStyle, XlsxWriteOptions};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

const STYLES_CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";

fn bold() -> XlsxStyle {
    XlsxStyle {
        font: Some(anyfiles_office::xlsx::types::XlsxFont {
            bold: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Builds a workbook whose `cellStyles` entries point at style records that do not exist.
fn workbook_with_dangling_style_refs() -> Vec<u8> {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("S", SheetCollision::Error).unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse("/xl/styles.xml").unwrap();
    let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();
    assert!(xml.contains("<cellStyles"), "{xml}");
    let start = xml.find("<cellStyle ").unwrap();
    let tag_end = xml[start..].find("/>").unwrap() + start;
    let tag = &xml[start..tag_end];
    assert!(tag.contains(r#"xfId="0""#), "{tag}");
    let broken = tag.replace(r#"xfId="0""#, r#"xfId="42""#);
    let xml = xml.replacen(tag, &broken, 1);
    pkg.set_part_bytes(part, STYLES_CT, xml.into_bytes())
        .unwrap();
    pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap()
}

#[test]
fn updating_the_default_named_style_with_a_dangling_reference_is_an_error() {
    let bytes = workbook_with_dangling_style_refs();
    let mut wb =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();

    let mut styles = BTreeMap::new();
    styles.insert("Normal".to_owned(), bold());
    let err = wb.styles.set_named_styles(&styles).unwrap_err();
    assert!(err.message.contains("Normal"), "{err:?}");
}

#[test]
fn updating_default_and_other_named_styles_still_works() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("S", SheetCollision::Error).unwrap();

    let mut styles = BTreeMap::new();
    styles.insert("Normal".to_owned(), bold());
    styles.insert("Custom".to_owned(), bold());
    wb.styles.set_named_styles(&styles).unwrap();

    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let reopened =
        XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    let named = reopened.styles.named_styles();
    assert_eq!(
        named["Normal"].font.as_ref().and_then(|f| f.bold),
        Some(true)
    );
    assert_eq!(
        named["Custom"].font.as_ref().and_then(|f| f.bold),
        Some(true)
    );
}
