//! A minimal reader for the local file headers at the start of a ZIP archive.

use anyformat_core::{read_u16_le, read_u32_le};

pub(crate) const LOCAL_FILE_HEADER_SIGNATURE: &[u8] = b"PK\x03\x04";

const LOCAL_FILE_HEADER_SIZE: usize = 30;
const FLAG_DATA_DESCRIPTOR: u16 = 1 << 3;
const METHOD_STORED: u16 = 0;
/// Stops a scan of a large archive whose identifying entry is not near the
/// start.
const MAX_ENTRIES: usize = 64;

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
        let compressed_size = read_u32_le(header, 18).unwrap_or(0) as usize;
        let name_len = usize::from(read_u16_le(header, 26).unwrap_or(0));
        let extra_len = usize::from(read_u16_le(header, 28).unwrap_or(0));

        let name_start = offset.saturating_add(LOCAL_FILE_HEADER_SIZE);
        let name_end = name_start.saturating_add(name_len);
        let Some(name) = data.get(name_start..name_end) else {
            return name_end;
        };
        let data_end = name_end
            .saturating_add(extra_len)
            .saturating_add(compressed_size);
        if name == MIMETYPE {
            return data_end;
        }
        let has_size = flags & FLAG_DATA_DESCRIPTOR == 0 || compressed_size != 0;
        if is_identifying(name) || !has_size {
            return name_end;
        }
        offset = data_end;
    }
    offset
}

/// An entry read from a local file header.
pub(crate) struct LocalEntry<'a> {
    pub name: &'a [u8],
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
        let data = self.rest;
        if !data.starts_with(LOCAL_FILE_HEADER_SIGNATURE) {
            return None;
        }
        let flags = read_u16_le(data, 6)?;
        let method = read_u16_le(data, 8)?;
        let compressed_size = usize::try_from(read_u32_le(data, 18)?).ok()?;
        let name_len = usize::from(read_u16_le(data, 26)?);
        let extra_len = usize::from(read_u16_le(data, 28)?);

        let name_start = LOCAL_FILE_HEADER_SIZE;
        let data_start = name_start + name_len + extra_len;
        let name = data.get(name_start..name_start + name_len)?;

        let has_size = flags & FLAG_DATA_DESCRIPTOR == 0 || compressed_size != 0;
        let data_end = data_start.checked_add(compressed_size)?;
        let (contents, rest) = match data.get(data_start..data_end) {
            Some(contents) if has_size => (contents, &data[data_end..]),
            // The entry can still be identified by its name, but the next
            // header cannot be found.
            _ => (&[][..], &[][..]),
        };

        self.rest = rest;
        Some(LocalEntry {
            name,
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
