//! Keeps the published format identifiers stable.
//!
//! The bindings expose `family/identifier` to JavaScript and Python, so a
//! published identifier must not change or go away. `published_formats.txt`
//! lists every identifier. Add a line for a new format; never edit or remove
//! a line.

use anyfiles::supported_formats;

const PUBLISHED: &str = include_str!("published_formats.txt");

fn current() -> Vec<String> {
    supported_formats()
        .into_iter()
        .map(|format| format!("{}/{}", format.family(), format.as_str()))
        .collect()
}

#[test]
fn published_identifiers_still_exist() {
    let current = current();
    let missing: Vec<&str> = PUBLISHED
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter(|line| !current.iter().any(|id| id == line))
        .collect();
    assert!(
        missing.is_empty(),
        "published format identifiers were renamed or removed: {missing:?}. The bindings expose them; restore them"
    );
}

#[test]
fn every_identifier_is_listed() {
    let unlisted: Vec<String> = current()
        .into_iter()
        .filter(|id| !PUBLISHED.lines().any(|line| line == id))
        .collect();
    assert!(
        unlisted.is_empty(),
        "add these lines to crates/anyfiles/tests/published_formats.txt: {unlisted:?}"
    );
}

#[test]
fn identifiers_are_lowercase_and_unique() {
    let current = current();
    for id in &current {
        assert_eq!(id, &id.to_lowercase(), "use a lowercase identifier: {id}");
        assert_eq!(
            current.iter().filter(|other| *other == id).count(),
            1,
            "duplicate identifier: {id}"
        );
    }
    for format in supported_formats() {
        assert!(!format.extensions().is_empty());
        for extension in format.extensions() {
            assert!(
                !extension.starts_with('.') && *extension == extension.to_lowercase(),
                "write the extension of {format} in lowercase without a dot: {extension}"
            );
        }
        assert!(
            format.mime_type().contains('/'),
            "invalid MIME type of {format}"
        );
    }
}
