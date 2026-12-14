//! Save must not drop an untouched package part that it cannot read.

use anyfiles_office::ooxml::ns::rel_type;
use anyfiles_office::ooxml::relationships::TargetMode;
use anyfiles_office::ooxml::{Limits, Package, PartName, ZipSource, ZipWriteOptions};
use anyfiles_office::xlsx::address::SheetCollision;
use anyfiles_office::xlsx::error::XlsxLimits;
use anyfiles_office::xlsx::types::{ExternalLinksMode, XlsxReadOptions, XlsxWriteOptions};
use anyfiles_office::xlsx::workbook::XlsxWorkbook;

const PAYLOAD: &[u8] = b"<?xml version=\"1.0\"?><extra>untouched optional part</extra>";
const REL_TYPE: &str = "http://example.com/relationships/extra";
const EXTRA_PART: &str = "/xl/extra/blob.xml";

/// Builds a workbook with an untouched optional part that the workbook part refers to. The ZIP
/// entry is stored without compression, so `corrupt` can break its CRC-32.
fn workbook_with_extra_part(corrupt: bool) -> Vec<u8> {
    workbook_with_part(corrupt, EXTRA_PART, REL_TYPE)
}

fn workbook_with_part(corrupt: bool, part: &str, rel_type: &str) -> Vec<u8> {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("S", SheetCollision::Error).unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let mut pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let target = part.strip_prefix("/xl/").unwrap().to_owned();
    let part = PartName::parse(part).unwrap();
    pkg.set_part_bytes(part, "application/xml", PAYLOAD.to_vec())
        .unwrap();
    let workbook = PartName::parse("/xl/workbook.xml").unwrap();
    pkg.part_rels_mut(&workbook)
        .unwrap()
        .add(rel_type, target, TargetMode::Internal);
    let mut bytes = pkg
        .save_to_bytes(&ZipWriteOptions {
            compression: 0,
            ..Default::default()
        })
        .unwrap();
    if corrupt {
        let pos = bytes
            .windows(PAYLOAD.len())
            .position(|w| w == PAYLOAD)
            .expect("stored payload present verbatim");
        bytes[pos + 20] ^= 0xFF;
    }
    bytes
}

#[test]
fn save_fails_when_an_untouched_part_cannot_be_read() {
    let bytes = workbook_with_extra_part(true);
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();

    let err = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap_err();
    assert!(err.message.contains(EXTRA_PART), "{err:?}");
}

#[test]
fn save_keeps_a_readable_untouched_part_and_its_relationship() {
    let bytes = workbook_with_extra_part(false);
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();

    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let pkg = Package::open(ZipSource::from_bytes(saved), Limits::default()).unwrap();
    let part = PartName::parse(EXTRA_PART).unwrap();
    assert_eq!(pkg.read_part_bytes(&part).unwrap(), PAYLOAD);
    let workbook = PartName::parse("/xl/workbook.xml").unwrap();
    let rels = pkg.part_rels(&workbook).unwrap();
    assert!(rels.all().iter().any(|r| r.rel_type == REL_TYPE));
}

#[test]
fn save_may_skip_an_unreadable_part_that_it_removes_on_purpose() {
    let bytes = workbook_with_part(
        true,
        "/xl/externalLinks/externalLink1.xml",
        rel_type::EXTERNAL_LINK,
    );
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();

    let options = XlsxWriteOptions {
        external_links: ExternalLinksMode::Remove,
        ..Default::default()
    };
    wb.save_to_bytes(&options).unwrap();
    assert!(wb.save_to_bytes(&XlsxWriteOptions::default()).is_err());
}

/// The ZIP entry and the relationship that targets it can spell the part name with different
/// letter casing; the intentional removal must still match.
#[test]
fn save_matches_a_removed_part_whose_relationship_differs_in_letter_casing() {
    let bytes = workbook_with_part(
        false,
        "/xl/externalLinks/ExternalLink1.xml",
        rel_type::EXTERNAL_LINK,
    );
    // Retarget the relationship to a spelling that differs from the ZIP entry name.
    let mut pkg = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    let workbook = PartName::parse("/xl/workbook.xml").unwrap();
    let rels = pkg.part_rels_mut(&workbook).unwrap();
    let id = rels
        .by_type(rel_type::EXTERNAL_LINK)
        .next()
        .unwrap()
        .id
        .clone();
    rels.by_id_mut(&id).unwrap().target = "externalLinks/externalLink1.xml".to_owned();
    let mut bytes = pkg
        .save_to_bytes(&ZipWriteOptions {
            compression: 0,
            ..Default::default()
        })
        .unwrap();
    let pos = bytes
        .windows(PAYLOAD.len())
        .position(|w| w == PAYLOAD)
        .expect("stored payload present verbatim");
    bytes[pos + 20] ^= 0xFF;
    let wb = XlsxWorkbook::open(ZipSource::from_bytes(bytes), &XlsxReadOptions::default()).unwrap();

    let options = XlsxWriteOptions {
        external_links: ExternalLinksMode::Remove,
        ..Default::default()
    };
    wb.save_to_bytes(&options).unwrap();
}

/// Opening reads the whole package once, so a budget that just fits the open leaves nothing for
/// the second read that the save makes of every untouched part.
#[test]
fn save_regenerates_document_properties_when_the_read_budget_is_spent() {
    let mut wb = XlsxWorkbook::new();
    wb.add_sheet("S", SheetCollision::Error).unwrap();
    let bytes = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();

    let open_with_budget = |max_expanded_bytes: u64| {
        let options = XlsxReadOptions {
            limits: XlsxLimits {
                max_expanded_bytes,
                ..Default::default()
            },
            ..Default::default()
        };
        XlsxWorkbook::open(ZipSource::from_bytes(bytes.clone()), &options)
    };
    let budget = (1..)
        .find(|n| open_with_budget(*n).is_ok())
        .expect("some budget opens the workbook");
    let wb = open_with_budget(budget).unwrap();

    let saved = wb.save_to_bytes(&XlsxWriteOptions::default()).unwrap();
    let pkg = Package::open(ZipSource::from_bytes(saved), Limits::default()).unwrap();
    let app = PartName::parse("/docProps/app.xml").unwrap();
    let xml = String::from_utf8(pkg.read_part_bytes(&app).unwrap()).unwrap();
    assert!(xml.contains("anyfiles"), "{xml}");
}

/// When the read budget is spent, the save cannot copy the workbook part and its relationships,
/// but a part that the options remove on purpose must not make the save fail.
#[test]
fn save_removes_external_links_on_purpose_when_the_read_budget_is_spent() {
    let bytes = workbook_with_part(
        false,
        "/xl/externalLinks/externalLink1.xml",
        rel_type::EXTERNAL_LINK,
    );
    let open_with_budget = |max_expanded_bytes: u64| {
        let options = XlsxReadOptions {
            limits: XlsxLimits {
                max_expanded_bytes,
                ..Default::default()
            },
            ..Default::default()
        };
        XlsxWorkbook::open(ZipSource::from_bytes(bytes.clone()), &options)
    };
    let budget = (1..)
        .find(|n| open_with_budget(*n).is_ok())
        .expect("some budget opens the workbook");
    let wb = open_with_budget(budget).unwrap();

    let options = XlsxWriteOptions {
        external_links: ExternalLinksMode::Remove,
        ..Default::default()
    };
    wb.save_to_bytes(&options).unwrap();
}
