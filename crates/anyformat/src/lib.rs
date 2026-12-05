//! Detects the format of a file of any family that anyformat supports.
//!
//! [`detect`] tries the `detect` function of each family crate and returns
//! the first match. Use it when a file can be of any family, for example the
//! file of an upload. It uses only the detection code of the family crates.

#![deny(unsafe_code)]

use std::error::Error;
use std::fmt;
use std::str::FromStr;

pub use anyformat_audio::AudioFormat;
pub use anyformat_font::FontFormat;
pub use anyformat_image::ImageFormat;
pub use anyformat_office::OfficeFormat;
pub use anyformat_pdf::PdfFormat;
pub use anyformat_video::VideoFormat;

/// A format family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Family {
    /// Images, for example PNG and JPEG.
    Image,
    /// Video, for example MP4 and WebM.
    Video,
    /// Audio, for example MP3 and FLAC.
    Audio,
    /// Fonts, for example TTF and WOFF2.
    Font,
    /// PDF documents.
    Pdf,
    /// Office documents, for example DOCX and ODT.
    Office,
}

impl Family {
    /// Every family, in the order that [`detect`] tries them.
    pub const ALL: &'static [Self] = &[
        Self::Image,
        Self::Video,
        Self::Audio,
        Self::Font,
        Self::Pdf,
        Self::Office,
    ];

    /// Returns the stable lowercase name of the family, for example `"image"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Font => "font",
            Self::Pdf => "pdf",
            Self::Office => "office",
        }
    }

    /// Identifies the format of `data` with the `detect` function of this
    /// family only.
    pub fn detect(self, data: &[u8]) -> Option<Format> {
        match self {
            Self::Image => anyformat_image::detect(data).map(Format::Image),
            Self::Video => anyformat_video::detect(data).map(Format::Video),
            Self::Audio => anyformat_audio::detect(data).map(Format::Audio),
            Self::Font => anyformat_font::detect(data).map(Format::Font),
            Self::Pdf => anyformat_pdf::detect(data).map(Format::Pdf),
            Self::Office => anyformat_office::detect(data).map(Format::Office),
        }
    }

    /// Returns every format of this family.
    pub fn formats(self) -> Vec<Format> {
        match self {
            Self::Image => ImageFormat::ALL
                .iter()
                .copied()
                .map(Format::Image)
                .collect(),
            Self::Video => VideoFormat::ALL
                .iter()
                .copied()
                .map(Format::Video)
                .collect(),
            Self::Audio => AudioFormat::ALL
                .iter()
                .copied()
                .map(Format::Audio)
                .collect(),
            Self::Font => FontFormat::ALL.iter().copied().map(Format::Font).collect(),
            Self::Pdf => PdfFormat::ALL.iter().copied().map(Format::Pdf).collect(),
            Self::Office => OfficeFormat::ALL
                .iter()
                .copied()
                .map(Format::Office)
                .collect(),
        }
    }
}

impl fmt::Display for Family {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Family {
    type Err = ParseFamilyError;

    /// Parses the name that [`Family::as_str`] returns.
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .iter()
            .copied()
            .find(|family| family.as_str() == name)
            .ok_or_else(|| ParseFamilyError {
                name: name.to_owned(),
            })
    }
}

/// The error of [`Family::from_str`] for a name that is not a family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseFamilyError {
    name: String,
}

impl fmt::Display for ParseFamilyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown family \"{}\"", self.name)
    }
}

impl Error for ParseFamilyError {}

/// A format that [`detect`] can identify, with its family.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Format {
    /// A format of the image family.
    Image(ImageFormat),
    /// A format of the video family.
    Video(VideoFormat),
    /// A format of the audio family.
    Audio(AudioFormat),
    /// A format of the font family.
    Font(FontFormat),
    /// A format of the PDF family.
    Pdf(PdfFormat),
    /// A format of the office family.
    Office(OfficeFormat),
}

impl Format {
    /// Returns the family of the format.
    pub const fn family(self) -> Family {
        match self {
            Self::Image(_) => Family::Image,
            Self::Video(_) => Family::Video,
            Self::Audio(_) => Family::Audio,
            Self::Font(_) => Family::Font,
            Self::Pdf(_) => Family::Pdf,
            Self::Office(_) => Family::Office,
        }
    }

    /// Returns the stable lowercase identifier of the format in its family,
    /// for example `"png"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image(format) => format.as_str(),
            Self::Video(format) => format.as_str(),
            Self::Audio(format) => format.as_str(),
            Self::Font(format) => format.as_str(),
            Self::Pdf(format) => format.as_str(),
            Self::Office(format) => format.as_str(),
        }
    }

    /// Returns the most common MIME type of the format.
    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Image(format) => format.mime_type(),
            Self::Video(format) => format.mime_type(),
            Self::Audio(format) => format.mime_type(),
            Self::Font(format) => format.mime_type(),
            Self::Pdf(format) => format.mime_type(),
            Self::Office(format) => format.mime_type(),
        }
    }

    /// Returns the usual file extensions of the format, without a dot. The
    /// first extension is the most common one.
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Image(format) => format.extensions(),
            Self::Video(format) => format.extensions(),
            Self::Audio(format) => format.extensions(),
            Self::Font(format) => format.extensions(),
            Self::Pdf(format) => format.extensions(),
            Self::Office(format) => format.extensions(),
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Identifies the format of `data` from its leading bytes.
///
/// Tries the families in the order of [`Family::ALL`] (image, video, audio,
/// font, PDF, office) and returns the first match. Each family reads only
/// the leading bytes; see the `detect` function of each family crate for the
/// number of bytes that it needs.
pub fn detect(data: &[u8]) -> Option<Format> {
    detect_in(data, Family::ALL)
}

/// Identifies the format of `data` with the families in `families` only.
///
/// The families are tried in the order of [`Family::ALL`], not in the order
/// of `families`. Returns `None` when `families` is empty.
pub fn detect_in(data: &[u8], families: &[Family]) -> Option<Format> {
    Family::ALL
        .iter()
        .filter(|family| families.contains(family))
        .find_map(|family| family.detect(data))
}

/// Returns every format that [`detect`] can return, grouped by family in the
/// order of [`Family::ALL`].
pub fn supported_formats() -> Vec<Format> {
    Family::ALL
        .iter()
        .flat_map(|family| family.formats())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_formats_of_each_family() {
        assert_eq!(
            detect(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
            Some(Format::Image(ImageFormat::Png))
        );
        assert_eq!(
            detect(b"\0\0\0\x18ftypM4A \0\0\0\0M4A mp42"),
            Some(Format::Audio(AudioFormat::M4a))
        );
        assert_eq!(
            detect(b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2"),
            Some(Format::Video(VideoFormat::Mp4))
        );
        assert_eq!(detect(b"%PDF-1.7\n"), Some(Format::Pdf(PdfFormat::Pdf)));
    }

    #[test]
    fn limits_families() {
        let png = b"\x89PNG\r\n\x1a\n";
        assert_eq!(detect_in(png, &[Family::Audio]), None);
        assert_eq!(detect_in(png, &[]), None);
        assert_eq!(
            detect_in(png, &[Family::Audio, Family::Image]),
            Some(Format::Image(ImageFormat::Png))
        );
    }

    #[test]
    fn rejects_unknown_data() {
        assert_eq!(detect(b""), None);
        assert_eq!(detect(b"plain text"), None);
        assert_eq!(detect(&[0x5a; 16]), None);
    }

    #[test]
    fn describes_pdf() {
        let pdf = Format::Pdf(PdfFormat::Pdf);
        assert_eq!(pdf.family(), Family::Pdf);
        assert_eq!(pdf.as_str(), "pdf");
        assert_eq!(pdf.mime_type(), "application/pdf");
        assert_eq!(pdf.extensions(), &["pdf"]);
        assert_eq!(pdf.to_string(), "pdf");
    }

    #[test]
    fn parses_family_names() {
        for &family in Family::ALL {
            assert_eq!(family.as_str().parse(), Ok(family));
        }
        let error = "zip".parse::<Family>().unwrap_err();
        assert_eq!(error.to_string(), "unknown family \"zip\"");
    }

    #[test]
    fn lists_supported_formats() {
        let formats = supported_formats();
        let total = ImageFormat::ALL.len()
            + VideoFormat::ALL.len()
            + AudioFormat::ALL.len()
            + FontFormat::ALL.len()
            + PdfFormat::ALL.len()
            + OfficeFormat::ALL.len();
        assert_eq!(formats.len(), total);
        assert_eq!(formats[0], Format::Image(ImageFormat::Png));
        assert!(formats.contains(&Format::Pdf(PdfFormat::Pdf)));
        for format in formats {
            assert!(!format.extensions().is_empty(), "{format}");
        }
    }
}
