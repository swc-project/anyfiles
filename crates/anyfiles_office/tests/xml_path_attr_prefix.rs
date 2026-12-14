//! Prefixed attribute selectors resolve against the selected element's own namespace bindings.

use anyfiles_office::ooxml::ns::Dialect;
use anyfiles_office::ooxml::xml::{XmlDocument, path};
use anyfiles_office::ooxml::{Package, PartName};

const DIALECT: Dialect = Dialect::Transitional;

fn parse(xml: &str) -> XmlDocument {
    XmlDocument::parse_slice(xml.as_bytes()).unwrap()
}

fn read(xml: &str, p: &str) -> Option<String> {
    path::read(&parse(xml).root, &[], p, DIALECT).unwrap()
}

#[test]
fn root_attribute_uses_prefix_declared_on_the_root() {
    let xml = r#"<root xmlns:p="urn:custom" p:id="root-value"/>"#;
    assert_eq!(read(xml, "@p:id").as_deref(), Some("root-value"));
    assert_eq!(read(xml, "@{urn:custom}id").as_deref(), Some("root-value"));
}

#[test]
fn child_attribute_uses_prefix_rebound_on_the_child() {
    let xml = r#"<root xmlns:p="urn:outer"><child xmlns:p="urn:inner" p:id="child-value"/></root>"#;
    assert_eq!(read(xml, "child/@p:id").as_deref(), Some("child-value"));
    assert_eq!(
        read(xml, "child/@{urn:inner}id").as_deref(),
        Some("child-value")
    );
    // The inherited binding must not be used in place of the child's own binding.
    assert_eq!(read(xml, "child/@{urn:outer}id"), None);
}

#[test]
fn child_attribute_uses_prefix_declared_only_on_the_child() {
    let xml = r#"<root><child xmlns:q="urn:q" q:id="v"/></root>"#;
    assert_eq!(read(xml, "child/@q:id").as_deref(), Some("v"));
}

#[test]
fn package_xml_read_resolves_local_attribute_prefixes() {
    let part = PartName::parse("probe.xml").unwrap();
    let mut package = Package::new(Dialect::Transitional);
    package
        .set_part_bytes(
            part.clone(),
            "application/xml",
            br#"<root xmlns:p="urn:custom" p:id="root-value"><child xmlns:p="urn:inner" p:id="child-value"/></root>"#
                .to_vec(),
        )
        .unwrap();
    assert_eq!(
        package.xml_read(&part, "@p:id").unwrap().as_deref(),
        Some("root-value")
    );
    assert_eq!(
        package.xml_read(&part, "child/@p:id").unwrap().as_deref(),
        Some("child-value")
    );
}

#[test]
fn unprefixed_and_canonical_prefix_reads_are_unchanged() {
    let plain = r#"<root xmlns="urn:d"><child id="plain"/></root>"#;
    assert_eq!(read(plain, "child/@id").as_deref(), Some("plain"));
    assert_eq!(read(plain, "{urn:d}child/@id").as_deref(), Some("plain"));
    // An unprefixed attribute stays in no namespace even under a default namespace.
    assert_eq!(read(plain, "{urn:d}child/@{}id").as_deref(), Some("plain"));

    let canonical = r#"<root xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:a val="1"/></root>"#;
    assert_eq!(read(canonical, "c:a/@val").as_deref(), Some("1"));
}
