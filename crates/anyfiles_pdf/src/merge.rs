//! The functions that copy pages to a new page list: [`merge_pdfs`],
//! [`select_pages`], and [`remove_pages`].

use std::collections::HashSet;

use crate::copy::{PartPlan, Plan, Source, copy_and_write};
use crate::error::{Error, Result};
use crate::load::{Loaded, Password, guard, load};
use crate::rotate::{RotateMode, check_angle};
use crate::selection::{SelectionItem, resolve_selection};
use crate::write::{WriteOptions, resolve_write_params};

/// What to do when a copied form field has the same full name as a field
/// from another input, or from another copy of the same page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FormFields {
    /// Adds `_2`, `_3`, and so on to the name of the later top-level field,
    /// so that the fields keep separate values.
    #[default]
    Rename,
    /// Makes the fields one field with the value of the first field.
    Join,
}

/// The options of each function that copies pages to a new page list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CopyOptions {
    /// The options of the output file.
    pub write: WriteOptions,
    /// The default of [`Part::outlines`]: copy the outline items that point
    /// at copied pages. Default: true.
    pub outlines: bool,
    /// true: each page keeps the label that it had in a labeled input.
    /// false: the output has no page labels, also with a base document.
    /// Default: true.
    pub page_labels: bool,
    /// What to do with form fields whose names conflict. Default:
    /// [`FormFields::Rename`].
    pub form_fields: FormFields,
}

impl Default for CopyOptions {
    fn default() -> Self {
        Self {
            write: WriteOptions::default(),
            outlines: true,
            page_labels: true,
            form_fields: FormFields::default(),
        }
    }
}

/// The pages of one input of [`merge_pdfs`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// The index of the PDF file in the `sources` of [`merge_pdfs`].
    pub source: usize,
    /// The pages to copy, in order. `None`: all pages.
    pub pages: Option<Vec<SelectionItem>>,
    /// An angle in degrees, clockwise, a multiple of 90.
    pub rotate: i64,
    /// How `rotate` changes the rotation of each copied page.
    pub rotate_mode: RotateMode,
    /// The password of the source. It applies to every part with the same
    /// source. `None`: the password that another part of the source gives,
    /// or the empty password.
    pub password: Option<Password>,
    /// Add an outline item with this title that points at the first copied
    /// page of this part. The outline items of the source that are copied
    /// with this part become its children. A part that copies no pages gets
    /// the item, without a destination, only when it has such children.
    pub outline: Option<String>,
    /// Copy the outline items of the source with this part. `None`:
    /// [`CopyOptions::outlines`]. For the base document, only the value of
    /// `parts[base]` counts.
    pub outlines: Option<bool>,
    /// true: this part is a separate copy of its source, as if it came from
    /// another file.
    pub separate: bool,
}

/// The options of [`merge_pdfs`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergeOptions {
    /// The copy options.
    pub copy: CopyOptions,
    /// The index in `parts` of the base document. A negative index counts
    /// from the end. `None`: a new document with only the data that belongs
    /// to the copied pages.
    pub base: Option<i64>,
}

/// Copies the pages of the parts, in order, to a new PDF file.
///
/// `sources` are the distinct PDF files; each part refers to one of them by
/// its index. The bindings decide the identity of a source: the same buffer
/// object or the same absolute path. Each source is parsed once, and the
/// copies of its pages share their content streams and resources. The parts
/// of a source that are not `separate` share one copy of its
/// document-level data, and their links point at the first occurrence of a
/// page; a `separate` part is a copy of its own.
///
/// With `base`, the output keeps all document-level data of the base
/// document (`parts[base]`, and, when it is not `separate`, every other part
/// of its source that is not `separate`). Without it, the output is a new
/// document with only the data that belongs to the copied pages, and no
/// document information dictionary.
///
/// A part whose selection selects no pages copies nothing. A document with
/// no pages is valid: on it, a selection without a page index selects no
/// pages. When every source has no pages, the output has no pages.
///
/// # Errors
///
/// - [`ErrorKind::InvalidArgument`]: `parts` is empty, the parts give no
///   pages (unless every source has no pages), a part refers to a source
///   that is not in `sources`, an angle is not a multiple of 90, `base` is
///   not an index of `parts`, two parts of one source give two different
///   passwords, a range has a step of 0, or the write options are not
///   valid.
/// - [`ErrorKind::PageIndex`]: a page index is not in its document.
/// - [`ErrorKind::Password`], [`ErrorKind::Unsupported`],
///   [`ErrorKind::Parse`]: as for [`read_pdf_info`](crate::read_pdf_info).
///
/// An error that belongs to one part has its index as
/// [`Error::input`]; an error of a source has the index of the first part
/// of that source. The argument errors that do not depend on the files are
/// reported before the files are read.
///
/// [`ErrorKind::InvalidArgument`]: crate::ErrorKind::InvalidArgument
/// [`ErrorKind::PageIndex`]: crate::ErrorKind::PageIndex
/// [`ErrorKind::Password`]: crate::ErrorKind::Password
/// [`ErrorKind::Unsupported`]: crate::ErrorKind::Unsupported
/// [`ErrorKind::Parse`]: crate::ErrorKind::Parse
pub fn merge_pdfs(sources: &[&[u8]], parts: &[Part], options: &MergeOptions) -> Result<Vec<u8>> {
    if parts.is_empty() {
        return Err(Error::invalid_argument("the list of inputs is empty"));
    }
    for (index, part) in parts.iter().enumerate() {
        if part.source >= sources.len() {
            return Err(Error::invalid_argument(format!(
                "the source {} is not in the {} sources",
                part.source,
                sources.len()
            ))
            .with_input(index));
        }
        check_angle(part.rotate).map_err(|error| error.with_input(index))?;
    }
    let base = options
        .base
        .map(|base| normalize_base(base, parts.len()))
        .transpose()?;
    // The checks of the write options that do not depend on the inputs.
    resolve_write_params(&options.copy.write, None, &[], None)?;
    let passwords = source_passwords(sources.len(), parts)?;

    // Each source that a part uses, in the order of its first part.
    let mut engine_index = vec![None; sources.len()];
    let mut loaded: Vec<Loaded> = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        if engine_index[part.source].is_some() {
            continue;
        }
        let password = passwords[part.source];
        let document = load(sources[part.source], password).map_err(|e| e.with_input(index))?;
        engine_index[part.source] = Some(loaded.len());
        loaded.push(document);
    }

    guard(|| {
        let sources: Vec<Source<'_>> = loaded.iter().map(Source::new).collect();
        let mut plans = Vec::with_capacity(parts.len());
        for (index, part) in parts.iter().enumerate() {
            let source = engine_index[part.source].unwrap_or_default();
            let page_count = sources[source].pages.len();
            let pages = match &part.pages {
                None => (0..page_count).collect(),
                Some(items) => {
                    resolve_selection(items, page_count).map_err(|e| e.with_input(index))?
                }
            };
            plans.push(PartPlan {
                source,
                pages,
                rotate: part.rotate,
                rotate_mode: part.rotate_mode,
                separate: part.separate,
                outline: part.outline.clone(),
                outlines: part.outlines.unwrap_or(options.copy.outlines),
            });
        }
        let no_pages = plans.iter().all(|plan| plan.pages.is_empty());
        if no_pages && sources.iter().any(|source| !source.pages.is_empty()) {
            return Err(Error::invalid_argument("the inputs give no pages"));
        }
        let plan = Plan {
            parts: &plans,
            base,
            page_labels: options.copy.page_labels,
            form_fields: options.copy.form_fields,
        };
        copy_and_write(&sources, plan, &options.copy.write)
    })
}

/// Makes a copy of the document with only the selected pages, in the order
/// of the selection.
///
/// Use it to extract, reorder, reverse, or duplicate pages. The output keeps
/// all document-level data: `select_pages(data, pages, password, options)`
/// is [`merge_pdfs`] with one part and the base document 0. On a document
/// with no pages, a selection without a page index writes a copy with no
/// pages, so `select_pages` with an empty range writes a decrypted copy of
/// any file.
///
/// # Errors
///
/// - [`ErrorKind::InvalidArgument`]: the selection selects no pages of a
///   document that has pages, a range has a step of 0, or the write options
///   are not valid.
/// - [`ErrorKind::PageIndex`]: a page index is not in the document.
/// - [`ErrorKind::Password`], [`ErrorKind::Unsupported`],
///   [`ErrorKind::Parse`]: as for [`read_pdf_info`](crate::read_pdf_info).
///
/// [`ErrorKind::InvalidArgument`]: crate::ErrorKind::InvalidArgument
/// [`ErrorKind::PageIndex`]: crate::ErrorKind::PageIndex
/// [`ErrorKind::Password`]: crate::ErrorKind::Password
/// [`ErrorKind::Unsupported`]: crate::ErrorKind::Unsupported
/// [`ErrorKind::Parse`]: crate::ErrorKind::Parse
pub fn select_pages(
    data: &[u8],
    pages: &[SelectionItem],
    password: Option<&Password>,
    options: &CopyOptions,
) -> Result<Vec<u8>> {
    select_with(data, password, options, |count| {
        resolve_selection(pages, count)
    })
}

/// Select pages with the one-based syntax of [`crate::parse_page_ranges`].
/// Resolve references to the last page against the same document that is copied.
///
/// # Errors
/// Returns the errors of [`crate::parse_page_ranges`] or [`select_pages`].
pub fn select_page_ranges(
    data: &[u8],
    text: &str,
    password: Option<&Password>,
    options: &CopyOptions,
) -> Result<Vec<u8>> {
    select_with(data, password, options, |count| {
        let pages = crate::parse_page_ranges(text, Some(count))?;
        resolve_selection(&pages, count)
    })
}

fn select_with(
    data: &[u8],
    password: Option<&Password>,
    options: &CopyOptions,
    select: impl FnOnce(usize) -> Result<Vec<usize>>,
) -> Result<Vec<u8>> {
    resolve_write_params(&options.write, None, &[], None)?;
    let loaded = load(data, password)?;
    guard(|| {
        let source = Source::new(&loaded);
        let page_count = source.pages.len();
        let pages = select(page_count)?;
        if pages.is_empty() && page_count > 0 {
            return Err(Error::invalid_argument("the selection selects no pages"));
        }
        copy_one(&source, pages, true, options)
    })
}

/// Removes the selected pages, and writes the result as a new PDF file.
///
/// The other pages keep their order. A page that the selection gives more
/// than once is removed once. The output keeps all document-level data, as
/// [`select_pages`] does. A selection that selects no pages changes nothing,
/// and the copy is written; so does a selection without a page index on a
/// document with no pages.
///
/// # Errors
///
/// - [`ErrorKind::InvalidArgument`]: the selection removes every page, a
///   range has a step of 0, or the write options are not valid.
/// - [`ErrorKind::PageIndex`]: a page index is not in the document.
/// - [`ErrorKind::Password`], [`ErrorKind::Unsupported`],
///   [`ErrorKind::Parse`]: as for [`read_pdf_info`](crate::read_pdf_info).
///
/// [`ErrorKind::InvalidArgument`]: crate::ErrorKind::InvalidArgument
/// [`ErrorKind::PageIndex`]: crate::ErrorKind::PageIndex
/// [`ErrorKind::Password`]: crate::ErrorKind::Password
/// [`ErrorKind::Unsupported`]: crate::ErrorKind::Unsupported
/// [`ErrorKind::Parse`]: crate::ErrorKind::Parse
pub fn remove_pages(
    data: &[u8],
    pages: &[SelectionItem],
    password: Option<&Password>,
    options: &WriteOptions,
) -> Result<Vec<u8>> {
    resolve_write_params(options, None, &[], None)?;
    let loaded = load(data, password)?;
    guard(|| {
        let source = Source::new(&loaded);
        let page_count = source.pages.len();
        let removed: HashSet<usize> = resolve_selection(pages, page_count)?.into_iter().collect();
        if page_count > 0 && removed.len() == page_count {
            return Err(Error::invalid_argument(
                "the selection removes every page of the document",
            ));
        }
        let kept = (0..page_count)
            .filter(|index| !removed.contains(index))
            .collect();
        // `remove_pages` keeps the outline and the page labels of the
        // remaining pages.
        let options = CopyOptions {
            write: options.clone(),
            ..CopyOptions::default()
        };
        copy_one(&source, kept, true, &options)
    })
}

/// Copies `pages` of one source, with the source as the base document when
/// `base` is true.
pub(crate) fn copy_one(
    source: &Source<'_>,
    pages: Vec<usize>,
    base: bool,
    options: &CopyOptions,
) -> Result<Vec<u8>> {
    let parts = [PartPlan {
        source: 0,
        pages,
        rotate: 0,
        rotate_mode: RotateMode::Add,
        separate: false,
        outline: None,
        outlines: options.outlines,
    }];
    let plan = Plan {
        parts: &parts,
        base: base.then_some(0),
        page_labels: options.page_labels,
        form_fields: options.form_fields,
    };
    copy_and_write(std::slice::from_ref(source), plan, &options.write)
}

/// Normalizes the `base` index: a negative index counts from the end.
fn normalize_base(base: i64, count: usize) -> Result<usize> {
    let count_i = i128::try_from(count).unwrap_or(i128::MAX);
    let index = i128::from(base);
    let index = if index < 0 { index + count_i } else { index };
    usize::try_from(index)
        .ok()
        .filter(|&index| index < count)
        .ok_or_else(|| {
            Error::invalid_argument(format!(
                "the base index {base} is not in the {count} inputs"
            ))
        })
}

/// The password of each source: the one that its parts give. Two different
/// passwords for one source are an invalid argument of the later part.
fn source_passwords(source_count: usize, parts: &[Part]) -> Result<Vec<Option<&Password>>> {
    let mut passwords: Vec<Option<&Password>> = vec![None; source_count];
    for (index, part) in parts.iter().enumerate() {
        let Some(password) = &part.password else {
            continue;
        };
        match &mut passwords[part.source] {
            Some(first) if *first != password => {
                return Err(Error::invalid_argument(
                    "two inputs of the same source give different passwords",
                )
                .with_input(index));
            }
            slot => *slot = Some(password),
        }
    }
    Ok(passwords)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use crate::selection::PageRange;
    use crate::test_pdf::{PdfBuilder, simple_pdf};

    fn no_pages() -> Vec<u8> {
        PdfBuilder::new("1.4")
            .object(1, "<< /Type /Catalog /Pages 2 0 R /Lang (de) >>")
            .object(2, "<< /Type /Pages /Kids [] /Count 0 >>")
            .build("/Root 1 0 R")
    }

    fn part(source: usize, pages: Option<Vec<SelectionItem>>) -> Part {
        Part {
            source,
            pages,
            ..Part::default()
        }
    }

    fn all_range() -> Vec<SelectionItem> {
        vec![SelectionItem::Range(PageRange::default())]
    }

    fn merge_error(sources: &[&[u8]], parts: &[Part], base: Option<i64>) -> Error {
        let options = MergeOptions {
            base,
            ..MergeOptions::default()
        };
        merge_pdfs(sources, parts, &options).unwrap_err()
    }

    fn page_count(data: &[u8]) -> usize {
        crate::read_pdf_info(data, None).unwrap().pages.len()
    }

    #[test]
    fn has_defaults() {
        let options = CopyOptions::default();
        assert!(options.outlines);
        assert!(options.page_labels);
        assert_eq!(options.form_fields, FormFields::Rename);
        assert_eq!(options.write, WriteOptions::default());
    }

    #[test]
    fn checks_the_arguments() {
        let data = simple_pdf();
        let error = merge_error(&[&data], &[], None);
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        assert_eq!(error.input(), None);

        let error = merge_error(&[&data], &[part(0, None), part(1, None)], None);
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        assert_eq!(error.input(), Some(1));

        let parts = [
            part(0, None),
            Part {
                rotate: 45,
                ..part(0, None)
            },
        ];
        let error = merge_error(&[&data], &parts, None);
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        assert_eq!(error.input(), Some(1));

        for base in [2, -3, i64::MAX, i64::MIN] {
            let error = merge_error(&[&data], &[part(0, None), part(0, None)], Some(base));
            assert_eq!(error.kind(), &ErrorKind::InvalidArgument, "{base}");
            assert_eq!(error.input(), None);
        }
        let options = MergeOptions {
            copy: CopyOptions {
                write: WriteOptions {
                    object_streams: Some(true),
                    version: Some("1.4".to_owned()),
                },
                ..CopyOptions::default()
            },
            base: None,
        };
        let error = merge_pdfs(&[&data], &[part(0, None)], &options).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
    }

    #[test]
    fn checks_the_arguments_before_the_files() {
        let error = merge_error(&[b"not a pdf"], &[part(1, None)], None);
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        let error = merge_error(&[b"not a pdf"], &[part(0, None)], Some(1));
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        let error = merge_error(&[b"not a pdf"], &[part(0, None)], None);
        assert_eq!(error.kind(), &ErrorKind::Parse);
        assert_eq!(error.input(), Some(0));
    }

    #[test]
    fn reports_the_input_of_an_error() {
        let data = simple_pdf();
        let bad: &[u8] = b"%PDF-1.7 broken";
        // A source error has the index of the first part of the source.
        let parts = [part(0, None), part(1, None), part(0, None), part(1, None)];
        let error = merge_error(&[&data, bad], &parts, None);
        assert_eq!(error.kind(), &ErrorKind::Parse);
        assert_eq!(error.input(), Some(1));
        // A page index error has the index of its part.
        let parts = [part(0, None), part(0, Some(vec![SelectionItem::Index(-2)]))];
        let error = merge_error(&[&data], &parts, None);
        assert_eq!(
            error.kind(),
            &ErrorKind::PageIndex {
                page: -2,
                page_count: 1
            }
        );
        assert_eq!(error.input(), Some(1));
    }

    #[test]
    fn takes_one_password_for_each_source() {
        let data = simple_pdf();
        let with = |password: &str| Part {
            password: Some(Password::Text(password.to_owned())),
            ..part(0, None)
        };
        // The same password twice, or once, is fine (the file is not
        // encrypted, so the password is ignored).
        let options = MergeOptions::default();
        merge_pdfs(&[&data], &[with("a"), part(0, None), with("a")], &options).unwrap();
        let error = merge_error(&[&data], &[with("a"), part(0, None), with("b")], None);
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        assert_eq!(error.input(), Some(2));
        let bytes = Part {
            password: Some(Password::Bytes(b"a".to_vec())),
            ..part(0, None)
        };
        let error = merge_error(&[&data], &[with("a"), bytes], None);
        assert_eq!(error.input(), Some(1));
        // Different sources can have different passwords.
        let other = Part {
            source: 1,
            ..with("b")
        };
        merge_pdfs(&[&data, &data], &[with("a"), other], &options).unwrap();
    }

    #[test]
    fn applies_the_selection_rules() {
        let data = simple_pdf();
        let empty = Some(Vec::new());
        // A part that selects no pages copies nothing.
        let out = merge_pdfs(
            &[&data],
            &[part(0, empty.clone()), part(0, None)],
            &MergeOptions::default(),
        )
        .unwrap();
        assert_eq!(page_count(&out), 1);
        // Parts that give no pages.
        let error = merge_error(&[&data], &[part(0, empty.clone())], Some(0));
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        let error = select_pages(&data, &[], None, &CopyOptions::default()).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        let error = select_pages(
            &data,
            &[SelectionItem::Index(1)],
            None,
            &CopyOptions::default(),
        )
        .unwrap_err();
        assert_eq!(
            error.kind(),
            &ErrorKind::PageIndex {
                page: 1,
                page_count: 1
            }
        );
    }

    #[test]
    fn copies_documents_without_pages() {
        let empty = no_pages();
        let out = select_pages(&empty, &all_range(), None, &CopyOptions::default()).unwrap();
        assert_eq!(page_count(&out), 0);
        let document = lopdf::Document::load_mem(&out).unwrap();
        assert_eq!(
            document
                .catalog()
                .unwrap()
                .get(b"Lang")
                .unwrap()
                .as_str()
                .unwrap(),
            b"de"
        );
        let error = select_pages(
            &empty,
            &[SelectionItem::Index(0)],
            None,
            &CopyOptions::default(),
        )
        .unwrap_err();
        assert_eq!(
            error.kind(),
            &ErrorKind::PageIndex {
                page: 0,
                page_count: 0
            }
        );
        for base in [None, Some(1)] {
            let options = MergeOptions {
                base,
                ..MergeOptions::default()
            };
            let parts = [
                part(0, None),
                part(1, Some(all_range())),
                part(0, Some(vec![])),
            ];
            let out = merge_pdfs(&[&empty, &empty], &parts, &options).unwrap();
            assert_eq!(page_count(&out), 0);
        }
        // A source with pages makes an output without pages an error.
        let data = simple_pdf();
        let error = merge_error(
            &[&empty, &data],
            &[part(0, None), part(1, Some(vec![]))],
            None,
        );
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
    }

    #[test]
    fn removes_pages() {
        let data = crate::test_pdf::PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>")
            .object(4, "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>")
            .object(5, "<< /Type /Page /Parent 2 0 R /Contents 8 0 R >>")
            .stream(6, "", b"(page-0) Tj")
            .stream(7, "", b"(page-1) Tj")
            .stream(8, "", b"(page-2) Tj")
            .build("/Root 1 0 R");
        let remove =
            |pages: Vec<SelectionItem>| remove_pages(&data, &pages, None, &WriteOptions::default());
        let contents = |out: &[u8]| -> Vec<Vec<u8>> {
            let loaded = load(out, None).unwrap();
            loaded
                .pages
                .iter()
                .map(|page| {
                    let page = loaded.document.get_dictionary(page.id).unwrap();
                    let id = page.get(b"Contents").unwrap().as_reference().unwrap();
                    let stream = loaded.document.get_object(id).unwrap();
                    stream.as_stream().unwrap().content.clone()
                })
                .collect()
        };
        let out = remove(vec![SelectionItem::Index(-1)]).unwrap();
        assert_eq!(contents(&out), [b"(page-0) Tj", b"(page-1) Tj"]);
        // Duplicates are removed once, and the order stays.
        let out = remove(vec![SelectionItem::Index(1), SelectionItem::Index(-2)]).unwrap();
        assert_eq!(contents(&out), [b"(page-0) Tj", b"(page-2) Tj"]);
        // No pages: the copy is written unchanged.
        let out = remove(vec![]).unwrap();
        assert_eq!(contents(&out).len(), 3);
        let range = SelectionItem::Range(PageRange {
            start: Some(5),
            ..PageRange::default()
        });
        assert_eq!(contents(&remove(vec![range]).unwrap()).len(), 3);
        // Every page.
        let error = remove(all_range()).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        let error = remove(vec![SelectionItem::Index(3)]).unwrap_err();
        assert_eq!(
            error.kind(),
            &ErrorKind::PageIndex {
                page: 3,
                page_count: 3
            }
        );
        // A document without pages.
        let empty = no_pages();
        let out = remove_pages(&empty, &all_range(), None, &WriteOptions::default()).unwrap();
        assert_eq!(page_count(&out), 0);
        let error = remove_pages(
            &empty,
            &[SelectionItem::Index(0)],
            None,
            &WriteOptions::default(),
        )
        .unwrap_err();
        assert!(matches!(error.kind(), ErrorKind::PageIndex { .. }));
    }

    #[test]
    fn normalizes_the_base_index() {
        assert_eq!(normalize_base(0, 3).unwrap(), 0);
        assert_eq!(normalize_base(-1, 3).unwrap(), 2);
        assert_eq!(normalize_base(-3, 3).unwrap(), 0);
        assert!(normalize_base(3, 3).is_err());
        assert!(normalize_base(-4, 3).is_err());
        assert!(normalize_base(0, 0).is_err());
    }
}
