//! The rotation of pages: [`rotate_pages`].
//!
//! The rules are those of "Rotation" and "Page selection" in §5 of the
//! design. The output is a full rewrite of the input that keeps all of its
//! document-level data: the input is its own base document.

use std::collections::HashSet;

use lopdf::{Object, ObjectId};

use crate::error::{Error, Result};
use crate::info::read_rotation;
use crate::load::{Loaded, Password, guard, load};
use crate::selection::{SelectionItem, normalize_index, resolve_selection};
use crate::tree::Inheritable;
use crate::write::{
    BaseLayout, WriteOptions, document_version, resolve_write_params, write_document,
};

/// How an angle changes the rotation of a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RotateMode {
    /// Turns the page by the angle in addition to its current rotation.
    #[default]
    Add,
    /// Sets the rotation of the page to the angle.
    Set,
}

/// Checks that `angle`, in degrees, is a multiple of 90.
///
/// # Errors
///
/// [`ErrorKind::InvalidArgument`](crate::ErrorKind::InvalidArgument) when
/// `angle` is not a multiple of 90.
pub fn check_angle(angle: i64) -> Result<()> {
    if angle % 90 == 0 {
        Ok(())
    } else {
        Err(Error::invalid_argument(format!(
            "the angle {angle} is not a multiple of 90"
        )))
    }
}

/// The angles of [`rotate_pages`], in degrees clockwise. Each angle must be
/// a multiple of 90; it can be negative or larger than 360.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageAngles {
    /// One angle for the pages of `pages`. A page that `pages` gives more
    /// than once is rotated once.
    Uniform {
        /// The angle of each selected page.
        angle: i64,
        /// The pages to rotate. `None`: all pages.
        pages: Option<Vec<SelectionItem>>,
    },
    /// Pairs of a page index and the angle of that page. A negative index
    /// counts from the end. Two indices for the same page are an invalid
    /// argument.
    Map(Vec<(i64, i64)>),
    /// Item `i` is the angle of page `i`; `None` leaves the page unchanged.
    /// The list can be longer than the page count only with `None` items
    /// past the end.
    List(Vec<Option<i64>>),
}

impl PageAngles {
    /// Checks every angle with [`check_angle`].
    fn check(&self) -> Result<()> {
        match self {
            Self::Uniform { angle, .. } => check_angle(*angle),
            Self::Map(pairs) => pairs.iter().try_for_each(|&(_, angle)| check_angle(angle)),
            Self::List(angles) => angles
                .iter()
                .flatten()
                .try_for_each(|&angle| check_angle(angle)),
        }
    }

    /// Returns the angle of each page of a document with `page_count`
    /// pages: item `i` is the angle of page `i`, or `None` when the page
    /// does not change.
    fn resolve(&self, page_count: usize) -> Result<Vec<Option<i64>>> {
        let mut targets = vec![None; page_count];
        match self {
            Self::Uniform { angle, pages: None } => targets.fill(Some(*angle)),
            Self::Uniform {
                angle,
                pages: Some(pages),
            } => {
                for index in resolve_selection(pages, page_count)? {
                    if let Some(target) = targets.get_mut(index) {
                        *target = Some(*angle);
                    }
                }
            }
            Self::Map(pairs) => {
                // The key that gave each page, for the error message.
                let mut keys = vec![None; page_count];
                for &(key, angle) in pairs {
                    let index = normalize_index(key, page_count as i128)
                        .and_then(|index| usize::try_from(index).ok())
                        .ok_or_else(|| Error::page_index(key, page_count))?;
                    let (Some(slot), Some(target)) = (keys.get_mut(index), targets.get_mut(index))
                    else {
                        return Err(Error::page_index(key, page_count));
                    };
                    if let Some(first) = *slot {
                        return Err(Error::invalid_argument(format!(
                            "the page indices {first} and {key} are the same page, {index}"
                        )));
                    }
                    *slot = Some(key);
                    *target = Some(angle);
                }
            }
            Self::List(angles) => {
                for (index, angle) in angles.iter().enumerate() {
                    let Some(angle) = *angle else {
                        continue;
                    };
                    match targets.get_mut(index) {
                        Some(target) => *target = Some(angle),
                        None => {
                            let page = i64::try_from(index).unwrap_or(i64::MAX);
                            return Err(Error::page_index(page, page_count));
                        }
                    }
                }
            }
        }
        Ok(targets)
    }
}

/// Rotates pages clockwise, and writes the result as a new PDF file.
///
/// Changes only the `/Rotate` entry of the rotated pages, not their content.
/// With [`RotateMode::Add`], a page turns by its angle from its current
/// rotation (its own `/Rotate`, or the one that it inherits from a `/Pages`
/// node, read as [`read_pdf_info`](crate::read_pdf_info) reads it); with
/// [`RotateMode::Set`], its rotation becomes the angle. The new rotation,
/// normalized to 0, 90, 180, or 270, is written as an integer `/Rotate` on
/// the page dictionary itself. The other pages keep their dictionaries
/// unchanged.
///
/// A page dictionary that occurs more than once in the page tree (a page
/// that two `/Pages` nodes share) is one object, so all of its occurrences
/// show the same rotation. It is rotated once: the first of its occurrences
/// in page order that `angles` gives decides the angle, and with
/// [`RotateMode::Add`] its current rotation is the start. The other
/// occurrences are ignored, also when `angles` gives them other angles.
///
/// The output is a full rewrite of the input that keeps all document-level
/// data, as the design's "Output file" describes: it is not encrypted, it
/// keeps the first element of the input's `/ID`, its catalog `/Version` is
/// the header version, and by default it keeps the layout of the input
/// (object streams or a classic cross-reference table). The `/Count` of
/// each `/Pages` node is corrected to the pages that the walk of the page
/// tree finds, and the catalog `/Pages` points at the root of that walk.
///
/// On a document with no pages, angles that give no page index change
/// nothing, and the copy is written.
///
/// # Errors
///
/// - [`ErrorKind::InvalidArgument`]: an angle is not a multiple of 90, a
///   [`PageAngles::Map`] has two indices for the same page, a range of
///   `pages` has a step of 0, or the write options are not valid.
/// - [`ErrorKind::PageIndex`]: a page index of `pages` or of a
///   [`PageAngles::Map`] is not in the document (the error holds the index
///   as given), or a [`PageAngles::List`] has an angle past the last page
///   (the error holds the index of the first such angle).
/// - [`ErrorKind::Password`], [`ErrorKind::Unsupported`],
///   [`ErrorKind::Parse`]: as for [`read_pdf_info`](crate::read_pdf_info).
///
/// The argument errors that do not depend on the file are reported before
/// the file is read.
///
/// [`ErrorKind::InvalidArgument`]: crate::ErrorKind::InvalidArgument
/// [`ErrorKind::PageIndex`]: crate::ErrorKind::PageIndex
/// [`ErrorKind::Password`]: crate::ErrorKind::Password
/// [`ErrorKind::Unsupported`]: crate::ErrorKind::Unsupported
/// [`ErrorKind::Parse`]: crate::ErrorKind::Parse
pub fn rotate_pages(
    data: &[u8],
    angles: &PageAngles,
    mode: RotateMode,
    password: Option<&Password>,
    options: &WriteOptions,
) -> Result<Vec<u8>> {
    angles.check()?;
    // The checks of the write options that do not depend on the input.
    resolve_write_params(options, None, &[], None)?;
    let mut loaded = load(data, password)?;
    guard(move || {
        let targets = angles.resolve(loaded.pages.len())?;
        rotate(&mut loaded, &targets, mode);
        loaded.nodes.correct(&mut loaded.document);
        let document = &loaded.document;
        let base = BaseLayout::of(document);
        let versions: Vec<_> = document_version(document).into_iter().collect();
        let params = resolve_write_params(options, Some(&base), &versions, None)?;
        write_document(document, &params)
    })
}

/// Sets the `/Rotate` of each page that `targets` gives an angle, once for
/// each page dictionary.
fn rotate(loaded: &mut Loaded, targets: &[Option<i64>], mode: RotateMode) {
    let document = &loaded.document;
    let mut seen = HashSet::new();
    let mut rotations: Vec<(ObjectId, i64)> = Vec::new();
    for (page, target) in loaded.pages.iter().zip(targets) {
        let Some(angle) = *target else {
            continue;
        };
        if !seen.insert(page.id) {
            continue;
        }
        let current = page
            .get(document, Inheritable::Rotate)
            .map_or(0, read_rotation);
        rotations.push((page.id, rotated(current, angle, mode)));
    }
    for (id, rotation) in rotations {
        if let Ok(page) = loaded.document.get_dictionary_mut(id) {
            page.set("Rotate", Object::Integer(rotation));
        }
    }
}

/// The rotation of a page, 0, 90, 180, or 270, after `angle` (a multiple
/// of 90) is applied with `mode` to its current rotation `current` (as
/// [`read_rotation`] reads it).
pub(crate) fn rotated(current: u16, angle: i64, mode: RotateMode) -> i64 {
    let current = match mode {
        RotateMode::Add => i64::from(current / 90),
        RotateMode::Set => 0,
    };
    // `rem_euclid` before the sum, so that no angle overflows.
    (current + (angle / 90).rem_euclid(4)).rem_euclid(4) * 90
}

#[cfg(test)]
mod tests {
    use lopdf::Document;

    use super::*;
    use crate::error::ErrorKind;
    use crate::selection::PageRange;
    use crate::test_pdf::PdfBuilder;

    /// A file with five pages. Pages 0 and 1 are below a node with
    /// `/Rotate 90`, and page 1 has its own `/Rotate 180`. Page 2 has
    /// `/Rotate 135` (read as 90), page 3 `/Rotate -90.0` (read as 270), and
    /// page 4 none.
    fn five_pages() -> Vec<u8> {
        PdfBuilder::new("1.6")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(
                2,
                "<< /Type /Pages /Kids [3 0 R 6 0 R 7 0 R 8 0 R] /Count 5 \
                 /MediaBox [0 0 100 200] >>",
            )
            .object(
                3,
                "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R 5 0 R] /Count 2 /Rotate 90 >>",
            )
            .object(4, "<< /Type /Page /Parent 3 0 R >>")
            .object(5, "<< /Type /Page /Parent 3 0 R /Rotate 180 >>")
            .object(6, "<< /Type /Page /Parent 2 0 R /Rotate 135 >>")
            .object(7, "<< /Type /Page /Parent 2 0 R /Rotate -90.0 >>")
            .object(8, "<< /Type /Page /Parent 2 0 R >>")
            .build("/Root 1 0 R")
    }

    fn uniform(angle: i64, pages: Option<Vec<SelectionItem>>) -> PageAngles {
        PageAngles::Uniform { angle, pages }
    }

    fn rotations(data: &[u8]) -> Vec<u16> {
        crate::read_pdf_info(data, None)
            .unwrap()
            .pages
            .iter()
            .map(|page| page.rotation)
            .collect()
    }

    fn rotated(angles: &PageAngles, mode: RotateMode) -> Vec<u16> {
        let out =
            rotate_pages(&five_pages(), angles, mode, None, &WriteOptions::default()).unwrap();
        rotations(&out)
    }

    fn fail(data: &[u8], angles: &PageAngles) -> crate::Error {
        rotate_pages(
            data,
            angles,
            RotateMode::Add,
            None,
            &WriteOptions::default(),
        )
        .unwrap_err()
    }

    /// The page dictionaries of a written file, in page order.
    fn page_dictionaries(data: &[u8]) -> Vec<lopdf::Dictionary> {
        let loaded = load(data, None).unwrap();
        loaded
            .pages
            .iter()
            .map(|page| loaded.document.get_dictionary(page.id).unwrap().clone())
            .collect()
    }

    #[test]
    fn computes_rotations() {
        assert_eq!(super::rotated(90, 90, RotateMode::Add), 180);
        assert_eq!(super::rotated(270, 180, RotateMode::Add), 90);
        assert_eq!(super::rotated(90, -90, RotateMode::Add), 0);
        assert_eq!(super::rotated(180, -450, RotateMode::Set), 270);
        assert_eq!(super::rotated(0, i64::MIN / 90 * 90, RotateMode::Add), 0);
        assert_eq!(super::rotated(270, 90 * 1_000_000_001, RotateMode::Add), 0);
    }

    #[test]
    fn checks_angles() {
        for angle in [0, 90, -90, 180, 270, 360, -720, 90 * 1_000_000_000] {
            check_angle(angle).unwrap();
        }
        for angle in [1, 45, -45, 89, 91, i64::MAX, i64::MIN] {
            let error = check_angle(angle).unwrap_err();
            assert_eq!(error.kind(), &ErrorKind::InvalidArgument, "{angle}");
            assert_eq!(
                error.message(),
                format!("the angle {angle} is not a multiple of 90")
            );
        }
    }

    #[test]
    fn reads_the_input() {
        assert_eq!(rotations(&five_pages()), [90, 180, 90, 270, 0]);
    }

    #[test]
    fn adds_angles() {
        assert_eq!(
            rotated(&uniform(90, None), RotateMode::Add),
            [180, 270, 180, 0, 90]
        );
        assert_eq!(
            rotated(&uniform(-90, None), RotateMode::Add),
            [0, 90, 0, 180, 270]
        );
        assert_eq!(
            rotated(&uniform(450, None), RotateMode::Add),
            [180, 270, 180, 0, 90]
        );
        assert_eq!(
            rotated(&uniform(0, None), RotateMode::Add),
            [90, 180, 90, 270, 0]
        );
    }

    #[test]
    fn sets_angles() {
        assert_eq!(
            rotated(&uniform(90, None), RotateMode::Set),
            [90, 90, 90, 90, 90]
        );
        assert_eq!(
            rotated(&uniform(-90, None), RotateMode::Set),
            [270, 270, 270, 270, 270]
        );
        assert_eq!(
            rotated(&uniform(720, None), RotateMode::Set),
            [0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn handles_large_angles() {
        // A quarter count that is 1 modulo 4.
        let angle = (i64::MAX / 90 - 3) * 90;
        assert_eq!(
            rotated(&uniform(angle, None), RotateMode::Set),
            [90, 90, 90, 90, 90]
        );
        assert_eq!(
            rotated(&uniform(-angle, None), RotateMode::Add),
            [0, 90, 0, 180, 270]
        );
        // A quarter count that is 3 modulo 4.
        let angle = (i64::MIN / 90 + 3) * 90;
        assert_eq!(
            rotated(&uniform(angle, None), RotateMode::Set),
            [270, 270, 270, 270, 270]
        );
    }

    #[test]
    fn writes_integers_on_the_rotated_pages_only() {
        let out = rotate_pages(
            &five_pages(),
            &PageAngles::Map(vec![(0, 90), (2, 0), (-2, -180)]),
            RotateMode::Add,
            None,
            &WriteOptions::default(),
        )
        .unwrap();
        let pages = page_dictionaries(&out);
        let rotate = |page: &lopdf::Dictionary| page.get(b"Rotate").ok().cloned();
        // Page 0 inherited 90 and gets its own 180.
        assert_eq!(rotate(&pages[0]), Some(Object::Integer(180)));
        // Page 1 is not rotated: it keeps its dictionary, and page 4 still
        // has no `/Rotate`.
        assert_eq!(rotate(&pages[1]), Some(Object::Integer(180)));
        assert_eq!(rotate(&pages[4]), None);
        // 135 is read as 90; 0 writes the normalized value.
        assert_eq!(rotate(&pages[2]), Some(Object::Integer(90)));
        // -90.0 is read as 270.
        assert_eq!(rotate(&pages[3]), Some(Object::Integer(90)));
        assert_eq!(rotations(&out), [180, 180, 90, 90, 0]);
    }

    #[test]
    fn selects_pages() {
        let range = |start, end, step| SelectionItem::Range(PageRange { start, end, step });
        // Each selected page turns once, also when the selection repeats it.
        assert_eq!(
            rotated(
                &uniform(
                    90,
                    Some(vec![
                        SelectionItem::Index(0),
                        SelectionItem::Index(0),
                        SelectionItem::Index(-1),
                        range(Some(-1), None, None),
                        range(None, None, Some(-4)),
                    ])
                ),
                RotateMode::Add,
            ),
            [180, 180, 90, 270, 90]
        );
        // A selection with no pages changes nothing.
        for pages in [vec![], vec![range(Some(3), Some(1), None)]] {
            assert_eq!(
                rotated(&uniform(90, Some(pages)), RotateMode::Add),
                [90, 180, 90, 270, 0]
            );
        }
        let error = fail(
            &five_pages(),
            &uniform(90, Some(vec![SelectionItem::Index(-6)])),
        );
        assert_eq!(
            error.kind(),
            &ErrorKind::PageIndex {
                page: -6,
                page_count: 5
            }
        );
        let error = fail(
            &five_pages(),
            &uniform(90, Some(vec![range(None, None, Some(0))])),
        );
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
    }

    #[test]
    fn maps_pages() {
        assert_eq!(
            rotated(
                &PageAngles::Map(vec![(-5, 90), (4, -90), (1, 180)]),
                RotateMode::Set,
            ),
            [90, 180, 90, 270, 270]
        );
        assert_eq!(
            rotated(&PageAngles::Map(vec![]), RotateMode::Add),
            [90, 180, 90, 270, 0]
        );
        for key in [5, -6, i64::MAX, i64::MIN] {
            let error = fail(&five_pages(), &PageAngles::Map(vec![(0, 90), (key, 90)]));
            assert_eq!(
                error.kind(),
                &ErrorKind::PageIndex {
                    page: key,
                    page_count: 5
                }
            );
        }
        // Two keys for the same page.
        for pairs in [vec![(1, 90), (-4, 90)], vec![(2, 90), (2, 180)]] {
            let error = fail(&five_pages(), &PageAngles::Map(pairs));
            assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        }
        let error = fail(&five_pages(), &PageAngles::Map(vec![(1, 90), (-4, 90)]));
        assert_eq!(
            error.message(),
            "the page indices 1 and -4 are the same page, 1"
        );
    }

    #[test]
    fn lists_angles() {
        assert_eq!(
            rotated(
                &PageAngles::List(vec![Some(90), None, Some(-90)]),
                RotateMode::Add,
            ),
            [180, 180, 0, 270, 0]
        );
        // `None` items past the end are allowed.
        assert_eq!(
            rotated(
                &PageAngles::List(vec![None, None, None, None, Some(180), None, None]),
                RotateMode::Set,
            ),
            [90, 180, 90, 270, 180]
        );
        // An angle past the end fails with the index of the first one.
        let error = fail(
            &five_pages(),
            &PageAngles::List(vec![
                Some(90),
                None,
                None,
                None,
                None,
                None,
                Some(90),
                Some(90),
            ]),
        );
        assert_eq!(
            error.kind(),
            &ErrorKind::PageIndex {
                page: 6,
                page_count: 5
            }
        );
    }

    #[test]
    fn checks_the_arguments_before_the_file() {
        // The data is not a PDF file, so each error comes from the
        // arguments.
        let data = b"not a pdf";
        for angles in [
            uniform(45, None),
            PageAngles::Map(vec![(0, 90), (1, 30)]),
            PageAngles::List(vec![None, Some(-1)]),
        ] {
            assert_eq!(fail(data, &angles).kind(), &ErrorKind::InvalidArgument);
        }
        let options = WriteOptions {
            object_streams: Some(true),
            version: Some("1.4".to_owned()),
        };
        let error =
            rotate_pages(data, &uniform(90, None), RotateMode::Add, None, &options).unwrap_err();
        assert_eq!(error.kind(), &ErrorKind::InvalidArgument);
        // Then the file.
        assert_eq!(fail(data, &uniform(90, None)).kind(), &ErrorKind::Parse);
    }

    /// A file with no pages.
    fn no_pages() -> Vec<u8> {
        PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [] /Count 0 >>")
            .build("/Root 1 0 R")
    }

    #[test]
    fn writes_a_copy_of_a_document_without_pages() {
        let range = SelectionItem::Range(PageRange::default());
        for angles in [
            uniform(90, None),
            uniform(90, Some(vec![])),
            uniform(90, Some(vec![range])),
            PageAngles::Map(vec![]),
            PageAngles::List(vec![]),
            PageAngles::List(vec![None, None]),
        ] {
            let out = rotate_pages(
                &no_pages(),
                &angles,
                RotateMode::Add,
                None,
                &WriteOptions::default(),
            )
            .unwrap();
            assert!(rotations(&out).is_empty(), "{angles:?}");
        }
        for (angles, page) in [
            (uniform(90, Some(vec![SelectionItem::Index(0)])), 0),
            (uniform(90, Some(vec![range, SelectionItem::Index(-1)])), -1),
            (PageAngles::Map(vec![(0, 90)]), 0),
            (PageAngles::List(vec![None, Some(90)]), 1),
        ] {
            let error = fail(&no_pages(), &angles);
            assert_eq!(
                error.kind(),
                &ErrorKind::PageIndex {
                    page,
                    page_count: 0
                },
                "{angles:?}"
            );
        }
    }

    /// A file whose page 4 is in the tree twice: below node 2, which has
    /// `/Rotate 90`, and below node 3, which has none. The page order is
    /// 4, 5, 4.
    fn shared_page() -> Vec<u8> {
        PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 6 0 R >>")
            .object(6, "<< /Type /Pages /Kids [2 0 R 3 0 R] /Count 3 >>")
            .object(
                2,
                "<< /Type /Pages /Kids [4 0 R] /Rotate 90 /Parent 6 0 R >>",
            )
            .object(3, "<< /Type /Pages /Kids [5 0 R 4 0 R] /Parent 6 0 R >>")
            .object(4, "<< /Type /Page /Parent 2 0 R >>")
            .object(5, "<< /Type /Page /Parent 3 0 R >>")
            .build("/Root 1 0 R")
    }

    fn rotate_shared(angles: PageAngles, mode: RotateMode) -> Vec<u16> {
        let out = rotate_pages(
            &shared_page(),
            &angles,
            mode,
            None,
            &WriteOptions::default(),
        )
        .unwrap();
        rotations(&out)
    }

    #[test]
    fn rotates_a_shared_page_once() {
        assert_eq!(rotations(&shared_page()), [90, 0, 0]);
        // Once, although two occurrences are selected; the first occurrence
        // gives the current rotation, 90.
        assert_eq!(
            rotate_shared(uniform(90, None), RotateMode::Add),
            [180, 90, 180]
        );
        // Only the second occurrence: its current rotation is 0.
        assert_eq!(
            rotate_shared(
                uniform(90, Some(vec![SelectionItem::Index(2)])),
                RotateMode::Add
            ),
            [90, 0, 90]
        );
        // Different angles: the first occurrence in page order wins, also
        // when the map gives it later.
        assert_eq!(
            rotate_shared(PageAngles::Map(vec![(2, 270), (0, 180)]), RotateMode::Set),
            [180, 0, 180]
        );
        assert_eq!(
            rotate_shared(
                PageAngles::List(vec![Some(90), Some(90), Some(180)]),
                RotateMode::Add,
            ),
            [180, 90, 180]
        );
    }

    #[test]
    fn corrects_the_page_tree() {
        // `/Count` is wrong, and the catalog points at a page.
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 3 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 7 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R >>")
            .object(4, "<< /Type /Page /Parent 2 0 R >>")
            .build("/Root 1 0 R");
        assert!(crate::read_pdf_info(&data, None).unwrap().repaired);
        let out = rotate_pages(
            &data,
            &uniform(90, None),
            RotateMode::Add,
            None,
            &WriteOptions::default(),
        )
        .unwrap();
        let info = crate::read_pdf_info(&out, None).unwrap();
        assert!(!info.repaired);
        assert_eq!(rotations(&out), [90, 90]);
        let document = Document::load_mem(&out).unwrap();
        assert_eq!(document.get_pages().len(), 2);
        let root = document
            .catalog()
            .unwrap()
            .get(b"Pages")
            .unwrap()
            .as_reference()
            .unwrap();
        let root = document.get_dictionary(root).unwrap();
        assert_eq!(root.get(b"Count").unwrap().as_i64().unwrap(), 2);
    }
}
