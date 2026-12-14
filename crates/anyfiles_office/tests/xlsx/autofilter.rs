use anyfiles_office::ooxml::{Limits, Package, PartName, ZipSource};
use anyfiles_office::xlsx::XlsxErrorCode;
use anyfiles_office::xlsx::XlsxLayout;
use anyfiles_office::xlsx::address::SheetCollision;
use anyfiles_office::xlsx::stream::StreamWorkbookBuilder;
use anyfiles_office::xlsx::types::{
    SheetVisibility, XlsxFilter, XlsxFilterColumn, XlsxObject, XlsxSortKey, XlsxStreamSheet,
    XlsxTable, XlsxTableColumn, XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

fn filter(range: &str, column: u32, sort_column: Option<u32>) -> XlsxFilter {
    XlsxFilter {
        range: range.to_owned(),
        columns: Some(vec![XlsxFilterColumn {
            column: Some(column),
            filter_type: Some("values".to_owned()),
            values: Some(vec!["x".to_owned()]),
            date_groups: None,
            operator: None,
            value: None,
            second_operator: None,
            second_value: None,
            join: None,
            blank: None,
        }]),
        sort: sort_column.map(|c| {
            vec![XlsxSortKey {
                column: Some(c),
                descending: Some(true),
            }]
        }),
    }
}

fn part_xml(bytes: Vec<u8>, part: &str) -> String {
    let pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let part = PartName::parse(part).unwrap();
    String::from_utf8(pkg.read_part_bytes(&part).unwrap()).unwrap()
}

fn worksheet_bytes(f: &XlsxFilter) -> Result<Vec<u8>, anyfiles_office::xlsx::XlsxError> {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    wb.worksheet_at_mut(idx)
        .unwrap()
        .set_layout(&XlsxLayout {
            filter: Some(f.clone()),
            ..Default::default()
        })
        .unwrap();
    wb.save_to_bytes(&XlsxWriteOptions::default())
}

fn stream_bytes(f: &XlsxFilter) -> Result<Vec<u8>, anyfiles_office::xlsx::XlsxError> {
    let mut w = StreamWorkbookBuilder::new(XlsxWriteOptions::default()).unwrap();
    w.declare_sheet(XlsxStreamSheet {
        name: "S".to_owned(),
        visibility: SheetVisibility::Visible,
        layout: Some(XlsxLayout {
            filter: Some(f.clone()),
            ..Default::default()
        }),
        ..Default::default()
    })
    .unwrap();
    w.finish_into_writer(Vec::new())
}

fn table_bytes(f: &XlsxFilter) -> Result<Vec<u8>, anyfiles_office::xlsx::XlsxError> {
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
                range: "A1:B10".to_owned(),
                columns: vec![column("A"), column("B")],
                header: Some(true),
                totals: Some(false),
                style: None,
                filter: Some(true),
                filter_settings: Some(f.clone()),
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
    wb.save_to_bytes(&XlsxWriteOptions::default())
}

type Writer = fn(&XlsxFilter) -> Result<Vec<u8>, anyfiles_office::xlsx::XlsxError>;

const WRITERS: [(&str, Writer, &str); 3] = [
    ("worksheet", worksheet_bytes, "/xl/worksheets/sheet1.xml"),
    ("stream", stream_bytes, "/xl/worksheets/sheet1.xml"),
    ("table", table_bytes, "/xl/tables/table1.xml"),
];

#[test]
fn autofilter_rejects_filter_columns_outside_the_range() {
    for (name, write, _) in WRITERS {
        for f in [filter("A1:A10", 1, None), filter("A1:B10", 2, None)] {
            let err = write(&f).expect_err(name);
            assert_eq!(err.code, XlsxErrorCode::Value, "{name}");
        }
    }
}

#[test]
fn autofilter_rejects_sort_keys_outside_the_range_without_panicking() {
    for (name, write, _) in WRITERS {
        for offset in [1, 16_384, 1_000_000, u32::MAX] {
            let err = write(&filter("A1:A10", 0, Some(offset))).expect_err(name);
            assert_eq!(err.code, XlsxErrorCode::Value, "{name} {offset}");
        }
    }
}

#[test]
fn autofilter_keeps_in_range_filter_columns_and_sort_keys() {
    for (name, write, part) in WRITERS {
        let xml = part_xml(write(&filter("A1:A10", 0, Some(0))).unwrap(), part);
        assert!(xml.contains("colId=\"0\""), "{name}: {xml}");
        assert!(xml.contains("<filter val=\"x\""), "{name}: {xml}");
        assert!(xml.contains("ref=\"A1:A10\""), "{name}: {xml}");

        let xml = part_xml(write(&filter("A1:B10", 1, Some(1))).unwrap(), part);
        assert!(xml.contains("colId=\"1\""), "{name}: {xml}");
        assert!(xml.contains("<filter val=\"x\""), "{name}: {xml}");
        assert!(
            xml.contains("<sortCondition ref=\"B1:B10\" descending=\"1\""),
            "{name}: {xml}"
        );
    }
}
