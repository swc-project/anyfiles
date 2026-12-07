//! The page selection text: page ranges that a person typed, for example
//! `"1-3, 5, 8-"`.
//!
//! The grammar and its meaning are those of qpdf (`QUtil::parse_numrange`),
//! plus the forms of print dialogs, PDFium, pdf-merger-js, and PyMuPDF. The
//! text is a list of groups separated by commas, with an optional `:odd` or
//! `:even` at the end. Spaces are ignored, and letters are not
//! case-sensitive. Page numbers are 1-based.
//!
//! With a page count, [`parse_page_ranges`] expands the text with the qpdf
//! rules ([`expand`]). Without a page count, it returns a compact selection
//! that gives the same pages as qpdf on every page count where qpdf accepts
//! the text, or fails when the text needs the page count ([`compact`]).
//! The compact result never expands a range, so its size and the time to
//! make it do not depend on the page numbers in the text.
//!
//! For a block with `x` groups, the compact result is the candidate of
//! [`template`]: the runs of pages on a very large page count. [`verify`]
//! proves that the candidate gives the qpdf pages on every page count, with
//! a finite number of page counts. The check is sound. It is complete for
//! the selections whose items each give pages on large page counts; a text
//! whose only compact form has an item that gives pages only on small page
//! counts (for example `"r4-r4,xr2-2"`, one page on 4 pages and none on
//! more, which `{ start: -4, end: 1 }` gives) needs the page count.
//!
//! `r1` is the same reference as `z`, so `"3-r1"` does not need the page
//! count.

use std::collections::BTreeSet;

use crate::selection::{PageRange, SelectionItem, normalize_index, span};
use crate::{Error, Result};

/// The largest page count that [`parse_page_ranges`] accepts: 2^20.
pub const MAX_PAGE_COUNT: usize = 1 << 20;

/// Parses a page selection that a person typed, with 1-based page numbers,
/// for example `"1-3, 5, 8-"`, to a 0-based selection.
///
/// Without `page_count`, the result has indices and ranges, and its length
/// is at most linear in the length of the text: `"1-3, 5, 8-"` gives
/// `[{ start: 0, end: 3 }, 4, { start: 7 }]`. A text whose pages depend on
/// the page count fails with [`Error::invalid_argument`]: a range between
/// `rk` (k > 1) and a page number other than 1, an `x` group whose pages
/// depend on the page count, and a trailing `:odd` or `:even` after more than one group
/// when a group uses `z`, `N`, `rk`, `all`, or an open end.
///
/// With `page_count` (from 0 to [`MAX_PAGE_COUNT`]), the result has only
/// [`SelectionItem::Index`] items, each in `0..page_count`, as qpdf gives
/// them. A page number past the end, and an `rk` before the first page,
/// fail with [`Error::page_index`] with the index that the reference gives
/// (`"13"` gives 12, `"r20"` gives -20). `all` on a document with no pages
/// gives no pages.
///
/// A text that is not valid fails with [`Error::invalid_argument`]: an empty
/// text, an empty group, a `:` anywhere but in `:odd` or `:even` at the end,
/// an `x` group first, the page number 0, and `r0`.
pub fn parse_page_ranges(text: &str, page_count: Option<usize>) -> Result<Vec<SelectionItem>> {
    if let Some(count) = page_count
        && count > MAX_PAGE_COUNT
    {
        return Err(Error::invalid_argument(format!(
            "the page count must be an integer from 0 to {MAX_PAGE_COUNT}, not {count}"
        )));
    }
    let text = Text::parse(text)?;
    match page_count {
        Some(count) => Ok(expand(&text, count)?
            .into_iter()
            // An index is less than MAX_PAGE_COUNT, so it fits in `i64`.
            .map(|index| SelectionItem::Index(index as i64))
            .collect()),
        None => compact(&text),
    }
}

/// A page reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageRef {
    /// A page number from 1. A number larger than `i64::MAX` saturates.
    Number(i64),
    /// The k-th page from the end, from 1: `rk`. `z` and `N` are `r1`.
    FromEnd(i64),
}

impl PageRef {
    /// The 1-based page number on `count` pages.
    fn page(self, count: i128) -> i128 {
        match self {
            Self::Number(number) => i128::from(number),
            Self::FromEnd(k) => count + 1 - i128::from(k),
        }
    }

    /// The 0-based index that the reference gives, negative from the end.
    fn index(self) -> i64 {
        match self {
            // `number` and `k` are at least 1, so nothing overflows.
            Self::Number(number) => number - 1,
            Self::FromEnd(k) => -k,
        }
    }

    /// The smallest page count where the reference is a page.
    fn min_count(self) -> i64 {
        match self {
            Self::Number(value) | Self::FromEnd(value) => value,
        }
    }

    /// The exclusive end of a forward range whose last page is `self`.
    fn forward_end(self) -> Option<i64> {
        match self {
            Self::Number(number) => Some(number),
            Self::FromEnd(1) => None,
            Self::FromEnd(k) => Some(1 - k),
        }
    }

    /// The exclusive end of a backward range whose last page is `self`.
    fn backward_end(self) -> Option<i64> {
        match self {
            Self::Number(1) => None,
            Self::Number(number) => Some(number - 2),
            Self::FromEnd(k) => Some((-k).saturating_sub(1)),
        }
    }
}

/// The pages of one group, without its `x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `p`.
    Single(PageRef),
    /// `p-q` and `p to q`.
    Range(PageRef, PageRef),
    /// `a-`: a to the last page.
    From(PageRef),
    /// `-b`: 1 to b.
    UpTo(PageRef),
    /// `all`.
    All,
}

impl Kind {
    /// The references that the text of the group has, in text order.
    fn refs(self) -> impl Iterator<Item = PageRef> {
        let (first, second) = match self {
            Self::Single(p) | Self::From(p) | Self::UpTo(p) => (Some(p), None),
            Self::Range(p, q) => (Some(p), Some(q)),
            Self::All => (None, None),
        };
        first.into_iter().chain(second)
    }

    /// `true` when the group uses `z`, `N`, `rk`, `all`, or an open end.
    fn depends_on_count(self) -> bool {
        matches!(self, Self::From(_) | Self::All)
            || self.refs().any(|r| matches!(r, PageRef::FromEnd(_)))
    }

    /// The first and the last page of the group on `count` pages, 1-based.
    /// `None` for `all` on a document with no pages.
    fn pages(self, count: i128) -> Option<(i128, i128)> {
        match self {
            Self::Single(p) => Some((p.page(count), p.page(count))),
            Self::Range(p, q) => Some((p.page(count), q.page(count))),
            Self::From(p) => Some((p.page(count), count)),
            Self::UpTo(q) => Some((1, q.page(count))),
            Self::All => (count >= 1).then_some((1, count)),
        }
    }
}

/// A group that does not start with `x`, and the `x` groups after it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Block {
    base: Kind,
    exclusions: Vec<Kind>,
}

impl Block {
    fn kinds(&self) -> impl Iterator<Item = Kind> + '_ {
        std::iter::once(self.base).chain(self.exclusions.iter().copied())
    }
}

/// The trailing `:odd` or `:even`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Parity {
    Odd,
    Even,
}

impl Parity {
    /// The 0-based position in the list of the first page that it keeps.
    fn first(self) -> usize {
        match self {
            Self::Odd => 0,
            Self::Even => 1,
        }
    }
}

/// A parsed page selection text.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Text {
    blocks: Vec<Block>,
    parity: Option<Parity>,
    /// The number of groups, `x` groups included.
    group_count: usize,
}

impl Text {
    fn parse(text: &str) -> Result<Self> {
        let text: String = text
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if text.is_empty() {
            return Err(Error::invalid_argument("the page range text is empty"));
        }
        let (list, parity) = match text.split_once(':') {
            None => (text.as_str(), None),
            Some((list, "odd")) => (list, Some(Parity::Odd)),
            Some((list, "even")) => (list, Some(Parity::Even)),
            Some(_) => {
                return Err(Error::invalid_argument(
                    "the page range text can have a ':' only in ':odd' or ':even' at the end",
                ));
            }
        };
        let mut blocks: Vec<Block> = Vec::new();
        let mut group_count = 0;
        for group in list.split(',') {
            if group.is_empty() {
                return Err(Error::invalid_argument(
                    "the page range text has an empty group",
                ));
            }
            group_count += 1;
            if let Some(body) = group.strip_prefix('x') {
                let Some(block) = blocks.last_mut() else {
                    return Err(Error::invalid_argument(
                        "the first group of the page range text must not start with 'x'",
                    ));
                };
                block.exclusions.push(parse_kind(body, group)?);
            } else {
                blocks.push(Block {
                    base: parse_kind(group, group)?,
                    exclusions: Vec::new(),
                });
            }
        }
        Ok(Self {
            blocks,
            parity,
            group_count,
        })
    }

    /// The smallest page count where qpdf accepts the text.
    fn min_count(&self) -> i128 {
        self.blocks
            .iter()
            .flat_map(Block::kinds)
            .flat_map(Kind::refs)
            .map(|r| i128::from(r.min_count()))
            .max()
            .unwrap_or(0)
    }
}

fn invalid_group(group: &str) -> Error {
    Error::invalid_argument(format!("'{group}' is not a valid group of page range text"))
}

fn parse_kind(body: &str, group: &str) -> Result<Kind> {
    if body == "all" {
        return Ok(Kind::All);
    }
    if let Some((first, last)) = body.split_once("to") {
        return Ok(Kind::Range(
            parse_ref(first, group)?,
            parse_ref(last, group)?,
        ));
    }
    if let Some((first, last)) = body.split_once('-') {
        return match (first.is_empty(), last.is_empty()) {
            (true, true) => Err(invalid_group(group)),
            (true, false) => Ok(Kind::UpTo(parse_ref(last, group)?)),
            (false, true) => Ok(Kind::From(parse_ref(first, group)?)),
            (false, false) => Ok(Kind::Range(
                parse_ref(first, group)?,
                parse_ref(last, group)?,
            )),
        };
    }
    Ok(Kind::Single(parse_ref(body, group)?))
}

fn parse_ref(text: &str, group: &str) -> Result<PageRef> {
    if text == "z" || text == "n" {
        return Ok(PageRef::FromEnd(1));
    }
    let (from_end, digits) = match text.strip_prefix('r') {
        Some(digits) => (true, digits),
        None => (false, text),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid_group(group));
    }
    let value = digits.bytes().fold(0i64, |value, digit| {
        value
            .saturating_mul(10)
            .saturating_add(i64::from(digit - b'0'))
    });
    match (from_end, value) {
        (true, 0) => Err(Error::invalid_argument(
            "r0 is not a valid page reference: r1 is the last page",
        )),
        (false, 0) => Err(Error::invalid_argument(
            "0 is not a valid page number: page numbers start at 1",
        )),
        (true, k) => Ok(PageRef::FromEnd(k)),
        (false, number) => Ok(PageRef::Number(number)),
    }
}

/// The reasons why a text needs the page count.
const NEEDS_COUNT_RK: &str =
    "the direction of a range between rk and a page number other than 1 depends on it";
const NEEDS_COUNT_X: &str = "the pages that an x group removes depend on it";
const NEEDS_COUNT_PARITY: &str = "the positions that ':odd' or ':even' keeps depend on it when \
    there is more than one group and a group uses z, N, rk, all, or an open end";

fn needs_count(reason: &str) -> Error {
    Error::invalid_argument(format!(
        "the page range text needs the page count, because {reason}"
    ))
}

/// The pages of a block on `count` pages, with the qpdf rules, as runs of
/// consecutive 1-based pages `(first, last)`. A run goes down when `first >
/// last`. The base group gives its pages in order, and each `x` group
/// removes the pages between its two ends from them. The values are `i128`,
/// so `count` can be very large (see [`template`]).
fn block_runs(block: &Block, count: i128) -> Vec<(i128, i128)> {
    let Some((first, last)) = block.base.pages(count) else {
        return Vec::new();
    };
    let mut excluded: Vec<(i128, i128)> = block
        .exclusions
        .iter()
        .filter_map(|kind| kind.pages(count))
        .map(|(a, b)| (a.min(b), a.max(b)))
        .collect();
    excluded.sort_unstable();
    let (low, high) = (first.min(last), first.max(last));
    let mut runs = Vec::new();
    let mut next = low;
    for (lo, hi) in excluded {
        if hi < next {
            continue;
        }
        if lo > high {
            break;
        }
        if lo > next {
            runs.push((next, lo - 1));
        }
        next = hi + 1;
        if next > high {
            break;
        }
    }
    if next <= high {
        runs.push((next, high));
    }
    if first > last {
        runs.reverse();
        for run in &mut runs {
            *run = (run.1, run.0);
        }
    }
    runs
}

/// Expands the text on `page_count` pages with the qpdf rules, to 0-based
/// indices. qpdf checks every reference before it builds the list, so the
/// first reference outside the document, in text order, gives the error.
fn expand(text: &Text, page_count: usize) -> Result<Vec<usize>> {
    for r in text
        .blocks
        .iter()
        .flat_map(Block::kinds)
        .flat_map(Kind::refs)
    {
        // A page count fits in `i64`.
        if r.min_count() > page_count as i64 {
            return Err(Error::page_index(r.index(), page_count));
        }
    }
    let mut pages = Vec::new();
    for block in &text.blocks {
        for (first, last) in block_runs(block, page_count as i128) {
            // Each page is in `1..=page_count`.
            if first <= last {
                pages.extend((first..=last).map(|page| (page - 1) as usize));
            } else {
                pages.extend((last..=first).rev().map(|page| (page - 1) as usize));
            }
        }
    }
    if let Some(parity) = text.parity {
        pages = pages.into_iter().skip(parity.first()).step_by(2).collect();
    }
    Ok(pages)
}

/// The compact result of a text, without the page count.
///
/// - A group without `x` groups maps to one item (the table of §5). A range
///   between `rk` (k > 1) and a page number other than 1 changes direction
///   with the page count, so it needs the page count.
/// - A block with `x` groups gives the runs of [`template`]. When the block
///   has no reference to the end, its pages do not depend on the page
///   count, and the runs are exact. Otherwise [`verify`] checks them.
/// - A trailing `:odd` or `:even` after one group turns its item into a
///   stepped range. After more than one group, the positions of the pages
///   depend on the page count unless every group has only page numbers
///   (§5); then each run gives a stepped range.
fn compact(text: &Text) -> Result<Vec<SelectionItem>> {
    match (text.parity, text.blocks.as_slice()) {
        (Some(parity), [block]) if text.group_count == 1 => {
            Ok(single_parity(group_item(block.base)?, parity))
        }
        (Some(parity), blocks) => {
            if blocks
                .iter()
                .flat_map(Block::kinds)
                .any(Kind::depends_on_count)
            {
                return Err(needs_count(NEEDS_COUNT_PARITY));
            }
            multi_parity(blocks, parity)
        }
        (None, blocks) => {
            let min_count = text.min_count();
            let mut budget = VERIFY_BUDGET;
            let mut items = Vec::new();
            for block in blocks {
                let item = group_item(block.base)?;
                if block.exclusions.is_empty() {
                    items.push(item);
                    continue;
                }
                let template = template(block).ok_or_else(|| needs_count(NEEDS_COUNT_X))?;
                if block.kinds().any(Kind::depends_on_count)
                    && !verify(block, &template, min_count, &mut budget)
                {
                    return Err(needs_count(NEEDS_COUNT_X));
                }
                items.extend(template);
            }
            Ok(items)
        }
    }
}

/// The item of a group without `x` groups.
fn group_item(kind: Kind) -> Result<SelectionItem> {
    use PageRef::{FromEnd, Number};
    let forward = |p: PageRef, q: PageRef| PageRange {
        start: Some(p.index()),
        end: q.forward_end(),
        step: None,
    };
    let backward = |p: PageRef, q: PageRef| PageRange {
        start: Some(p.index()),
        end: q.backward_end(),
        step: Some(-1),
    };
    let range = match kind {
        Kind::Single(p) => return Ok(SelectionItem::Index(p.index())),
        Kind::All => PageRange::default(),
        Kind::From(p) => PageRange {
            start: Some(p.index()),
            ..PageRange::default()
        },
        Kind::UpTo(q) => PageRange {
            end: q.forward_end(),
            ..PageRange::default()
        },
        Kind::Range(p, q) => match (p, q) {
            (Number(a), Number(b)) if a <= b => forward(p, q),
            (Number(_), Number(_)) => backward(p, q),
            (FromEnd(k), FromEnd(j)) if k >= j => forward(p, q),
            (FromEnd(_), FromEnd(_)) => backward(p, q),
            // Page 1 comes first, and the last page comes last.
            (Number(1), FromEnd(_)) | (Number(_), FromEnd(1)) => forward(p, q),
            (FromEnd(_), Number(1)) | (FromEnd(1), Number(_)) => backward(p, q),
            _ => return Err(needs_count(NEEDS_COUNT_RK)),
        },
    };
    Ok(SelectionItem::Range(range))
}

/// Applies `:odd` or `:even` to the item of the only group. The item keeps
/// its end, and its step becomes 2 or -2; `:even` moves the start by one
/// page. On every page count where qpdf accepts the text, the start of the
/// item is a page, so the slice is not clamped and keeps the same positions
/// as qpdf.
fn single_parity(item: SelectionItem, parity: Parity) -> Vec<SelectionItem> {
    let SelectionItem::Range(range) = item else {
        return match parity {
            Parity::Odd => vec![item],
            Parity::Even => Vec::new(),
        };
    };
    let backward = range.step == Some(-1);
    let start = match (parity, backward) {
        (Parity::Odd, false) => range.start.filter(|&start| start != 0),
        (Parity::Odd, true) => range.start,
        // The range starts on the last page, and has one page only.
        (Parity::Even, false) if range.start == Some(-1) => return Vec::new(),
        (Parity::Even, false) => Some(range.start.unwrap_or(0).saturating_add(1)),
        // The range starts on the first page, and has one page only.
        (Parity::Even, true) if range.start == Some(0) => return Vec::new(),
        (Parity::Even, true) => Some(range.start.unwrap_or(-1).saturating_sub(1)),
    };
    vec![SelectionItem::Range(PageRange {
        start,
        end: range.end,
        step: Some(if backward { -2 } else { 2 }),
    })]
}

/// Applies `:odd` or `:even` to a text of more than one group that has only
/// page numbers. Its pages do not depend on the page count, so the position
/// of each run is known: each run keeps every second page from its first
/// kept position.
fn multi_parity(blocks: &[Block], parity: Parity) -> Result<Vec<SelectionItem>> {
    let mut items = Vec::new();
    // The parity of the position of the next page in the list.
    let mut position = 0;
    for block in blocks {
        // Without references to the end, the count does not change the pages.
        let runs = block_runs(block, BIG);
        if block.exclusions.is_empty() {
            let item = group_item(block.base)?;
            let Some(&(first, last)) = runs.first() else {
                continue;
            };
            let len = (last - first).abs() + 1;
            let offset = (parity.first() + position) % 2;
            if (offset as i128) < len {
                items.push(match item {
                    SelectionItem::Index(_) => item,
                    SelectionItem::Range(range) => {
                        SelectionItem::Range(step_range(range, offset as i64))
                    }
                });
            }
            position = (position + (len % 2) as usize) % 2;
        } else {
            for (first, last) in runs {
                let len = (last - first).abs() + 1;
                let offset = ((parity.first() + position) % 2) as i128;
                if offset < len {
                    items.push(stepped_run(first, last, offset, len));
                }
                position = (position + (len % 2) as usize) % 2;
            }
        }
    }
    Ok(items)
}

/// A range of a group with a step of 2 or -2, from its `offset`-th page.
fn step_range(range: PageRange, offset: i64) -> PageRange {
    if range.step == Some(-1) {
        PageRange {
            start: range.start.map(|start| start.saturating_sub(offset)),
            end: range.end,
            step: Some(-2),
        }
    } else {
        let start = range.start.unwrap_or(0).saturating_add(offset);
        PageRange {
            start: (start != 0).then_some(start),
            end: range.end,
            step: Some(2),
        }
    }
}

/// The item for every second page of a run of page numbers, from its
/// `offset`-th page. A run of one page gives an index.
fn stepped_run(first: i128, last: i128, offset: i128, len: i128) -> SelectionItem {
    if len == 1 {
        return SelectionItem::Index(saturate(first - 1));
    }
    if first < last {
        let start = first - 1 + offset;
        SelectionItem::Range(PageRange {
            start: (start != 0).then(|| saturate(start)),
            end: Some(saturate(last)),
            step: Some(2),
        })
    } else {
        SelectionItem::Range(PageRange {
            start: Some(saturate(first - 1 - offset)),
            end: (last != 1).then(|| saturate(last - 2)),
            step: Some(-2),
        })
    }
}

/// Converts a value that fits in `i64` (a page number of the text, or one
/// less or more).
fn saturate(value: i128) -> i64 {
    i64::try_from(value).unwrap_or(if value < 0 { i64::MIN } else { i64::MAX })
}

/// A page count larger than every page number of a text, so that each
/// reference to the end gives a page after every page number. Page numbers
/// are at most `i64::MAX`, far below `BIG / 2`.
const BIG: i128 = 1 << 100;

/// The candidate compact result of a block with `x` groups: the runs of the
/// block on a very large page count ([`BIG`]), where every reference to the
/// end comes after every page number. Each end of a run is either a page
/// number of the text (or one more or less), which becomes a non-negative
/// index, or a page near the end, which becomes a negative index. A run of
/// one page becomes an index. Returns `None` when an index does not fit in
/// `i64`.
fn template(block: &Block) -> Option<Vec<SelectionItem>> {
    let from_end = |page: i128| page > BIG / 2;
    // The 0-based index of a page: negative for a page near the end.
    let index = |page: i128| {
        i64::try_from(if from_end(page) {
            page - BIG - 1
        } else {
            page - 1
        })
        .ok()
    };
    block_runs(block, BIG)
        .into_iter()
        .map(|(first, last)| {
            if first == last {
                return Some(SelectionItem::Index(index(first)?));
            }
            let (end, step) = if first < last {
                // The exclusive end: the index after `last`.
                let end = index(last)?.checked_add(1)?;
                ((end != 0).then_some(end), None)
            } else {
                // The exclusive end: the index before `last`. Before page 1
                // is the default end of a backward range.
                let end = if last == 1 {
                    None
                } else {
                    Some(index(last)?.checked_sub(1)?)
                };
                (end, Some(-1))
            };
            Some(SelectionItem::Range(PageRange {
                start: Some(index(first)?),
                end,
                step,
            }))
        })
        .collect()
}

/// The maximal work of [`verify`] for one text, in page counts times
/// groups. A text that needs more work needs the page count. Only texts of
/// hundreds of page references in one block reach it.
const VERIFY_BUDGET: u64 = 1 << 22;

/// The distance from a critical page count (see [`verify`]) that is
/// checked, on both sides.
const WINDOW: i128 = 8;

/// Checks that `items` give the qpdf pages of `block` on every page count
/// from `min_count`, where qpdf accepts the whole text.
///
/// Both the qpdf pages and the pages of `items` depend on the page count `n`
/// only through comparisons between two values, each a page number `a` of
/// the block (or 0 or 1), or a page from the end `n + 1 - k` (or `n` or
/// `n + 1`), plus a small constant. Comparisons between two page numbers,
/// or between two pages from the end, do not depend on `n`. A comparison
/// between `a + c1` and `n + 1 - k + c2` changes its result only at
/// `n = a + k + c` for a small `c`. Between two such points, every
/// comparison keeps its result, so each end of each run of both lists is
/// the same affine function of `n` (slope 0 or 1). Two affine functions that
/// are equal on two page counts are equal on all of them. So it is enough
/// to compare the lists on `min_count`, `min_count + 1`, and every
/// `a + k + c` with `|c| <= WINDOW` (larger than every constant of the
/// comparisons plus two). The lists are compared as runs of consecutive
/// pages ([`canonical_runs`]), so that no range is expanded.
fn verify(block: &Block, items: &[SelectionItem], min_count: i128, budget: &mut u64) -> bool {
    let mut numbers = vec![0, 1];
    let mut from_end = vec![0, 1];
    for r in block.kinds().flat_map(Kind::refs) {
        match r {
            PageRef::Number(a) => numbers.push(i128::from(a)),
            PageRef::FromEnd(k) => from_end.push(i128::from(k)),
        }
    }
    numbers.sort_unstable();
    numbers.dedup();
    from_end.sort_unstable();
    from_end.dedup();
    let size = block.exclusions.len() + items.len() + 2;
    let cost = (numbers.len() as u64)
        .saturating_mul(from_end.len() as u64)
        .saturating_mul((2 * WINDOW + 1) as u64)
        .saturating_mul(size as u64);
    let Some(rest) = budget.checked_sub(cost) else {
        return false;
    };
    *budget = rest;

    let mut counts = BTreeSet::from([min_count, min_count + 1]);
    for a in &numbers {
        for k in &from_end {
            for c in -WINDOW..=WINDOW {
                let count = a + k + c;
                if count >= min_count {
                    counts.insert(count);
                }
            }
        }
    }
    counts.into_iter().all(|count| {
        item_runs(items, count)
            .is_some_and(|runs| canonical_runs(runs) == canonical_runs(block_runs(block, count)))
    })
}

/// The pages of `items` on `count` pages as runs of 1-based pages. `None`
/// when an index is outside the document.
fn item_runs(items: &[SelectionItem], count: i128) -> Option<Vec<(i128, i128)>> {
    let mut runs = Vec::new();
    for item in items {
        match item {
            SelectionItem::Index(index) => {
                let page = normalize_index(*index, count)? + 1;
                runs.push((page, page));
            }
            SelectionItem::Range(range) => {
                let span = span(range, count).ok()?;
                if span.len > 0 {
                    let first = span.first + 1;
                    runs.push((first, first + (span.len - 1) * span.step));
                }
            }
        }
    }
    Some(runs)
}

/// Splits the list of pages of `runs` into maximal runs, from left to right:
/// a run continues while the next page is one more (or one less, the same
/// direction as the run) than the last page. Two lists of runs give the
/// same pages exactly when their canonical runs are equal.
fn canonical_runs(runs: Vec<(i128, i128)>) -> Vec<(i128, i128)> {
    let mut out: Vec<(i128, i128)> = Vec::new();
    for (mut first, last) in runs {
        let direction = (last - first).signum();
        if let Some(current) = out.last_mut() {
            let current_direction = (current.1 - current.0).signum();
            let joins = if current_direction == 0 {
                (first - current.1).abs() == 1
            } else {
                first == current.1 + current_direction
            };
            if joins {
                let joined_direction = first - current.1;
                if direction == 0 || direction == joined_direction {
                    current.1 = last;
                    continue;
                }
                // Only the first page joins; the rest goes the other way.
                current.1 = first;
                first += direction;
            }
        }
        out.push((first, last));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ErrorKind, resolve_selection};

    fn index(i: i64) -> SelectionItem {
        SelectionItem::Index(i)
    }

    fn range(start: Option<i64>, end: Option<i64>, step: Option<i64>) -> SelectionItem {
        SelectionItem::Range(PageRange { start, end, step })
    }

    fn compact_of(text: &str) -> Vec<SelectionItem> {
        parse_page_ranges(text, None).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    fn indices(text: &str, count: usize) -> Vec<i64> {
        parse_page_ranges(text, Some(count))
            .unwrap_or_else(|e| panic!("{text}: {e}"))
            .into_iter()
            .map(|item| match item {
                SelectionItem::Index(i) => i,
                SelectionItem::Range(_) => panic!("{text}: a range with a page count"),
            })
            .collect()
    }

    fn assert_needs_count(text: &str) {
        let error = parse_page_ranges(text, None).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument, "{text}");
        assert!(
            error.message().contains("needs the page count"),
            "{text}: {error}"
        );
    }

    /// A reference implementation of the qpdf rules, written separately from
    /// the parser: it expands every group to a list of pages. `None` when
    /// qpdf rejects the text on `n` pages (a reference outside the
    /// document). The texts must be valid.
    fn qpdf(text: &str, n: usize) -> Option<Vec<usize>> {
        let text: String = text
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_lowercase();
        let (list, skip) = match text.split_once(':') {
            Some((list, "odd")) => (list.to_string(), Some(0)),
            Some((list, "even")) => (list.to_string(), Some(1)),
            None => (text.clone(), None),
            _ => panic!("not valid: {text}"),
        };
        let page = |r: &str| -> Option<usize> {
            if r == "z" || r == "n" {
                return (n >= 1).then_some(n);
            }
            if let Some(k) = r.strip_prefix('r') {
                let k: usize = k.parse().unwrap();
                return (k <= n).then(|| n + 1 - k);
            }
            let a: usize = r.parse().unwrap();
            (a <= n).then_some(a)
        };
        let span = |p: usize, q: usize| -> Vec<usize> {
            if p <= q {
                (p..=q).collect()
            } else {
                (q..=p).rev().collect()
            }
        };
        let mut blocks: Vec<Vec<usize>> = Vec::new();
        let mut ok = true;
        for group in list.split(',') {
            let (exclude, body) = match group.strip_prefix('x') {
                Some(body) => (true, body),
                None => (false, group),
            };
            let pages = if body == "all" {
                (1..=n).collect()
            } else if let Some((p, q)) = body.split_once("to").or_else(|| body.split_once('-')) {
                let p = if p.is_empty() { Some(1) } else { page(p) };
                let q = if q.is_empty() { Some(n) } else { page(q) };
                match (p, q) {
                    (Some(p), Some(q)) => span(p, q),
                    _ => {
                        ok = false;
                        Vec::new()
                    }
                }
            } else {
                match page(body) {
                    Some(p) => vec![p],
                    None => {
                        ok = false;
                        Vec::new()
                    }
                }
            };
            if exclude {
                blocks.last_mut().unwrap().retain(|p| !pages.contains(p));
            } else {
                blocks.push(pages);
            }
        }
        if !ok {
            return None;
        }
        let pages: Vec<usize> = blocks.concat().into_iter().map(|p| p - 1).collect();
        Some(match skip {
            Some(skip) => pages.into_iter().skip(skip).step_by(2).collect(),
            None => pages,
        })
    }

    /// Checks the text on page counts 0 to 24 against the reference: with
    /// the page count, the same pages or a page index error; without it, a
    /// compact result that gives the same pages wherever qpdf accepts the
    /// text. Returns whether the compact result exists.
    fn check(text: &str) -> bool {
        let compact = parse_page_ranges(text, None);
        if let Err(error) = &compact {
            assert_eq!(error.kind(), &ErrorKind::InvalidArgument, "{text}");
            assert!(
                error.message().contains("needs the page count"),
                "{text}: {error}"
            );
        }
        for n in 0..=24 {
            let expected = qpdf(text, n);
            let actual = parse_page_ranges(text, Some(n));
            match &expected {
                Some(expected) => {
                    let actual: Vec<usize> = actual
                        .unwrap_or_else(|e| panic!("{text} on {n}: {e}"))
                        .into_iter()
                        .map(|item| match item {
                            SelectionItem::Index(i) => usize::try_from(i).unwrap(),
                            SelectionItem::Range(_) => panic!("a range"),
                        })
                        .collect();
                    assert_eq!(&actual, expected, "{text} on {n} pages");
                    if let Ok(compact) = &compact {
                        assert_eq!(
                            &resolve_selection(compact, n)
                                .unwrap_or_else(|e| panic!("{text} on {n}: {compact:?}: {e}")),
                            expected,
                            "{text} on {n} pages: {compact:?}"
                        );
                    }
                }
                None => {
                    let error = actual.unwrap_err();
                    assert!(
                        matches!(error.kind(), ErrorKind::PageIndex { page_count, .. } if *page_count == n),
                        "{text} on {n}: {error}"
                    );
                }
            }
        }
        compact.is_ok()
    }

    #[test]
    fn gives_the_compact_results_of_the_table() {
        let cases = [
            ("3", vec![index(2)]),
            ("z", vec![index(-1)]),
            ("N", vec![index(-1)]),
            ("r2", vec![index(-2)]),
            ("2-5", vec![range(Some(1), Some(5), None)]),
            ("2 to 5", vec![range(Some(1), Some(5), None)]),
            ("5-2", vec![range(Some(4), Some(0), Some(-1))]),
            ("3-1", vec![range(Some(2), None, Some(-1))]),
            ("3-", vec![range(Some(2), None, None)]),
            ("3-z", vec![range(Some(2), None, None)]),
            ("-4", vec![range(None, Some(4), None)]),
            ("z-1", vec![range(Some(-1), None, Some(-1))]),
            ("z-3", vec![range(Some(-1), Some(1), Some(-1))]),
            ("r3-r1", vec![range(Some(-3), None, None)]),
            ("r1-r3", vec![range(Some(-1), Some(-4), Some(-1))]),
            ("1-r2", vec![range(Some(0), Some(-1), None)]),
            ("r2-1", vec![range(Some(-2), None, Some(-1))]),
            ("all", vec![range(None, None, None)]),
            ("1-z", vec![range(Some(0), None, None)]),
            ("1-z:odd", vec![range(None, None, Some(2))]),
            ("1-z:even", vec![range(Some(1), None, Some(2))]),
            ("z-1:even", vec![range(Some(-2), None, Some(-2))]),
            ("r1-z:even", vec![]),
            (
                "1-10,x3-4",
                vec![
                    range(Some(0), Some(2), None),
                    range(Some(4), Some(10), None),
                ],
            ),
            (
                "1-9,3:even",
                vec![range(Some(1), Some(9), Some(2)), index(2)],
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(compact_of(text), expected, "{text}");
            check(text);
        }
    }

    #[test]
    fn gives_compact_results_for_x_groups() {
        assert_eq!(
            compact_of("1-z,x3-4"),
            [range(Some(0), Some(2), None), range(Some(4), None, None)]
        );
        assert_eq!(compact_of("1-z,xr1"), [range(Some(0), Some(-1), None)]);
        assert_eq!(
            compact_of("z-3,x5"),
            [
                range(Some(-1), Some(4), Some(-1)),
                range(Some(3), Some(1), Some(-1))
            ]
        );
        assert_eq!(
            compact_of("-4,x2"),
            [index(0), range(Some(2), Some(4), None)]
        );
        for text in ["1-z,x3-4", "1-z,xr1", "z-3,x5", "-4,x2"] {
            assert!(check(text), "{text}");
        }
    }

    #[test]
    fn gives_the_examples_of_qpdf() {
        assert_eq!(indices("5,7-9,12:odd", 12), [4, 7, 11]);
        let compact = compact_of("5,7-9,12:odd");
        assert_eq!(resolve_selection(&compact, 12).unwrap(), [4, 7, 11]);
        assert_eq!(indices("4-10,x7-9,12-8,xr5", 15), [3, 4, 5, 9, 11, 9, 8, 7]);
        // r5 removes a page only on 12 to 16 pages.
        assert_needs_count("4-10,x7-9,12-8,xr5");
        assert!(check("5,7-9,12:odd"));
        assert!(!check("4-10,x7-9,12-8,xr5"));
    }

    #[test]
    fn needs_the_page_count() {
        for text in [
            "3-r2",
            "r2-3",
            "1-z,x5-r2",
            "1-z,3:odd",
            "all,3:odd",
            "3-,5:odd",
            "1-5,x2,r1:odd",
            // Only an item that gives pages on small page counts matches.
            "r4-r4,xr2-2",
        ] {
            assert_needs_count(text);
        }
        // "1-z,x5-r2": 1 to 3 on 5 pages, 1 to 4 and N on N >= 6 pages.
        assert_eq!(indices("1-z,x5-r2", 5), [0, 1, 2]);
        assert_eq!(indices("1-z,x5-r2", 8), [0, 1, 2, 3, 7]);
        // r1 is z.
        assert_eq!(compact_of("3-r1"), [range(Some(2), None, None)]);
        assert_eq!(compact_of("r1-3"), [range(Some(-1), Some(1), Some(-1))]);
        // Only page numbers: the positions do not depend on the page count.
        assert_eq!(
            compact_of("1-10,x3-4:odd"),
            [
                range(None, Some(2), Some(2)),
                range(Some(4), Some(10), Some(2))
            ]
        );
        assert_eq!(compact_of("-4,6:even"), [range(Some(1), Some(4), Some(2))]);
    }

    #[test]
    fn reports_pages_outside_the_document() {
        for (text, count, page) in [
            ("13", 12, 12),
            ("r20", 15, -20),
            ("1-20", 15, 19),
            ("1-5,x16", 15, 15),
            ("1", 0, 0),
            ("z", 0, -1),
            ("r2-r20", 15, -20),
        ] {
            let error = parse_page_ranges(text, Some(count)).unwrap_err();
            assert_eq!(
                error.kind(),
                &ErrorKind::PageIndex {
                    page,
                    page_count: count
                },
                "{text}"
            );
        }
        // The page index of the first reference outside the document.
        let error = parse_page_ranges("1-20,r30", Some(15)).unwrap_err();
        assert_eq!(
            error.kind(),
            &ErrorKind::PageIndex {
                page: 19,
                page_count: 15
            }
        );
        assert_eq!(indices("all", 0), Vec::<i64>::new());
        assert_eq!(indices("all,xall:even", 0), Vec::<i64>::new());
    }

    #[test]
    fn rejects_text_that_is_not_valid() {
        for text in [
            "",
            " ",
            "1,,3",
            "1,3,",
            ",1",
            "1:odd,2",
            "1:",
            ":odd",
            "1:odd:even",
            "1:foo",
            "x1",
            "x1,2",
            "0",
            "1-0",
            "r0",
            "xr0",
            "1-2-3",
            "-",
            "a",
            "1x2",
            "xx2",
            "1,x",
            "1to",
            "to3",
            "1to2to3",
            "r",
            "z1",
            "rz",
            "1.5",
            "+1",
            "--1",
            "allx",
        ] {
            for count in [None, Some(10)] {
                let error = parse_page_ranges(text, count).unwrap_err();
                assert_eq!(error.kind(), &ErrorKind::InvalidArgument, "{text:?}");
                assert!(!error.message().contains("page count"), "{text:?}: {error}");
            }
        }
    }

    #[test]
    fn rejects_page_counts_above_the_limit() {
        assert!(parse_page_ranges("1", Some(MAX_PAGE_COUNT)).is_ok());
        let error = parse_page_ranges("1", Some(MAX_PAGE_COUNT + 1)).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
    }

    #[test]
    fn ignores_spaces_and_case() {
        assert_eq!(compact_of(" 1 - 3 ,\t5 , 8 -"), compact_of("1-3,5,8-"));
        assert_eq!(
            compact_of("1 TO 3, Z, N, R2, ALL"),
            compact_of("1to3,z,n,r2,all")
        );
        assert_eq!(compact_of("1-Z : ODD"), compact_of("1-z:odd"));
        assert_eq!(compact_of("1-10, X3-4"), compact_of("1-10,x3-4"));
        assert_eq!(
            compact_of("1-3, 5, 8-"),
            [
                range(Some(0), Some(3), None),
                index(4),
                range(Some(7), None, None)
            ]
        );
        assert_eq!(compact_of("007"), [index(6)]);
    }

    #[test]
    fn keeps_large_page_numbers_compact() {
        assert_eq!(
            compact_of("1-1000000000,x5"),
            [
                range(Some(0), Some(4), None),
                range(Some(5), Some(1_000_000_000), None)
            ]
        );
        assert_eq!(
            compact_of("1-1000000000,x5:even"),
            [
                range(Some(1), Some(4), Some(2)),
                range(Some(6), Some(1_000_000_000), Some(2))
            ]
        );
        assert_needs_count("1-1000000000,x5-r2");
        assert_eq!(
            compact_of("1-z,x3-999999999999"),
            [
                range(Some(0), Some(2), None),
                range(Some(999_999_999_999), None, None)
            ]
        );
        // A page number past i64::MAX saturates.
        assert_eq!(compact_of("99999999999999999999999"), [index(i64::MAX - 1)]);
        assert_eq!(
            compact_of("r99999999999999999999999-1"),
            [range(Some(-i64::MAX), None, Some(-1))]
        );
        assert_eq!(
            compact_of("1-r99999999999999999999999"),
            [range(Some(0), Some(1 - i64::MAX), None)]
        );
        let error = parse_page_ranges("99999999999999999999999", Some(3)).unwrap_err();
        assert_eq!(
            error.kind(),
            &ErrorKind::PageIndex {
                page: i64::MAX - 1,
                page_count: 3
            }
        );
        // Many groups: the result grows with the text only.
        let text = "1-1000000000,x7".to_string() + &",x9,1-z,x3,z-1,xr4".repeat(2000);
        assert!(compact_of(&text).len() < 20_000);
    }

    #[test]
    fn matches_qpdf_for_hand_written_texts() {
        let texts = [
            "1-z,x3-4",
            "1-z,x3-4,x6",
            "1-z,xr1",
            "1-z,xr2-z",
            "1-z,x1",
            "1-z,x2-r2",
            "z-1,x2-r2",
            "z-1,xr3-r2",
            "z-3,x5",
            "-4,x2",
            "all,x2",
            "all,xall",
            "all,xz",
            "r3-r1,x2",
            "r3-r1,xr2",
            "1-z,x5-r2",
            "1-z,x3-r3",
            "1-r2,x1-z",
            "3-1,x2,z,xr1",
            "1-5,x2,x4,7-9,x8",
            "1-5,3-1,r2-z",
            "z-r3,x1",
            "4-,x5,xr2",
            "-r2,x3",
            "2-r1,x1",
            "1,2,3:even",
            "1-3,5-7:odd",
            "5-1,x3,9:even",
            "all:even",
            "-6:even",
            "z:even",
            "r2-z:even",
            "r3-r2:even",
            "z-r3:even",
            "1-r2:odd",
            "r2-1:even",
            "3-1:even",
            "1-1:even",
            "z-z:odd",
        ];
        for text in texts {
            check(text);
        }
    }

    /// Random texts, from a small deterministic generator.
    #[test]
    fn matches_qpdf_for_generated_texts() {
        let mut state: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move |bound: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % bound
        };
        let refs = [
            "1", "2", "3", "4", "5", "6", "9", "z", "N", "r1", "r2", "r3", "r5",
        ];
        let mut compact = 0;
        for _ in 0..4000 {
            let mut groups = Vec::new();
            for i in 0..(1 + next(4)) {
                let a = refs[next(refs.len() as u64) as usize];
                let b = refs[next(refs.len() as u64) as usize];
                let body = match next(6) {
                    0 => a.to_string(),
                    1 | 2 => format!("{a}-{b}"),
                    3 => format!("{a}-"),
                    4 => format!("-{b}"),
                    _ => "all".to_string(),
                };
                let exclude = i > 0 && next(2) == 0;
                groups.push(format!("{}{body}", if exclude { "x" } else { "" }));
            }
            let parity = ["", "", ":odd", ":even"][next(4) as usize];
            let text = groups.join(",") + parity;
            compact += usize::from(check(&text));
        }
        // Most generated texts have a compact result.
        assert!(compact > 1000, "{compact}");
    }

    #[test]
    fn canonical_runs_merge_runs() {
        assert_eq!(canonical_runs(vec![(1, 1), (2, 2), (3, 5)]), [(1, 5)]);
        assert_eq!(canonical_runs(vec![(5, 5), (4, 6)]), [(5, 4), (5, 6)]);
        assert_eq!(canonical_runs(vec![(1, 3), (2, 2)]), [(1, 3), (2, 2)]);
        assert_eq!(canonical_runs(vec![(3, 1), (0, -2)]), [(3, -2)]);
        assert_eq!(canonical_runs(vec![(3, 3), (4, 2)]), [(3, 4), (3, 2)]);
    }
}
