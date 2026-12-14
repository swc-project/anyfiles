//! Page selections and their resolution against a page count.
//!
//! A selection is a list of items. An item is a 0-based page index or a
//! [`PageRange`], which follows the rules of a Python slice exactly. The
//! functions of the crate resolve a selection against the page count of a
//! document with [`resolve_selection`].

use crate::{Error, Result};

/// A range of 0-based page indices with the rules of a Python slice: `start`
/// is included and `end` is excluded. A negative value counts from the end:
/// -1 is the last page. `None` is the default. `i64::MIN` and `i64::MAX`
/// stand for -Infinity and Infinity; like other values outside the document,
/// they are clamped.
///
/// Defaults: `step` is 1. With a positive step, `start` is 0 and `end` is the
/// page count. With a negative step, `start` is the last page and `end` is
/// before the first page, so `PageRange { step: Some(-1), ..Default::default() }`
/// selects all pages in reverse order. A step of 0 is not valid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PageRange {
    /// The first index of the range. Default: the first page for a positive
    /// step, the last page for a negative step.
    pub start: Option<i64>,
    /// The index after the last index of the range (not included). Default:
    /// after the last page for a positive step, before the first page for a
    /// negative step.
    pub end: Option<i64>,
    /// The distance between two selected indices, not 0. Default: 1.
    pub step: Option<i64>,
}

/// An item of a page selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectionItem {
    /// A 0-based page index. A negative index counts from the end: -1 is the
    /// last page.
    Index(i64),
    /// A range of page indices.
    Range(PageRange),
}

/// The indices of a [`PageRange`] on a given page count: `len` indices from
/// `first`, at a distance of `step`. The values are `i128`, so that no
/// arithmetic overflows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) first: i128,
    pub(crate) len: i128,
    pub(crate) step: i128,
}

/// Computes the indices of `range` on `page_count` pages with the rules of
/// Python's `slice.indices`. Fails with [`Error::invalid_argument`] when the
/// step is 0.
pub(crate) fn span(range: &PageRange, page_count: i128) -> Result<Span> {
    let step = i128::from(range.step.unwrap_or(1));
    if step == 0 {
        return Err(Error::invalid_argument(
            "the step of a page range must not be 0",
        ));
    }
    let (lower, upper) = if step < 0 {
        (-1, page_count - 1)
    } else {
        (0, page_count)
    };
    let clamp = |value: Option<i64>, default: i128| match value {
        None => default,
        Some(value) => {
            let value = i128::from(value);
            if value < 0 {
                (value + page_count).max(lower)
            } else {
                value.min(upper)
            }
        }
    };
    let (first, len) = if step < 0 {
        let start = clamp(range.start, upper);
        let end = clamp(range.end, lower);
        let len = if start > end {
            (start - end - 1) / -step + 1
        } else {
            0
        };
        (start, len)
    } else {
        let start = clamp(range.start, lower);
        let end = clamp(range.end, upper);
        let len = if end > start {
            (end - start - 1) / step + 1
        } else {
            0
        };
        (start, len)
    };
    Ok(Span { first, len, step })
}

/// Normalizes a page index on `page_count` pages: a negative index counts
/// from the end. Returns `None` when the index is outside the document.
pub(crate) fn normalize_index(index: i64, page_count: i128) -> Option<i128> {
    let index = i128::from(index);
    let index = if index < 0 { index + page_count } else { index };
    (0..page_count).contains(&index).then_some(index)
}

/// The largest number of pages that one selection can give: 2^22. A
/// selection can repeat pages, so its length is not bounded by the page
/// count of the document. A selection of a document with more pages than
/// this can still select each page once.
pub const MAX_SELECTED_PAGES: usize = 1 << 22;

/// The error for a selection that gives more than [`MAX_SELECTED_PAGES`]
/// pages, or one page per page of the document.
pub(crate) fn selection_too_long(page_count: usize) -> Error {
    Error::invalid_argument(format!(
        "the selection gives more than {} pages",
        MAX_SELECTED_PAGES.max(page_count)
    ))
}

/// Resolves a selection against a page count, in order, with repeats.
///
/// Fails with [`Error::page_index`] for an index outside the document (the
/// error holds the index as given), and with [`Error::invalid_argument`] for
/// a range with a step of 0, and for a selection that gives more than
/// [`MAX_SELECTED_PAGES`] pages (or more pages than the document has, when
/// that is larger). A range can select no pages. On a document with no
/// pages, a selection without an index selects no pages (see
/// [`has_page_index`]).
pub fn resolve_selection(items: &[SelectionItem], page_count: usize) -> Result<Vec<usize>> {
    let count = page_count as i128;
    let limit = MAX_SELECTED_PAGES.max(page_count);
    let mut pages = Vec::new();
    for item in items {
        match item {
            SelectionItem::Index(index) => {
                let page = normalize_index(*index, count)
                    .ok_or_else(|| Error::page_index(*index, page_count))?;
                if pages.len() >= limit {
                    return Err(selection_too_long(page_count));
                }
                // `page` is in `0..page_count`, so it fits in `usize`.
                pages.push(page as usize);
            }
            SelectionItem::Range(range) => {
                let span = span(range, count)?;
                // Check the length before the pages are allocated.
                if span.len > (limit - pages.len()) as i128 {
                    return Err(selection_too_long(page_count));
                }
                // Every emitted index is in `0..page_count`. Use native-width
                // wrapping addition so the compiler can vectorize the loop.
                let mut page = span.first as usize;
                let step = span.step as usize;
                pages.extend((0..span.len as usize).map(|_| {
                    let current = page;
                    page = page.wrapping_add(step);
                    current
                }));
            }
        }
    }
    Ok(pages)
}

/// Returns `true` when the selection has a page index
/// ([`SelectionItem::Index`]). On a document with no pages, a selection
/// without a page index selects no pages, and a page index fails.
pub fn has_page_index(items: &[SelectionItem]) -> bool {
    items
        .iter()
        .any(|item| matches!(item, SelectionItem::Index(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorKind;

    fn range(start: Option<i64>, end: Option<i64>, step: Option<i64>) -> SelectionItem {
        SelectionItem::Range(PageRange { start, end, step })
    }

    fn pages(items: &[SelectionItem], page_count: usize) -> Vec<usize> {
        resolve_selection(items, page_count).unwrap()
    }

    /// `list(range(n)[start:end:step])` in Python, without the clamping
    /// shortcuts of `span`: it walks every candidate index.
    type Case = (Option<i64>, Option<i64>, Option<i64>, &'static [usize]);

    fn python_slice(
        start: Option<i64>,
        end: Option<i64>,
        step: Option<i64>,
        n: usize,
    ) -> Vec<usize> {
        let n = n as i128;
        let step = i128::from(step.unwrap_or(1));
        let normalize = |v: i64| {
            let v = i128::from(v);
            if v < 0 { v + n } else { v }
        };
        let mut out = Vec::new();
        if step > 0 {
            let mut i = start.map_or(0, normalize).max(0);
            let stop = end.map_or(n, normalize).min(n);
            while i < stop {
                out.push(i as usize);
                i += step;
            }
        } else {
            let mut i = start.map_or(n - 1, normalize).min(n - 1);
            let stop = end.map_or(-1, normalize).max(-1);
            while i > stop {
                out.push(i as usize);
                i += step;
            }
        }
        out
    }

    #[test]
    fn resolves_indices() {
        let items = [SelectionItem::Index(0), SelectionItem::Index(-1)];
        assert_eq!(pages(&items, 5), [0, 4]);
        assert_eq!(pages(&[SelectionItem::Index(2); 3], 5), [2, 2, 2]);
        assert_eq!(pages(&[SelectionItem::Index(-5)], 5), [0]);
    }

    #[test]
    fn rejects_indices_outside_the_document() {
        for (index, count) in [
            (5, 5),
            (-6, 5),
            (0, 0),
            (-1, 0),
            (i64::MAX, 3),
            (i64::MIN, 3),
        ] {
            let error = resolve_selection(&[SelectionItem::Index(index)], count).unwrap_err();
            assert_eq!(
                error.kind(),
                &ErrorKind::PageIndex {
                    page: index,
                    page_count: count
                }
            );
        }
    }

    #[test]
    fn rejects_a_step_of_zero() {
        let error = resolve_selection(&[range(None, None, Some(0))], 5).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        // Also when the document has no pages.
        assert!(resolve_selection(&[range(None, None, Some(0))], 0).is_err());
    }

    #[test]
    fn follows_python_slices() {
        // Values from Python: list(range(10)[start:end:step]).
        let cases: &[Case] = &[
            (None, None, None, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]),
            (None, None, Some(-1), &[9, 8, 7, 6, 5, 4, 3, 2, 1, 0]),
            (Some(2), Some(5), None, &[2, 3, 4]),
            (Some(5), Some(2), None, &[]),
            (Some(5), Some(2), Some(-1), &[5, 4, 3]),
            (Some(-3), None, None, &[7, 8, 9]),
            (Some(-1), Some(-4), Some(-1), &[9, 8, 7]),
            (Some(-20), Some(20), Some(3), &[0, 3, 6, 9]),
            (Some(20), Some(-20), Some(-3), &[9, 6, 3, 0]),
            (None, Some(-1), Some(-2), &[]),
            (None, Some(-11), Some(-2), &[9, 7, 5, 3, 1]),
            (Some(2), None, Some(-1), &[2, 1, 0]),
            (Some(2), Some(-11), Some(-1), &[2, 1, 0]),
            (Some(2), Some(-10), Some(-1), &[2, 1]),
            (
                Some(i64::MIN),
                Some(i64::MAX),
                None,
                &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
            ),
            (Some(i64::MAX), Some(i64::MIN), Some(-4), &[9, 5, 1]),
            (Some(i64::MAX), None, None, &[]),
            (Some(i64::MIN), None, Some(-1), &[]),
            (Some(1), None, Some(i64::MAX), &[1]),
            (None, None, Some(i64::MIN), &[9]),
        ];
        for &(start, end, step, expected) in cases {
            assert_eq!(
                pages(&[range(start, end, step)], 10),
                expected,
                "{start:?}:{end:?}:{step:?}"
            );
        }
    }

    #[test]
    fn matches_a_naive_slice_for_many_values() {
        let values = [
            None,
            Some(i64::MIN),
            Some(-12),
            Some(-7),
            Some(-6),
            Some(-5),
            Some(-1),
            Some(0),
            Some(1),
            Some(4),
            Some(5),
            Some(6),
            Some(12),
            Some(i64::MAX),
        ];
        let steps = [
            None,
            Some(i64::MIN),
            Some(-7),
            Some(-2),
            Some(-1),
            Some(1),
            Some(2),
            Some(3),
            Some(i64::MAX),
        ];
        for n in 0..8 {
            for start in values {
                for end in values {
                    for step in steps {
                        assert_eq!(
                            pages(&[range(start, end, step)], n),
                            python_slice(start, end, step, n),
                            "{start:?}:{end:?}:{step:?} on {n} pages"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn concatenates_items() {
        let items = [
            range(Some(-2), None, None),
            SelectionItem::Index(0),
            range(None, Some(2), Some(-1)),
        ];
        assert_eq!(pages(&items, 5), [3, 4, 0, 4, 3]);
    }

    #[test]
    fn resolves_ranges_near_the_largest_page_count() {
        let count = usize::MAX;
        let items = [
            range(Some(-3), None, Some(2)),
            range(None, Some(-6), Some(-2)),
        ];
        assert_eq!(
            pages(&items, count),
            [count - 3, count - 1, count - 1, count - 3, count - 5],
        );
    }

    #[test]
    fn selects_nothing_on_zero_pages_without_an_index() {
        let items = [
            range(None, None, None),
            range(Some(0), None, None),
            range(Some(-1), None, Some(-1)),
        ];
        assert!(!has_page_index(&items));
        assert_eq!(pages(&items, 0), Vec::<usize>::new());
        assert_eq!(pages(&[], 0), Vec::<usize>::new());
        let with_index = [range(None, None, None), SelectionItem::Index(0)];
        assert!(has_page_index(&with_index));
        assert!(resolve_selection(&with_index, 0).is_err());
    }

    #[test]
    fn bounds_the_length_of_a_selection() {
        let all = range(None, None, None);
        let half = MAX_SELECTED_PAGES / 2;
        // Exactly at the limit: two ranges, or a range and an index.
        assert_eq!(pages(&[all, all], half).len(), MAX_SELECTED_PAGES);
        let range_and_index = [all, SelectionItem::Index(0)];
        assert_eq!(
            pages(&range_and_index, MAX_SELECTED_PAGES - 1).len(),
            MAX_SELECTED_PAGES
        );
        // One page more, from a range and from an index.
        for items in [
            vec![all, all, SelectionItem::Index(0)],
            vec![all, SelectionItem::Index(0), all],
            vec![range(None, None, Some(-1)), all, all],
        ] {
            let error = resolve_selection(&items, half).unwrap_err();
            assert_eq!(error.kind(), &ErrorKind::InvalidArgument, "{items:?}");
        }
    }

    #[test]
    fn rejects_a_repeated_range_before_it_allocates() {
        // 2^20 pages, 8 repeats: 2^23 pages, over the limit. The error comes
        // from the length check, so the test stays within a small budget.
        let items = vec![range(None, None, None); 8];
        let error = resolve_selection(&items, 1 << 20).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        assert!(error.message().contains("more than"), "{error}");
        // A document with more pages than the limit can still select each
        // page once.
        let big = MAX_SELECTED_PAGES + 5;
        assert_eq!(pages(&[range(None, None, None)], big).len(), big);
        // The existing errors do not change.
        let error = resolve_selection(&[SelectionItem::Index(9)], 5).unwrap_err();
        assert!(matches!(error.kind(), ErrorKind::PageIndex { .. }));
        let error = resolve_selection(&[range(None, None, Some(0))], 5).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
    }
}
