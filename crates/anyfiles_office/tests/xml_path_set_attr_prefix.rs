//! Namespaced attributes written through `xml_set` must not change the meaning of the
//! prefixes that existing descendants inherit.

use anyfiles_office::ooxml::ns::Dialect;
use anyfiles_office::ooxml::xml::{XmlDocument, XmlElement};
use anyfiles_office::ooxml::{Package, PartName};

fn setup(xml: &str) -> (Package, PartName) {
    let part = PartName::parse("probe.xml").unwrap();
    let mut package = Package::new(Dialect::Transitional);
    package
        .set_part_bytes(part.clone(), "application/xml", xml.as_bytes().to_vec())
        .unwrap();
    (package, part)
}

/// Serializes the part, parses it again, and returns the reparsed root.
fn reparsed(package: &mut Package, part: &PartName) -> XmlElement {
    let bytes = package.read_part_bytes(part).unwrap();
    XmlDocument::parse_slice(&bytes).unwrap().root
}

#[test]
fn generated_prefix_does_not_shadow_an_inherited_prefix() {
    let (mut package, part) =
        setup(r#"<root xmlns:ns0="urn:a"><target><ns0:item/></target></root>"#);
    package
        .xml_set(&part, "target/@{urn:b}id", Some("v"))
        .unwrap();

    let root = reparsed(&mut package, &part);
    let target = root.child(None, "target").unwrap();
    assert_eq!(target.attributes.len(), 1);
    assert!(target.attributes[0].name.matches(Some("urn:b"), "id"));
    assert_eq!(target.attributes[0].value, "v");
    assert!(target.child(Some("urn:a"), "item").is_some());
    assert!(target.child(Some("urn:b"), "item").is_none());
}

#[test]
fn custom_uri_without_conflicting_prefix_keeps_existing_names() {
    let (mut package, part) =
        setup(r#"<root xmlns:x="urn:a" x:k="1"><target x:t="2"><x:item x:z="3"/></target></root>"#);
    package
        .xml_set(&part, "target/@{urn:b}id", Some("v"))
        .unwrap();

    let root = reparsed(&mut package, &part);
    assert_eq!(root.attributes.len(), 1);
    assert!(root.attributes[0].name.matches(Some("urn:a"), "k"));
    let target = root.child(None, "target").unwrap();
    let ids: Vec<_> = target
        .attributes
        .iter()
        .map(|a| (a.name.namespace.clone(), a.name.local.clone()))
        .collect();
    assert_eq!(
        ids,
        vec![
            (Some("urn:a".to_owned()), "t".to_owned()),
            (Some("urn:b".to_owned()), "id".to_owned()),
        ]
    );
    let item = target.child(Some("urn:a"), "item").unwrap();
    assert!(item.attributes[0].name.matches(Some("urn:a"), "z"));
}

#[test]
fn canonical_prefix_bound_to_another_uri_is_not_redeclared() {
    // `c` is the canonical chart prefix, but here an ancestor binds it to another URI that a
    // descendant relies on.
    let chart = "http://schemas.openxmlformats.org/drawingml/2006/chart";
    let (mut package, part) =
        setup(r#"<root xmlns:c="urn:other"><target><c:item/></target></root>"#);
    package
        .xml_set(&part, &format!("target/@{{{chart}}}id"), Some("v"))
        .unwrap();

    let root = reparsed(&mut package, &part);
    let target = root.child(None, "target").unwrap();
    assert!(target.attributes[0].name.matches(Some(chart), "id"));
    assert!(target.child(Some("urn:other"), "item").is_some());
}

#[test]
fn existing_prefix_for_the_uri_is_still_reused() {
    let (mut package, part) = setup(r#"<root xmlns:q="urn:b"><target/></root>"#);
    package
        .xml_set(&part, "target/@{urn:b}id", Some("v"))
        .unwrap();

    let root = reparsed(&mut package, &part);
    let target = root.child(None, "target").unwrap();
    assert!(target.ns_decls.is_empty());
    assert_eq!(target.attributes[0].name.prefix.as_deref(), Some("q"));
}
