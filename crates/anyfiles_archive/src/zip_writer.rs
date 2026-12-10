use crate::writer::{Output, copy_checked};
use crate::{
    Comment, CreateOptions, Entry, Error, Kind, Result, TextEncoding, WriteEntry, ZipMetadata,
};
use flate2::write::DeflateEncoder;
use rawzip::time::{DosDateTime, UtcDateTime};
use std::io::{self, Read, Seek, Write};

struct Record {
    name: Vec<u8>,
    comment: Vec<u8>,
    extra: Vec<u8>,
    mode: u32,
    dos: u8,
    time: DosDateTime,
    method: u16,
    flags: u16,
    offset: u64,
    size: u64,
    compressed: u64,
    crc: u32,
    large: bool,
}

fn short(n: usize) -> Result<u16> {
    u16::try_from(n)
        .map_err(|_| Error::new("ERR_OUT_OF_RANGE", "ZIP header field exceeds 65535 bytes"))
}
fn u16le(out: &mut Vec<u8>, n: u16) {
    out.extend(n.to_le_bytes())
}
fn u32le(out: &mut Vec<u8>, n: u32) {
    out.extend(n.to_le_bytes())
}
fn u64le(out: &mut Vec<u8>, n: u64) {
    out.extend(n.to_le_bytes())
}
fn extra(buf: &mut Vec<u8>, id: u16, bytes: &[u8]) -> Result<()> {
    u16le(buf, id);
    u16le(buf, short(bytes.len())?);
    buf.extend(bytes);
    Ok(())
}
fn unicode_extra(buf: &mut Vec<u8>, id: u16, text: &str, encoded: &[u8]) -> Result<()> {
    let mut body = vec![1];
    u32le(&mut body, crc32fast::hash(encoded));
    body.extend(text.as_bytes());
    extra(buf, id, &body)
}

impl Record {
    fn header(&self, central: bool) -> Result<Vec<u8>> {
        let large_offset = self.offset >= u64::from(u32::MAX);
        let zip64_offset = central && large_offset;
        let zip64_data_len = 16 * u16::from(self.large) + 8 * u16::from(zip64_offset);
        let zip64_extra_len = if zip64_data_len == 0 {
            0
        } else {
            usize::from(zip64_data_len) + 4
        };
        let name_len = short(self.name.len())?;
        let extra_len = short(self.extra.len() + zip64_extra_len)?;
        let comment_len = if central {
            short(self.comment.len())?
        } else {
            0
        };
        let fixed_len = if central { 46 } else { 30 };
        let capacity =
            fixed_len + usize::from(name_len) + usize::from(extra_len) + usize::from(comment_len);
        let mut bytes = Vec::with_capacity(capacity);
        if central {
            u32le(&mut bytes, 0x02014b50);
            u16le(&mut bytes, 0x032d)
        } else {
            u32le(&mut bytes, 0x04034b50)
        }
        u16le(&mut bytes, if self.large || large_offset { 45 } else { 20 });
        u16le(&mut bytes, self.flags);
        u16le(&mut bytes, self.method);
        u16le(&mut bytes, self.time.packed_time());
        u16le(&mut bytes, self.time.packed_date());
        u32le(&mut bytes, self.crc);
        u32le(
            &mut bytes,
            if self.large {
                u32::MAX
            } else {
                self.compressed as u32
            },
        );
        u32le(
            &mut bytes,
            if self.large {
                u32::MAX
            } else {
                self.size as u32
            },
        );
        u16le(&mut bytes, name_len);
        u16le(&mut bytes, extra_len);
        if central {
            u16le(&mut bytes, comment_len);
            u16le(&mut bytes, 0);
            u16le(&mut bytes, 0);
            u32le(&mut bytes, (self.mode << 16) | u32::from(self.dos));
            u32le(&mut bytes, self.offset.min(u32::MAX.into()) as u32)
        }
        bytes.extend(&self.name);
        bytes.extend(&self.extra);
        if zip64_data_len != 0 {
            u16le(&mut bytes, 1);
            u16le(&mut bytes, zip64_data_len);
            if self.large {
                u64le(&mut bytes, self.size);
                u64le(&mut bytes, self.compressed);
            }
            if zip64_offset {
                u64le(&mut bytes, self.offset)
            }
        }
        if central {
            bytes.extend(&self.comment)
        }
        Ok(bytes)
    }
}

pub(crate) struct ZipWriter<W> {
    output: Output<W>,
    records: Vec<Vec<u8>>,
    comment: Vec<u8>,
    force_large: bool,
    dir_size: u64,
}
impl<W: Write> ZipWriter<W> {
    pub(crate) fn new(output: Output<W>, options: &CreateOptions) -> Result<Self> {
        let comment = options
            .comment
            .as_ref()
            .map(|v| v.bytes(options.encoding))
            .transpose()?
            .unwrap_or_default();
        short(comment.len())?;
        Ok(Self {
            output,
            records: Vec::new(),
            comment,
            force_large: options.force_zip64,
            dir_size: 0,
        })
    }
    pub(crate) fn append(
        &mut self,
        options: &CreateOptions,
        entry: WriteEntry,
        input: &mut impl Read,
        limit: u64,
    ) -> Result<Entry> {
        let (mut record, level, descriptor) = record(options, &entry, self.output.count)?;
        let method = record.method;
        let large = record.large;
        let link = entry.target.as_deref().unwrap_or("").as_bytes();
        let mut link_reader = link;
        let (data, size): (&mut dyn Read, Option<u64>) = if entry.kind == Kind::Symlink {
            (&mut link_reader, Some(link.len() as u64))
        } else {
            (input, entry.size)
        };
        if size.is_some_and(|n| n > limit) {
            return Err(Error::limit());
        }
        if descriptor || (entry.kind == Kind::Directory && method == 0) {
            self.output.write_all(&record.header(false)?)?;
            let start = self.output.count;
            let (n, crc) = compress(data, &mut self.output, method, level, limit, size)?;
            record.size = n;
            record.compressed = self.output.count - start;
            record.crc = crc;
            if descriptor {
                let mut trailer = Vec::new();
                u32le(&mut trailer, 0x08074b50);
                u32le(&mut trailer, crc);
                if large {
                    u64le(&mut trailer, record.compressed);
                    u64le(&mut trailer, n)
                } else {
                    u32le(&mut trailer, record.compressed as u32);
                    u32le(&mut trailer, n as u32)
                }
                self.output.write_all(&trailer)?;
            }
        } else {
            let mut spool = Output {
                inner: crate::temporary_file()?,
                count: 0,
                limit: options.limits.max_input_bytes - self.output.count,
            };
            let (n, crc) = compress(data, &mut spool, method, level, limit, size)?;
            record.size = n;
            record.crc = crc;
            record.compressed = spool.count;
            self.output.write_all(&record.header(false)?)?;
            spool.inner.rewind()?;
            io::copy(&mut spool.inner, &mut self.output)?;
        }
        let header = record.header(true)?;
        self.dir_size = self
            .dir_size
            .checked_add(header.len() as u64)
            .ok_or_else(Error::limit)?;
        if self.dir_size > options.limits.max_input_bytes - self.output.count {
            return Err(Error::limit());
        }
        self.records.push(header);
        Ok(Entry {
            name: entry.name,
            kind: entry.kind,
            size: record.size,
            mode: entry.mode,
            mtime: entry.mtime,
            link_target: entry.target,
            zip: Some(ZipMetadata {
                method,
                compressed_size: record.compressed,
                crc32: record.crc,
                encrypted: false,
                dos_attributes: record.dos,
                comment: options.encoding.comment(&record.comment),
                raw_comment: record.comment,
            }),
        })
    }
    pub(crate) fn finish(mut self) -> Result<W> {
        let start = self.output.count;
        let n = self.records.len() as u64;
        for record in self.records {
            self.output.write_all(&record)?
        }
        let size = self.output.count - start;
        let mut end = Vec::new();
        let zip64 = self.force_large
            || n >= u64::from(u16::MAX)
            || size >= u64::from(u32::MAX)
            || start >= u64::from(u32::MAX);
        if zip64 {
            u32le(&mut end, 0x06064b50);
            u64le(&mut end, 44);
            u16le(&mut end, 45);
            u16le(&mut end, 45);
            u32le(&mut end, 0);
            u32le(&mut end, 0);
            u64le(&mut end, n);
            u64le(&mut end, n);
            u64le(&mut end, size);
            u64le(&mut end, start);
            u32le(&mut end, 0x07064b50);
            u32le(&mut end, 0);
            u64le(&mut end, self.output.count);
            u32le(&mut end, 1);
        }
        u32le(&mut end, 0x06054b50);
        u16le(&mut end, 0);
        u16le(&mut end, 0);
        let count = n.min(u16::MAX.into()) as u16;
        u16le(&mut end, count);
        u16le(&mut end, count);
        u32le(&mut end, size.min(u32::MAX.into()) as u32);
        u32le(&mut end, start.min(u32::MAX.into()) as u32);
        u16le(&mut end, short(self.comment.len())?);
        end.extend(self.comment);
        self.output.write_all(&end)?;
        Ok(self.output.inner)
    }
}

fn record(options: &CreateOptions, entry: &WriteEntry, offset: u64) -> Result<(Record, u32, bool)> {
    let level = entry.level.unwrap_or(options.level);
    let method = entry
        .method
        .unwrap_or(if level == 0 || entry.kind != Kind::File {
            0
        } else {
            8
        });
    if level > 9 || !matches!(method, 0 | 8) || (method == 0 && entry.level.is_some_and(|n| n != 0))
    {
        return Err(Error::new(
            "ERR_INVALID_ARG_VALUE",
            "invalid ZIP method or compression level",
        ));
    }
    if entry.kind == Kind::Hardlink {
        return Err(Error::new("UNSUPPORTED_FEATURE", "hardlinks require tar"));
    }
    let name = options.encoding.encode(&entry.name)?;
    let mut flags = if matches!(options.encoding, TextEncoding::Utf8) {
        0x0800
    } else {
        0
    };
    let mut fields = Vec::new();
    if flags == 0 && !entry.name.is_ascii() {
        unicode_extra(&mut fields, 0x7075, &entry.name, &name)?
    }
    let comment = entry
        .comment
        .as_ref()
        .map(|v| v.bytes(options.encoding))
        .transpose()?
        .unwrap_or_default();
    if flags == 0
        && let Some(Comment::Text(text)) = &entry.comment
        && !text.is_ascii()
    {
        unicode_extra(&mut fields, 0x6375, text, &comment)?
    }
    short(comment.len())?;
    let seconds = entry.mtime.unwrap_or(315532800000).div_euclid(1000);
    if let Ok(ts) = i32::try_from(seconds) {
        let mut time = vec![1];
        time.extend(ts.to_le_bytes());
        extra(&mut fields, 0x5455, &time)?;
    }
    let dt = UtcDateTime::from_unix(seconds.clamp(315532800, 4354819199));
    let file_type = match entry.kind {
        Kind::File => 0o100000,
        Kind::Symlink => 0o120000,
        Kind::Directory => 0o040000,
        _ => return Err(Error::invalid("unsupported ZIP file type")),
    };

    // Reserve room for incompressible DEFLATE overhead near the ZIP32 boundary.
    let size = match entry.kind {
        Kind::Symlink => entry.target.as_ref().map(|t| t.len() as u64),
        Kind::Directory => Some(0),
        _ => entry.size,
    };
    let large = options.force_zip64
        || size.is_none_or(|s| {
            s.saturating_add(if method == 8 { s / 1000 + 128 } else { 0 }) >= u64::from(u32::MAX)
        });
    let descriptor = !options.no_descriptors && entry.kind != Kind::Directory;
    if descriptor {
        flags |= 8
    }
    let record = Record {
        name,
        comment: comment.clone(),
        extra: fields,
        mode: file_type | entry.mode.unwrap_or(0o644),
        dos: entry
            .dos_attributes
            .unwrap_or(if entry.kind == Kind::Directory { 16 } else { 0 }),
        time: DosDateTime::from(&dt),
        method,
        flags,
        offset,
        size: 0,
        compressed: 0,
        crc: 0,
        large,
    };
    Ok((record, level, descriptor))
}

/// Compute the stored ZIP length using the same encoded headers as the writer.
pub(crate) fn planned_length(
    options: &CreateOptions,
    entries: Vec<WriteEntry>,
) -> Result<Option<u64>> {
    if options.format != crate::Format::Zip {
        return Ok(None);
    }
    let (mut offset, mut directory, mut total) = (0u64, 0u64, 0u64);
    let count = entries.len() as u64;
    if count > options.limits.max_entries {
        return Err(Error::limit());
    }
    for mut entry in entries {
        crate::writer::validate_name(&entry.name)?;
        if entry.kind == Kind::Directory && !entry.name.ends_with('/') {
            entry.name.push('/')
        }
        if options.reproducible {
            entry.mtime = Some(315532800000)
        }
        let (mut rec, _, descriptor) = record(options, &entry, offset)?;
        if rec.method != 0 {
            return Ok(None);
        }
        let size = match entry.kind {
            Kind::File => match entry.size {
                Some(n) => n,
                None => return Ok(None),
            },
            Kind::Symlink => entry
                .target
                .as_ref()
                .ok_or_else(|| Error::invalid("missing symlink target"))?
                .len() as u64,
            _ => 0,
        };
        total = total.checked_add(size).ok_or_else(Error::limit)?;
        if size > options.limits.max_entry_bytes || total > options.limits.max_total_bytes {
            return Err(Error::limit());
        }
        rec.size = size;
        rec.compressed = size;
        let header = rec.header(false)?.len() as u64;
        let trailer = if !descriptor {
            0
        } else if rec.large {
            24
        } else {
            16
        };
        offset = offset
            .checked_add(header + trailer)
            .and_then(|n| n.checked_add(size))
            .ok_or_else(Error::limit)?;
        directory = directory
            .checked_add(rec.header(true)?.len() as u64)
            .ok_or_else(Error::limit)?;
    }
    let large = options.force_zip64
        || count >= u16::MAX.into()
        || directory >= u32::MAX.into()
        || offset >= u32::MAX.into();
    let comment = options
        .comment
        .as_ref()
        .map(|c| c.bytes(options.encoding))
        .transpose()?
        .unwrap_or_default();
    let tail = 22 + u64::from(short(comment.len())?) + if large { 76 } else { 0 };
    let length = offset
        .checked_add(directory)
        .and_then(|n| n.checked_add(tail))
        .ok_or_else(Error::limit)?;
    if length > options.limits.max_input_bytes {
        return Err(Error::limit());
    }
    Ok(Some(length))
}

struct CheckedInput<'a> {
    inner: &'a mut dyn Read,
    crc: crc32fast::Hasher,
}
impl Read for CheckedInput<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.crc.update(&buf[..n]);
        Ok(n)
    }
}
fn compress(
    input: &mut dyn Read,
    out: &mut impl Write,
    method: u16,
    level: u32,
    limit: u64,
    size: Option<u64>,
) -> Result<(u64, u32)> {
    let mut data = CheckedInput {
        inner: input,
        crc: crc32fast::Hasher::new(),
    };
    let count = if method == 8 {
        let mut encoder = DeflateEncoder::new(out, flate2::Compression::new(level));
        let n = copy_checked(&mut data, &mut encoder, limit, size)?;
        encoder.finish()?;
        n
    } else {
        copy_checked(&mut data, out, limit, size)?
    };
    Ok((count, data.crc.finalize()))
}
