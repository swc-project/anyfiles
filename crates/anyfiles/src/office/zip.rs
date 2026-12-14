//! A minimal reader for the local file headers at the start of a ZIP archive.

use std::cell::RefCell;
use std::io::{self, Read};

use super::{OfficeFormat, mimetype_format};
use crate::source::ByteSource;
use crate::{read_u16_le, read_u32_le};

pub(crate) const LOCAL_FILE_HEADER_SIGNATURE: &[u8] = b"PK\x03\x04";

const LOCAL_FILE_HEADER_SIZE: usize = 30;
const FLAG_DATA_DESCRIPTOR: u16 = 1 << 3;
const METHOD_STORED: u16 = 0;
/// The 32-bit size field of an entry whose size is in the ZIP64 extra field.
const ZIP64_SIZE_SENTINEL: u32 = 0xffff_ffff;
const ZIP64_EXTRA_FIELD_ID: u16 = 1;
/// Stops a scan of a large archive whose identifying entry is not near the
/// start.
const MAX_ENTRIES: usize = 64;
/// Stops a scan of the central directory. A ZIP archive without ZIP64 has at
/// most 65,535 entries.
const MAX_DIRECTORY_ENTRIES: usize = 1 << 16;

/// The name of the entry whose contents identify an OpenDocument file.
pub(crate) const MIMETYPE: &[u8] = b"mimetype";

/// Returns the number of leading bytes that [`LocalEntries`] needs to reach
/// the same entries as on the whole archive, up to the first entry that
/// identifies the format. `is_identifying` tells if the name of an entry
/// identifies the format. The [`MIMETYPE`] entry also identifies the format,
/// and its contents are included.
pub(crate) fn detect_prefix_len(data: &[u8], is_identifying: impl Fn(&[u8]) -> bool) -> usize {
    let mut offset = 0usize;
    for _ in 0..MAX_ENTRIES {
        // The signature tells if there is a next header.
        let signature_end = offset.saturating_add(LOCAL_FILE_HEADER_SIGNATURE.len());
        if data.get(offset..signature_end) != Some(LOCAL_FILE_HEADER_SIGNATURE) {
            return signature_end;
        }
        let Some(header) = data.get(offset..offset.saturating_add(LOCAL_FILE_HEADER_SIZE)) else {
            return offset.saturating_add(LOCAL_FILE_HEADER_SIZE);
        };
        // The header is complete, so these reads succeed.
        let flags = read_u16_le(header, 6).unwrap_or(0);
        let size_field = read_u32_le(header, 18).unwrap_or(0);
        let name_len = usize::from(read_u16_le(header, 26).unwrap_or(0));
        let extra_len = usize::from(read_u16_le(header, 28).unwrap_or(0));

        let name_start = offset.saturating_add(LOCAL_FILE_HEADER_SIZE);
        let name_end = name_start.saturating_add(name_len);
        let Some(name) = data.get(name_start..name_end) else {
            return name_end;
        };
        let extra_end = name_end.saturating_add(extra_len);
        let mut compressed_size = u64::from(size_field);
        if flags & FLAG_DATA_DESCRIPTOR == 0 && size_field == ZIP64_SIZE_SENTINEL {
            // The size is in the ZIP64 extra field.
            let Some(extra) = data.get(name_end..extra_end) else {
                return extra_end;
            };
            compressed_size = zip64_compressed_size(header, extra).unwrap_or(compressed_size);
        }
        let data_end =
            extra_end.saturating_add(usize::try_from(compressed_size).unwrap_or(usize::MAX));
        if name == MIMETYPE {
            return data_end;
        }
        let has_size =
            flags & FLAG_DATA_DESCRIPTOR == 0 || !matches!(size_field, 0 | ZIP64_SIZE_SENTINEL);
        if is_identifying(name) || !has_size {
            return name_end;
        }
        offset = data_end;
    }
    offset
}

/// Reads the compressed size of an entry from the ZIP64 extra field of its
/// local file header. `header` is the local file header of the entry. The
/// field holds the uncompressed size, if the header has no size for it, and
/// then the compressed size.
fn zip64_compressed_size(header: &[u8], extra: &[u8]) -> Option<u64> {
    let mut fields = extra;
    while let Some((&[id_lo, id_hi, len_lo, len_hi], rest)) = fields.split_first_chunk::<4>() {
        let (body, rest) =
            rest.split_at_checked(usize::from(u16::from_le_bytes([len_lo, len_hi])))?;
        if u16::from_le_bytes([id_lo, id_hi]) == ZIP64_EXTRA_FIELD_ID {
            let skip = if read_u32_le(header, 22)? == ZIP64_SIZE_SENTINEL {
                8
            } else {
                0
            };
            let size = body.get(skip..skip + 8)?;
            return Some(u64::from_le_bytes(size.try_into().ok()?));
        }
        fields = rest;
    }
    None
}

/// An entry read from a local file header.
pub(crate) struct LocalEntry<'a> {
    pub name: &'a [u8],
    pub(crate) size_in_descriptor: bool,
    method: u16,
    data: &'a [u8],
}

impl<'a> LocalEntry<'a> {
    /// Returns the entry contents when they are stored without compression.
    pub fn stored_data(&self) -> Option<&'a [u8]> {
        (self.method == METHOD_STORED).then_some(self.data)
    }
}

/// Iterates over the local file headers at the start of a ZIP archive.
///
/// Iteration stops at the first header that is truncated or malformed, or
/// whose compressed size is only known from a trailing data descriptor.
pub(crate) struct LocalEntries<'a> {
    rest: &'a [u8],
    remaining: usize,
}

impl<'a> LocalEntries<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            rest: data,
            remaining: MAX_ENTRIES,
        }
    }

    fn parse_next(&mut self) -> Option<LocalEntry<'a>> {
        let (header, body) = self.rest.split_first_chunk::<LOCAL_FILE_HEADER_SIZE>()?;
        if !header.starts_with(LOCAL_FILE_HEADER_SIGNATURE) {
            return None;
        }
        let flags = read_u16_le(header, 6)?;
        let method = read_u16_le(header, 8)?;
        let size_field = read_u32_le(header, 18)?;
        let name_len = usize::from(read_u16_le(header, 26)?);
        let extra_len = usize::from(read_u16_le(header, 28)?);
        let name = body.get(..name_len)?;

        let size_in_descriptor =
            flags & FLAG_DATA_DESCRIPTOR != 0 && matches!(size_field, 0 | ZIP64_SIZE_SENTINEL);
        let payload = if size_in_descriptor {
            None
        } else {
            let mut compressed_size = u64::from(size_field);
            if flags & FLAG_DATA_DESCRIPTOR == 0 && size_field == ZIP64_SIZE_SENTINEL {
                // The size is in the ZIP64 extra field.
                let extra = body.get(name_len..name_len + extra_len).unwrap_or_default();
                compressed_size = zip64_compressed_size(header, extra).unwrap_or(compressed_size);
            }
            body.get(name_len + extra_len..).and_then(|payload| {
                payload.split_at_checked(usize::try_from(compressed_size).ok()?)
            })
        };
        // A local name can identify an entry before its payload is available.
        let (contents, rest) = payload.unwrap_or_default();

        self.rest = rest;
        Some(LocalEntry {
            name,
            size_in_descriptor,
            method,
            data: contents,
        })
    }
}

impl<'a> Iterator for LocalEntries<'a> {
    type Item = LocalEntry<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        let entry = self.parse_next();
        if entry.is_none() {
            self.rest = &[];
        }
        entry
    }
}

/// What the central directory of a ZIP archive tells about the format.
pub(crate) enum Directory {
    /// The directory lists a main document entry or an OpenDocument MIME
    /// entry that identifies the format.
    Format(OfficeFormat),
    /// The directory is complete, and no entry identifies an Office format.
    NoFormat,
    /// The source has no usable directory, for example because it ends
    /// early.
    Unavailable,
}

impl Directory {
    /// Returns the format of the directory, or `guess` when the directory is
    /// not available.
    pub(crate) fn format_or(self, guess: Option<OfficeFormat>) -> Option<OfficeFormat> {
        match self {
            Self::Format(format) => Some(format),
            Self::NoFormat => None,
            Self::Unavailable => guess,
        }
    }
}

/// Looks for a main document entry or reads the small, stored MIME entry.
#[cold]
pub(crate) fn directory_format<S: ByteSource + ?Sized>(source: &mut S) -> io::Result<Directory> {
    struct Reader<'a, S: ?Sized>(RefCell<&'a mut S>);

    impl<S: ByteSource + ?Sized> rawzip::ReaderAt for Reader<'_, S> {
        fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
            self.0.borrow_mut().read_at(offset, buffer)
        }
    }

    let len = source.len();
    let mut buffer = vec![0; rawzip::RECOMMENDED_BUFFER_SIZE];
    let archive = match rawzip::ZipLocator::new().locate_in_reader(
        Reader(RefCell::new(source)),
        &mut buffer,
        len,
    ) {
        Ok(archive) => archive,
        Err((_, error)) => return directory_error(error),
    };
    let mut entries = archive.entries(&mut buffer);
    for _ in 0..MAX_DIRECTORY_ENTRIES {
        let entry = match entries.next_entry() {
            Ok(Some(entry)) => entry,
            Ok(None) => return Ok(Directory::NoFormat),
            Err(error) => return directory_error(error),
        };
        let format = match entry.file_path().as_bytes() {
            b"word/document.xml" => OfficeFormat::Docx,
            b"xl/workbook.xml" => OfficeFormat::Xlsx,
            b"ppt/presentation.xml" => OfficeFormat::Pptx,
            MIMETYPE
                if entry.local_header_offset() == 0
                    && entry.compression_method() == rawzip::CompressionMethod::STORE =>
            {
                let mut mime = [0; 64];
                let size = entry.uncompressed_size_hint();
                if size != entry.compressed_size_hint() {
                    continue;
                }
                let Some(mime) = usize::try_from(size)
                    .ok()
                    .and_then(|size| mime.get_mut(..size))
                else {
                    continue;
                };
                let file = match archive.get_entry(entry.wayfinder()) {
                    Ok(file) => file,
                    Err(error) => return directory_error(error),
                };
                if let Err(error) = file.reader().read_exact(mime) {
                    return if error.kind() == io::ErrorKind::UnexpectedEof {
                        Ok(Directory::Unavailable)
                    } else {
                        Err(error)
                    };
                }
                return Ok(mimetype_format(mime).map_or(Directory::NoFormat, Directory::Format));
            }
            _ => continue,
        };
        return Ok(Directory::Format(format));
    }
    // The scan stopped before the end of the directory.
    Ok(Directory::Unavailable)
}

fn directory_error(error: rawzip::Error) -> io::Result<Directory> {
    match error.into_kind() {
        rawzip::ErrorKind::IO(error) if error.kind() != io::ErrorKind::UnexpectedEof => Err(error),
        _ => Ok(Directory::Unavailable),
    }
}
