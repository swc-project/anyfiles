//! The split of a document into several files: [`split_pdf`].

use crate::copy::Source;
use crate::error::{Error, Result};
use crate::load::{Password, guard, load};
use crate::merge::{CopyOptions, copy_one};
use crate::selection::{SelectionItem, resolve_selection};
use crate::write::resolve_write_params;

/// How [`split_pdf`] splits a document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SplitBy {
    /// One output file for each page.
    #[default]
    EachPage,
    /// One output file for each selection. Each selection must select one
    /// page or more.
    Ranges(Vec<Vec<SelectionItem>>),
    /// One output file for each `n` pages, in order. The last file can have
    /// fewer pages. `n` must not be 0.
    Every(usize),
}

/// The options of [`split_pdf`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SplitOptions {
    /// The copy options of each output.
    pub copy: CopyOptions,
    /// How to split the document.
    pub by: SplitBy,
    /// true: each output is [`select_pages`](crate::select_pages) of the
    /// input, with all of its document-level data. false: each output is a
    /// new document with only the data that belongs to its pages, as
    /// [`merge_pdfs`](crate::merge_pdfs) without a base document makes.
    pub document_data: bool,
}

/// Splits a PDF file into new PDF files.
///
/// The input is read and parsed once for all outputs. On a document with no
/// pages, a split without a page index returns no files.
///
/// # Errors
///
/// - [`ErrorKind::InvalidArgument`]: [`SplitBy::Every`] is 0,
///   [`SplitBy::Ranges`] is empty or has a selection that selects no pages
///   of a document that has pages, a range has a step of 0, or the write
///   options are not valid.
/// - [`ErrorKind::PageIndex`]: a page index of a selection is not in the
///   document.
/// - [`ErrorKind::Password`], [`ErrorKind::Unsupported`],
///   [`ErrorKind::Parse`]: as for [`read_pdf_info`](crate::read_pdf_info).
///
/// [`ErrorKind::InvalidArgument`]: crate::ErrorKind::InvalidArgument
/// [`ErrorKind::PageIndex`]: crate::ErrorKind::PageIndex
/// [`ErrorKind::Password`]: crate::ErrorKind::Password
/// [`ErrorKind::Unsupported`]: crate::ErrorKind::Unsupported
/// [`ErrorKind::Parse`]: crate::ErrorKind::Parse
pub fn split_pdf(
    data: &[u8],
    password: Option<&Password>,
    options: &SplitOptions,
) -> Result<Vec<Vec<u8>>> {
    match &options.by {
        SplitBy::Every(0) => {
            return Err(Error::invalid_argument(
                "the number of pages of each file must not be 0",
            ));
        }
        SplitBy::Ranges(ranges) if ranges.is_empty() => {
            return Err(Error::invalid_argument("the list of ranges is empty"));
        }
        _ => {}
    }
    resolve_write_params(&options.copy.write, None, &[], None)?;
    let loaded = load(data, password)?;
    guard(|| {
        let source = Source::new(&loaded);
        let page_count = source.pages.len();
        let outputs: Vec<Vec<usize>> = match &options.by {
            SplitBy::EachPage => (0..page_count).map(|page| vec![page]).collect(),
            SplitBy::Every(n) => (0..page_count)
                .collect::<Vec<_>>()
                .chunks(*n)
                .map(<[usize]>::to_vec)
                .collect(),
            SplitBy::Ranges(ranges) => {
                let mut outputs = Vec::with_capacity(ranges.len());
                for (index, range) in ranges.iter().enumerate() {
                    let pages = resolve_selection(range, page_count)?;
                    if pages.is_empty() && page_count > 0 {
                        return Err(Error::invalid_argument(format!(
                            "the range {index} selects no pages"
                        )));
                    }
                    outputs.push(pages);
                }
                if page_count == 0 {
                    // The zero-page rule: no files.
                    outputs.clear();
                }
                outputs
            }
        };
        outputs
            .into_iter()
            .map(|pages| copy_one(&source, pages, options.document_data, &options.copy))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use crate::selection::PageRange;
    use crate::test_pdf::PdfBuilder;

    /// Five pages, each with its own content `(page-N) Tj`, and a document
    /// information dictionary.
    fn five_pages() -> Vec<u8> {
        let mut builder = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R /Lang (en) >>")
            .object(
                2,
                "<< /Type /Pages /Kids [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R] /Count 5 >>",
            )
            .object(3, "<< /Title (Doc) >>");
        for page in 0..5 {
            builder = builder
                .object(
                    10 + page,
                    &format!(
                        "<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>",
                        20 + page
                    ),
                )
                .stream(20 + page, "", format!("(page-{page}) Tj").as_bytes());
        }
        builder.build("/Root 1 0 R /Info 3 0 R")
    }

    fn split(by: SplitBy, document_data: bool) -> Result<Vec<Vec<u8>>> {
        let options = SplitOptions {
            by,
            document_data,
            ..SplitOptions::default()
        };
        split_pdf(&five_pages(), None, &options)
    }

    /// The contents of the pages of each output.
    fn contents(outputs: &[Vec<u8>]) -> Vec<Vec<String>> {
        outputs
            .iter()
            .map(|out| {
                let loaded = load(out, None).unwrap();
                let doc = &loaded.document;
                loaded
                    .pages
                    .iter()
                    .map(|page| {
                        let page = doc.get_dictionary(page.id).unwrap();
                        let id = page.get(b"Contents").unwrap().as_reference().unwrap();
                        let content = &doc.get_object(id).unwrap().as_stream().unwrap().content;
                        String::from_utf8(content.clone()).unwrap()
                    })
                    .collect()
            })
            .collect()
    }

    fn index(i: i64) -> SelectionItem {
        SelectionItem::Index(i)
    }

    #[test]
    fn splits_into_one_file_for_each_page() {
        let outputs = split(SplitBy::EachPage, false).unwrap();
        assert_eq!(outputs.len(), 5);
        for (page, output) in contents(&outputs).iter().enumerate() {
            assert_eq!(output, &[format!("(page-{page}) Tj")]);
        }
        // A new document: no information dictionary, no language.
        let document = lopdf::Document::load_mem(&outputs[0]).unwrap();
        assert!(document.trailer.get(b"Info").is_err());
        assert!(!document.catalog().unwrap().has(b"Lang"));
        // Each output has only the content of its page.
        assert!(!outputs[0].windows(11).any(|w| w == b"(page-1) Tj"));

        let outputs = split(SplitBy::EachPage, true).unwrap();
        let document = lopdf::Document::load_mem(&outputs[0]).unwrap();
        assert!(document.trailer.get(b"Info").is_ok());
        assert!(document.catalog().unwrap().has(b"Lang"));
    }

    #[test]
    fn splits_every_n_pages() {
        let outputs = split(SplitBy::Every(2), false).unwrap();
        assert_eq!(
            contents(&outputs),
            [
                vec!["(page-0) Tj", "(page-1) Tj"],
                vec!["(page-2) Tj", "(page-3) Tj"],
                vec!["(page-4) Tj"],
            ]
        );
        assert_eq!(split(SplitBy::Every(9), false).unwrap().len(), 1);
        let error = split(SplitBy::Every(0), false).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
    }

    #[test]
    fn splits_by_ranges() {
        let ranges = vec![
            vec![index(-1), index(0)],
            vec![SelectionItem::Range(PageRange {
                start: Some(1),
                end: Some(3),
                step: None,
            })],
        ];
        let outputs = split(SplitBy::Ranges(ranges), false).unwrap();
        assert_eq!(
            contents(&outputs),
            [
                vec!["(page-4) Tj", "(page-0) Tj"],
                vec!["(page-1) Tj", "(page-2) Tj"],
            ]
        );
        let empty = SelectionItem::Range(PageRange {
            start: Some(3),
            end: Some(3),
            step: None,
        });
        let error = split(SplitBy::Ranges(vec![vec![index(0)], vec![empty]]), false).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        let error = split(SplitBy::Ranges(vec![vec![]]), false).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        let error = split(SplitBy::Ranges(vec![]), false).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        let error = split(SplitBy::Ranges(vec![vec![index(5)]]), false).unwrap_err();
        assert_eq!(
            error.kind(),
            &ErrorKind::PageIndex {
                page: 5,
                page_count: 5
            }
        );
    }

    #[test]
    fn splits_a_document_without_pages() {
        let empty = PdfBuilder::new("1.4")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [] /Count 0 >>")
            .build("/Root 1 0 R");
        let all = SelectionItem::Range(PageRange::default());
        for by in [
            SplitBy::EachPage,
            SplitBy::Every(3),
            SplitBy::Ranges(vec![vec![all], vec![]]),
        ] {
            let options = SplitOptions {
                by,
                ..SplitOptions::default()
            };
            assert!(split_pdf(&empty, None, &options).unwrap().is_empty());
        }
        let options = SplitOptions {
            by: SplitBy::Ranges(vec![vec![index(0)]]),
            ..SplitOptions::default()
        };
        let error = split_pdf(&empty, None, &options).unwrap_err();
        assert!(matches!(error.kind(), ErrorKind::PageIndex { .. }));
    }
}
