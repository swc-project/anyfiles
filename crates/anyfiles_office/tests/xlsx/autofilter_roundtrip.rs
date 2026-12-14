use anyfiles_office::ooxml::{Limits, Package, PartName, ZipSource};
use anyfiles_office::xlsx::XlsxLayout;
use anyfiles_office::xlsx::address::{CellCoord, SheetCollision};
use anyfiles_office::xlsx::types::{
    XlsxCoercion, XlsxFilter, XlsxFilterColumn, XlsxInputCell, XlsxObject, XlsxReadOptions,
    XlsxTable, XlsxTableColumn, XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

use crate::{num, row_cells};

fn part_xml(bytes: Vec<u8>, part: &str) -> String {
    let pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse(part).unwrap();
    String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap()
}

fn filter_with(columns: Vec<XlsxFilterColumn>) -> XlsxFilter {
    XlsxFilter {
        range: "A1:D101".to_owned(),
        columns: Some(columns),
        sort: None,
    }
}

fn criteria() -> Vec<XlsxFilterColumn> {
    vec![
        XlsxFilterColumn {
            column: Some(0),
            filter_type: Some("top10".to_owned()),
            value: Some("10".to_owned()),
            top: Some(false),
            percent: Some(true),
            ..Default::default()
        },
        XlsxFilterColumn {
            column: Some(1),
            filter_type: Some("top10".to_owned()),
            value: Some("5".to_owned()),
            top: Some(true),
            percent: Some(false),
            ..Default::default()
        },
        XlsxFilterColumn {
            column: Some(2),
            filter_type: Some("top10".to_owned()),
            value: Some("3".to_owned()),
            ..Default::default()
        },
        XlsxFilterColumn {
            column: Some(3),
            filter_type: Some("icon".to_owned()),
            icon_set: Some("3Arrows".to_owned()),
            icon_id: Some(1),
            ..Default::default()
        },
    ]
}

fn assert_criteria_xml(xml: &str) {
    assert!(
        xml.contains("<top10 top=\"0\" percent=\"1\" val=\"10\"")
            || xml.contains("<top10 percent=\"1\" top=\"0\" val=\"10\""),
        "{xml}"
    );
    assert!(
        xml.contains("<top10 top=\"1\" percent=\"0\" val=\"5\"")
            || xml.contains("<top10 percent=\"0\" top=\"1\" val=\"5\""),
        "{xml}"
    );
    assert!(xml.contains("<top10 val=\"3\""), "{xml}");
    assert!(
        xml.contains("<iconFilter iconSet=\"3Arrows\" iconId=\"1\"")
            || xml.contains("<iconFilter iconId=\"1\" iconSet=\"3Arrows\""),
        "{xml}"
    );
    assert!(xml.contains("ref=\"A1:D101\""), "{xml}");
}

fn edit_unrelated_cell(wb: &mut XlsxWorkbook) {
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(0)
        .unwrap()
        .write_rows(
            CellCoord::parse_a1("F1").unwrap(),
            &[row_cells(vec![XlsxInputCell::Value(num(1.0))])],
            &XlsxCoercion::default(),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
}

fn reopen_edit_save(bytes: Vec<u8>) -> Vec<u8> {
    let mut wb =
        XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();
    edit_unrelated_cell(&mut wb);
    wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap()
}

#[test]
fn worksheet_filter_keeps_top10_and_icon_criteria_after_an_edit() {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .set_layout(&XlsxLayout {
            filter: Some(filter_with(criteria())),
            ..Default::default()
        })
        .unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    assert_criteria_xml(&part_xml(bytes.clone(), "/xl/worksheets/sheet1.xml"));

    let saved = reopen_edit_save(bytes);
    assert_criteria_xml(&part_xml(saved.clone(), "/xl/worksheets/sheet1.xml"));

    let wb = XlsxWorkbook::open(ZipSource::from_bytes(saved), &XlsxReadOptions::default()).unwrap();
    let filter = wb.worksheet_at(0).unwrap().layout.filter.clone().unwrap();
    assert_eq!(filter.columns.unwrap(), criteria());
}

#[test]
fn table_filter_keeps_top10_and_icon_criteria_after_an_edit() {
    let column = |name: &str| XlsxTableColumn {
        name: name.to_owned(),
        formula: None,
        total_label: None,
        total_function: None,
        total_formula: None,
        total_cached: None,
        filter_button: None,
        body_style: None,
    };
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    wb.worksheet_at_mut(idx)
        .unwrap()
        .put_object(
            XlsxObject::Table(XlsxTable {
                name: "T".to_owned(),
                range: "A1:D101".to_owned(),
                columns: vec![column("A"), column("B"), column("C"), column("D")],
                header: Some(true),
                totals: Some(false),
                style: None,
                filter: Some(true),
                filter_settings: Some(filter_with(criteria())),
                stripes: None,
                row_bands: None,
                column_bands: None,
                first_column: None,
                last_column: None,
            }),
            &mut styles,
        )
        .unwrap();
    wb.styles = styles;
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    assert_criteria_xml(&part_xml(bytes.clone(), "/xl/tables/table1.xml"));

    let saved = reopen_edit_save(bytes);
    assert_criteria_xml(&part_xml(saved, "/xl/tables/table1.xml"));
}

#[test]
fn bridge_codec_carries_top10_and_icon_fields() {
    let column = |name: &str| XlsxTableColumn {
        name: name.to_owned(),
        formula: None,
        total_label: None,
        total_function: None,
        total_formula: None,
        total_cached: None,
        filter_button: None,
        body_style: None,
    };
    let table = XlsxObject::Table(XlsxTable {
        name: "T".to_owned(),
        range: "A1:D101".to_owned(),
        columns: vec![column("A"), column("B"), column("C"), column("D")],
        header: Some(true),
        totals: Some(false),
        style: None,
        filter: Some(true),
        filter_settings: Some(filter_with(criteria())),
        stripes: None,
        row_bands: None,
        column_bands: None,
        first_column: None,
        last_column: None,
    });
    let json = anyfiles_office::xlsx::bridge_codec::encode_object(&table);
    let columns = &json["filterSettings"]["columns"];
    assert_eq!(columns[0]["top"], false);
    assert_eq!(columns[0]["percent"], true);
    assert_eq!(columns[3]["iconSet"], "3Arrows");
    assert_eq!(columns[3]["iconId"], 1);
    let decoded = anyfiles_office::xlsx::bridge_codec::decode_object(&json, None).unwrap();
    assert_eq!(decoded, table);
}
