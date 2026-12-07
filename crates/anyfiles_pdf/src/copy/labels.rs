//! Page labels (§5 "Page labels" in the design).
//!
//! The engine reads the page labels of each source once
//! ([`PageLabels::read`]): a label is a numbering style (`/S`), a prefix
//! (`/P`), and a number, which is the start value (`/St`) of its range plus
//! the position of the page in the range. Pages before the first range of
//! the number tree have the label that viewers show for them: their page
//! number in decimal.
//!
//! When `page_labels` is true and a copied page comes from a labeled
//! source, the output has `/PageLabels` ([`Copier::page_labels`]): each page
//! from a labeled source keeps its label, and each page from a source
//! without labels gets its 1-based output page number as a decimal label.
//! The output number tree has one range for each run of pages whose labels
//! continue each other, so it reproduces the labels exactly and stays
//! compact. The writer of the output decides the labels of the base
//! document the same way, so `remove_pages` keeps the labels of the other
//! pages.

use lopdf::{Dictionary, Document, Object, StringFormat};

use super::trees::number_tree;
use super::{Copier, Occurrence};
use crate::tree::{get, resolve};

/// A range of page labels.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Range {
    /// The index of the first page of the range.
    start: usize,
    /// The numbering style, or `None` for labels with only a prefix.
    style: Option<Vec<u8>>,
    prefix: Vec<u8>,
    /// The number of the first page of the range, 1 or more.
    first: i64,
}

/// The page labels of a source.
#[derive(Debug, Default)]
pub(crate) struct PageLabels {
    /// The ranges, sorted by `start`. The first one starts at 0.
    ranges: Vec<Range>,
}

/// The label of a page: its style, its prefix, and its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Label<'l> {
    style: Option<&'l [u8]>,
    prefix: &'l [u8],
    number: i64,
}

impl Label<'_> {
    /// true when `self` is the label after `previous` in one range.
    fn continues(&self, previous: &Label<'_>) -> bool {
        self.style == previous.style
            && self.prefix == previous.prefix
            && (self.style.is_none() || Some(self.number) == previous.number.checked_add(1))
    }
}

/// The decimal label of a page from a source without labels.
const DECIMAL: &[u8] = b"D";

impl PageLabels {
    /// Reads the page labels of a document, or `None` when it has none.
    pub(crate) fn read(doc: &Document, catalog: Option<&Dictionary>) -> Option<Self> {
        let root = catalog?.get(b"PageLabels").ok()?;
        let mut ranges = Vec::new();
        for (start, value) in number_tree(doc, root) {
            let (Ok(start), Object::Dictionary(dict)) =
                (usize::try_from(start), resolve(doc, value).1)
            else {
                continue;
            };
            let style = match get(doc, dict, b"S") {
                Some(Object::Name(style)) => Some(style.clone()),
                _ => None,
            };
            let prefix = match get(doc, dict, b"P") {
                Some(Object::String(prefix, _)) => prefix.clone(),
                _ => Vec::new(),
            };
            let first = match get(doc, dict, b"St") {
                Some(Object::Integer(first)) => (*first).max(1),
                _ => 1,
            };
            ranges.push(Range {
                start,
                style,
                prefix,
                first,
            });
        }
        if ranges.is_empty() {
            return None;
        }
        if ranges.first().is_some_and(|range| range.start > 0) {
            ranges.insert(
                0,
                Range {
                    start: 0,
                    style: Some(DECIMAL.to_vec()),
                    prefix: Vec::new(),
                    first: 1,
                },
            );
        }
        Some(Self { ranges })
    }

    /// The label of the page `index`.
    fn label(&self, index: usize) -> Option<Label<'_>> {
        let position = self.ranges.partition_point(|range| range.start <= index);
        let range = self.ranges.get(position.checked_sub(1)?)?;
        let offset = i64::try_from(index - range.start).unwrap_or(i64::MAX);
        Some(Label {
            style: range.style.as_deref(),
            prefix: &range.prefix,
            number: range.first.saturating_add(offset),
        })
    }
}

impl Copier<'_, '_> {
    /// The output `/PageLabels`, or `None` when no copied page comes from a
    /// labeled source.
    pub(super) fn page_labels(&self, occurrences: &[Occurrence<'_>]) -> Option<Dictionary> {
        let labeled = |occurrence: &Occurrence<'_>| self.source(occurrence.scope).labels.as_ref();
        if !occurrences.iter().any(|o| labeled(o).is_some()) {
            return None;
        }
        let mut nums = Vec::new();
        let mut previous: Option<Label<'_>> = None;
        for (position, occurrence) in occurrences.iter().enumerate() {
            let number = i64::try_from(position)
                .unwrap_or(i64::MAX)
                .saturating_add(1);
            let label = labeled(occurrence)
                .and_then(|labels| labels.label(occurrence.index))
                .unwrap_or(Label {
                    style: Some(DECIMAL),
                    prefix: b"",
                    number,
                });
            if previous.is_some_and(|previous| label.continues(&previous)) {
                previous = Some(label);
                continue;
            }
            let mut range = Dictionary::new();
            if let Some(style) = label.style {
                range.set("S", Object::Name(style.to_vec()));
                if label.number != 1 {
                    range.set("St", Object::Integer(label.number));
                }
            }
            if !label.prefix.is_empty() {
                range.set(
                    "P",
                    Object::String(label.prefix.to_vec(), StringFormat::Literal),
                );
            }
            nums.push(Object::Integer(i64::try_from(position).unwrap_or(i64::MAX)));
            nums.push(Object::Dictionary(range));
            previous = Some(label);
        }
        let mut tree = Dictionary::new();
        tree.set("Nums", Object::Array(nums));
        Some(tree)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Output, merge, part, select};
    use super::*;
    use crate::merge::{CopyOptions, MergeOptions, merge_pdfs};
    use crate::selection::SelectionItem;
    use crate::test_pdf::PdfBuilder;
    use crate::{SplitOptions, WriteOptions, remove_pages, split_pdf};

    /// A document with `count` pages and the catalog entries `catalog`.
    fn document(count: u32, catalog: &str, objects: &[(u32, &str)]) -> Vec<u8> {
        let kids: Vec<String> = (0..count).map(|i| format!("{} 0 R", 100 + i)).collect();
        let mut builder = PdfBuilder::new("1.7")
            .object(1, &format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"))
            .object(
                2,
                &format!(
                    "<< /Type /Pages /Kids [{}] /Count {count} /MediaBox [0 0 10 10] >>",
                    kids.join(" ")
                ),
            );
        for i in 0..count {
            builder = builder.object(100 + i, "<< /Type /Page /Parent 2 0 R >>");
        }
        for &(number, body) in objects {
            builder = builder.object(number, body);
        }
        builder.build("/Root 1 0 R")
    }

    /// Four pages labeled `i`, `ii`, `A-5`, `A-6`.
    fn labeled() -> Vec<u8> {
        document(
            4,
            "/PageLabels << /Nums [0 << /S /r >> 2 << /S /D /P (A-) /St 5 >>] >>",
            &[],
        )
    }

    fn roman(mut n: i64) -> String {
        let table = [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ];
        let mut text = String::new();
        for (value, digits) in table {
            while n >= value {
                text.push_str(digits);
                n -= value;
            }
        }
        text
    }

    /// The label of each page of an output as a viewer shows it, and the
    /// number of ranges. `None` when the output has no page labels.
    fn labels(data: &[u8]) -> Option<(Vec<String>, usize)> {
        let output = Output::new(data);
        let tree = output.catalog_entry(b"PageLabels")?.as_dict().unwrap();
        let nums = tree.get(b"Nums").unwrap().as_array().unwrap();
        let ranges: Vec<(usize, &Dictionary)> = nums
            .chunks(2)
            .map(|pair| {
                (
                    pair[0].as_i64().unwrap() as usize,
                    pair[1].as_dict().unwrap(),
                )
            })
            .collect();
        assert_eq!(ranges[0].0, 0);
        let texts = (0..output.pages.len())
            .map(|index| {
                let &(start, range) = ranges.iter().rev().find(|(s, _)| *s <= index).unwrap();
                let first = range.get(b"St").map_or(1, |st| st.as_i64().unwrap());
                let number = first + (index - start) as i64;
                let prefix = range
                    .get(b"P")
                    .map(|p| String::from_utf8_lossy(p.as_str().unwrap()).into_owned())
                    .unwrap_or_default();
                let digits = match range.get(b"S").ok().map(|s| s.as_name().unwrap()) {
                    Some(b"D") => number.to_string(),
                    Some(b"r") => roman(number),
                    Some(b"R") => roman(number).to_uppercase(),
                    Some(b"a") => ((b'a' + (number - 1) as u8) as char).to_string(),
                    None => String::new(),
                    Some(other) => panic!("style {other:?}"),
                };
                prefix + &digits
            })
            .collect();
        Some((texts, ranges.len()))
    }

    fn texts(labels: &[&str], ranges: usize) -> Option<(Vec<String>, usize)> {
        Some((labels.iter().map(|&s| s.to_owned()).collect(), ranges))
    }

    #[test]
    fn keeps_the_labels_of_copied_pages() {
        let data = labeled();
        assert_eq!(
            labels(&select(&data, &[0, 1, 2, 3])),
            texts(&["i", "ii", "A-5", "A-6"], 2)
        );
        assert_eq!(
            labels(&select(&data, &[3, 0, 1, 2, 2])),
            texts(&["A-6", "i", "ii", "A-5", "A-5"], 4)
        );
        // `remove_pages` keeps the labels of the other pages.
        let out = remove_pages(
            &data,
            &[SelectionItem::Index(1)],
            None,
            &WriteOptions::default(),
        )
        .unwrap();
        assert_eq!(labels(&out), texts(&["i", "A-5", "A-6"], 2));
        let out = remove_pages(
            &data,
            &[SelectionItem::Index(2)],
            None,
            &WriteOptions::default(),
        )
        .unwrap();
        assert_eq!(labels(&out), texts(&["i", "ii", "A-6"], 2));
    }

    #[test]
    fn labels_the_pages_of_unlabeled_inputs() {
        let (data, plain) = (labeled(), document(2, "", &[]));
        let out = merge(
            &[&plain, &data],
            &[part(0, &[0, 1]), part(1, &[0, 1, 2])],
            None,
        );
        assert_eq!(labels(&out), texts(&["1", "2", "i", "ii", "A-5"], 3));
        let out = merge(
            &[&data, &plain],
            &[part(0, &[3]), part(1, &[0, 1])],
            Some(1),
        );
        assert_eq!(labels(&out), texts(&["A-6", "2", "3"], 2));
        // No labeled input: no labels.
        let out = merge(&[&plain, &data], &[part(0, &[0, 1]), part(0, &[1])], None);
        assert_eq!(labels(&out), None);
        // The labeled input has no copied page.
        let out = merge(&[&plain, &data], &[part(0, &[0]), part(1, &[])], Some(1));
        assert_eq!(labels(&out), None);
    }

    #[test]
    fn writes_no_labels_when_the_option_is_false() {
        let data = labeled();
        let options = MergeOptions {
            copy: CopyOptions {
                page_labels: false,
                ..CopyOptions::default()
            },
            base: Some(0),
        };
        let out = merge_pdfs(&[&data], &[part(0, &[0, 1])], &options).unwrap();
        assert_eq!(labels(&out), None);
    }

    #[test]
    fn splits_labels() {
        let data = labeled();
        for document_data in [false, true] {
            let options = SplitOptions {
                document_data,
                ..SplitOptions::default()
            };
            let outputs = split_pdf(&data, None, &options).unwrap();
            let all: Vec<_> = outputs.iter().map(|out| labels(out)).collect();
            assert_eq!(
                all,
                [
                    texts(&["i"], 1),
                    texts(&["ii"], 1),
                    texts(&["A-5"], 1),
                    texts(&["A-6"], 1),
                ]
            );
        }
    }

    #[test]
    fn reads_damaged_label_trees() {
        // A cycle of `/Kids`, a first range at page 2, a start value of 0,
        // and a range with only a prefix.
        let data = document(
            6,
            "/PageLabels 10 0 R",
            &[
                (10, "<< /Kids [11 0 R 10 0 R] >>"),
                (
                    11,
                    "<< /Kids [10 0 R 11 0 R] /Nums [2 << /S /R /St 0 >> \
                     4 << /P (Cover) >> -1 << /S /a >>] >>",
                ),
            ],
        );
        assert_eq!(
            labels(&select(&data, &[0, 1, 2, 3, 4, 5])),
            texts(&["1", "2", "I", "II", "Cover", "Cover"], 3)
        );
        // Labels with only a prefix continue each other.
        assert_eq!(
            labels(&select(&data, &[5, 4, 0])),
            texts(&["Cover", "Cover", "1"], 2)
        );
        // An empty tree is no labels.
        let data = document(1, "/PageLabels << /Nums [] >>", &[]);
        assert_eq!(labels(&select(&data, &[0])), None);
    }
}
