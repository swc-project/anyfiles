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
fn counts_only_the_pages_that_parity_keeps() {
    // `:even` keeps the pages at the odd positions of the whole list.
    assert_eq!(indices("1-3,3-1,2:even", 3), [1, 2, 0]);
    assert_eq!(indices("1-3,3-1,2:odd", 3), [0, 2, 1, 1]);
    assert_eq!(indices("1-2,1-3,3:even", 3), [1, 1, 2]);
    // The pages before the parity filter are over the limit, but the result
    // is not.
    let text = format!("{}:even", ["all"; 5].join(","));
    let pages = parse_page_ranges(&text, Some(1 << 20)).unwrap();
    assert_eq!(pages.len(), 5 * (1 << 20) / 2);
    // Exactly at the limit after the filter.
    let text = format!("{}:odd", ["all"; 8].join(","));
    let pages = parse_page_ranges(&text, Some(1 << 20)).unwrap();
    assert_eq!(pages.len(), MAX_SELECTED_PAGES);
    // A result over the limit still fails.
    let text = format!("{}:even", ["all"; 9].join(","));
    let error = parse_page_ranges(&text, Some(1 << 20)).unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
}

#[test]
fn bounds_the_length_of_the_expanded_selection() {
    // Repeated groups give the pages of each group, in order, with repeats.
    assert_eq!(indices("all,all", 3), [0, 1, 2, 0, 1, 2]);
    assert_eq!(indices("1-3,3-1", 3), [0, 1, 2, 2, 1, 0]);
    // Exactly at the limit, then one page more.
    let at_limit = ["all"; MAX_SELECTED_PAGES / MAX_PAGE_COUNT].join(",");
    assert_eq!(
        parse_page_ranges(&at_limit, Some(MAX_PAGE_COUNT))
            .unwrap()
            .len(),
        MAX_SELECTED_PAGES
    );
    let over = format!("{at_limit},1");
    let error = parse_page_ranges(&over, Some(MAX_PAGE_COUNT)).unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
    assert!(error.message().contains("more than"), "{error}");
    // A text that repeats a broad group many times fails without a large
    // allocation, and a small text still parses in the same process.
    let many = ["all"; 5000].join(",");
    let error = parse_page_ranges(&many, Some(MAX_PAGE_COUNT)).unwrap_err();
    assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
    assert_eq!(indices("2,all", 3), [1, 0, 1, 2]);
    // A reference outside the document keeps its error.
    let error = parse_page_ranges("all,all,13", Some(12)).unwrap_err();
    assert_eq!(
        error.kind(),
        &ErrorKind::PageIndex {
            page: 12,
            page_count: 12
        }
    );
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
