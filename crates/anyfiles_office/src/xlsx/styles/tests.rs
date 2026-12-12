use super::elements::{build_dxf_element, build_xf_element, parse_dxf_element, parse_xf_element};
use super::*;

#[test]
fn dxf_roundtrips_alignment_and_protection() {
    let style = XlsxStyle {
        horizontal: Some("center".to_owned()),
        vertical: Some("top".to_owned()),
        wrap: Some(true),
        shrink_to_fit: Some(false),
        rotation: Some(-45),
        indent: Some(2),
        reading_order: Some(1),
        locked: Some(false),
        hidden: Some(true),
        ..XlsxStyle::default()
    };
    let dxf = build_dxf_element(&style, SPREADSHEETML);
    let parsed = parse_dxf_element(&dxf);
    assert_eq!(parsed.horizontal.as_deref(), Some("center"));
    assert_eq!(parsed.vertical.as_deref(), Some("top"));
    assert_eq!(parsed.wrap, Some(true));
    assert_eq!(parsed.shrink_to_fit, Some(false));
    assert_eq!(parsed.rotation, Some(-45));
    assert_eq!(parsed.indent, Some(2));
    assert_eq!(parsed.reading_order, Some(1));
    assert_eq!(parsed.locked, Some(false));
    assert_eq!(parsed.hidden, Some(true));
}

#[test]
fn checkbox_patch_reconciles_preserved_extensions() {
    let xf_xml = r#"<xf xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"><extLst><ext uri="{11111111-1111-1111-1111-111111111111}"><custom/></ext><ext uri="{C7286773-470A-42A8-94C5-96B5CB345126}" xmlns:xfpb="http://schemas.microsoft.com/office/spreadsheetml/2022/featurepropertybag"><xfpb:xfComplement i="0"/></ext></extLst></xf>"#;
    let parsed = parse_xf_element(&XmlElement::parse_fragment(xf_xml, &[], 32).unwrap());
    assert!(parsed.checkbox);

    let mut sheet = StyleSheet::new_default();
    let idx = sheet.intern_cell_xf(parsed);

    // Disable checkbox: checkbox ext is removed while unrelated ext stays.
    let disabled_idx = sheet
        .patch_xf(
            Some(idx),
            &XlsxStyle {
                checkbox: Some(false),
                ..XlsxStyle::default()
            },
        )
        .unwrap();
    let disabled_el = build_xf_element(&sheet.cell_xfs[disabled_idx as usize], SPREADSHEETML, true);
    let disabled_xml = disabled_el.to_self_contained_xml(&[]).unwrap();
    assert!(disabled_xml.contains("{11111111-1111-1111-1111-111111111111}"));
    assert!(!disabled_xml.contains("xfComplement"));
    let reparsed_disabled = parse_xf_element(&disabled_el);
    assert!(!reparsed_disabled.checkbox);

    // Re-enable checkbox on a style with an unrelated ext: both are present.
    let reenabled_idx = sheet
        .patch_xf(
            Some(disabled_idx),
            &XlsxStyle {
                checkbox: Some(true),
                ..XlsxStyle::default()
            },
        )
        .unwrap();
    let reenabled_el =
        build_xf_element(&sheet.cell_xfs[reenabled_idx as usize], SPREADSHEETML, true);
    let reenabled_xml = reenabled_el.to_self_contained_xml(&[]).unwrap();
    assert!(reenabled_xml.contains("{11111111-1111-1111-1111-111111111111}"));
    assert!(reenabled_xml.contains("xfComplement"));
    let reparsed_reenabled = parse_xf_element(&reenabled_el);
    assert!(reparsed_reenabled.checkbox);
}

#[test]
fn dxf_serializes_explicit_false_font_flags() {
    let style = XlsxStyle {
        font: Some(XlsxFont {
            bold: Some(false),
            italic: Some(false),
            strike: Some(false),
            outline: Some(false),
            shadow: Some(false),
            underline: Some(false),
            ..XlsxFont::default()
        }),
        ..XlsxStyle::default()
    };
    let dxf = build_dxf_element(&style, SPREADSHEETML);
    let xml = dxf.to_self_contained_xml(&[]).unwrap();
    assert!(xml.contains(r#"<b val="0""#));
    assert!(xml.contains(r#"<i val="0""#));
    assert!(xml.contains(r#"<strike val="0""#));
    assert!(xml.contains(r#"<outline val="0""#));
    assert!(xml.contains(r#"<shadow val="0""#));
    assert!(xml.contains(r#"<u val="none""#));

    let parsed = parse_dxf_element(&dxf);
    let font = parsed.font.expect("parsed dxf font");
    assert_eq!(font.bold, Some(false));
    assert_eq!(font.italic, Some(false));
    assert_eq!(font.strike, Some(false));
    assert_eq!(font.outline, Some(false));
    assert_eq!(font.shadow, Some(false));
    assert_eq!(font.underline, Some(false));
}

#[test]
fn dxf_serializes_builtin_number_format_id() {
    let mut sheet = StyleSheet::new_default();
    let idx = sheet
        .intern_dxf(XlsxStyle {
            number_format_id: Some(10),
            ..XlsxStyle::default()
        })
        .unwrap();
    let dxf = build_dxf_element(&sheet.dxfs[idx as usize], SPREADSHEETML);
    let xml = dxf.to_self_contained_xml(&[]).unwrap();
    assert!(xml.contains(r#"numFmtId="10""#));
    assert!(xml.contains(r#"formatCode="0.00%""#));

    // Direct build_dxf_element with only number_format_id also resolves built-in format.
    let direct = build_dxf_element(
        &XlsxStyle {
            number_format_id: Some(10),
            ..XlsxStyle::default()
        },
        SPREADSHEETML,
    );
    let parsed = parse_dxf_element(&direct);
    assert_eq!(parsed.number_format_id, Some(10));
    assert_eq!(parsed.number_format.as_deref(), Some("0.00%"));
}
