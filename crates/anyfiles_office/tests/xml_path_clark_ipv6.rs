//! Clark-notation XML paths whose namespace URI contains a bracketed IP literal.

use anyfiles_office::ooxml::ns::Dialect;
use anyfiles_office::ooxml::xml::{XmlDocument, path};
use anyfiles_office::ooxml::{Package, PartName};

const DIALECT: Dialect = Dialect::Transitional;

fn parse(xml: &str) -> XmlDocument {
    XmlDocument::parse_slice(xml.as_bytes()).unwrap()
}

#[test]
fn clark_namespace_with_ipv6_host_selects_element() {
    let doc = parse(r#"<root xmlns="http://[::1]/office"><item>text</item></root>"#);

    let nodes = path::nodes(&doc.root, &[], "{http://[::1]/office}item", DIALECT).unwrap();
    assert_eq!(nodes.len(), 1);
    let item = XmlDocument::parse_slice(nodes[0].as_bytes()).unwrap();
    assert!(item.root.name.matches(Some("http://[::1]/office"), "item"));

    assert_eq!(
        path::read(&doc.root, &[], "{http://[::1]/office}item", DIALECT)
            .unwrap()
            .as_deref(),
        Some("text")
    );
}

#[test]
fn package_xml_nodes_accepts_ipv6_clark_names() {
    let part = PartName::parse("probe.xml").unwrap();
    let mut package = Package::new(Dialect::Transitional);
    package
        .set_part_bytes(
            part.clone(),
            "application/xml",
            br#"<doc xmlns="http://[::1]/office"><root/></doc>"#.to_vec(),
        )
        .unwrap();

    let nodes = package
        .xml_nodes(&part, "{http://[::1]/office}root")
        .unwrap();
    assert_eq!(nodes.len(), 1);
    let root = XmlDocument::parse_slice(nodes[0].as_bytes()).unwrap();
    assert!(root.root.name.matches(Some("http://[::1]/office"), "root"));
}

#[test]
fn occurrence_predicates_still_select_the_requested_occurrence() {
    let doc = parse(r#"<root xmlns="http://[::1]/office"><i>a</i><i>b</i><i>c</i></root>"#);
    assert_eq!(
        path::read(&doc.root, &[], "{http://[::1]/office}i[2]", DIALECT)
            .unwrap()
            .as_deref(),
        Some("b")
    );

    let ordinary = parse(r#"<root xmlns="urn:x"><i>a</i><i>b</i></root>"#);
    assert_eq!(
        path::read(&ordinary.root, &[], "{urn:x}i[2]", DIALECT)
            .unwrap()
            .as_deref(),
        Some("b")
    );
}

#[test]
fn malformed_predicates_still_fail_with_an_ordinary_path_error() {
    let doc = parse(r#"<root xmlns="http://[::1]/office"><i/></root>"#);
    for bad in [
        "{http://[::1]/office}i[2",
        "{http://[::1]/office}i[x]",
        "{http://[::1]/office}i[0]",
        "{http://[::1]/office}i[]",
    ] {
        let err = path::read(&doc.root, &[], bad, DIALECT).unwrap_err();
        assert!(
            err.to_string().contains("predicate") || err.to_string().contains("[0]"),
            "{bad}: {err}"
        );
    }
}
