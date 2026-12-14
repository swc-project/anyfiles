//! Editable open and save keep the formatting of text boxes.

use anyfiles_office::ooxml::ZipSource;
use anyfiles_office::xlsx::address::SheetCollision;
use anyfiles_office::xlsx::types::{
    XlsxAnchorSpec, XlsxFont, XlsxObject, XlsxReadOptions, XlsxRun, XlsxStyle, XlsxTextBox,
    XlsxWriteOptions,
};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

fn font(f: impl FnOnce(&mut XlsxFont)) -> Option<XlsxFont> {
    let mut font = XlsxFont::default();
    f(&mut font);
    Some(font)
}

fn run(text: &str, font: Option<XlsxFont>) -> XlsxRun {
    XlsxRun {
        text: text.to_owned(),
        font,
    }
}

fn text_box(name: &str, anchor: &str, text: &str) -> XlsxTextBox {
    XlsxTextBox {
        name: name.to_owned(),
        anchor: XlsxAnchorSpec::Range(anchor.to_owned()),
        text: text.to_owned(),
        text_ref: None,
        link: None,
        runs: None,
        style: None,
    }
}

fn save_with(boxes: Vec<XlsxTextBox>) -> Vec<u8> {
    let mut wb = XlsxWorkbook::new();
    let sid = wb.add_sheet("S", SheetCollision::Error).unwrap();
    let idx = wb.resolve_worksheet_by_id(sid).unwrap();
    let mut styles = std::mem::take(&mut wb.styles);
    for tb in boxes {
        wb.worksheet_at_mut(idx)
            .unwrap()
            .put_object(XlsxObject::TextBox(tb), &mut styles)
            .unwrap();
    }
    wb.styles = styles;
    wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap()
}

fn open(bytes: Vec<u8>) -> XlsxWorkbook {
    XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap()
}

/// Opens, makes an unrelated edit, saves, and opens again.
fn round_trip(bytes: Vec<u8>) -> XlsxWorkbook {
    let mut wb = open(bytes);
    wb.add_sheet("Other", SheetCollision::Error).unwrap();
    open(wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap())
}

fn text_boxes(wb: &XlsxWorkbook) -> Vec<XlsxTextBox> {
    wb.worksheet_at(0)
        .unwrap()
        .objects
        .iter()
        .filter_map(|o| match o {
            XlsxObject::TextBox(t) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn styled_runs_and_solid_fill_survive_an_unrelated_edit() {
    let mut styled = text_box("Styled", "B2:F8", "Hello bold world");
    styled.runs = Some(vec![
        run("Hello ", None),
        run(
            "bold ",
            font(|f| {
                f.bold = Some(true);
                f.size = Some(14.0);
                f.color = Some("FF0000".to_owned());
            }),
        ),
        run(
            "world",
            font(|f| {
                f.italic = Some(true);
                f.name = Some("Arial".to_owned());
                f.color = Some("theme:4:0.25".to_owned());
            }),
        ),
    ]);
    styled.style = Some(XlsxStyle {
        fill: Some("00FF00".to_owned()),
        ..XlsxStyle::default()
    });

    let wb = round_trip(save_with(vec![styled.clone()]));
    let got = text_boxes(&wb);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].text, "Hello bold world");
    assert_eq!(got[0].runs, styled.runs);
    assert_eq!(got[0].style, styled.style);
    assert_eq!(got[0].anchor, styled.anchor);
}

#[test]
fn theme_fill_keeps_its_tint() {
    let mut tb = text_box("Tinted", "A1:C3", "x");
    tb.style = Some(XlsxStyle {
        fill: Some("theme:4:-0.25".to_owned()),
        ..XlsxStyle::default()
    });
    let wb = round_trip(save_with(vec![tb.clone()]));
    assert_eq!(text_boxes(&wb)[0].style, tb.style);
}

#[test]
fn plain_and_linked_text_boxes_keep_their_current_shape() {
    let plain = text_box("Plain", "A1:B2", "Just text");
    let mut linked = text_box("Linked", "D1:E2", "cached");
    linked.text_ref = Some("S!$A$1".to_owned());
    linked.runs = Some(vec![run("cached", font(|f| f.bold = Some(true)))]);
    let wb = round_trip(save_with(vec![plain.clone(), linked.clone()]));
    let got = text_boxes(&wb);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].text, "Just text");
    assert_eq!(got[0].runs, None);
    assert_eq!(got[0].style, None);
    assert_eq!(got[1].text_ref, linked.text_ref);
    assert_eq!(got[1].runs, None);
}
