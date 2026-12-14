//! Fragments returned by `xml_nodes` keep their expanded QNames when appended elsewhere.

use anyfiles_office::ooxml::ns::Dialect;
use anyfiles_office::ooxml::{Package, PartName};

fn setup(xml: &str) -> (Package, PartName) {
    let part = PartName::parse("probe.xml").unwrap();
    let mut package = Package::new(Dialect::Transitional);
    package
        .set_part_bytes(part.clone(), "application/xml", xml.as_bytes().to_vec())
        .unwrap();
    (package, part)
}

fn count(package: &mut Package, part: &PartName, path: &str) -> usize {
    package.xml_nodes(part, path).unwrap().len()
}

#[test]
fn no_namespace_fragment_survives_a_move_under_a_default_namespace() {
    let (mut package, part) =
        setup(r#"<root xmlns="urn:parent"><empty xmlns=""><leaf/></empty><dest/></root>"#);
    let fragment = package
        .xml_nodes(&part, "{}empty/{}leaf")
        .unwrap()
        .remove(0);
    package
        .xml_append(&part, "{urn:parent}dest", &fragment, None)
        .unwrap();

    assert_eq!(count(&mut package, &part, "{urn:parent}dest/{}leaf"), 1);
    assert_eq!(
        count(&mut package, &part, "{urn:parent}dest/{urn:parent}leaf"),
        0
    );
}

#[test]
fn appending_an_explicit_empty_default_keeps_no_namespace() {
    let (mut package, part) = setup(r#"<root xmlns="urn:parent"><dest/></root>"#);
    package
        .xml_append(&part, "{urn:parent}dest", r#"<leaf xmlns=""/>"#, None)
        .unwrap();

    assert_eq!(count(&mut package, &part, "{urn:parent}dest/{}leaf"), 1);
    assert_eq!(
        count(&mut package, &part, "{urn:parent}dest/{urn:parent}leaf"),
        0
    );
}

#[test]
fn prefixed_fragment_keeps_its_namespace() {
    let (mut package, part) = setup(
        r#"<root xmlns="urn:parent" xmlns:p="urn:child"><source><p:leaf/></source><dest/></root>"#,
    );
    let fragment = package
        .xml_nodes(&part, "{urn:parent}source/{urn:child}leaf")
        .unwrap()
        .remove(0);
    package
        .xml_append(&part, "{urn:parent}dest", &fragment, None)
        .unwrap();

    assert_eq!(
        count(&mut package, &part, "{urn:parent}dest/{urn:child}leaf"),
        1
    );
    assert_eq!(
        count(&mut package, &part, "{urn:parent}dest/{urn:parent}leaf"),
        0
    );
}

#[test]
fn fragments_without_any_default_undeclaration_are_unchanged() {
    let (mut package, part) = setup(r#"<root><item a="1"/></root>"#);
    assert_eq!(
        package.xml_nodes(&part, "item").unwrap(),
        [r#"<item a="1"/>"#]
    );

    // Same default namespace on both sides keeps the plain serialization.
    let (mut package, part) = setup(r#"<root xmlns="urn:parent"><item/></root>"#);
    let fragment = package
        .xml_nodes(&part, "{urn:parent}item")
        .unwrap()
        .remove(0);
    assert!(fragment.contains(r#"xmlns="urn:parent""#));
    assert!(!fragment.contains(r#"xmlns="""#));
}

#[test]
fn nested_no_namespace_descendants_keep_their_namespace() {
    let (mut package, part) = setup(
        r#"<root xmlns="urn:parent"><empty xmlns=""><leaf><inner/></leaf></empty><dest/></root>"#,
    );
    let fragment = package
        .xml_nodes(&part, "{}empty/{}leaf")
        .unwrap()
        .remove(0);
    package
        .xml_append(&part, "{urn:parent}dest", &fragment, None)
        .unwrap();
    assert_eq!(
        count(&mut package, &part, "{urn:parent}dest/{}leaf/{}inner"),
        1
    );
}
