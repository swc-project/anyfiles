//! Comprehensive clean-room tests for `anyfiles_office::ooxml`.

use std::io::Write;

use chrono::{TimeZone, Utc};

use anyfiles_office::ooxml::content_types::ContentTypes;
use anyfiles_office::ooxml::ns::{self, CHART, Dialect, SPREADSHEETML, content_type, rel_type};
use anyfiles_office::ooxml::properties::{
    CoreProperties, CustomProperties, CustomPropertyValue, ExtendedProperties,
};
use anyfiles_office::ooxml::relationships::{Relationships, TargetMode};
use anyfiles_office::ooxml::xml::chars::{
    escape_excel_xstring, strip_discouraged_xml_chars, strip_illegal_xml_chars,
    unescape_excel_xstring,
};
use anyfiles_office::ooxml::xml::{
    QName, XmlDocument, XmlElement, XmlEvent, XmlNode, XmlReader, XmlReaderOptions, XmlWriter, path,
};
use anyfiles_office::ooxml::{
    ErrorKind, ErrorReason, Limits, Package, PackageBuilder, PackageReader, PartName, Spool,
    SpoolConfig, SpoolMode, Zip64Mode, ZipSource, ZipWriteOptions,
};

#[test]
fn part_name_normalization_and_relative_resolution() {
    let wb = PartName::parse("/xl/workbook.xml").unwrap();
    assert_eq!(wb.as_str(), "/xl/workbook.xml");
    assert_eq!(wb.to_zip_name(), "xl/workbook.xml");
    assert_eq!(wb.extension(), Some("xml"));
    assert_eq!(wb.rels_part().as_str(), "/xl/_rels/workbook.xml.rels");
    assert!(wb.rels_part().is_rels_part());
    assert!(!wb.is_rels_part());

    // Case-insensitive matching per ECMA-376 Part 2 §9.1.1.7.
    let wb_upper = PartName::parse("XL/WorkBook.XML").unwrap();
    assert!(wb.eq_ignore_ascii_case(&wb_upper));
    assert_eq!(wb.key(), wb_upper.key());

    // Relative target resolution.
    let sheet = wb.resolve_relative("worksheets/sheet1.xml").unwrap();
    assert_eq!(sheet.as_str(), "/xl/worksheets/sheet1.xml");

    let img = sheet.resolve_relative("../media/my%20image.png").unwrap();
    assert_eq!(img.as_str(), "/xl/media/my image.png");
    assert_eq!(img.relative_to(Some(&sheet)), "../media/my%20image.png");
    assert_eq!(sheet.relative_to(Some(&wb)), "worksheets/sheet1.xml");
    assert_eq!(wb.relative_to(None), "xl/workbook.xml");

    // Absolute target resolution.
    let styles = sheet.resolve_relative("/xl/styles.xml").unwrap();
    assert_eq!(styles.as_str(), "/xl/styles.xml");

    // Backslash normalization for Windows-authored targets.
    let ws2 = wb.resolve_relative("worksheets\\sheet2.xml").unwrap();
    assert_eq!(ws2.as_str(), "/xl/worksheets/sheet2.xml");

    // Security rejections.
    assert!(sheet.resolve_relative("../../../etc/passwd").is_err());
    assert!(PartName::parse("/xl/%2Fevil.xml").is_err());
    assert!(PartName::parse("/xl//sheet1.xml").is_err());
    assert!(PartName::parse("/xl/sheet1.").is_err());
    assert!(PartName::from_zip_entry("xl/").is_err());
}

/// A sink that counts bytes and keeps only the first bytes and a bounded tail.
struct HeadTailSink {
    len: u64,
    head: Vec<u8>,
    tail: Vec<u8>,
}

impl Write for HeadTailSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        const HEAD: usize = 256;
        const TAIL: usize = 4096;
        if self.head.len() < HEAD {
            let n = (HEAD - self.head.len()).min(buf.len());
            self.head.extend_from_slice(&buf[..n]);
        }
        self.tail
            .extend_from_slice(&buf[buf.len().saturating_sub(TAIL)..]);
        if self.tail.len() > 2 * TAIL {
            self.tail.drain(..self.tail.len() - TAIL);
        }
        self.len += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[test]
fn auto_zip64_publishes_streamed_parts_that_reach_the_classic_size_limit() {
    // A stored entry of exactly 4 GiB starts at a small offset and has no known size up front.
    let opts = ZipWriteOptions {
        compression: 0,
        zip64: Zip64Mode::Auto,
        ..Default::default()
    };
    let sink = HeadTailSink {
        len: 0,
        head: Vec::new(),
        tail: Vec::new(),
    };
    let mut builder = PackageBuilder::new(sink, Dialect::Transitional, opts).unwrap();
    let big = PartName::parse("/xl/big.bin").unwrap();
    let chunk = vec![0u8; 1 << 20];
    {
        let mut entry = builder.begin_part(&big, content_type::XML).unwrap();
        for _ in 0..4096 {
            entry.write_all(&chunk).unwrap();
        }
        entry.finish().unwrap();
    }
    let sink = builder.finish().unwrap();
    assert!(sink.len > 1 << 32);
    // The local header is the ZIP64 form (version 45) and the central directory has sizes.
    assert_eq!(&sink.head[..4], b"PK\x03\x04");
    assert_eq!(u16::from_le_bytes([sink.head[4], sink.head[5]]), 45);
    assert!(
        find(&sink.tail, b"PK\x06\x06").is_some(),
        "missing ZIP64 end of central directory"
    );
}

#[test]
fn auto_zip64_keeps_small_streamed_parts_in_classic_form() {
    let part = PartName::parse("/xl/small.xml").unwrap();
    let payload: Vec<u8> = (0..200_000u32).flat_map(|i| i.to_le_bytes()).collect();
    for compression in [0, 6] {
        let opts = ZipWriteOptions {
            compression,
            zip64: Zip64Mode::Auto,
            ..Default::default()
        };
        let mut builder =
            PackageBuilder::new(Vec::new(), Dialect::Transitional, opts.clone()).unwrap();
        // The entry ends before Auto must commit to a header, so it stays classic.
        builder
            .copy_part(&part, content_type::XML, &mut &payload[..])
            .unwrap();
        let bytes = builder.finish().unwrap();
        assert!(find(&bytes, b"PK\x06\x06").is_none());
        assert_eq!(u16::from_le_bytes([bytes[4], bytes[5]]), 20);
        let reopened = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
        assert_eq!(reopened.read_part_bytes(&part).unwrap(), payload);
    }
}

#[test]
fn auto_zip64_streams_parts_larger_than_the_probe_and_reads_them_back() {
    let part = PartName::parse("/xl/medium.xml").unwrap();
    let payload: Vec<u8> = (0..1_000_000u32).flat_map(|i| i.to_le_bytes()).collect();
    for compression in [0, 6] {
        let opts = ZipWriteOptions {
            compression,
            zip64: Zip64Mode::Auto,
            ..Default::default()
        };
        let mut builder = PackageBuilder::new(Vec::new(), Dialect::Transitional, opts).unwrap();
        {
            let mut entry = builder.begin_part(&part, content_type::XML).unwrap();
            for piece in payload.chunks(10_007) {
                entry.write_all(piece).unwrap();
            }
            entry.finish().unwrap();
        }
        let bytes = builder.finish().unwrap();
        let reopened = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
        assert_eq!(reopened.read_part_bytes(&part).unwrap(), payload);
    }
}

/// Builds a minimal package whose workbook relationships entry has the given file name.
fn package_with_rels_entry(rels_entry: &str) -> Vec<u8> {
    let mut zip =
        anyfiles_office::ooxml::zip::ZipPackageWriter::new(Vec::new(), ZipWriteOptions::default())
            .unwrap();
    let mut ct = ContentTypes::standard();
    ct.set_default("rels", content_type::RELATIONSHIPS);
    zip.write_entry(&PartName::content_types(), &ct.to_bytes().unwrap())
        .unwrap();
    zip.write_entry(
        &PartName::parse("/xl/workbook.xml").unwrap(),
        b"<workbook/>",
    )
    .unwrap();
    let mut rels = Relationships::new();
    rels.add(rel_type::STYLES, "styles.xml", TargetMode::Internal);
    zip.write_entry(
        &PartName::from_zip_entry(rels_entry).unwrap(),
        &rels.to_bytes().unwrap(),
    )
    .unwrap();
    zip.finish().unwrap()
}

#[test]
fn editing_relationships_of_a_part_with_any_rels_suffix_case_saves_one_entry() {
    for rels_entry in [
        "xl/_rels/workbook.xml.rels",
        "xl/_rels/workbook.xml.ReLs",
        "xl/_rels/workbook.xml.RELS",
        "xl/_RELS/workbook.xml.Rels",
    ] {
        let wb = PartName::parse("/xl/workbook.xml").unwrap();
        let mut pkg = Package::open(
            ZipSource::from_bytes(package_with_rels_entry(rels_entry)),
            Limits::default(),
        )
        .unwrap();
        pkg.part_rels_mut(&wb).unwrap().add(
            rel_type::THEME,
            "theme/theme1.xml",
            TargetMode::Internal,
        );
        let saved = pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap();

        let reopened =
            Package::open(ZipSource::from_bytes(saved), Limits::default()).expect(rels_entry);
        let rels_parts = reopened
            .part_names()
            .into_iter()
            .filter(|p| p.is_rels_part())
            .count();
        assert_eq!(rels_parts, 1, "{rels_entry}");
        let rels = reopened.part_rels(&wb).unwrap();
        assert_eq!(rels.len(), 2, "{rels_entry}");
        assert_eq!(
            reopened.read_part_bytes(&wb).unwrap(),
            b"<workbook/>",
            "{rels_entry}"
        );
    }
}

#[test]
fn part_name_parse_applies_segment_rules_to_decoded_segments() {
    for rejected in [
        "/xl/%2e%2e/evil.xml",
        "/xl/%2E/evil.xml",
        "/xl/sheet1%2E",
        "/xl/%2e%2e",
        "/xl/%00evil.xml",
        "/xl/a%3Fb.xml",
        "/xl/a%23b.xml",
        "/xl/a%5Cb.xml",
        "/xl/%2f/evil.xml",
    ] {
        assert!(
            PartName::parse(rejected).is_err(),
            "{rejected} must be rejected"
        );
    }

    // Every accepted name round-trips through the ZIP writer and reader.
    let encoded = PartName::parse("/xl/my%20data%2Bx.xml").unwrap();
    assert_eq!(encoded.as_str(), "/xl/my data+x.xml");
    let mut pkg = Package::new(Dialect::Transitional);
    pkg.set_part_bytes(encoded.clone(), content_type::XML, b"<a/>".to_vec())
        .unwrap();
    let bytes = pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap();
    let reopened = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    assert_eq!(reopened.read_part_bytes(&encoded).unwrap(), b"<a/>");
}

#[test]
fn writers_reject_ordinary_parts_with_reserved_manifest_names() {
    for reserved in [
        PartName::content_types(),
        PartName::package_rels(),
        PartName::parse("/[CONTENT_TYPES].xml").unwrap(),
    ] {
        let mut pkg = Package::new(Dialect::Transitional);
        let err = pkg
            .set_part_bytes(reserved.clone(), content_type::XML, b"<a/>".to_vec())
            .unwrap_err();
        assert_eq!(err.reason, Some(ErrorReason::InvalidPartName));
        let err = pkg
            .set_part_xml(
                reserved.clone(),
                content_type::XML,
                XmlDocument::parse(&b"<a/>"[..], 16).unwrap(),
            )
            .unwrap_err();
        assert_eq!(err.reason, Some(ErrorReason::InvalidPartName));

        let mut builder = PackageBuilder::new(
            Vec::new(),
            Dialect::Transitional,
            ZipWriteOptions::default(),
        )
        .unwrap();
        let err = builder
            .write_part(&reserved, content_type::XML, b"<a/>")
            .unwrap_err();
        assert_eq!(err.reason, Some(ErrorReason::InvalidPartName));
        assert!(builder.begin_part(&reserved, content_type::XML).is_err());
        let err = builder
            .copy_part(&reserved, content_type::XML, &mut &b"<a/>"[..])
            .unwrap_err();
        assert_eq!(err.reason, Some(ErrorReason::InvalidPartName));
    }

    // Ordinary parts and the generated manifests still produce a readable package.
    let mut builder = PackageBuilder::new(
        Vec::new(),
        Dialect::Transitional,
        ZipWriteOptions::default(),
    )
    .unwrap();
    builder.package_rels_mut().add(
        rel_type::OFFICE_DOCUMENT,
        "xl/workbook.xml",
        TargetMode::Internal,
    );
    let wb = PartName::parse("/xl/workbook.xml").unwrap();
    builder
        .write_part(&wb, content_type::XML, b"<workbook/>")
        .unwrap();
    let bytes = builder.finish().unwrap();
    let reopened = Package::open(ZipSource::from_bytes(bytes), Limits::default()).unwrap();
    assert_eq!(reopened.read_part_bytes(&wb).unwrap(), b"<workbook/>");
}

#[test]
fn properties_round_trip_subsecond_timestamps_without_losing_precision() {
    for text in [
        "2026-06-15T12:30:00.123456789Z",
        "2026-06-15T12:30:00.123456Z",
        "2026-06-15T12:30:00.000000001Z",
        "2026-06-15T12:30:00.12Z",
        "2026-06-15T12:30:00Z",
    ] {
        let ts = chrono::DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc);
        let core = CoreProperties {
            created: Some(ts),
            modified: Some(ts),
            last_printed: Some(ts),
            ..Default::default()
        };
        let core2 = CoreProperties::parse(&core.to_bytes().unwrap()[..], 64).unwrap();
        for read_back in [core2.created, core2.modified, core2.last_printed] {
            let read_back = read_back.unwrap();
            assert_eq!(read_back, ts, "{text}");
            assert_eq!(
                read_back.timestamp_subsec_nanos(),
                ts.timestamp_subsec_nanos(),
                "{text}"
            );
        }

        let mut custom = CustomProperties::new();
        custom.set("When", CustomPropertyValue::DateTime(ts), None);
        let bytes = custom.to_bytes(Dialect::Transitional).unwrap();
        let custom2 = CustomProperties::parse(&bytes[..], 64).unwrap();
        assert_eq!(custom2, custom, "{text}");
    }
}

#[test]
fn xml_reader_rejects_dtd_entities_and_malformed_input() {
    let cases = [
        // DTD / XXE
        "<!DOCTYPE foo [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]><root>&xxe;</root>",
        // Unknown entity
        "<root>&unknown;</root>",
        // Illegal XML 1.0 char reference (NUL and surrogate)
        "<root>&#0;</root>",
        "<root>&#xD800;</root>",
        // Mismatched tags
        "<a><b></a></b>",
        // Duplicate raw attributes
        "<a x=\"1\" x=\"2\"/>",
        // Duplicate expanded namespace attributes
        "<a xmlns:p=\"urn:test\" xmlns:q=\"urn:test\" p:x=\"1\" q:x=\"2\"/>",
        // Undeclared prefix
        "<p:a/>",
        // Prefix bound to empty URI in XML 1.0
        "<a xmlns:p=\"\"/>",
        // Comment with '--'
        "<a/><!-- bad -- comment -->",
        // ']]>' in character data
        "<a>hello]]>world</a>",
        // XML declaration not at position 0
        " <?xml version=\"1.0\"?><a/>",
        // Multiple root elements
        "<a/><b/>",
        // No root element
        "   ",
        // Unclosed element
        "<a><b>",
    ];

    for xml in cases {
        let err = XmlDocument::parse_slice(xml.as_bytes()).expect_err(xml);
        assert_eq!(err.kind, ErrorKind::Invalid, "xml={xml}");
        assert_eq!(err.reason, Some(ErrorReason::InvalidXml), "xml={xml}");
    }
}

#[test]
fn xml_reader_depth_limit() {
    let mut xml = String::new();
    for _ in 0..20 {
        xml.push_str("<a>");
    }
    for _ in 0..20 {
        xml.push_str("</a>");
    }
    let err = XmlDocument::parse(xml.as_bytes(), 10).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Limit);
    assert_eq!(err.reason, Some(ErrorReason::LimitExceeded));
}

#[test]
fn xml_reader_namespaces_normalization_and_encodings() {
    // Default namespace + unbinding + unprefixed attribute staying in no namespace
    // + attribute whitespace normalization preserving &#xA; / &#x9;
    let xml = concat!(
        "\u{FEFF}",
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>",
        "<root xmlns=\"urn:main\" xmlns:r=\"urn:rel\" a=\"line1\n\tline2&#xA;line3\" r:id=\"rId1\">",
        "<child xmlns=\"\" k=\"v\">A &amp; B\r\nC<![CDATA[x]]>D</child>",
        "</root>"
    );
    let doc = XmlDocument::parse_slice(xml.as_bytes()).unwrap();
    assert_eq!(doc.root.name.namespace.as_deref(), Some("urn:main"));
    assert_eq!(doc.root.attr("a"), Some("line1  line2\nline3"));
    assert_eq!(doc.root.attr_ns("urn:rel", "id"), Some("rId1"));

    let child = doc.root.child(None, "child").unwrap();
    assert_eq!(child.name.namespace, None);
    assert_eq!(child.attr("k"), Some("v"));
    assert_eq!(child.text_content(), "A & B\nCxD");

    // UTF-16LE with BOM.
    let utf16_src = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><r>hello Ω</r>";
    let mut utf16_le = vec![0xFF, 0xFE];
    for u in utf16_src.encode_utf16() {
        utf16_le.extend_from_slice(&u.to_le_bytes());
    }
    let doc16 = XmlDocument::parse_slice(&utf16_le).unwrap();
    assert_eq!(doc16.root.text_content(), "hello Ω");

    // ISO-8859-1 declared encoding.
    let mut latin1 = b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><r>caf".to_vec();
    latin1.push(0xE9); // 'é' in ISO-8859-1
    latin1.extend_from_slice(b"</r>");
    let doc_latin1 = XmlDocument::parse_slice(&latin1).unwrap();
    assert_eq!(doc_latin1.root.text_content(), "café");
}

#[test]
fn xml_streaming_across_large_buffer_boundaries() {
    // Build a >100 KiB XML document crossing multiple 32 KiB BufReader boundaries.
    let mut buf = Vec::new();
    let mut w = XmlWriter::new(&mut buf);
    w.write_xml_decl(Some(true)).unwrap();
    w.start_element("rows").unwrap().finish().unwrap();
    let row_count = 2_500usize;
    for i in 0..row_count {
        let mut r = w.start_element("r").unwrap();
        r.attr("i", &i.to_string()).unwrap();
        r.finish().unwrap();
        w.write_text(&format!("한국어-row-{i}-&-<test>")).unwrap();
        if i % 100 == 0 {
            w.write_comment("boundary comment").unwrap();
            w.write_cdata("cdata with ]]> split").unwrap();
        }
        w.end_element("r").unwrap();
    }
    w.end_element("rows").unwrap();
    assert!(buf.len() > 80_000);

    let mut reader = XmlReader::new(&buf[..], XmlReaderOptions::default()).unwrap();
    let mut seen_rows = 0usize;
    let mut seen_cdata = 0usize;
    let mut current_cdata = String::new();
    loop {
        match reader.next_event().unwrap() {
            XmlEvent::StartElement(se) if se.name.local == "r" => {
                assert_eq!(se.attr("i").unwrap().parse::<usize>().unwrap(), seen_rows);
                current_cdata.clear();
                seen_rows += 1;
            }
            XmlEvent::CData(c) => {
                current_cdata.push_str(&c);
            }
            XmlEvent::EndElement(name) if name.local == "r" => {
                if !current_cdata.is_empty() {
                    assert_eq!(current_cdata, "cdata with ]]> split");
                    seen_cdata += 1;
                }
            }
            XmlEvent::Eof => break,
            _ => {}
        }
    }
    assert_eq!(seen_rows, row_count);
    assert_eq!(seen_cdata, row_count / 100);
}

#[test]
fn excel_xstring_and_discouraged_chars() {
    let inputs = [
        "plain text",
        "with\x00null\x07bell\x1Funit",
        "literal _x000A_ stays literal",
        "double _x005F_x000A_ roundtrip",
        "emoji 😀 and 한국어",
    ];
    for s in inputs {
        let escaped = escape_excel_xstring(s);
        let decoded = unescape_excel_xstring(&escaped);
        assert_eq!(decoded, s, "escaped={escaped:?}");
    }
    // Surrogate pair escape decoding.
    assert_eq!(unescape_excel_xstring("_xD83D__xDE00_"), "😀");

    // Strip illegal vs discouraged XML 1.0 chars.
    let mixed = "ok\t\n\r\x00\x0B\u{007F}\u{0085}\u{009F}\u{FDD0}\u{FFFE}😀";
    assert_eq!(
        strip_illegal_xml_chars(mixed),
        "ok\t\n\r\u{007F}\u{0085}\u{009F}\u{FDD0}😀"
    );
    assert_eq!(strip_discouraged_xml_chars(mixed), "ok\t\n\r\u{0085}😀");
}

#[test]
fn xml_path_api_and_mce_resolution() {
    let chart_xml = format!(
        concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>",
            "<c:chartSpace xmlns:c=\"{}\" xmlns:a=\"{}\">",
            "<c:chart><c:plotArea><c:doughnutChart/></c:plotArea></c:chart>",
            "</c:chartSpace>"
        ),
        CHART,
        ns::DRAWINGML,
    );
    let mut doc = XmlDocument::parse_slice(chart_xml.as_bytes()).unwrap();

    // Matches the exact api-v19.md example:
    // sheet.xml('chart','Revenue chart').set('c:chart/c:plotArea/c:doughnutChart/c:firstSliceAng/@val','270')
    path::set(
        &mut doc.root,
        &[],
        "c:chart/c:plotArea/c:doughnutChart/c:firstSliceAng/@val",
        Some("270"),
        Dialect::Transitional,
    )
    .unwrap();

    assert_eq!(
        path::read(
            &doc.root,
            &[],
            "c:chart/c:plotArea/c:doughnutChart/c:firstSliceAng/@val",
            Dialect::Transitional,
        )
        .unwrap()
        .as_deref(),
        Some("270")
    );

    // Self-contained XML serialization injects inherited `xmlns:c`.
    let matched = path::nodes(
        &doc.root,
        &[],
        "c:chart/c:plotArea/c:doughnutChart/c:firstSliceAng",
        Dialect::Transitional,
    )
    .unwrap();
    assert_eq!(matched.len(), 1);
    let reparsed = XmlDocument::parse_slice(matched[0].as_bytes()).unwrap();
    assert!(reparsed.root.name.matches(Some(CHART), "firstSliceAng"));
    assert_eq!(reparsed.root.attr("val"), Some("270"));

    // Clark notation read works identically.
    let clark_path = format!(
        "{{{CHART}}}chart/{{{CHART}}}plotArea/{{{CHART}}}doughnutChart/{{{CHART}}}firstSliceAng/@val"
    );
    assert_eq!(
        path::read(&doc.root, &[], &clark_path, Dialect::Transitional)
            .unwrap()
            .as_deref(),
        Some("270")
    );

    // Append with canonical prefix & indexed selection.
    path::append(
        &mut doc.root,
        &[],
        "c:chart/c:plotArea/c:doughnutChart",
        "<c:ser><c:idx val=\"0\"/></c:ser>",
        Dialect::Transitional,
        None,
    )
    .unwrap();
    path::append(
        &mut doc.root,
        &[],
        "c:chart/c:plotArea/c:doughnutChart",
        "<c:ser><c:idx val=\"1\"/></c:ser>",
        Dialect::Transitional,
        None,
    )
    .unwrap();
    assert_eq!(
        path::read(
            &doc.root,
            &[],
            "c:chart/c:plotArea/c:doughnutChart/c:ser[2]/c:idx/@val",
            Dialect::Transitional,
        )
        .unwrap()
        .as_deref(),
        Some("1")
    );

    // Replace and delete.
    path::replace(
        &mut doc.root,
        &[],
        "c:chart/c:plotArea/c:doughnutChart/c:ser[1]",
        Some("<c:ser><c:idx val=\"9\"/></c:ser>"),
        Dialect::Transitional,
    )
    .unwrap();
    assert_eq!(
        path::read(
            &doc.root,
            &[],
            "c:chart/c:plotArea/c:doughnutChart/c:ser[1]/c:idx/@val",
            Dialect::Transitional,
        )
        .unwrap()
        .as_deref(),
        Some("9")
    );
    path::set(
        &mut doc.root,
        &[],
        "c:chart/c:plotArea/c:doughnutChart/c:firstSliceAng/@val",
        None,
        Dialect::Transitional,
    )
    .unwrap();
    assert_eq!(
        path::read(
            &doc.root,
            &[],
            "c:chart/c:plotArea/c:doughnutChart/c:firstSliceAng/@val",
            Dialect::Transitional,
        )
        .unwrap(),
        None
    );

    // MCE AlternateContent resolution.
    let mce_xml = format!(
        concat!(
            "<root xmlns=\"{}\" xmlns:mc=\"{}\" xmlns:x14=\"{}\">",
            "<mc:AlternateContent>",
            "<mc:Choice Requires=\"x14\"><x14:choiceVal>modern</x14:choiceVal></mc:Choice>",
            "<mc:Fallback><fallbackVal>legacy</fallbackVal></mc:Fallback>",
            "</mc:AlternateContent>",
            "</root>"
        ),
        SPREADSHEETML,
        ns::MC,
        ns::X14
    );
    let mce_doc = XmlDocument::parse_slice(mce_xml.as_bytes()).unwrap();
    let with_x14 = mce_doc.root.resolve_mce_children(&[], &[ns::X14]);
    assert_eq!(with_x14.len(), 1);
    assert_eq!(with_x14[0].name.local, "choiceVal");
    let without_x14 = mce_doc.root.resolve_mce_children(&[], &[]);
    assert_eq!(without_x14.len(), 1);
    assert_eq!(without_x14[0].name.local, "fallbackVal");
}

#[test]
fn content_types_relationships_and_properties_roundtrip() {
    let mut ct = ContentTypes::standard();
    ct.set_default("png", content_type::PNG);
    let wb_part = PartName::parse("/xl/workbook.xml").unwrap();
    ct.set_override(wb_part.clone(), content_type::WORKBOOK);
    let ct_bytes = ct.to_bytes().unwrap();
    let ct2 = ContentTypes::parse(&ct_bytes[..], 64).unwrap();
    assert_eq!(ct2.content_type_of(&wb_part), Some(content_type::WORKBOOK));
    assert_eq!(
        ct2.content_type_of(&PartName::parse("/xl/media/logo.PNG").unwrap()),
        Some(content_type::PNG)
    );

    // Relationships (Strict matching + External target safety).
    let mut rels = Relationships::new();
    let id1 = rels.add(
        ns::rel_type_for_dialect(rel_type::WORKSHEET, Dialect::Strict),
        "worksheets/sheet1.xml",
        TargetMode::Internal,
    );
    let id2 = rels.add(
        rel_type::HYPERLINK,
        "https://example.com/",
        TargetMode::External,
    );
    let rels_bytes = rels.to_bytes().unwrap();
    let rels2 = Relationships::parse(&rels_bytes[..], 64, &wb_part.rels_part()).unwrap();
    assert_eq!(rels2.first_by_type(rel_type::WORKSHEET).unwrap().id, id1);
    assert_eq!(
        rels2
            .by_id(&id1)
            .unwrap()
            .resolve_internal(Some(&wb_part))
            .unwrap()
            .as_str(),
        "/xl/worksheets/sheet1.xml"
    );
    // External relationships must never resolve as internal package parts.
    assert!(
        rels2
            .by_id(&id2)
            .unwrap()
            .resolve_internal(Some(&wb_part))
            .is_err()
    );

    // Core, Extended, and Custom properties round-trip.
    let ts = Utc.with_ymd_and_hms(2026, 6, 15, 12, 30, 0).unwrap();
    let core = CoreProperties {
        title: Some("Quarterly Report".to_owned()),
        creator: Some("Alice".to_owned()),
        created: Some(ts),
        modified: Some(ts),
        ..Default::default()
    };
    let core_bytes = core.to_bytes().unwrap();
    assert_eq!(CoreProperties::parse(&core_bytes[..], 64).unwrap(), core);

    let ext = ExtendedProperties {
        application: Some("anyfiles".to_owned()),
        app_version: Some("1.0".to_owned()),
        shared_doc: Some(false),
        doc_security: Some(0),
        ..Default::default()
    };
    let ext_bytes = ext.to_bytes(Dialect::Strict).unwrap();
    assert_eq!(ExtendedProperties::parse(&ext_bytes[..], 64).unwrap(), ext);

    let mut custom = CustomProperties::new();
    custom.set("IntVal", CustomPropertyValue::I4(42), None);
    custom.set("FloatVal", CustomPropertyValue::R8(42.5), None);
    custom.set("Flag", CustomPropertyValue::Bool(true), None);
    custom.set(
        "Region",
        CustomPropertyValue::String("APAC".to_owned()),
        Some("ReportRegion".to_owned()),
    );
    let custom_bytes = custom.to_bytes(Dialect::Transitional).unwrap();
    let custom2 = CustomProperties::parse(&custom_bytes[..], 64).unwrap();
    assert_eq!(custom2, custom);
}

#[test]
fn package_lossless_roundtrip_strict_signed_and_streaming() {
    // 1. Build a Strict OOXML package with PackageBuilder (streaming).
    let mut raw_bytes = Vec::new();
    let mut builder = PackageBuilder::new(
        &mut raw_bytes,
        Dialect::Strict,
        ZipWriteOptions {
            compression: 6,
            zip64: Zip64Mode::Always,
            ..Default::default()
        },
    )
    .unwrap();

    let wb_part = PartName::parse("/xl/workbook.xml").unwrap();
    let sheet_part = PartName::parse("/xl/worksheets/sheet1.xml").unwrap();
    let opaque_part = PartName::parse("/xl/customOpaque/blob.bin").unwrap();
    let opaque_payload = vec![0u8, 1, 2, 3, 255, 42, 99];

    builder.package_rels_mut().add(
        ns::rel_type_for_dialect(rel_type::OFFICE_DOCUMENT, Dialect::Strict),
        "xl/workbook.xml",
        TargetMode::Internal,
    );
    builder.part_rels_mut(&wb_part).add(
        ns::rel_type_for_dialect(rel_type::WORKSHEET, Dialect::Strict),
        "worksheets/sheet1.xml",
        TargetMode::Internal,
    );

    let wb_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <workbook xmlns=\"{}\" xmlns:r=\"{}\"><sheets><sheet name=\"Data\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>",
        ns::SPREADSHEETML_STRICT,
        ns::OFFICE_RELS_STRICT
    );
    builder
        .write_part(&wb_part, content_type::WORKBOOK, wb_xml.as_bytes())
        .unwrap();

    // Stream worksheet directly into ZIP entry.
    {
        let mut entry = builder
            .begin_part(&sheet_part, content_type::WORKSHEET)
            .unwrap();
        let mut xw = XmlWriter::new(&mut entry);
        xw.write_xml_decl(Some(true)).unwrap();
        let mut root = xw.start_element("worksheet").unwrap();
        root.ns(None, ns::SPREADSHEETML_STRICT).unwrap();
        root.finish().unwrap();
        xw.start_element("sheetData").unwrap().finish().unwrap();
        let mut row = xw.start_element("row").unwrap();
        row.attr("r", "1").unwrap();
        row.finish().unwrap();
        let mut c = xw.start_element("c").unwrap();
        c.attr("r", "A1").unwrap();
        c.attr("t", "n").unwrap();
        c.finish().unwrap();
        xw.start_element("v").unwrap().finish().unwrap();
        xw.write_text("12345").unwrap();
        xw.end_element("v").unwrap();
        xw.end_element("c").unwrap();
        xw.end_element("row").unwrap();
        xw.end_element("sheetData").unwrap();
        xw.end_element("worksheet").unwrap();
        entry.finish().unwrap();
    }

    builder
        .write_part(&opaque_part, "application/octet-stream", &opaque_payload)
        .unwrap();
    builder.finish().unwrap();

    // 2. Inspect via streaming PackageReader.
    let reader =
        PackageReader::open(ZipSource::from_bytes(raw_bytes.clone()), Limits::default()).unwrap();
    assert_eq!(reader.dialect(), Dialect::Strict);
    assert!(!reader.is_signed());
    assert_eq!(
        reader
            .resolve_package_rel(rel_type::OFFICE_DOCUMENT)
            .unwrap()
            .as_ref(),
        Some(&wb_part)
    );
    assert_eq!(
        reader.resolve_part_rel_by_id(&wb_part, "rId1").unwrap(),
        sheet_part
    );

    // 3. Edit via Package: modify workbook XML via QName path, attach binary part, preserve opaque part.
    let mut pkg = Package::open(ZipSource::from_bytes(raw_bytes), Limits::default()).unwrap();
    assert_eq!(pkg.dialect(), Dialect::Strict);
    pkg.xml_set(&wb_part, "s:sheets/s:sheet[1]/@name", Some("Renamed"))
        .unwrap();
    let img_part = pkg.allocate_part_name("xl/media", "image", "png");
    let img_rid = pkg
        .attach_part(
            &sheet_part,
            rel_type::IMAGE,
            img_part.clone(),
            content_type::PNG,
            vec![0x89, b'P', b'N', b'G'],
        )
        .unwrap();
    assert_eq!(pkg.related_part(&sheet_part, &img_rid).unwrap(), img_part);

    pkg.set_core_properties(&CoreProperties {
        creator: Some("Tester".to_owned()),
        ..Default::default()
    })
    .unwrap();

    // Save twice to verify snapshot repeatability and atomic file write.
    let saved1 = pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap();
    let saved2 = pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap();
    assert_eq!(saved1, saved2);

    let dir = tempfile::tempdir().unwrap();
    let out_path = dir.path().join("out.xlsx");
    pkg.save_to_file(&out_path, &ZipWriteOptions::default())
        .unwrap();

    // Reopen from disk and verify everything survived with Strict dialect preserved.
    let mut reopened =
        Package::open(ZipSource::from_path(&out_path).unwrap(), Limits::default()).unwrap();
    assert_eq!(reopened.dialect(), Dialect::Strict);
    assert_eq!(
        reopened
            .xml_read(&wb_part, "s:sheets/s:sheet[1]/@name")
            .unwrap()
            .as_deref(),
        Some("Renamed")
    );
    assert_eq!(
        reopened.read_part_bytes(&opaque_part).unwrap(),
        opaque_payload
    );
    assert_eq!(
        reopened.read_part_bytes(&img_part).unwrap(),
        vec![0x89, b'P', b'N', b'G']
    );
    assert_eq!(
        reopened
            .read_core_properties()
            .unwrap()
            .unwrap()
            .creator
            .as_deref(),
        Some("Tester")
    );

    // 4. Signed package rejects edits and saves.
    let mut signed = Package::new(Dialect::Transitional);
    signed.package_rels_mut().unwrap().add(
        rel_type::DIGITAL_SIGNATURE_ORIGIN,
        "_xmlsignatures/origin.sigs",
        TargetMode::Internal,
    );
    let signed_bytes = signed.save_to_bytes(&ZipWriteOptions::default()).unwrap();
    let mut opened_signed =
        Package::open(ZipSource::from_bytes(signed_bytes), Limits::default()).unwrap();
    assert!(opened_signed.is_signed());
    let edit_err = opened_signed.content_types_mut().unwrap_err();
    assert_eq!(edit_err.kind, ErrorKind::Unsupported);
    assert_eq!(edit_err.reason, Some(ErrorReason::SignedPackage));
    let save_err = opened_signed
        .save_to_bytes(&ZipWriteOptions::default())
        .unwrap_err();
    assert_eq!(save_err.reason, Some(ErrorReason::SignedPackage));
}

/// A source of `len` bytes that starts with a ZIP signature and has zeros
/// after it, so that no ZIP directory can be found.
struct SignatureReader;

impl rawzip::ReaderAt for SignatureReader {
    fn read_at(&self, buf: &mut [u8], offset: u64) -> std::io::Result<usize> {
        const SIGNATURE: &[u8] = b"PK\x03\x04";
        for (index, byte) in buf.iter_mut().enumerate() {
            let position = usize::try_from(offset + index as u64).ok();
            *byte = position
                .and_then(|position| SIGNATURE.get(position))
                .copied()
                .unwrap_or(0);
        }
        Ok(buf.len())
    }
}

#[test]
fn reads_the_header_of_a_source_longer_than_four_gibibytes() {
    // The length modulo 2^32 is 2, so a 32-bit length cannot hold the ZIP
    // signature.
    let len = (1u64 << 32) + 2;
    let limits = Limits {
        max_input_bytes: len,
        ..Limits::default()
    };
    let err = PackageReader::open(ZipSource::new(SignatureReader, len), limits)
        .err()
        .unwrap();
    assert_eq!(err.reason, Some(ErrorReason::InvalidZip));

    // The limit applies to the same source.
    let limits = Limits {
        max_input_bytes: len - 1,
        ..Limits::default()
    };
    let err = PackageReader::open(ZipSource::new(SignatureReader, len), limits)
        .err()
        .unwrap();
    assert_eq!(err.kind, ErrorKind::Limit);
}

#[test]
fn error_classification_budget_and_spool_directory() {
    // Empty input.
    let err = PackageReader::open(ZipSource::from_bytes(Vec::new()), Limits::default())
        .err()
        .unwrap();
    assert_eq!(err.reason, Some(ErrorReason::EmptyInput));

    // Plain text / unsupported format.
    let err = PackageReader::open(
        ZipSource::from_bytes(b"not a zip file".to_vec()),
        Limits::default(),
    )
    .err()
    .unwrap();
    assert_eq!(err.reason, Some(ErrorReason::UnsupportedFormat));

    // Corrupt ZIP with valid signature.
    let err = PackageReader::open(
        ZipSource::from_bytes(b"PK\x03\x04truncated".to_vec()),
        Limits::default(),
    )
    .err()
    .unwrap();
    assert_eq!(err.reason, Some(ErrorReason::InvalidZip));

    // Synthetic CFB with EncryptionInfo vs Legacy Workbook.
    let make_cfb = |entry_name: &str| -> Vec<u8> {
        let mut buf = vec![0u8; 1024];
        buf[..8].copy_from_slice(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1");
        buf[30..32].copy_from_slice(&9u16.to_le_bytes()); // 512-byte sector
        buf[48..52].copy_from_slice(&0u32.to_le_bytes()); // dir sector 0 -> offset 512
        let mut utf16: Vec<u16> = entry_name.encode_utf16().collect();
        utf16.push(0);
        for (i, u) in utf16.iter().enumerate() {
            buf[512 + i * 2..512 + i * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        let byte_len = (utf16.len() * 2) as u16;
        buf[512 + 64..512 + 66].copy_from_slice(&byte_len.to_le_bytes());
        buf
    };

    let enc_err = PackageReader::open(
        ZipSource::from_bytes(make_cfb("EncryptionInfo")),
        Limits::default(),
    )
    .err()
    .unwrap();
    assert_eq!(enc_err.reason, Some(ErrorReason::Encrypted));

    let xls_err = PackageReader::open(
        ZipSource::from_bytes(make_cfb("Workbook")),
        Limits::default(),
    )
    .err()
    .unwrap();
    assert_eq!(xls_err.reason, Some(ErrorReason::LegacyXls));

    // Expanded payload limit (zip-bomb protection).
    let mut pkg = Package::new(Dialect::Transitional);
    let big_part = PartName::parse("/xl/big.bin").unwrap();
    pkg.set_part_bytes(
        big_part.clone(),
        "application/octet-stream",
        vec![b'A'; 100_000],
    )
    .unwrap();
    let bytes = pkg.save_to_bytes(&ZipWriteOptions::default()).unwrap();
    assert!(bytes.len() < 5_000); // Highly compressed.
    let tight = Limits {
        max_expanded_bytes: 10_000,
        ..Default::default()
    };
    let bomb_err = PackageReader::open(ZipSource::from_bytes(bytes), tight)
        .err()
        .unwrap();
    assert_eq!(bomb_err.kind, ErrorKind::Limit);

    // Spool auto-spill into custom directory and nonexistent directory error.
    let tmp = tempfile::tempdir().unwrap();
    let mut spool = Spool::new(SpoolConfig {
        mode: SpoolMode::Auto,
        directory: Some(tmp.path().to_path_buf()),
        spill_threshold: Some(16),
    })
    .unwrap();
    spool.write_all(b"0123456789").unwrap();
    assert!(!spool.is_disk_backed());
    spool.write_all(b"0123456789").unwrap();
    assert!(spool.is_disk_backed());
    let mut read_back = Vec::new();
    std::io::Read::read_to_end(&mut spool.into_reader().unwrap(), &mut read_back).unwrap();
    assert_eq!(read_back, b"01234567890123456789");

    let missing_dir = tmp.path().join("does-not-exist");
    let bad_spool = Spool::new(SpoolConfig {
        mode: SpoolMode::Disk,
        directory: Some(missing_dir),
        spill_threshold: None,
    });
    assert!(bad_spool.is_err());

    // Add `XmlElement` schema ordering sanity check.
    let mut ws = XmlElement::new(QName::new(Some(SPREADSHEETML), None::<&str>, "worksheet"));
    let order = ["dimension", "sheetViews", "cols", "sheetData", "mergeCells"];
    ws.insert_child_ordered(
        XmlElement::new(QName::new(Some(SPREADSHEETML), None::<&str>, "sheetData")),
        &order,
    );
    ws.insert_child_ordered(
        XmlElement::new(QName::new(Some(SPREADSHEETML), None::<&str>, "mergeCells")),
        &order,
    );
    ws.insert_child_ordered(
        XmlElement::new(QName::new(Some(SPREADSHEETML), None::<&str>, "cols")),
        &order,
    );
    ws.insert_child_ordered(
        XmlElement::new(QName::new(Some(SPREADSHEETML), None::<&str>, "dimension")),
        &order,
    );
    let locals: Vec<&str> = ws.child_elements().map(|e| e.name.local.as_str()).collect();
    assert_eq!(locals, vec!["dimension", "cols", "sheetData", "mergeCells"]);
}

#[test]
fn zip_stored_mode_crc_verification_and_stream_source() {
    let mut pkg = Package::new(Dialect::Transitional);
    let part = PartName::parse("/xl/data.xml").unwrap();
    let payload = b"<?xml version=\"1.0\"?><data>hello stored world</data>".to_vec();
    pkg.set_part_bytes(part.clone(), content_type::XML, payload.clone())
        .unwrap();

    // Stored (compression = 0) + Zip64Mode::Never.
    let opts = ZipWriteOptions {
        compression: 0,
        zip64: Zip64Mode::Never,
        ..Default::default()
    };
    let bytes = pkg.save_to_bytes(&opts).unwrap();

    // Open via sequential Read stream (testing ZipSource::from_reader + SpoolMode::Memory).
    let src = ZipSource::from_reader(
        &bytes[..],
        Limits::default(),
        SpoolConfig {
            mode: SpoolMode::Memory,
            ..Default::default()
        },
    )
    .unwrap();
    let reader = PackageReader::open(src, Limits::default()).unwrap();
    assert_eq!(reader.read_part_bytes(&part).unwrap(), payload);

    // Flip a byte inside the stored payload and verify CRC-32 detection catches it.
    let mut corrupted = bytes.clone();
    let needle = b"hello stored world";
    let pos = corrupted
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("stored payload present verbatim");
    corrupted[pos] ^= 0xFF;

    let corrupted_reader =
        PackageReader::open(ZipSource::from_bytes(corrupted), Limits::default()).unwrap();
    let err = corrupted_reader.read_part_bytes(&part).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert_eq!(err.reason, Some(ErrorReason::InvalidZip));
}

#[test]
fn xml_start_tag_with_many_attributes_keeps_names_values_and_order() {
    const COUNT: usize = 40_000;
    let mut xml = String::from("<r xmlns:p=\"urn:p\" xmlns:q=\"urn:q\"");
    for i in 0..COUNT {
        let prefix = if i % 2 == 0 { "p:" } else { "" };
        xml.push_str(&format!(" {prefix}a{i}=\"v{i}\""));
    }
    xml.push_str("/>");

    let started = std::time::Instant::now();
    let doc = XmlDocument::parse_slice(xml.as_bytes()).unwrap();
    // Quadratic duplicate checks take about 30s here in a debug build.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "parsing {COUNT} unique attributes took {:?}",
        started.elapsed()
    );
    assert_eq!(doc.root.attributes.len(), COUNT);
    for (i, attr) in doc.root.attributes.iter().enumerate() {
        assert_eq!(attr.name.local, format!("a{i}"));
        assert_eq!(
            attr.name.namespace.as_deref(),
            (i % 2 == 0).then_some("urn:p")
        );
        assert_eq!(attr.value, format!("v{i}"));
    }

    // Duplicates are still found when the repeated name is far from the first use.
    let dup_raw = xml.replace("/>", " p:a0=\"x\"/>");
    let dup_expanded = xml
        .replace("/>", " q:a0=\"x\" />")
        .replace("xmlns:q=\"urn:q\"", "xmlns:q=\"urn:p\"");
    for bad in [dup_raw, dup_expanded] {
        let err = XmlDocument::parse_slice(bad.as_bytes()).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Invalid);
        assert_eq!(err.reason, Some(ErrorReason::InvalidXml));
    }
}

fn first_pi(xml: &str) -> (String, Option<String>) {
    let doc = XmlDocument::parse_slice(xml.as_bytes()).expect(xml);
    doc.root
        .children
        .iter()
        .find_map(|node| match node {
            XmlNode::ProcessingInstruction { target, data } => Some((target.clone(), data.clone())),
            _ => None,
        })
        .expect("processing instruction child")
}

#[test]
fn xml_reader_accepts_name_grammar_pi_targets() {
    // XML 1.0 PITarget is a `Name`, so ':' is allowed.
    assert_eq!(
        first_pi("<root><?vendor:instruction data?></root>"),
        ("vendor:instruction".to_owned(), Some("data".to_owned()))
    );
    // Non-ASCII name characters whose low byte equals an XML whitespace byte
    // (U+0120 and U+0420 both end in 0x20) stay inside the target.
    assert_eq!(
        first_pi("<root><?\u{120} payload?></root>"),
        ("\u{120}".to_owned(), Some("payload".to_owned()))
    );
    assert_eq!(
        first_pi("<root><?alpha\u{420}beta payload?></root>"),
        ("alpha\u{420}beta".to_owned(), Some("payload".to_owned()))
    );
    assert_eq!(
        first_pi("<root><?alpha beta?></root>"),
        ("alpha".to_owned(), Some("beta".to_owned()))
    );
    assert_eq!(
        first_pi("<root><?alpha?></root>"),
        ("alpha".to_owned(), None)
    );

    // The XML declaration and reserved targets keep their behavior.
    let doc = XmlDocument::parse_slice(b"<?xml version=\"1.0\"?><a:r xmlns:a=\"urn:t\"/>").unwrap();
    assert!(doc.decl.is_some());
    for xml in [
        "<root><?xml data?></root>",
        "<root><?XML data?></root>",
        "<root><?1bad data?></root>",
        "<root><? data?></root>",
    ] {
        assert!(
            XmlDocument::parse_slice(xml.as_bytes()).is_err(),
            "xml={xml}"
        );
    }
}

#[test]
fn xml_pi_targets_round_trip_through_writer() {
    for (target, data) in [
        ("vendor:instruction", "data"),
        ("alpha\u{120}beta", "payload"),
        ("\u{420}", "payload"),
        ("target", "data"),
    ] {
        let mut out = Vec::new();
        XmlWriter::new(&mut out)
            .write_pi(target, Some(data))
            .unwrap();
        assert_eq!(
            String::from_utf8(out.clone()).unwrap(),
            format!("<?{target} {data}?>")
        );

        let xml = format!("<root>{}</root>", String::from_utf8(out).unwrap());
        assert_eq!(
            first_pi(&xml),
            (target.to_owned(), Some(data.to_owned())),
            "xml={xml}"
        );
        let doc = XmlDocument::parse_slice(xml.as_bytes()).unwrap();
        let again = doc.to_bytes().unwrap();
        assert_eq!(again, xml.as_bytes(), "xml={xml}");
    }
}

#[test]
fn xml_writer_rejects_invalid_pi_parts() {
    let cases: [(&str, Option<&str>); 8] = [
        ("1invalid", None),
        ("", None),
        ("has space", None),
        ("xml", Some("data")),
        ("XmL", None),
        ("target\u{1}", None),
        ("target", Some("bad \u{1} data")),
        ("target", Some("a ?> b")),
    ];
    for (target, data) in cases {
        let mut out = Vec::new();
        let err = XmlWriter::new(&mut out)
            .write_pi(target, data)
            .expect_err(target);
        assert_eq!(err.kind, ErrorKind::Invalid, "target={target:?}");
        assert!(out.is_empty(), "no partial output for target={target:?}");
    }

    let mut out = Vec::new();
    XmlWriter::new(&mut out)
        .write_pi("target", Some("data"))
        .unwrap();
    assert_eq!(out, b"<?target data?>");
}

/// A `Read` that returns at most one byte per call.
struct OneByteReader<'a>(&'a [u8]);

impl std::io::Read for OneByteReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some((&first, rest)) = self.0.split_first() else {
            return Ok(0);
        };
        if buf.is_empty() {
            return Ok(0);
        }
        buf[0] = first;
        self.0 = rest;
        Ok(1)
    }
}

#[test]
fn xml_utf16_parses_across_short_reads() {
    let text = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><r>hello \u{3a9} \u{1f600}</r>";
    let mut le = vec![0xFF, 0xFE];
    let mut be = vec![0xFE, 0xFF];
    let mut le_no_bom = Vec::new();
    for unit in text.encode_utf16() {
        le.extend_from_slice(&unit.to_le_bytes());
        be.extend_from_slice(&unit.to_be_bytes());
        le_no_bom.extend_from_slice(&unit.to_le_bytes());
    }

    for bytes in [&le, &be, &le_no_bom] {
        let whole = XmlDocument::parse_slice(bytes).unwrap();
        let short = XmlDocument::parse(OneByteReader(bytes), 256).unwrap();
        assert_eq!(whole.to_bytes().unwrap(), short.to_bytes().unwrap());
        assert!(
            String::from_utf8(short.to_bytes().unwrap())
                .unwrap()
                .contains("<r>hello \u{3a9} \u{1f600}</r>")
        );

        // A truncated final code unit is still an error at real EOF.
        let truncated = &bytes[..bytes.len() - 1];
        assert!(XmlDocument::parse_slice(truncated).is_err());
        assert!(XmlDocument::parse(OneByteReader(truncated), 256).is_err());
    }
}
