//! Detects file formats from the leading bytes of a file.
//!
//! Each format family has a module with its format enum and its `detect`
//! function, for example [`image::detect`]. The crate-level [`detect`] tries
//! every family and returns the first match. Use it when a file can be of any
//! family, for example the file of an upload.
//!
//! The family crates (`anyfiles_<family>`) hold the processing code of each
//! family, for example decoding. They do not detect formats.

#![deny(unsafe_code)]
// Detection reads untrusted input, so it must not index or slice unchecked.
#![cfg_attr(not(test), deny(clippy::indexing_slicing))]

mod isobmff;
mod macros;
mod riff;

pub mod archive;
pub mod audio;
pub mod font;
pub mod image;
pub mod office;
pub mod pdf;
pub mod source;
pub mod video;

use std::error::Error;
use std::fmt;
use std::io;
use std::path::Path;
use std::str::FromStr;

pub use archive::ArchiveFormat;
pub use audio::AudioFormat;
pub use font::FontFormat;
pub use image::ImageFormat;
pub use office::OfficeFormat;
pub use pdf::{PdfFormat, PdfVersion};
pub use video::VideoFormat;

use source::{ByteSource, FileSource, read_prefix};

/// A four-character code, such as an ISO BMFF brand or a RIFF form type.
type FourCc = [u8; 4];

/// Reads a big-endian `u32` at `offset`, or returns `None` when `data` is too
/// short.
#[inline]
fn read_u32_be(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

/// Reads a little-endian `u32` at `offset`, or returns `None` when `data` is
/// too short.
#[inline]
fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// Reads a little-endian `u16` at `offset`, or returns `None` when `data` is
/// too short.
#[inline]
fn read_u16_le(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

/// Reads a four-character code at `offset`, or returns `None` when `data` is
/// too short.
#[inline]
fn read_fourcc(data: &[u8], offset: usize) -> Option<FourCc> {
    data.get(offset..offset.checked_add(4)?)?.try_into().ok()
}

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
    /// Archives and compressed files, for example ZIP and gzip.
    Archive,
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
        Self::Archive,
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
            Self::Archive => "archive",
            Self::Pdf => "pdf",
            Self::Office => "office",
        }
    }

    /// Identifies the format of `data` with the `detect` function of this
    /// family only, for example [`image::detect`].
    pub fn detect(self, data: &[u8]) -> Option<Format> {
        match self {
            Self::Image => image::detect(data).map(Format::Image),
            Self::Video => video::detect(data).map(Format::Video),
            Self::Audio => audio::detect(data).map(Format::Audio),
            Self::Font => font::detect(data).map(Format::Font),
            Self::Archive => archive::detect(data).map(Format::Archive),
            Self::Pdf => pdf::detect(data).map(Format::Pdf),
            Self::Office => office::detect(data).map(Format::Office),
        }
    }

    /// The number of leading bytes that [`Family::detect`] needs to give its
    /// final result for this input, from the `detect_prefix_len` function of
    /// this family, for example [`image::detect_prefix_len`].
    pub fn detect_prefix_len(self, data: &[u8]) -> usize {
        match self {
            Self::Image => image::detect_prefix_len(data),
            Self::Video => video::detect_prefix_len(data),
            Self::Audio => audio::detect_prefix_len(data),
            Self::Font => font::detect_prefix_len(data),
            Self::Archive => archive::detect_prefix_len(data),
            Self::Pdf => pdf::detect_prefix_len(data),
            Self::Office => office::detect_prefix_len(data),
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
            Self::Archive => ArchiveFormat::ALL
                .iter()
                .copied()
                .map(Format::Archive)
                .collect(),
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
    /// A format of the archive family.
    Archive(ArchiveFormat),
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
            Self::Archive(_) => Family::Archive,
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
            Self::Archive(format) => format.as_str(),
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
            Self::Archive(format) => format.mime_type(),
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
            Self::Archive(format) => format.extensions(),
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
/// font, archive, PDF, office) and returns the first match. Each family reads only
/// the leading bytes; see the `detect` function of each family module for the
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

/// The number of leading bytes that [`detect`] needs to give its final
/// result for this input: the largest value of the `detect_prefix_len`
/// functions of the families. The value can grow when more bytes are
/// available. The maximum value is 16 MiB ([`source::MAX_PREFIX_LEN`]).
pub fn detect_prefix_len(data: &[u8]) -> usize {
    // Archive already includes the Office prefix requirement.
    Family::ALL
        .iter()
        .filter(|&&family| family != Family::Office)
        .map(|family| family.detect_prefix_len(data))
        .max()
        .unwrap_or(0)
}

/// The number of leading bytes that [`detect_in`] needs to give its final
/// result for this input with the families in `families`. Returns 0 when
/// `families` is empty.
pub fn detect_prefix_len_in(data: &[u8], families: &[Family]) -> usize {
    families
        .iter()
        .map(|family| family.detect_prefix_len(data))
        .max()
        .unwrap_or(0)
}

/// Identifies the format of `source`. Reads the leading bytes that
/// [`detect_prefix_len`] asks for and may check a ZIP central directory.
pub fn detect_source<S: ByteSource + ?Sized>(source: &mut S) -> io::Result<Option<Format>> {
    detect_source_in(source, Family::ALL)
}

/// Identifies the format of `source` with the families in `families` only.
/// Reads the leading bytes that [`detect_prefix_len_in`] asks for and may
/// check a ZIP central directory.
pub fn detect_source_in<S: ByteSource + ?Sized>(
    source: &mut S,
    families: &[Family],
) -> io::Result<Option<Format>> {
    let data = read_prefix(source, |data| detect_prefix_len_in(data, families))?;
    // The prefix ends inside an ID3v2 tag that is larger than the prefix
    // limit. Only the audio family can see the stream after the tag.
    if families.contains(&Family::Audio)
        && audio::id3v2_tag_len(&data).is_some_and(|len| data.len() < len)
        && let Some(format) = audio::detect_source(source)?
    {
        return Ok(Some(Format::Audio(format)));
    }
    if data.starts_with(office::LOCAL_FILE_HEADER_SIGNATURE) {
        return detect_zip_source_in(source, &data, families);
    }
    Ok(detect_in(&data, families))
}

fn detect_zip_source_in<S: ByteSource + ?Sized>(
    source: &mut S,
    data: &[u8],
    families: &[Family],
) -> io::Result<Option<Format>> {
    let mut office_format = None;
    for &family in Family::ALL
        .iter()
        .filter(|family| families.contains(family))
    {
        match family {
            Family::Archive => {
                office_format = office::detect_zip_source(source, data)?;
                if office_format.is_none() {
                    return Ok(Some(Format::Archive(ArchiveFormat::Zip)));
                }
            }
            Family::Office => {
                // Keep the result from the archive check when both families are selected.
                let format = match office_format {
                    Some(format) => Some(format),
                    None => office::detect_zip_source(source, data)?,
                };
                return Ok(format.map(Format::Office));
            }
            _ => {
                if let Some(format) = family.detect(data) {
                    return Ok(Some(format));
                }
            }
        }
    }
    Ok(None)
}

/// Identifies the format of the file at `path`. Reads only the leading bytes
/// that [`detect_prefix_len`] asks for.
pub fn detect_file(path: impl AsRef<Path>) -> io::Result<Option<Format>> {
    detect_file_in(path, Family::ALL)
}

/// Identifies the format of the file at `path` with the families in
/// `families` only. Reads only the leading bytes that
/// [`detect_prefix_len_in`] asks for.
pub fn detect_file_in(path: impl AsRef<Path>, families: &[Family]) -> io::Result<Option<Format>> {
    detect_source_in(&mut FileSource::open(path)?, families)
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
    use source::CountingSource;

    use super::*;

    /// Returns the detection samples of every family, with the format that
    /// the `detect` function of the family returns for them.
    fn samples() -> Vec<(Vec<u8>, Format)> {
        let mut samples: Vec<(Vec<u8>, Format)> = Vec::new();
        samples.extend(
            image::detect_cases()
                .into_iter()
                .map(|(d, f)| (d, Format::Image(f))),
        );
        samples.extend(
            video::detect_cases()
                .into_iter()
                .map(|(d, f)| (d, Format::Video(f))),
        );
        samples.extend(
            audio::detect_cases()
                .into_iter()
                .map(|(d, f)| (d, Format::Audio(f))),
        );
        samples.extend(
            font::detect_cases()
                .into_iter()
                .map(|(d, f)| (d, Format::Font(f))),
        );
        samples.extend(
            archive::detect_cases()
                .into_iter()
                .map(|(d, f)| (d, Format::Archive(f))),
        );
        samples.extend(
            pdf::detect_cases()
                .into_iter()
                .map(|(d, _)| (d, Format::Pdf(PdfFormat::Pdf))),
        );
        samples.extend(
            office::detect_cases()
                .into_iter()
                .map(|(d, f)| (d, Format::Office(f))),
        );
        samples
    }

    #[test]
    fn detects_the_samples_of_each_family() {
        let samples = samples();
        for &family in Family::ALL {
            assert!(
                samples.iter().any(|(_, format)| format.family() == family),
                "no samples of {family}"
            );
        }
        // Each format has a sample in the `detect_cases` of its family.
        for format in supported_formats() {
            assert!(
                samples.iter().any(|(_, sample)| *sample == format),
                "add a sample of {}/{format} to detect_cases of the {} module",
                format.family(),
                format.family()
            );
        }
        for (data, expected) in &samples {
            let family = expected.family();
            assert_eq!(detect(data), Some(*expected), "{family}/{expected}");
            // No other family matches the sample.
            let matching: Vec<Family> = Family::ALL
                .iter()
                .copied()
                .filter(|family| family.detect(data).is_some())
                .collect();
            assert_eq!(matching, [family], "{family}/{expected}");
            assert_eq!(detect_in(data, &[family]), Some(*expected));
            // The prefix that the family asks for gives the same result.
            let len = family.detect_prefix_len(data).min(data.len());
            assert_eq!(
                family.detect(&data[..len]),
                Some(*expected),
                "{family}/{expected}"
            );
            // The prefix that every family asks for gives the same result,
            // and the source functions read no more than that prefix.
            let len = detect_prefix_len(data);
            assert_eq!(
                len,
                detect_prefix_len_in(data, Family::ALL),
                "{family}/{expected}"
            );
            let len = len.min(data.len());
            assert_eq!(detect(&data[..len]), Some(*expected), "{family}/{expected}");
            let mut source = CountingSource::new(data.as_slice());
            assert_eq!(
                detect_source(&mut source).unwrap(),
                Some(*expected),
                "{family}/{expected}"
            );
            assert!(source.end() <= len as u64, "{family}/{expected}");
            let mut source = CountingSource::new(data.as_slice());
            assert_eq!(
                detect_source_in(&mut source, &[family]).unwrap(),
                Some(*expected),
                "{family}/{expected}"
            );
            let family_len = family.detect_prefix_len(data).min(data.len());
            assert!(source.end() <= family_len as u64, "{family}/{expected}");
        }
    }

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
    fn detects_a_tar_archive_of_a_pdf_file() {
        // The PDF header of the first entry is at offset 512, in the bytes
        // that the PDF family searches. The archive family comes first.
        let mut tar = vec![0u8; 1024];
        tar[..8].copy_from_slice(b"file.pdf");
        tar[257..263].copy_from_slice(b"ustar\0");
        tar[512..521].copy_from_slice(b"%PDF-1.7\n");
        assert_eq!(detect(&tar), Some(Format::Archive(ArchiveFormat::Tar)));
    }

    #[test]
    fn detects_a_zip_source_in_family_order() {
        let pdf_entry = (b"file.pdf".as_slice(), b"%PDF-1.7\n".as_slice());
        let zip = office::zip_archive(&[pdf_entry]);
        let docx = office::zip_archive(&[pdf_entry, (b"word/document.xml", b"<w:document/>")]);
        let families = [Family::Office, Family::Pdf, Family::Archive];

        assert_eq!(
            detect_source_in(&mut zip.as_slice(), &families).unwrap(),
            Some(Format::Archive(ArchiveFormat::Zip)),
        );
        assert_eq!(
            detect_source_in(&mut docx.as_slice(), &families).unwrap(),
            Some(Format::Pdf(PdfFormat::Pdf)),
        );
        assert_eq!(
            detect_source_in(&mut docx.as_slice(), &[Family::Archive]).unwrap(),
            None,
        );
        assert_eq!(
            detect_source_in(&mut docx.as_slice(), &[Family::Office]).unwrap(),
            Some(Format::Office(OfficeFormat::Docx)),
        );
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
    fn limits_the_prefix_to_the_families() {
        // An ID3v2 tag with a body of 100000 bytes: the audio family asks for
        // the whole tag, and the other families ask for fewer bytes.
        let mut data = b"ID3\x04\0\0".to_vec();
        data.extend_from_slice(&[0x00, 0x06, 0x0d, 0x20]);
        assert_eq!(
            detect_prefix_len(&data),
            Family::Audio.detect_prefix_len(&data)
        );
        assert!(detect_prefix_len_in(&data, &[Family::Image]) < detect_prefix_len(&data));
        assert_eq!(detect_prefix_len_in(&data, &[]), 0);

        let mut source = CountingSource::new(data.as_slice());
        assert_eq!(detect_source_in(&mut source, &[]).unwrap(), None);
        assert_eq!(source.bytes_read(), 0);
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
            + ArchiveFormat::ALL.len()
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
