use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::SheetCollision;
use anyfiles_office::xlsx::error::XlsxErrorCode;
use anyfiles_office::xlsx::scan::XlsxRowScanner;
use anyfiles_office::xlsx::types::{
    SheetSelector, XlsxProjection, XlsxScanOptions, XlsxValue, XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

/// Builds a workbook whose only sheet has the given `<sheetData>` content.
fn workbook_with_sheet_data(sheet_data: &str) -> Vec<u8> {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("S1", SheetCollision::Error).unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let mut pkg = anyfiles_office::ooxml::Package::open(
        ZipSource::from_bytes(bytes),
        anyfiles_office::ooxml::Limits::default(),
    )
    .unwrap();
    let part = anyfiles_office::ooxml::PartName::parse("/xl/worksheets/sheet1.xml").unwrap();
    let xml = String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap();
    let xml = xml
        .replace(
            "<sheetData/>",
            &format!("<sheetData>{sheet_data}</sheetData>"),
        )
        .replace(
            "<sheetData></sheetData>",
            &format!("<sheetData>{sheet_data}</sheetData>"),
        );
    assert!(xml.contains(sheet_data));
    pkg.set_part_bytes(
        part,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
        xml.into_bytes(),
    )
    .unwrap();
    pkg.save_to_bytes(&anyfiles_office::ooxml::ZipWriteOptions::default())
        .unwrap()
}

fn scan_range(
    bytes: Vec<u8>,
    range: &str,
) -> anyfiles_office::xlsx::error::XlsxResult<Vec<anyfiles_office::xlsx::types::XlsxRow>> {
    let mut scanner = XlsxRowScanner::open(
        ZipSource::from_bytes(bytes),
        XlsxScanOptions {
            sheet: Some(SheetSelector::Name("S1".to_owned())),
            projection: XlsxProjection {
                range: Some(range.to_owned()),
                ..Default::default()
            },
            ..Default::default()
        },
        false,
    )?;
    scanner.next_batch(10)
}

#[test]
fn out_of_bounds_shared_master_in_excluded_row_is_a_scan_error() {
    // Row 1 is excluded by the range. The second cell has no `r`, so its inferred column is
    // 16385, which lies past the last column. A follower in row 2 refers to that master.
    let bytes = workbook_with_sheet_data(
        "<row r=\"1\"><c r=\"XFD1\"/><c><f t=\"shared\" si=\"0\" ref=\"A1:A3\">B1*2</f><v>1</v></c></row>\
         <row r=\"2\"><c r=\"A2\"><f t=\"shared\" si=\"0\"/><v>1</v></c></row>",
    );
    let err = scan_range(bytes, "A2:B3").unwrap_err();
    assert_eq!(err.code, XlsxErrorCode::Invalid);
    assert_eq!(err.sheet.as_deref(), Some("S1"));
}

#[test]
fn in_bounds_shared_master_in_excluded_row_still_expands_followers() {
    let bytes = workbook_with_sheet_data(
        "<row r=\"1\"><c r=\"B1\"><f t=\"shared\" si=\"0\" ref=\"B1:B3\">A1*10</f><v>1</v></c></row>\
         <row r=\"2\"><c r=\"A2\"><v>2</v></c><c r=\"B2\"><f t=\"shared\" si=\"0\"/><v>20</v></c></row>\
         <row r=\"3\"><c r=\"A3\"><v>3</v></c><c r=\"B3\"><f t=\"shared\" si=\"0\"/><v>30</v></c></row>",
    );
    let rows = scan_range(bytes, "A2:B3").unwrap();
    assert_eq!(rows.len(), 2);
    for (row, expected) in rows.iter().zip(["A2*10", "A3*10"]) {
        match &row.values[1] {
            XlsxValue::Formula(f) => assert_eq!(f.formula, expected),
            other => panic!("expected {expected}, got {other:?}"),
        }
    }
}
