//! The version, the page boxes, and the page rotations of a PDF file.

use lopdf::{Document, Object};

use crate::Result;
use crate::load::{Password, guard, load};
use crate::tree::{Inheritable, PageRef, resolve};

/// A rectangle in PDF user space. `x` and `y` are the lower-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    /// The x coordinate of the lower-left corner.
    pub x: f64,
    /// The y coordinate of the lower-left corner.
    pub y: f64,
    /// The width. It is positive.
    pub width: f64,
    /// The height. It is positive.
    pub height: f64,
}

impl Rect {
    /// US Letter, 0 0 612 792: the media box of a page whose media box is
    /// missing or invalid.
    const LETTER: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 612.0,
        height: 792.0,
    };

    /// The intersection with `other`, or `None` when it is empty.
    fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let top = (self.y + self.height).min(other.y + other.height);
        (right > x && top > y).then_some(Self {
            x,
            y,
            width: right - x,
            height: top - y,
        })
    }
}

/// A page box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PageBox {
    /// The media box, `/MediaBox`.
    Media,
    /// The crop box, `/CropBox`.
    Crop,
    /// The bleed box, `/BleedBox`.
    Bleed,
    /// The trim box, `/TrimBox`.
    Trim,
    /// The art box, `/ArtBox`.
    Art,
}

impl PageBox {
    /// The name of the box in the bindings: `"media"`, `"crop"`, `"bleed"`,
    /// `"trim"`, or `"art"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Media => "media",
            Self::Crop => "crop",
            Self::Bleed => "bleed",
            Self::Trim => "trim",
            Self::Art => "art",
        }
    }
}

/// The boxes and the rotation of a page. The boxes are in user space units,
/// before rotation, with inherited values resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct PageInfo {
    /// The width of the page as a viewer shows it, in points (1/72 inch):
    /// the width of `crop_box` times `user_unit`, or its height times
    /// `user_unit` when `rotation` is 90 or 270.
    pub width: f64,
    /// The height of the page as a viewer shows it, in points. See `width`.
    pub height: f64,
    /// The clockwise rotation of the page: 0, 90, 180, or 270.
    pub rotation: u16,
    /// The media box. A missing or invalid media box is US Letter, 0 0 612
    /// 792.
    pub media_box: Rect,
    /// The crop box, intersected with the media box. Default: the media
    /// box.
    pub crop_box: Rect,
    /// The bleed box, intersected with the media box. Default: the crop box.
    pub bleed_box: Rect,
    /// The trim box, intersected with the media box. Default: the crop box.
    pub trim_box: Rect,
    /// The art box, intersected with the media box. Default: the crop box.
    pub art_box: Rect,
    /// The size of a user space unit in points. Default: 1.
    pub user_unit: f64,
    /// The boxes that the page, or a `/Pages` node above it, defines with a
    /// valid value, in the order media, crop, bleed, trim, art. A box that
    /// is not in the list has its default value.
    pub defined_boxes: Vec<PageBox>,
}

/// Document properties without the geometry of individual pages.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PdfSummary {
    /// The PDF header version.
    pub version: String,
    /// The number of pages in the resolved page tree.
    pub page_count: usize,
    /// Whether the file contains an encryption dictionary.
    pub encrypted: bool,
    /// Whether the parser repaired the document.
    pub repaired: bool,
    /// The /Title text in the information dictionary.
    pub title: Option<String>,
    /// The /Author text in the information dictionary.
    pub author: Option<String>,
    /// The /Subject text in the information dictionary.
    pub subject: Option<String>,
    /// The /Keywords text in the information dictionary.
    pub keywords: Option<String>,
    /// The /Creator text in the information dictionary.
    pub creator: Option<String>,
    /// The /Producer text in the information dictionary.
    pub producer: Option<String>,
    /// The /CreationDate text in the information dictionary.
    pub creation_date: Option<String>,
    /// The /ModDate text in the information dictionary.
    pub mod_date: Option<String>,
}

/// Read the resolved page count and standard information dictionary strings.
/// This loads the document like [`read_pdf_info`] but skips page geometry.
/// Dates are the original PDF text, not timestamps. XMP is not consulted.
pub fn read_pdf_summary(data: &[u8], password: Option<&Password>) -> Result<PdfSummary> {
    let loaded = load(data, password)?;
    guard(|| {
        let doc = &loaded.document;
        let info = doc
            .trailer
            .get(b"Info")
            .ok()
            .and_then(|obj| doc.dereference(obj).ok())
            .and_then(|(_, obj)| obj.as_dict().ok());
        let text = |key: &[u8]| {
            let obj = info?.get(key).ok()?;
            let (_, value) = doc.dereference(obj).ok()?;
            lopdf::decode_text_string(value).ok()
        };
        Ok(PdfSummary {
            version: loaded.version,
            page_count: loaded.pages.len(),
            encrypted: loaded.encrypted,
            repaired: loaded.repaired,
            title: text(b"Title"),
            author: text(b"Author"),
            subject: text(b"Subject"),
            keywords: text(b"Keywords"),
            creator: text(b"Creator"),
            producer: text(b"Producer"),
            creation_date: text(b"CreationDate"),
            mod_date: text(b"ModDate"),
        })
    })
}

/// The result of [`read_pdf_info`].
#[derive(Clone, Debug, PartialEq)]
pub struct PdfInfo {
    /// The version of the PDF header, for example `"1.7"`.
    pub version: String,
    /// true when the file has an encryption dictionary, also when the empty
    /// password opens it.
    pub encrypted: bool,
    /// true when the parser corrected the cross-reference data or the page
    /// tree, because the file is damaged.
    pub repaired: bool,
    /// One item for each page, in page order, from a walk of the page tree.
    /// Its length is the page count that every page function uses; the
    /// `/Count` entries of the file are not used.
    pub pages: Vec<PageInfo>,
}

/// Reads the version, the page count, and the boxes and rotations of the
/// pages of a PDF file.
///
/// Without `password`, the empty password is tried. A password for a file
/// that is not encrypted is ignored.
///
/// # Errors
///
/// - [`ErrorKind::Password`]: the password does not open an encrypted file.
/// - [`ErrorKind::Unsupported`]: the file uses a security handler other
///   than the standard one.
/// - [`ErrorKind::Parse`]: the file cannot be read.
///
/// [`ErrorKind::Password`]: crate::ErrorKind::Password
/// [`ErrorKind::Unsupported`]: crate::ErrorKind::Unsupported
/// [`ErrorKind::Parse`]: crate::ErrorKind::Parse
pub fn read_pdf_info(data: &[u8], password: Option<&Password>) -> Result<PdfInfo> {
    let loaded = load(data, password)?;
    guard(|| {
        Ok(PdfInfo {
            pages: loaded
                .pages
                .iter()
                .map(|page| page_info(&loaded.document, page))
                .collect(),
            version: loaded.version,
            encrypted: loaded.encrypted,
            repaired: loaded.repaired,
        })
    })
}

/// Reads the boxes and the rotation of `page`.
pub(crate) fn page_info(document: &Document, page: &PageRef) -> PageInfo {
    let mut defined_boxes = Vec::new();
    let mut read_box = |page_box: PageBox, entry: Inheritable, media: Option<Rect>| {
        let rect = page
            .get(document, entry)
            .and_then(|object| read_rect(document, object))
            .and_then(|rect| match media {
                Some(media) => rect.intersection(media),
                None => (rect.width > 0.0 && rect.height > 0.0).then_some(rect),
            });
        if rect.is_some() {
            defined_boxes.push(page_box);
        }
        rect
    };

    let media_box = read_box(PageBox::Media, Inheritable::MediaBox, None).unwrap_or(Rect::LETTER);
    let media = Some(media_box);
    let crop_box = read_box(PageBox::Crop, Inheritable::CropBox, media).unwrap_or(media_box);
    let bleed_box = read_box(PageBox::Bleed, Inheritable::BleedBox, media).unwrap_or(crop_box);
    let trim_box = read_box(PageBox::Trim, Inheritable::TrimBox, media).unwrap_or(crop_box);
    let art_box = read_box(PageBox::Art, Inheritable::ArtBox, media).unwrap_or(crop_box);

    let rotation = page
        .get(document, Inheritable::Rotate)
        .map_or(0, read_rotation);
    let user_unit = document
        .get_dictionary(page.id)
        .ok()
        .and_then(|dictionary| dictionary.get(b"UserUnit").ok())
        .and_then(|object| number(document, object))
        .filter(|&unit| unit > 0.0)
        .unwrap_or(1.0);
    let (width, height) = if matches!(rotation, 90 | 270) {
        (crop_box.height, crop_box.width)
    } else {
        (crop_box.width, crop_box.height)
    };

    PageInfo {
        width: width * user_unit,
        height: height * user_unit,
        rotation,
        media_box,
        crop_box,
        bleed_box,
        trim_box,
        art_box,
        user_unit,
        defined_boxes,
    }
}

/// Reads a finite number.
fn number(document: &Document, object: &Object) -> Option<f64> {
    let value = match resolve(document, object).1 {
        Object::Integer(value) => *value as f64,
        Object::Real(value) => *value,
        _ => return None,
    };
    value.is_finite().then_some(value)
}

/// Reads a rectangle: an array of four numbers. The result is normalized,
/// and can be empty.
fn read_rect(document: &Document, object: &Object) -> Option<Rect> {
    let [a, b, c, d] = object.as_array().ok()?.as_slice() else {
        return None;
    };
    let [x0, y0, x1, y1] = [a, b, c, d].map(|item| number(document, item));
    let (x0, y0, x1, y1) = (x0?, y0?, x1?, y1?);
    let width = (x1 - x0).abs();
    let height = (y1 - y0).abs();
    (width.is_finite() && height.is_finite()).then_some(Rect {
        x: x0.min(x1),
        y: y0.min(y1),
        width,
        height,
    })
}

/// Reads `/Rotate`: the value divided by 90 with truncation toward zero, as
/// PDFium does, normalized to 0, 90, 180, or 270.
pub(crate) fn read_rotation(object: &Object) -> u16 {
    let quarters = match object {
        Object::Integer(value) => value / 90,
        // `as` saturates, and reads NaN as 0.
        Object::Real(value) => (value / 90.0).trunc() as i64,
        _ => 0,
    };
    match quarters.rem_euclid(4) {
        1 => 90,
        2 => 180,
        3 => 270,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ErrorKind;
    use crate::test_pdf::{PdfBuilder, simple_pdf};

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    const LETTER: Rect = Rect::LETTER;

    /// The information of the only page of a file whose page has the
    /// entries `page` and whose root node has the entries `node`.
    fn page(node: &str, page: &str) -> PageInfo {
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, &format!("<< /Type /Pages /Kids [3 0 R] {node} >>"))
            .object(3, &format!("<< /Type /Page /Parent 2 0 R {page} >>"))
            .object(4, "300")
            .object(5, "45.5")
            .build("/Root 1 0 R");
        let mut info = read_pdf_info(&data, None).unwrap();
        assert_eq!(info.pages.len(), 1);
        info.pages.remove(0)
    }

    fn boxes(info: &PageInfo) -> [Rect; 5] {
        [
            info.media_box,
            info.crop_box,
            info.bleed_box,
            info.trim_box,
            info.art_box,
        ]
    }

    #[test]
    fn summary_uses_the_page_tree_and_resolves_info_strings() {
        let data = PdfBuilder::new("1.7")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [3 0 R] /Count 97 >>")
            .object(3, "<< /Type /Page /Parent 2 0 R >>")
            .object(
                4,
                "<< /Title 5 0 R /Author (Sam) /Subject 1 /ModDate (D:20260101) >>",
            )
            .object(5, "<FEFFD55C>")
            .build("/Root 1 0 R /Info 4 0 R");
        let summary = read_pdf_summary(&data, None).unwrap();
        assert_eq!(summary.page_count, 1);
        assert_eq!(summary.title.as_deref(), Some("한"));
        assert_eq!(summary.author.as_deref(), Some("Sam"));
        assert_eq!(summary.subject, None);
        assert_eq!(summary.mod_date.as_deref(), Some("D:20260101"));
    }

    #[test]
    fn reads_a_file() {
        let info = read_pdf_info(&simple_pdf(), None).unwrap();
        assert_eq!(info.version, "1.7");
        assert!(!info.encrypted);
        assert!(!info.repaired);
        assert_eq!(info.pages.len(), 1);
        let page = &info.pages[0];
        assert_eq!(page.media_box, rect(0.0, 0.0, 200.0, 300.0));
        assert_eq!((page.width, page.height), (200.0, 300.0));
        assert_eq!(page.defined_boxes, [PageBox::Media]);
    }

    #[test]
    fn reads_a_file_with_no_pages() {
        let data = PdfBuilder::new("2.0")
            .object(1, "<< /Type /Catalog /Pages 2 0 R >>")
            .object(2, "<< /Type /Pages /Kids [] /Count 0 >>")
            .build("/Root 1 0 R");
        let info = read_pdf_info(&data, None).unwrap();
        assert_eq!(info.version, "2.0");
        assert!(info.pages.is_empty());
        assert!(!info.repaired);
    }

    #[test]
    fn reports_a_direct_pages_dictionary_as_repaired() {
        let data = PdfBuilder::new("1.7")
            .object(
                1,
                "<< /Type /Catalog /Pages << /Type /Pages /Kids [2 0 R] /Count 1 >> >>",
            )
            .object(2, "<< /Type /Page /MediaBox [0 0 200 300] >>")
            .build("/Root 1 0 R");
        let info = read_pdf_info(&data, None).unwrap();
        assert_eq!(info.pages.len(), 1);
        assert!(info.repaired);
        let summary = read_pdf_summary(&data, None).unwrap();
        assert_eq!(summary.page_count, 1);
        assert!(summary.repaired);
    }

    #[test]
    fn reports_errors() {
        assert_eq!(
            read_pdf_info(b"text", None).unwrap_err().kind(),
            &ErrorKind::Parse
        );
    }

    #[test]
    fn uses_defaults() {
        let info = page("", "");
        assert_eq!(boxes(&info), [LETTER; 5]);
        assert_eq!(info.defined_boxes, []);
        assert_eq!(info.rotation, 0);
        assert_eq!(info.user_unit, 1.0);
        assert_eq!((info.width, info.height), (612.0, 792.0));
    }

    #[test]
    fn reads_invalid_media_boxes_as_letter() {
        for media in [
            "[0 0 0 100]",
            "[0 0 100 0]",
            "[0 0 100]",
            "[0 0 100 100 100]",
            "[0 0 /A 100]",
            "(text)",
            "null",
            "9 0 R",
        ] {
            let info = page("", &format!("/MediaBox {media}"));
            assert_eq!(info.media_box, LETTER, "{media}");
            assert_eq!(info.defined_boxes, [], "{media}");
        }
    }

    #[test]
    fn normalizes_boxes() {
        let info = page("", "/MediaBox [100 200 -10.5 4 0 R]");
        assert_eq!(info.media_box, rect(-10.5, 200.0, 110.5, 100.0));
        assert_eq!(info.crop_box, info.media_box);
        assert_eq!(info.defined_boxes, [PageBox::Media]);
    }

    #[test]
    fn intersects_boxes_with_the_media_box() {
        let info = page(
            "",
            "/MediaBox [0 0 100 100] /CropBox [50 50 150 150] /BleedBox [-10 -10 20 30] \
             /TrimBox [10 10 20 20] /ArtBox [0 0 1000 1000]",
        );
        assert_eq!(
            boxes(&info),
            [
                rect(0.0, 0.0, 100.0, 100.0),
                rect(50.0, 50.0, 50.0, 50.0),
                // The bleed box is intersected with the media box, not the
                // crop box.
                rect(0.0, 0.0, 20.0, 30.0),
                rect(10.0, 10.0, 10.0, 10.0),
                rect(0.0, 0.0, 100.0, 100.0),
            ]
        );
        assert_eq!(
            info.defined_boxes,
            [
                PageBox::Media,
                PageBox::Crop,
                PageBox::Bleed,
                PageBox::Trim,
                PageBox::Art
            ]
        );
    }

    #[test]
    fn reads_missing_invalid_and_outside_boxes_as_defaults() {
        let info = page(
            "",
            "/MediaBox [0 0 100 100] /CropBox [10 10 90 90] /BleedBox [100 0 200 100] \
             /TrimBox [20 20 20 50] /ArtBox [1 2 3]",
        );
        let crop = rect(10.0, 10.0, 80.0, 80.0);
        assert_eq!(
            boxes(&info),
            [rect(0.0, 0.0, 100.0, 100.0), crop, crop, crop, crop]
        );
        assert_eq!(info.defined_boxes, [PageBox::Media, PageBox::Crop]);

        // A crop box outside the media box is the media box, and the other
        // boxes follow it.
        let info = page("", "/MediaBox [0 0 100 100] /CropBox [200 200 300 300]");
        assert_eq!(boxes(&info), [rect(0.0, 0.0, 100.0, 100.0); 5]);
        assert_eq!(info.defined_boxes, [PageBox::Media]);
    }

    #[test]
    fn inherits_boxes_and_rotation_but_not_the_user_unit() {
        let info = page(
            "/MediaBox [0 0 100 200] /CropBox [0 0 50 50] /BleedBox [0 0 60 60] \
             /TrimBox [0 0 70 70] /ArtBox [0 0 80 80] /Rotate 90 /UserUnit 2",
            "/CropBox [0 0 40 40]",
        );
        assert_eq!(
            boxes(&info),
            [
                rect(0.0, 0.0, 100.0, 200.0),
                rect(0.0, 0.0, 40.0, 40.0),
                rect(0.0, 0.0, 60.0, 60.0),
                rect(0.0, 0.0, 70.0, 70.0),
                rect(0.0, 0.0, 80.0, 80.0),
            ]
        );
        assert_eq!(info.defined_boxes.len(), 5);
        assert_eq!(info.rotation, 90);
        assert_eq!(info.user_unit, 1.0);
    }

    #[test]
    fn reads_the_size_after_rotation_in_points() {
        let info = page("", "/MediaBox [0 0 100 200] /Rotate 270 /UserUnit 2");
        assert_eq!(info.user_unit, 2.0);
        assert_eq!((info.width, info.height), (400.0, 200.0));
        assert_eq!(info.media_box, rect(0.0, 0.0, 100.0, 200.0));

        let info = page("", "/MediaBox [0 0 100 200] /Rotate 180 /UserUnit 5 0 R");
        assert_eq!(info.user_unit, 45.5);
        assert_eq!((info.width, info.height), (4550.0, 9100.0));

        for unit in ["0", "-1", "/A"] {
            assert_eq!(page("", &format!("/UserUnit {unit}")).user_unit, 1.0);
        }
    }

    #[test]
    fn reads_rotations() {
        for (value, rotation) in [
            ("0", 0),
            ("90", 90),
            ("180", 180),
            ("270", 270),
            ("360", 0),
            ("450", 90),
            ("-90", 270),
            ("-270", 90),
            ("80", 0),
            ("-45", 0),
            ("135", 90),
            ("-135", 270),
            ("90.0", 90),
            ("269.9", 180),
            ("-180.5", 180),
            ("4 0 R", 270),
            ("/Ninety", 0),
            ("(90)", 0),
            ("9223372036854775807", 0),
            ("900000000000000090", 90),
            ("-9223372036854775808", 0),
        ] {
            assert_eq!(
                page("", &format!("/Rotate {value}")).rotation,
                rotation,
                "{value}"
            );
        }
        assert_eq!(page("/Rotate 90", "").rotation, 90);
        assert_eq!(page("/Rotate 90", "/Rotate 0").rotation, 0);
    }

    #[test]
    fn reads_rotation_of_real_numbers() {
        assert_eq!(read_rotation(&Object::Real(f64::NAN)), 0);
        assert_eq!(read_rotation(&Object::Real(f64::INFINITY)), 270);
        assert_eq!(read_rotation(&Object::Real(1e300)), 270);
    }

    #[test]
    fn names_boxes() {
        let names = [
            PageBox::Media,
            PageBox::Crop,
            PageBox::Bleed,
            PageBox::Trim,
            PageBox::Art,
        ]
        .map(PageBox::as_str);
        assert_eq!(names, ["media", "crop", "bleed", "trim", "art"]);
    }
}
