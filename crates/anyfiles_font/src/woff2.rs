//! Read the shared WOFF2 table stream and reconstruct a TTC directory.
use super::{Error, MAX_OUTPUT, Result};
use fontoxide_ttlib::{
    Font, ReadOptions, Tag,
    binary::{calc_checksum, get_search_range},
    sfnt::WoffLimits,
    woff2::{unpack_255_ushort, unpack_base128},
};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    ops::Range,
};

// WOFF2 specification, Table Directory Format, predefined tag values 0 to 62.
const TAGS: &[u8;252]=b"cmapheadhheahmtxmaxpnameOS/2postcvt fpgmglyflocaprepCFF VORGEBDTEBLCgasphdmxkernLTSHPCLTVDMXvheavmtxBASEGDEFGPOSGSUBEBSCJSTFMATHCBDTCBLCCOLRCPALSVG sbixacntavarbdatblocbslncvarfdscfeatfmtxfvargvarhstyjustlcarmortmorxopbdproptrakZapfSilfGlatGlocFeatSill";

fn truncated() -> Error {
    Error::Parse("truncated WOFF2 directory".into())
}

fn take<'a>(data: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (head, tail) = data.split_at_checked(len).ok_or_else(truncated)?;
    *data = tail;
    Ok(head)
}

fn base128(data: &mut &[u8]) -> Result<usize> {
    let (n, len) = unpack_base128(data)?;
    take(data, len)?;
    Ok(n as usize)
}

fn ushort(data: &mut &[u8]) -> Result<usize> {
    let (n, len) = unpack_255_ushort(data)?;
    take(data, len)?;
    Ok(n as usize)
}

fn add_size(size: usize, extra: usize) -> Result<usize> {
    size.checked_add(extra)
        .filter(|&v| v <= MAX_OUTPUT)
        .ok_or(Error::Limit)
}

struct Table<'a> {
    tag: Tag,
    entry: &'a [u8],
    stored: Range<usize>,
    transformed: bool,
}

struct Face {
    flavor: [u8; 4],
    indices: Vec<usize>,
}

struct Directory<'a> {
    tables: Vec<Table<'a>>,
    faces: Vec<Face>,
    directory_size: usize,
    stream_size: usize,
    compressed: &'a [u8],
    version: u32,
}

impl<'a> Directory<'a> {
    fn read(input: &'a [u8], collection: bool) -> Result<Self> {
        let mut data = input;
        let header = take(&mut data, 48)?;
        let word = |i| {
            u32::from_be_bytes(
                header[i..i + 4]
                    .try_into()
                    .expect("fixed WOFF2 header field"),
            ) as usize
        };
        if word(8) != input.len() {
            return Err(Error::Parse("invalid WOFF2 length".into()));
        }
        let count = u16::from_be_bytes([header[12], header[13]]) as usize;
        let mut tables = Vec::with_capacity(count);
        let mut stream_size = 0;
        let mut expanded = 0;
        let mut tags = BTreeSet::new();
        for _ in 0..count {
            let start = data;
            let flags = take(&mut data, 1)?[0];
            let code = (flags & 63) as usize;
            let raw_tag = if code == 63 {
                take(&mut data, 4)?
            } else {
                &TAGS[code * 4..code * 4 + 4]
            };
            let tag = Tag(raw_tag.try_into().expect("four byte table tag"));
            if !collection && !tags.insert(tag) {
                return Err(Error::Parse("duplicate WOFF2 table".into()));
            }
            let original = base128(&mut data)?;
            expanded = add_size(expanded, original)?;
            let transform = flags >> 6;
            let transformed = match (&tag.0, transform) {
                (b"glyf" | b"loca", 0) | (b"hmtx", 1) => true,
                (b"glyf" | b"loca", 3) => false,
                (b"glyf" | b"loca", _) => {
                    return Err(Error::Unsupported(
                        "reserved WOFF2 outline transform".into(),
                    ));
                }
                (_, 0) => false,
                _ => {
                    return Err(Error::Unsupported(format!(
                        "unsupported WOFF2 transform for {tag}"
                    )));
                }
            };
            let len = if transformed {
                base128(&mut data)?
            } else {
                original
            };
            if tag == *b"loca" && transformed && len != 0 {
                return Err(Error::Parse("invalid transformed loca length".into()));
            }
            let end = add_size(stream_size, len)?;
            tables.push(Table {
                tag,
                entry: &start[..start.len() - data.len()],
                stored: stream_size..end,
                transformed,
            });
            stream_size = end;
        }
        let mut faces = Vec::new();
        let mut directory_size = 0;
        let mut version = 0;
        if collection {
            version =
                u32::from_be_bytes(take(&mut data, 4)?.try_into().expect("four byte version"));
            if !matches!(version, 0x10000 | 0x20000) {
                return Err(Error::Unsupported(
                    "unknown WOFF2 collection version".into(),
                ));
            }
            let face_count = ushort(&mut data)?;
            if face_count == 0 {
                return Err(Error::Parse("empty WOFF2 collection".into()));
            }
            directory_size = 12 + 4 * face_count + if version == 0x20000 { 12 } else { 0 };
            for _ in 0..face_count {
                let n = ushort(&mut data)?;
                if !(1..4096).contains(&n) {
                    return Err(Error::Parse("invalid number of face tables".into()));
                }
                directory_size = add_size(directory_size, 12 + 16 * n)?;
                let flavor = take(&mut data, 4)?
                    .try_into()
                    .expect("four byte SFNT flavor");
                tags.clear();
                let mut indices = Vec::with_capacity(n);
                for _ in 0..n {
                    let index = ushort(&mut data)?;
                    let table = tables.get(index).ok_or_else(truncated)?;
                    if !tags.insert(table.tag) {
                        return Err(Error::Parse("duplicate collection member table".into()));
                    }
                    indices.push(index);
                }
                indices.sort_unstable_by_key(|&i| tables[i].tag);
                faces.push(Face { flavor, indices });
            }
        }
        let compressed = take(&mut data, word(20))?;
        let mut end = input.len() - data.len();
        if word(36) > MAX_OUTPUT {
            return Err(Error::Limit);
        }
        for (offset, length) in [(word(28), word(32)), (word(40), word(44))] {
            if offset == 0 && length == 0 {
                continue;
            }
            if offset != end.next_multiple_of(4) || length == 0 {
                return Err(Error::Parse("invalid optional WOFF2 block".into()));
            }
            end = offset
                .checked_add(length)
                .filter(|&n| n <= input.len())
                .ok_or_else(truncated)?;
        }
        if input.len() > end.next_multiple_of(4) {
            return Err(Error::Parse("unexpected bytes after WOFF2 data".into()));
        }
        Ok(Self {
            tables,
            faces,
            compressed,
            stream_size,
            directory_size,
            version,
        })
    }
}

// Reuse the single-face codec for transforms. Only its required outline and
// metric tables enter this temporary wrapper. Other tables use the shared stream.
fn transformed_face(face: &Face, tables: &[Table<'_>], stream: &[u8]) -> Result<Font> {
    let mut packed = vec![0; 48];
    let mut compressed = Vec::new();
    let mut encoder = brotli::CompressorWriter::new(&mut compressed, 8192, 0, 18);
    let mut count = 0u16;
    for &i in &face.indices {
        let table = &tables[i];
        if !matches!(
            &table.tag.0,
            b"glyf" | b"loca" | b"hmtx" | b"head" | b"maxp" | b"hhea"
        ) {
            continue;
        }
        count += 1;
        packed.extend(table.entry);
        encoder
            .write_all(&stream[table.stored.clone()])
            .map_err(Error::Io)?;
    }
    drop(encoder);
    let size = packed.len() + compressed.len();
    packed[..4].copy_from_slice(b"wOF2");
    packed[4..8].copy_from_slice(&face.flavor);
    packed[8..12].copy_from_slice(&(size as u32).to_be_bytes());
    packed[12..14].copy_from_slice(&count.to_be_bytes());
    packed[20..24].copy_from_slice(&(compressed.len() as u32).to_be_bytes());
    packed.extend(compressed);
    Ok(Font::read(
        packed,
        ReadOptions {
            woff_limits: WoffLimits {
                max_decompressed_size: Some(MAX_OUTPUT as u64),
                max_compression_ratio: None,
                ..Default::default()
            },
            ..Default::default()
        },
    )?)
}

/// Validate the complete directory before entering the single-face codec.
pub(super) fn preflight(input: &[u8]) -> Result<()> {
    Directory::read(input, false).map(|_| ())
}

pub(super) fn decode_collection(input: &[u8]) -> Result<Vec<u8>> {
    let dir = Directory::read(input, true)?;
    let mut stream = Vec::new();
    brotli::Decompressor::new(dir.compressed, 8192)
        .take(dir.stream_size as u64 + 1)
        .read_to_end(&mut stream)
        .map_err(|e| Error::Parse(e.to_string()))?;
    if stream.len() != dir.stream_size {
        return Err(Error::Parse("WOFF2 table stream length mismatch".into()));
    }
    let mut output = vec![0; dir.directory_size];
    let mut written = vec![None; dir.tables.len()];
    output[..4].copy_from_slice(b"ttcf");
    output[4..8].copy_from_slice(&dir.version.to_be_bytes());
    output[8..12].copy_from_slice(&(dir.faces.len() as u32).to_be_bytes());
    let mut cursor = 12 + dir.faces.len() * 4 + if dir.version == 0x20000 { 12 } else { 0 };
    for (index, face) in dir.faces.iter().enumerate() {
        let needs_codec = face
            .indices
            .iter()
            .any(|&i| dir.tables[i].transformed && written[i].is_none());
        let mut codec = needs_codec
            .then(|| transformed_face(face, &dir.tables, &stream))
            .transpose()?;
        output[12 + 4 * index..16 + 4 * index].copy_from_slice(&(cursor as u32).to_be_bytes());
        output[cursor..cursor + 4].copy_from_slice(&face.flavor);
        let count = face.indices.len() as u32;
        let (search, selector, shift) = get_search_range(count, 16);
        cursor += 4;
        for value in [count, search, selector, shift] {
            output[cursor..cursor + 2].copy_from_slice(&(value as u16).to_be_bytes());
            cursor += 2;
        }
        for &i in &face.indices {
            let table = &dir.tables[i];
            let record = if let Some(record) = written[i] {
                record
            } else {
                let reconstructed;
                let data = if table.transformed {
                    reconstructed = codec
                        .as_mut()
                        .expect("initialized transform codec")
                        .table_data(table.tag)?;
                    &reconstructed[..]
                } else {
                    &stream[table.stored.clone()]
                };
                let offset = output.len();
                let end = add_size(offset, data.len())?.next_multiple_of(4);
                output.extend_from_slice(data);
                output.resize(end, 0);
                if table.tag == *b"head" {
                    if data.len() < 12 {
                        return Err(Error::Parse("truncated head table".into()));
                    }
                    output[offset + 8..offset + 12].fill(0);
                }
                let record = [
                    calc_checksum(&output[offset..end]),
                    offset as u32,
                    data.len() as u32,
                ];
                written[i] = Some(record);
                record
            };
            output[cursor..cursor + 4].copy_from_slice(&table.tag.0);
            cursor += 4;
            for word in record {
                output[cursor..cursor + 4].copy_from_slice(&word.to_be_bytes());
                cursor += 4;
            }
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FaceSelector, FontFile, OutputFormat};
    #[test]
    fn external_collection_accepts_unpadded_stream_and_advisory_size() {
        // This two-face fixture was encoded by Google's WOFF2 codec via wawoff2.
        let input = include_bytes!("../tests/fixtures/pair.woff2");
        let directory = Directory::read(input, true).unwrap();
        let compressed_end = directory.compressed.as_ptr() as usize - input.as_ptr() as usize
            + directory.compressed.len();
        let mut bytes = input[..compressed_end].to_vec();
        bytes[8..12].copy_from_slice(&(compressed_end as u32).to_be_bytes());
        bytes[16..20].fill(0);
        let source = FontFile::from_bytes(bytes.into()).unwrap();
        assert_eq!(source.face_count(), 2);
        let face = source
            .convert(
                OutputFormat::Sfnt,
                Some(&FaceSelector::Name("AnyfilesTest-Second".into())),
            )
            .unwrap();
        let mut font = FontFile::from_bytes(face.into()).unwrap().load(0).unwrap();
        assert_eq!(font.glyph_count().unwrap(), 3);
        assert!(font.table_data(Tag::new(b"glyf")).unwrap().len() > 20);
    }
}
