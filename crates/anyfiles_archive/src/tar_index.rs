use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::ops::Range;
use tar::{GnuExtSparseHeader, GnuSparseHeader, Header, PaxExtensions};

use crate::reader::Location;
use crate::{Archive, Entry, Error, Kind, Result, TextEncoding};

type Fields = BTreeMap<String, Vec<u8>>;

fn pax_time(bytes: &[u8]) -> Result<i64> {
    let value = std::str::from_utf8(bytes)
        .map_err(Error::invalid)?
        .parse::<f64>()
        .map_err(Error::invalid)?;
    if !value.is_finite() {
        return Err(Error::invalid("invalid tar mtime"));
    }
    Ok((value * 1000.).round() as i64)
}

fn padded(size: u64) -> Result<u64> {
    size.checked_add(511)
        .map(|v| v & !511)
        .ok_or_else(Error::limit)
}
fn number(bytes: &[u8]) -> Result<u64> {
    std::str::from_utf8(bytes)
        .map_err(Error::invalid)?
        .parse()
        .map_err(Error::invalid)
}
fn field_size(fields: &Fields, key: &str) -> Result<Option<u64>> {
    fields.get(key).map(|v| number(v)).transpose()
}

fn header_checksum(bytes: &[u8; 512]) -> u32 {
    // Each lane sums 32 bytes, so it fits in u16. The compiler can
    // vectorize the sums of the 16 lanes.
    let mut lanes = [0u16; 16];
    let (blocks, _) = bytes.as_chunks::<16>();
    for block in blocks {
        for (lane, &byte) in lanes.iter_mut().zip(block) {
            *lane += u16::from(byte);
        }
    }
    let total = lanes.into_iter().map(u32::from).sum::<u32>();
    // Treat the eight bytes of the checksum field as spaces.
    let field = bytes[148..156].iter().copied().map(u32::from).sum::<u32>();
    total - field + 8 * u32::from(b' ')
}

pub(crate) fn index(archive: &mut Archive) -> Result<()> {
    let src = archive.source.clone();
    visit(&src, &archive.options().clone(), |entry, loc, _| {
        archive.push(entry, loc)
    })
}

pub(crate) fn visit(
    src: &crate::Source,
    options: &crate::OpenOptions,
    mut emit: impl FnMut(Entry, Location, u64) -> Result<()>,
) -> Result<()> {
    let mut index = 0;
    let mut offset = 0;
    let mut global_mtime = None;
    let mut global_binary = false;
    let mut local = Fields::new();
    let mut longname = None;
    let mut longlink = None;
    let mut sparse = Vec::new();
    let mut extensions_size = 0u64;
    loop {
        let mut bytes = [0u8; 512];
        if offset == src.len && index != 0 && extensions_size == 0 {
            break;
        }
        if src.len.saturating_sub(offset) < 512 {
            return Err(if offset == 0 {
                Error::new("UNSUPPORTED_FORMAT", "input is not a tar archive")
            } else {
                Error::invalid("truncated tar header")
            });
        }
        if src.len == u64::MAX {
            // Ask for the whole header in one read. A scan of a sequential
            // source sends each read to the binding.
            let n = src.reader.read_at(&mut bytes, offset)?;
            if n == 0 && index != 0 && extensions_size == 0 {
                break;
            }
            if n == 0 {
                return Err(Error::new("UNSUPPORTED_FORMAT", "input is not tar"));
            }
            src.reader
                .read_exact_at(&mut bytes[n..], offset + n as u64)?;
        } else {
            src.at(offset, &mut bytes)?;
        }
        offset += 512;
        if bytes == [0; 512] {
            if extensions_size != 0 {
                return Err(Error::invalid("missing member after tar extension"));
            }
            if index == 0 {
                let mut end = [0; 512];
                src.at(offset, &mut end)?;
                if end != [0; 512] {
                    return Err(Error::invalid("invalid empty tar"));
                }
            }
            break;
        }
        let header = Header::from_byte_slice(&bytes);
        if header.cksum().ok() != Some(header_checksum(&bytes)) {
            return Err(Error::invalid("invalid tar header checksum"));
        }
        let tag = header.entry_type().as_byte();
        let stored = header.entry_size().map_err(Error::invalid)?;
        if matches!(tag, b'x' | b'g' | b'L' | b'K') {
            extensions_size = extensions_size
                .checked_add(stored)
                .ok_or_else(Error::limit)?;
            if extensions_size > options.limits.max_entry_bytes.min(16 << 20) {
                return Err(Error::limit());
            }
            let stop = offset
                .checked_add(padded(stored)?)
                .filter(|end| *end <= src.len)
                .ok_or_else(|| Error::invalid("truncated tar extension"))?;
            let mut data = vec![0; stored as usize];
            src.at(offset, &mut data)?;
            offset = stop;
            if matches!(tag, b'L' | b'K') {
                if data.last() == Some(&0) {
                    data.pop();
                }
                if tag == b'L' {
                    longname = Some(data)
                } else {
                    longlink = Some(data)
                }
            } else {
                for item in PaxExtensions::new(&data) {
                    let item = item.map_err(Error::invalid)?;
                    let key = item.key().map_err(Error::invalid)?;
                    if tag == b'g' {
                        let value = item.value_bytes();
                        match key {
                            "path" | "linkpath" | "size" => {
                                return Err(Error::invalid(
                                    "per-member field in global PAX header",
                                ));
                            }
                            key if key.starts_with("GNU.sparse.") => {
                                return Err(Error::invalid("sparse field in global PAX header"));
                            }
                            "mtime" => {
                                global_mtime = if value.is_empty() {
                                    None
                                } else {
                                    Some(pax_time(value)?)
                                }
                            }
                            "hdrcharset" => global_binary = value == b"BINARY",
                            _ => {}
                        }
                        continue;
                    }
                    if matches!(key, "GNU.sparse.offset" | "GNU.sparse.numbytes") {
                        sparse.push(number(item.value_bytes())?)
                    }
                    if matches!(
                        key,
                        "path"
                            | "linkpath"
                            | "size"
                            | "mtime"
                            | "hdrcharset"
                            | "GNU.sparse.map"
                            | "GNU.sparse.size"
                            | "GNU.sparse.realsize"
                            | "GNU.sparse.major"
                            | "GNU.sparse.name"
                    ) {
                        local.insert(key.into(), item.value_bytes().to_vec());
                    }
                }
            }
            continue;
        }
        let fields = std::mem::take(&mut local);
        let enc = options.tar_encoding;
        let pax_enc = if fields
            .get("hdrcharset")
            .map_or(global_binary, |s| s == b"BINARY")
        {
            enc
        } else {
            TextEncoding::Utf8
        };
        let name = if let Some(p) = fields.get("GNU.sparse.name").or_else(|| fields.get("path")) {
            pax_enc.decode(p)?
        } else if let Some(p) = longname.take() {
            enc.decode(&p)?
        } else {
            enc.decode(&header.path_bytes())?
        };
        let link_target = if let Some(p) = fields.get("linkpath") {
            Some(pax_enc.decode(p)?)
        } else if let Some(p) = longlink.take() {
            Some(enc.decode(&p)?)
        } else {
            header
                .link_name_bytes()
                .map(|p| enc.decode(&p))
                .transpose()?
        };
        let stored = field_size(&fields, "size")?.unwrap_or(stored);
        let mut size = stored;
        let mut data_start = offset;
        let mut payload_size = stored;
        let mut is_sparse = false;
        if tag == b'S' {
            let gnu = header
                .as_gnu()
                .ok_or_else(|| Error::invalid("invalid GNU sparse header"))?;
            size = gnu.real_size().map_err(Error::invalid)?;
            add_gnu(&gnu.sparse, &mut sparse)?;
            let mut more = gnu.is_extended();
            while more {
                let mut ext = GnuExtSparseHeader::new();
                src.at(data_start, ext.as_mut_bytes())?;
                data_start += 512;
                add_gnu(&ext.sparse, &mut sparse)?;
                more = ext.is_extended();
            }
            is_sparse = true;
        } else if let Some(real) =
            field_size(&fields, "GNU.sparse.realsize")?.or(field_size(&fields, "GNU.sparse.size")?)
        {
            size = real;
            is_sparse = true;
            if let Some(map) = fields.get("GNU.sparse.map") {
                sparse = map
                    .split(|b| *b == b',')
                    .map(number)
                    .collect::<Result<_>>()?
            }
            if fields.get("GNU.sparse.major").is_some_and(|s| s == b"1") {
                let mut lines = BufReader::new(src.range(offset..src.len));
                let mut consumed = 0;
                let count = sparse_number(&mut lines, &mut consumed)?;
                if count > 1_000_000 {
                    return Err(Error::limit());
                }
                for _ in 0..count * 2 {
                    sparse.push(sparse_number(&mut lines, &mut consumed)?)
                }
                let map_size = padded(consumed)?;
                payload_size = stored
                    .checked_sub(map_size)
                    .ok_or_else(|| Error::invalid("invalid sparse map size"))?;
                data_start += map_size;
            }
        }
        let data_end = data_start
            .checked_add(payload_size)
            .filter(|v| *v <= src.len)
            .ok_or_else(|| Error::invalid("truncated tar member"))?;
        offset = padded(data_end)?;
        let location = if is_sparse {
            Location::Sparse(extents(&sparse, size, data_start, data_end)?)
        } else {
            Location::Tar(data_start)
        };
        let kind = match tag {
            0 | b'0' | b'7' | b'S' => Kind::File,
            b'5' => Kind::Directory,
            b'1' => Kind::Hardlink,
            b'2' => Kind::Symlink,
            _ => Kind::Other,
        };
        let mtime = match fields.get("mtime") {
            Some(bytes) => Some(pax_time(bytes)?),
            None if global_mtime.is_some() => global_mtime,
            None => header
                .mtime()
                .ok()
                .and_then(|s| i64::try_from(s).ok()?.checked_mul(1000)),
        };
        emit(
            Entry {
                name,
                kind,
                size,
                mode: header.mode().ok().map(|m| m & 0o7777),
                mtime,
                link_target,
                zip: None,
            },
            location,
            index,
        )?;
        index += 1;
        extensions_size = 0;
        longname = None;
        longlink = None;
        sparse.clear();
    }
    Ok(())
}

fn add_gnu(items: &[GnuSparseHeader], out: &mut Vec<u64>) -> Result<()> {
    for s in items.iter().filter(|s| !s.is_empty()) {
        if out.len() >= 2_000_000 {
            return Err(Error::limit());
        }
        out.extend([
            s.offset().map_err(Error::invalid)?,
            s.length().map_err(Error::invalid)?,
        ]);
    }
    Ok(())
}
fn sparse_number(lines: &mut impl BufRead, total: &mut u64) -> Result<u64> {
    let mut line = Vec::new();
    (&mut *lines).take(22).read_until(b'\n', &mut line)?;
    *total += line.len() as u64;
    if line.pop() != Some(b'\n') {
        return Err(Error::invalid("invalid sparse map number"));
    }
    number(&line)
}
fn extents(map: &[u64], size: u64, mut offset: u64, end: u64) -> Result<Vec<(Range<u64>, u64)>> {
    let (pairs, tail) = map.as_chunks::<2>();
    if !tail.is_empty() {
        return Err(Error::invalid("incomplete sparse map"));
    }
    let mut ranges = Vec::new();
    let mut prev = 0;
    for &[start, len] in pairs {
        let stop = start
            .checked_add(len)
            .filter(|v| *v <= size && start >= prev)
            .ok_or_else(|| Error::invalid("invalid sparse extents"))?;
        if len > 0 {
            ranges.push((start..stop, offset))
        }
        offset = offset.checked_add(len).ok_or_else(Error::limit)?;
        prev = stop;
    }
    if offset != end {
        return Err(Error::invalid("sparse payload size mismatch"));
    }
    Ok(ranges)
}

#[cfg(test)]
mod tests {
    use super::header_checksum;

    #[test]
    fn checksum_sums_unsigned_bytes_and_substitutes_spaces() {
        let mut bytes = [u8::MAX; 512];
        let expected = 504 * u32::from(u8::MAX) + 8 * u32::from(b' ');
        assert_eq!(header_checksum(&bytes), expected);
        bytes[148..156].copy_from_slice(b"012345\0 ");
        assert_eq!(header_checksum(&bytes), expected);
    }
}
