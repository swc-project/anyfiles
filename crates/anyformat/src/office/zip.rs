//! A minimal reader for the local file headers at the start of a ZIP archive.

use crate::{read_u16_le, read_u32_le};

pub(crate) const LOCAL_FILE_HEADER_SIGNATURE: &[u8] = b"PK\x03\x04";

const LOCAL_FILE_HEADER_SIZE: usize = 30;
const FLAG_DATA_DESCRIPTOR: u16 = 1 << 3;
const METHOD_STORED: u16 = 0;
/// Stops a scan of a large archive whose identifying entry is not near the
/// start.
const MAX_ENTRIES: usize = 64;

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
