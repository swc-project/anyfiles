//! Sheet ID allocation must stay valid and unique at the `u32` boundary.

use std::collections::BTreeSet;

use anyfiles_office::ooxml::{Limits, Package, PartName, ZipSource, ZipWriteOptions};
use anyfiles_office::xlsx::address::SheetCollision;
use anyfiles_office::xlsx::types::{XlsxReadOptions, XlsxWriteOptions};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

const WORKBOOK_CT: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";

/// Builds a workbook whose first sheet has the sheet ID `id` and whose other sheets get the
/// following IDs.
fn workbook_with_first_sheet_id(id: u32) -> Vec<u8> {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("First", SheetCollision::Error).unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse("/xl/workbook.xml").unwrap();
    let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();
    assert!(xml.contains(r#"sheetId="1""#), "{xml}");
    let xml = xml.replace(r#"sheetId="1""#, &format!(r#"sheetId="{id}""#));
    pkg.set_part_bytes(part, WORKBOOK_CT, xml.into_bytes())
        .unwrap();
    pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap()
}

fn sheet_ids(wb: &XlsxWorkbook) -> Vec<u32> {
    (0..wb.tabs.len())
        .map(|i| wb.worksheet_at(i).unwrap().id)
        .collect()
}

#[test]
fn adding_sheets_after_the_largest_sheet_id_gives_unique_ids() {
    let bytes = workbook_with_first_sheet_id(u32::MAX);
    let mut wb =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();

    let second = wb.add_sheet("Second", SheetCollision::Error).unwrap();
    let third = wb.add_sheet("Third", SheetCollision::Error).unwrap();

    assert_ne!(second, 0);
    assert_ne!(third, 0);
    let ids: BTreeSet<u32> = sheet_ids(&wb).into_iter().collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert!(ids.contains(&u32::MAX));

    // The new sheets stay addressable after a save and reopen.
    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let reopened =
        XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    assert_eq!(
        sheet_ids(&reopened).into_iter().collect::<BTreeSet<_>>(),
        ids
    );
    assert!(reopened.resolve_worksheet_by_id(second).is_ok());
    assert!(reopened.resolve_worksheet_by_id(third).is_ok());
}

#[test]
fn opening_a_workbook_with_the_largest_sheet_id_does_not_panic() {
    let bytes = workbook_with_first_sheet_id(u32::MAX);
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    assert_eq!(sheet_ids(&wb), vec![u32::MAX]);
}

#[test]
fn ordinary_sheet_ids_keep_counting_up() {
    let mut wb = XlsxWorkbook::new();
    let a = wb.add_sheet("A", SheetCollision::Error).unwrap();
    let b = wb.add_sheet("B", SheetCollision::Error).unwrap();
    let c = wb.add_sheet("C", SheetCollision::Error).unwrap();
    assert_eq!((a, b, c), (1, 2, 3));
}
