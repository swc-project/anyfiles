//! Benchmarks of PDF inspection and page operations.
//!
//! Run them with `cargo bench -p anyfiles_pdf`. CI runs them on CodSpeed.
//!
//! The inputs are synthetic PDF files built at startup, so the benchmarks do
//! not need Git LFS fixtures or downloaded files.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::sync::{Arc, LazyLock};

use anyfiles_malloc as _;
use anyfiles_pdf::{
    CopyOptions, FormFields, MergeOptions, PageAngles, PageRange, Part, Password, RotateMode,
    SelectionItem, SplitBy, SplitOptions, WriteOptions, merge_pdfs, parse_page_ranges,
    read_pdf_info, remove_pages, resolve_selection, rotate_pages, select_pages, split_pdf,
};
use divan::{Bencher, black_box};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::xref::XrefType;
use lopdf::{
    Dictionary, Document, EncryptionState, EncryptionVersion, Object, ObjectId, Permissions,
    Stream, dictionary,
};

fn main() {
    divan::main();
}

const SMALL_PAGES: usize = 20;
const LARGE_PAGES: usize = 200;
const FORM_PAGES: usize = 20;
const ENCRYPTED_PASSWORD: &str = "bench-secret";

fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// Builds a realistic synthetic PDF with a 2-level page tree, compressed
/// content streams, shared font resources, internal link annotations,
/// document outlines, and page labels.
fn build_document(page_count: usize, object_streams: bool, password: Option<&str>) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let root_pages = doc.new_object_id();

    let font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font },
    });

    // Build pages in groups of 16 under intermediate `/Pages` nodes.
    let mut group_ids = Vec::new();
    let mut page_ids = Vec::with_capacity(page_count);
    for chunk_start in (0..page_count).step_by(16) {
        let chunk_end = (chunk_start + 16).min(page_count);
        let group_id = doc.new_object_id();
        let mut kids = Vec::with_capacity(chunk_end - chunk_start);
        for i in chunk_start..chunk_end {
            let text = format!(
                "BT /F1 12 Tf 72 720 Td (Benchmark page {i} of {page_count}) Tj \
                 0 -18 Td (Synthetic content stream for CodSpeed benchmarks.) Tj ET\n\
                 0.2 0.4 0.8 RG 1 w 72 680 468 20 re S\n"
            );
            let stream = Stream::new(
                dictionary! { "Filter" => "FlateDecode" },
                zlib_compress(text.as_bytes()),
            );
            let content = doc.add_object(stream);
            let mut page = dictionary! {
                "Type" => "Page",
                "Parent" => group_id,
                "Resources" => resources,
                "Contents" => content,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
                "CropBox" => vec![18.into(), 18.into(), 594.into(), 774.into()],
            };
            if i % 4 == 3 {
                page.set("Rotate", 90);
            }
            let page_id = doc.add_object(page);
            kids.push(Object::Reference(page_id));
            page_ids.push(page_id);
        }
        doc.objects.insert(
            group_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Parent" => root_pages,
                "Kids" => kids,
                "Count" => (chunk_end - chunk_start) as i64,
            }),
        );
        group_ids.push(Object::Reference(group_id));
    }

    doc.objects.insert(
        root_pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => group_ids,
            "Count" => page_count as i64,
        }),
    );

    // Add an internal link annotation on every page pointing to the next page.
    for (i, &page_id) in page_ids.iter().enumerate() {
        let target = page_ids[(i + 1) % page_count];
        let annot = doc.add_object(dictionary! {
            "Type" => "Annot",
            "Subtype" => "Link",
            "Rect" => vec![72.into(), 680.into(), 200.into(), 700.into()],
            "Dest" => vec![target.into(), Object::Name(b"Fit".to_vec())],
        });
        doc.get_dictionary_mut(page_id)
            .unwrap()
            .set("Annots", vec![Object::Reference(annot)]);
    }

    // Add outlines pointing to every 10th page.
    let outlines_root = doc.new_object_id();
    let outline_pages: Vec<usize> = (0..page_count).step_by(10).collect();
    let outline_ids: Vec<ObjectId> = outline_pages.iter().map(|_| doc.new_object_id()).collect();
    for (idx, (&outline_id, &page_idx)) in outline_ids.iter().zip(&outline_pages).enumerate() {
        let mut item = dictionary! {
            "Title" => Object::string_literal(format!("Chapter {}", idx + 1)),
            "Parent" => outlines_root,
            "Dest" => vec![page_ids[page_idx].into(), Object::Name(b"Fit".to_vec())],
        };
        if idx > 0 {
            item.set("Prev", outline_ids[idx - 1]);
        }
        if idx + 1 < outline_ids.len() {
            item.set("Next", outline_ids[idx + 1]);
        }
        doc.objects.insert(outline_id, Object::Dictionary(item));
    }
    doc.objects.insert(
        outlines_root,
        Object::Dictionary(dictionary! {
            "Type" => "Outlines",
            "First" => outline_ids[0],
            "Last" => *outline_ids.last().unwrap(),
            "Count" => outline_ids.len() as i64,
        }),
    );

    // Page labels: Roman numerals for the first 4 pages, decimal afterwards.
    let page_labels = doc.add_object(dictionary! {
        "Nums" => vec![
            0.into(),
            Object::Dictionary(dictionary! { "S" => "r" }),
            4.into(),
            Object::Dictionary(dictionary! { "S" => "D" }),
        ],
    });

    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => root_pages,
        "Outlines" => outlines_root,
        "PageLabels" => page_labels,
        "Lang" => Object::string_literal("en"),
    });
    let info = doc.add_object(dictionary! {
        "Title" => Object::string_literal("anyfiles PDF Benchmark"),
        "Author" => Object::string_literal("anyfiles"),
    });
    doc.trailer.set("Root", catalog);
    doc.trailer.set("Info", info);
    let id = Object::string_literal(b"0123456789abcdef".to_vec());
    doc.trailer.set("ID", vec![id.clone(), id]);

    if let Some(user) = password {
        let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
        let state = EncryptionState::try_from(EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: BTreeMap::from([(b"StdCF".to_vec(), filter)]),
            file_encryption_key: &[7; 32],
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: "owner",
            user_password: user,
            permissions: Permissions::all(),
        })
        .unwrap();
        doc.encrypt(&state).unwrap();
    }

    doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();

    if object_streams && password.is_none() {
        let options = CopyOptions {
            write: WriteOptions {
                object_streams: Some(true),
                ..WriteOptions::default()
            },
            ..CopyOptions::default()
        };
        let all = [SelectionItem::Range(PageRange::default())];
        out = select_pages(&out, &all, None, &options).unwrap();
    }
    out
}

/// Builds a PDF with interactive AcroForm fields (text inputs and checkboxes)
/// across `page_count` pages.
fn build_form_document(page_count: usize, value_prefix: &str) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages_root = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });

    let mut page_ids = Vec::with_capacity(page_count);
    let mut fields = Vec::with_capacity(page_count * 2);
    let mut calc_order = Vec::with_capacity(page_count);

    for i in 0..page_count {
        let content = doc.add_object(Stream::new(
            dictionary! { "Filter" => "FlateDecode" },
            zlib_compress(format!("BT /F1 12 Tf 72 720 Td (Form page {i}) Tj ET").as_bytes()),
        ));
        let page_id = doc.new_object_id();
        let text_field = doc.add_object(Dictionary::from_iter([
            ("Type", Object::Name(b"Annot".to_vec())),
            ("Subtype", Object::Name(b"Widget".to_vec())),
            ("P", page_id.into()),
            (
                "Rect",
                vec![72.into(), 650.into(), 272.into(), 670.into()].into(),
            ),
            ("FT", Object::Name(b"Tx".to_vec())),
            ("T", Object::string_literal(format!("field_{i}"))),
            ("V", Object::string_literal(format!("{value_prefix}_{i}"))),
        ]));
        let check_field = doc.add_object(Dictionary::from_iter([
            ("Type", Object::Name(b"Annot".to_vec())),
            ("Subtype", Object::Name(b"Widget".to_vec())),
            ("P", page_id.into()),
            (
                "Rect",
                vec![72.into(), 620.into(), 92.into(), 640.into()].into(),
            ),
            ("FT", Object::Name(b"Btn".to_vec())),
            ("T", Object::string_literal(format!("agree_{i}"))),
            ("V", Object::Name(b"Yes".to_vec())),
            ("AS", Object::Name(b"Yes".to_vec())),
        ]));
        doc.objects.insert(
            page_id,
            Object::Dictionary(dictionary! {
                "Type" => "Page",
                "Parent" => pages_root,
                "Contents" => content,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
                "Annots" => vec![Object::Reference(text_field), Object::Reference(check_field)],
            }),
        );
        page_ids.push(Object::Reference(page_id));
        fields.push(Object::Reference(text_field));
        fields.push(Object::Reference(check_field));
        calc_order.push(Object::Reference(text_field));
    }

    doc.objects.insert(
        pages_root,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => page_ids,
            "Count" => page_count as i64,
        }),
    );

    let acro_form = doc.add_object(dictionary! {
        "Fields" => fields,
        "CO" => calc_order,
        "DR" => dictionary! { "Font" => dictionary! { "Helv" => font } },
        "DA" => Object::string_literal("/Helv 12 Tf 0 g"),
    });
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_root,
        "AcroForm" => acro_form,
    });
    doc.trailer.set("Root", catalog);
    doc.reference_table.cross_reference_type = XrefType::CrossReferenceTable;
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

static SMALL_PDF: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let data = build_document(SMALL_PAGES, false, None);
    let info = read_pdf_info(&data, None).unwrap();
    assert_eq!(info.pages.len(), SMALL_PAGES);
    assert!(!info.encrypted);
    assert!(!info.repaired);
    data
});

static LARGE_CLASSIC_PDF: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let data = build_document(LARGE_PAGES, false, None);
    let info = read_pdf_info(&data, None).unwrap();
    assert_eq!(info.pages.len(), LARGE_PAGES);
    assert!(!info.repaired);
    data
});

static LARGE_PDF: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let data = build_document(LARGE_PAGES, true, None);
    let info = read_pdf_info(&data, None).unwrap();
    assert_eq!(info.pages.len(), LARGE_PAGES);
    assert!(!info.repaired);
    data
});

static ENCRYPTED_PDF: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let data = build_document(SMALL_PAGES, false, Some(ENCRYPTED_PASSWORD));
    let pw = Password::Text(ENCRYPTED_PASSWORD.to_owned());
    let info = read_pdf_info(&data, Some(&pw)).unwrap();
    assert_eq!(info.pages.len(), SMALL_PAGES);
    assert!(info.encrypted);
    assert!(!info.repaired);
    data
});

static FORM_A: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let data = build_form_document(FORM_PAGES, "alpha");
    let info = read_pdf_info(&data, None).unwrap();
    assert_eq!(info.pages.len(), FORM_PAGES);
    data
});

static FORM_B: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let data = build_form_document(FORM_PAGES, "beta");
    let info = read_pdf_info(&data, None).unwrap();
    assert_eq!(info.pages.len(), FORM_PAGES);
    data
});

#[derive(Clone, Copy, Debug)]
enum InfoInput {
    Small,
    LargeClassic,
    LargeObjectStreams,
    Encrypted,
}

impl InfoInput {
    const ALL: [Self; 4] = [
        Self::Small,
        Self::LargeClassic,
        Self::LargeObjectStreams,
        Self::Encrypted,
    ];

    fn data_and_password(self) -> (&'static [u8], Option<Password>) {
        match self {
            Self::Small => (&SMALL_PDF, None),
            Self::LargeClassic => (&LARGE_CLASSIC_PDF, None),
            Self::LargeObjectStreams => (&LARGE_PDF, None),
            Self::Encrypted => (
                &ENCRYPTED_PDF,
                Some(Password::Text(ENCRYPTED_PASSWORD.to_owned())),
            ),
        }
    }
}

/// Reads version, page count, page boxes, and rotations.
#[divan::bench(name = "pdf/read_info", args = InfoInput::ALL)]
fn read_info(bencher: Bencher, input: InfoInput) {
    let (data, password) = input.data_and_password();
    bencher.bench(|| read_pdf_info(black_box(data), password.as_ref()).unwrap());
}

/// Merges a 200-page PDF and a 20-page PDF using default compressed object streams.
#[divan::bench(name = "pdf/merge_two")]
fn merge_two(bencher: Bencher) {
    let sources: [&[u8]; 2] = [&LARGE_PDF, &SMALL_PDF];
    let parts = [
        Part {
            source: 0,
            ..Part::default()
        },
        Part {
            source: 1,
            ..Part::default()
        },
    ];
    let options = MergeOptions::default();
    let out = merge_pdfs(&sources, &parts, &options).unwrap();
    assert_eq!(
        read_pdf_info(&out, None).unwrap().pages.len(),
        LARGE_PAGES + SMALL_PAGES
    );
    bencher.bench(|| merge_pdfs(black_box(&sources), &parts, &options).unwrap());
}

/// Merges two PDFs using a classic cross-reference table (`object_streams = false`).
#[divan::bench(name = "pdf/merge_two_classic_xref")]
fn merge_two_classic_xref(bencher: Bencher) {
    let sources: [&[u8]; 2] = [&LARGE_PDF, &SMALL_PDF];
    let parts = [
        Part {
            source: 0,
            ..Part::default()
        },
        Part {
            source: 1,
            ..Part::default()
        },
    ];
    let options = MergeOptions {
        copy: CopyOptions {
            write: WriteOptions {
                object_streams: Some(false),
                ..WriteOptions::default()
            },
            ..CopyOptions::default()
        },
        base: None,
    };
    bencher.bench(|| merge_pdfs(black_box(&sources), &parts, &options).unwrap());
}

/// Merges two PDFs keeping the first document as the base document.
#[divan::bench(name = "pdf/merge_two_with_base")]
fn merge_two_with_base(bencher: Bencher) {
    let sources: [&[u8]; 2] = [&LARGE_PDF, &SMALL_PDF];
    let parts = [
        Part {
            source: 0,
            ..Part::default()
        },
        Part {
            source: 1,
            ..Part::default()
        },
    ];
    let options = MergeOptions {
        copy: CopyOptions::default(),
        base: Some(0),
    };
    bencher.bench(|| merge_pdfs(black_box(&sources), &parts, &options).unwrap());
}

/// Merges 10 distinct 20-page PDFs with per-part outline wrappers and rotation.
#[divan::bench(name = "pdf/merge_many")]
fn merge_many(bencher: Bencher) {
    let sources: Vec<&[u8]> = vec![SMALL_PDF.as_slice(); 10];
    let parts: Vec<Part> = (0..10)
        .map(|i| Part {
            source: i,
            rotate: if i % 2 == 1 { 90 } else { 0 },
            outline: Some(format!("Section {}", i + 1)),
            ..Part::default()
        })
        .collect();
    let options = MergeOptions::default();
    let out = merge_pdfs(&sources, &parts, &options).unwrap();
    assert_eq!(
        read_pdf_info(&out, None).unwrap().pages.len(),
        SMALL_PAGES * 10
    );
    bencher.bench(|| merge_pdfs(black_box(&sources), &parts, &options).unwrap());
}

/// Merges two interactive form PDFs with conflicting field names.
#[divan::bench(name = "pdf/merge_forms", args = [FormFields::Rename, FormFields::Join])]
fn merge_forms(bencher: Bencher, mode: FormFields) {
    let sources: [&[u8]; 2] = [&FORM_A, &FORM_B];
    let parts = [
        Part {
            source: 0,
            ..Part::default()
        },
        Part {
            source: 1,
            ..Part::default()
        },
    ];
    let options = MergeOptions {
        copy: CopyOptions {
            form_fields: mode,
            ..CopyOptions::default()
        },
        base: None,
    };
    let out = merge_pdfs(&sources, &parts, &options).unwrap();
    assert_eq!(
        read_pdf_info(&out, None).unwrap().pages.len(),
        FORM_PAGES * 2
    );
    bencher.bench(|| merge_pdfs(black_box(&sources), &parts, &options).unwrap());
}

/// Selects the first 10 pages from a 200-page PDF.
#[divan::bench(name = "pdf/select_first_10")]
fn select_first_10(bencher: Bencher) {
    let data = &*LARGE_PDF;
    let selection = [SelectionItem::Range(PageRange {
        start: Some(0),
        end: Some(10),
        step: None,
    })];
    let options = CopyOptions::default();
    let out = select_pages(data, &selection, None, &options).unwrap();
    assert_eq!(read_pdf_info(&out, None).unwrap().pages.len(), 10);
    bencher.bench(|| select_pages(black_box(data), &selection, None, &options).unwrap());
}

/// Selects every second page from a 200-page PDF.
#[divan::bench(name = "pdf/select_half_strided")]
fn select_half_strided(bencher: Bencher) {
    let data = &*LARGE_PDF;
    let selection = [SelectionItem::Range(PageRange {
        start: Some(0),
        end: None,
        step: Some(2),
    })];
    let options = CopyOptions::default();
    let out = select_pages(data, &selection, None, &options).unwrap();
    assert_eq!(
        read_pdf_info(&out, None).unwrap().pages.len(),
        LARGE_PAGES / 2
    );
    bencher.bench(|| select_pages(black_box(data), &selection, None, &options).unwrap());
}

/// Reverses all 200 pages of a PDF.
#[divan::bench(name = "pdf/select_reverse_all")]
fn select_reverse_all(bencher: Bencher) {
    let data = &*LARGE_PDF;
    let selection = [SelectionItem::Range(PageRange {
        start: None,
        end: None,
        step: Some(-1),
    })];
    let options = CopyOptions::default();
    bencher.bench(|| select_pages(black_box(data), &selection, None, &options).unwrap());
}

/// Selects 50 pages while skipping outlines and page labels.
#[divan::bench(name = "pdf/select_without_metadata")]
fn select_without_metadata(bencher: Bencher) {
    let data = &*LARGE_PDF;
    let selection = [SelectionItem::Range(PageRange {
        start: Some(0),
        end: Some(50),
        step: None,
    })];
    let options = CopyOptions {
        outlines: false,
        page_labels: false,
        ..CopyOptions::default()
    };
    bencher.bench(|| select_pages(black_box(data), &selection, None, &options).unwrap());
}

/// Selects 10 pages from an AES-256 encrypted PDF.
#[divan::bench(name = "pdf/select_encrypted")]
fn select_encrypted(bencher: Bencher) {
    let data = &*ENCRYPTED_PDF;
    let password = Password::Text(ENCRYPTED_PASSWORD.to_owned());
    let selection = [SelectionItem::Range(PageRange {
        start: Some(0),
        end: Some(10),
        step: None,
    })];
    let options = CopyOptions::default();
    let out = select_pages(data, &selection, Some(&password), &options).unwrap();
    assert_eq!(read_pdf_info(&out, None).unwrap().pages.len(), 10);
    bencher.bench(|| select_pages(black_box(data), &selection, Some(&password), &options).unwrap());
}

/// Removes 10 pages from a 200-page PDF.
#[divan::bench(name = "pdf/remove_10_pages")]
fn remove_10_pages(bencher: Bencher) {
    let data = &*LARGE_PDF;
    let selection = [SelectionItem::Range(PageRange {
        start: Some(10),
        end: Some(20),
        step: None,
    })];
    let options = WriteOptions::default();
    let out = remove_pages(data, &selection, None, &options).unwrap();
    assert_eq!(
        read_pdf_info(&out, None).unwrap().pages.len(),
        LARGE_PAGES - 10
    );
    bencher.bench(|| remove_pages(black_box(data), &selection, None, &options).unwrap());
}

/// Splits a 20-page PDF into 20 single-page PDFs.
#[divan::bench(name = "pdf/split_each_page")]
fn split_each_page(bencher: Bencher) {
    let data = &*SMALL_PDF;
    let options = SplitOptions {
        by: SplitBy::EachPage,
        document_data: false,
        ..SplitOptions::default()
    };
    let files = split_pdf(data, None, &options).unwrap();
    assert_eq!(files.len(), SMALL_PAGES);
    bencher.bench(|| split_pdf(black_box(data), None, &options).unwrap());
}

/// Splits a 200-page PDF into 10 chunks of 20 pages, with and without document data.
#[divan::bench(name = "pdf/split_every_20", args = [false, true])]
fn split_every_20(bencher: Bencher, document_data: bool) {
    let data = &*LARGE_PDF;
    let options = SplitOptions {
        by: SplitBy::Every(20),
        document_data,
        ..SplitOptions::default()
    };
    let files = split_pdf(data, None, &options).unwrap();
    assert_eq!(files.len(), LARGE_PAGES / 20);
    bencher.bench(|| split_pdf(black_box(data), None, &options).unwrap());
}

/// Splits a 200-page PDF by four explicit page ranges.
#[divan::bench(name = "pdf/split_ranges")]
fn split_ranges(bencher: Bencher) {
    let data = &*LARGE_PDF;
    let options = SplitOptions {
        by: SplitBy::Ranges(vec![
            vec![SelectionItem::Range(PageRange {
                start: Some(0),
                end: Some(25),
                step: None,
            })],
            vec![SelectionItem::Range(PageRange {
                start: Some(25),
                end: Some(100),
                step: None,
            })],
            vec![SelectionItem::Range(PageRange {
                start: Some(100),
                end: Some(175),
                step: None,
            })],
            vec![SelectionItem::Range(PageRange {
                start: Some(175),
                end: None,
                step: None,
            })],
        ]),
        document_data: false,
        ..SplitOptions::default()
    };
    let files = split_pdf(data, None, &options).unwrap();
    assert_eq!(files.len(), 4);
    bencher.bench(|| split_pdf(black_box(data), None, &options).unwrap());
}

/// Rotates all 200 pages by +90 degrees (`RotateMode::Add`).
#[divan::bench(name = "pdf/rotate_all_add")]
fn rotate_all_add(bencher: Bencher) {
    let data = &*LARGE_PDF;
    let angles = PageAngles::Uniform {
        angle: 90,
        pages: None,
    };
    let write = WriteOptions::default();
    let out = rotate_pages(data, &angles, RotateMode::Add, None, &write).unwrap();
    assert_eq!(read_pdf_info(&out, None).unwrap().pages[0].rotation, 90);
    bencher
        .bench(|| rotate_pages(black_box(data), &angles, RotateMode::Add, None, &write).unwrap());
}

/// Sets the rotation of every second page to 180 degrees (`RotateMode::Set`).
#[divan::bench(name = "pdf/rotate_subset_set")]
fn rotate_subset_set(bencher: Bencher) {
    let data = &*LARGE_PDF;
    let angles = PageAngles::Uniform {
        angle: 180,
        pages: Some(vec![SelectionItem::Range(PageRange {
            start: Some(0),
            end: None,
            step: Some(2),
        })]),
    };
    let write = WriteOptions::default();
    bencher
        .bench(|| rotate_pages(black_box(data), &angles, RotateMode::Set, None, &write).unwrap());
}

/// Rotates 50 pages specified by a `(page, angle)` map.
#[divan::bench(name = "pdf/rotate_map")]
fn rotate_map(bencher: Bencher) {
    let data = &*LARGE_PDF;
    let pairs: Vec<(i64, i64)> = (0..50).map(|i| (i * 4, ((i % 3) + 1) * 90)).collect();
    let angles = PageAngles::Map(pairs);
    let write = WriteOptions::default();
    bencher
        .bench(|| rotate_pages(black_box(data), &angles, RotateMode::Add, None, &write).unwrap());
}

/// Parses page range expressions in compact mode (without page count).
#[divan::bench(name = "pdf/parse_ranges_compact", args = ["1-3, 5, 8-", "1-100, x10-20, x50-60, r5-r1", "1-1000:odd"])]
fn parse_ranges_compact(bencher: Bencher, text: &str) {
    assert!(!parse_page_ranges(text, None).unwrap().is_empty());
    bencher.bench(|| parse_page_ranges(black_box(text), None).unwrap());
}

/// Parses and expands page range expressions against a 1000-page document.
#[divan::bench(name = "pdf/parse_ranges_expand_1000", args = ["1-3, 5, 8-", "1-500, x100-200, r20-r1", "1-1000:odd"])]
fn parse_ranges_expand_1000(bencher: Bencher, text: &str) {
    assert!(!parse_page_ranges(text, Some(1000)).unwrap().is_empty());
    bencher.bench(|| parse_page_ranges(black_box(text), Some(1000)).unwrap());
}

/// Resolves a selection of ranges against a 10,000-page document.
#[divan::bench(name = "pdf/resolve_selection_10k")]
fn resolve_selection_10k(bencher: Bencher) {
    let items = [
        SelectionItem::Range(PageRange {
            start: Some(0),
            end: Some(5000),
            step: Some(2),
        }),
        SelectionItem::Range(PageRange {
            start: Some(-1),
            end: Some(-2001),
            step: Some(-1),
        }),
    ];
    assert_eq!(resolve_selection(&items, 10_000).unwrap().len(), 4500);
    bencher.bench(|| resolve_selection(black_box(&items), 10_000).unwrap());
}
