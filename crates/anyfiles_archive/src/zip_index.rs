use chrono::{Local, NaiveDate, TimeZone};
use rawzip::time::ZipDateTimeKind;
use rawzip::{ZipFileHeaderRecord, ZipLocator};
use std::io::Read;

use crate::reader::Location;
use crate::{Archive, Entry, Error, Kind, OpenOptions, Result, TextEncoding, ZipMetadata};

pub(crate) fn index(result: &mut Archive) -> Result<()> {
    // The fixed header, name, extra fields and comment can each use the full ZIP16 length.
    let mut buffer = vec![0; 46 + 3 * usize::from(u16::MAX)];
    let zip = ZipLocator::new()
        .locate_in_reader(result.source.reader.clone(), &mut buffer, result.source.len)
        .map_err(|(_, e)| Error::invalid(e))?;
    let count = zip.entries_hint();
    if count > result.options().limits.max_entries {
        return Err(Error::limit());
    }
    let mut raw = Vec::new();
    zip.comment().read_to_end(&mut raw)?;
    let options = result.options().clone();
    result.comment = Some(match options.zip_comment_encoding {
        Some(enc) => enc.comment(&raw),
        None => std::str::from_utf8(&raw)
            .map(str::to_owned)
            .unwrap_or_else(|_| options.zip_encoding.comment(&raw)),
    });
    result.raw_comment = Some(raw);
    let mut iter = zip.entries(&mut buffer);
    while let Some(record) = iter.next_entry()? {
        if result.entries.len() as u64 >= count {
            return Err(Error::invalid("incorrect ZIP member count"));
        }
        let entry = metadata(&record, &options)?;
        result.push(entry, Location::Zip(record.wayfinder()))?;
    }
    if count != result.entries.len() as u64 {
        return Err(Error::invalid("incomplete ZIP central directory"));
    }
    result.zip = Some(zip);
    for idx in 0..result.entries.len() {
        read_target(result, idx)?;
    }
    Ok(())
}

pub(crate) fn read_target(result: &mut Archive, idx: usize) -> Result<()> {
    let entry = &result.entries[idx];
    if entry.kind == Kind::Symlink
        && entry
            .zip
            .as_ref()
            .is_some_and(|z| !z.encrypted && matches!(z.method, 0 | 8))
    {
        if entry.size > u16::MAX.into() {
            return Err(Error::limit().at(idx));
        }
        let mut bytes = Vec::new();
        result
            .payload(idx, 0, None)?
            .read_to_end(&mut bytes)
            .map_err(|e| Error::invalid(e).at(idx))?;
        result.entries[idx].link_target = Some(match std::str::from_utf8(&bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => result.options().zip_encoding.decode(&bytes)?,
        });
    }
    Ok(())
}

pub(crate) fn metadata(record: &ZipFileHeaderRecord<'_>, options: &OpenOptions) -> Result<Entry> {
    let name_bytes = record.file_path().as_bytes();
    let raw_comment = record.comment().as_bytes();
    let enc = if record.flags().is_utf8() {
        TextEncoding::Utf8
    } else {
        options.zip_encoding
    };
    let mut name = None;
    let mut comment = None;
    for (id, bytes) in record.extra_fields() {
        let (raw, out) = match id.as_u16() {
            0x7075 => (name_bytes, &mut name),
            0x6375 => (raw_comment, &mut comment),
            _ => continue,
        };
        if let [1, a, b, c, d, text @ ..] = bytes
            && u32::from_le_bytes([*a, *b, *c, *d]) == crc32fast::hash(raw)
        {
            *out = std::str::from_utf8(text).ok().map(str::to_owned);
        }
    }
    let mut name = match name {
        Some(s) => s,
        None => enc.decode(name_bytes)?,
    };
    if options.windows_separators {
        name = name.replace('\\', "/")
    }
    let mode = record.mode();
    let kind = if mode.is_symlink() {
        Kind::Symlink
    } else if record.is_dir() || name.ends_with('/') || mode.value() & 0o170000 == 0o040000 {
        Kind::Directory
    } else if matches!(mode.value() & 0o170000, 0 | 0o100000) {
        Kind::File
    } else {
        Kind::Other
    };
    Ok(Entry {
        name,
        kind,
        size: record.uncompressed_size_hint(),
        mode: Some(mode.permissions()),
        mtime: timestamp(record, options),
        link_target: None,
        zip: Some(ZipMetadata {
            method: record.compression_method().as_u16(),
            compressed_size: record.compressed_size_hint(),
            crc32: record.crc32(),
            encrypted: record.flags().is_encrypted(),
            dos_attributes: record.external_attributes() as u8,
            comment: comment.unwrap_or_else(|| enc.comment(raw_comment)),
            raw_comment: raw_comment.to_vec(),
        }),
    })
}

fn timestamp(record: &ZipFileHeaderRecord<'_>, options: &OpenOptions) -> Option<i64> {
    if !options.dos_timestamp
        && let ZipDateTimeKind::Utc(dt) = record.last_modified()
    {
        return Some(dt.to_unix() * 1000 + i64::from(dt.nanosecond() / 1_000_000));
    }
    let dos = record.last_modified_dos();
    let naive = NaiveDate::from_ymd_opt(dos.year().into(), dos.month().into(), dos.day().into())?
        .and_hms_opt(dos.hour().into(), dos.minute().into(), dos.second().into())?;
    if options.local_time {
        // Move a wall time within a spring-forward gap by the change in UTC offset.
        Local
            .from_local_datetime(&naive)
            .earliest()
            .map(|dt| dt.timestamp_millis())
            .or_else(|| {
                let before = Local
                    .from_local_datetime(&naive.checked_sub_signed(chrono::Duration::days(1))?)
                    .earliest()?;
                Some(
                    naive.and_utc().timestamp_millis()
                        - i64::from(before.offset().local_minus_utc()) * 1000,
                )
            })
    } else {
        Some(naive.and_utc().timestamp_millis())
    }
}
