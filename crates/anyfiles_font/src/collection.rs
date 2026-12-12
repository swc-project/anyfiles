//! WOFF2 collection directory and shared, untransformed table stream.

use super::{Error, FontFile, MAX_OUTPUT, Result};
use fontoxide_ttlib::{
    Tag,
    woff2::{pack_255_ushort, pack_base128},
};
use std::{collections::BTreeMap, io::Write};

pub(super) fn encode(file: &FontFile, quality: u32) -> Result<Vec<u8>> {
    let mut table_indices = BTreeMap::new();
    let mut directory = Vec::new();
    let mut faces = Vec::new();
    let mut stream = Vec::new();
    for index in 0..file.count {
        let font = file.load(index)?;
        let reader = font.reader().expect("a loaded font has a reader");
        let mut indices = Vec::new();
        // WOFF2 numbers a glyf/loca pair consecutively, even when
        // only one of its members is shared between two TTC faces.
        let mut entries: Vec<_> = reader.entries().iter().collect();
        entries.sort_by_key(|e| match &e.tag.0 {
            b"glyf" => 0,
            b"loca" => 1,
            _ => 2,
        });
        let pair = entries
            .iter()
            .filter(|e| e.tag == *b"glyf" || e.tag == *b"loca")
            .map(|e| (e.offset, e.length))
            .collect::<Vec<_>>();
        for entry in entries {
            if entry.tag == *b"DSIG" {
                continue;
            }
            let companion = if entry.tag == *b"glyf" || entry.tag == *b"loca" {
                pair.as_slice()
            } else {
                &[]
            };
            let key = (entry.offset, entry.length, entry.tag, companion.to_vec());
            let next = u16::try_from(table_indices.len()).map_err(|_| Error::Limit)?;
            let id = match table_indices.entry(key) {
                std::collections::btree_map::Entry::Occupied(e) => *e.get(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let data = reader.table_data(entry.tag)?;
                    if stream.len().saturating_add(data.len()) > MAX_OUTPUT {
                        return Err(Error::Limit);
                    }
                    // Known glyf and loca tags use transform version 3 for a null transform.
                    match entry.tag {
                        Tag(t) if t == *b"glyf" => directory.push(0xca),
                        Tag(t) if t == *b"loca" => directory.push(0xcb),
                        tag => {
                            directory.push(63);
                            directory.extend(tag.0);
                        }
                    }
                    directory.extend(pack_base128(data.len() as u32));
                    stream.extend_from_slice(&data);
                    *e.insert(next)
                }
            };
            indices.push(id);
        }
        if faces.len().saturating_add(indices.len() * 3 + 7) > MAX_OUTPUT {
            return Err(Error::Limit);
        }
        faces.extend(pack_255_ushort(indices.len() as i64)?);
        faces.extend(font.sfnt_version.0);
        for id in indices {
            faces.extend(pack_255_ushort(i64::from(id))?);
        }
    }
    let count = u16::try_from(table_indices.len()).map_err(|_| Error::Limit)?;
    directory.extend(0x0001_0000u32.to_be_bytes());
    directory.extend(pack_255_ushort(file.count as i64)?);
    directory.extend(faces);
    let mut compressed = Vec::new();
    {
        let mut encoder = brotli::CompressorWriter::new(&mut compressed, 8192, quality, 22);
        encoder.write_all(&stream).map_err(Error::Io)?;
    }
    let len = (48 + directory.len() + compressed.len()).next_multiple_of(4);
    if len > MAX_OUTPUT {
        return Err(Error::Limit);
    }
    let mut out = Vec::with_capacity(len);
    out.extend(b"wOF2ttcf");
    out.extend((len as u32).to_be_bytes());
    out.extend(count.to_be_bytes());
    out.extend([0; 2]);
    out.extend((file.data.len() as u32).to_be_bytes());
    out.extend((compressed.len() as u32).to_be_bytes());
    out.resize(48, 0);
    out.extend(directory);
    out.extend(compressed);
    out.resize(len, 0);
    Ok(out)
}
