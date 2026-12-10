//! Vorbis comments and FLAC picture blocks.

use crate::PictureMode;
use crate::input::Reader;
use crate::tags::{ParsedBlock, Picture, PictureType, TagBlockKind, TagKey, push, push_pair};
use crate::text::utf8;

/// Parses a Vorbis comment: the vendor string, then the comments. `data`
/// starts at the length of the vendor string. Comments after a comment that
/// is not valid are ignored.
pub(crate) fn parse(data: &[u8], pictures: PictureMode) -> ParsedBlock {
    let mut parsed = ParsedBlock::new(TagBlockKind::VorbisComment, None);
    let mut reader = Reader::new(data);
    let Some(vendor_len) = reader.u32_le() else {
        return parsed;
    };
    if reader.skip(vendor_len as usize).is_none() {
        return parsed;
    }
    let Some(count) = reader.u32_le() else {
        return parsed;
    };
    let mut year = None;
    for _ in 0..count {
        let Some(comment) = reader.u32_le().and_then(|len| reader.bytes(len as usize)) else {
            break;
        };
        let Some(eq) = comment.iter().position(|&b| b == b'=') else {
            continue;
        };
        let key = utf8(&comment[..eq]);
        let value = &comment[eq + 1..];
        let upper = key.to_ascii_uppercase();
        if upper == "METADATA_BLOCK_PICTURE" {
            if pictures != PictureMode::None
                && let Some(picture) = base64_picture(value, pictures)
            {
                parsed.pictures.push(picture);
            }
            continue;
        }
        let value = utf8(value);
        if upper == "YEAR" {
            year.get_or_insert_with(|| value.clone());
        }
        map(&mut parsed, &upper, &value);
        parsed.push_entry(&key, [value]);
    }
    if !parsed.tags.contains_key(&TagKey::Date)
        && let Some(year) = year
    {
        push(&mut parsed.tags, TagKey::Date, &year);
    }
    parsed
}

fn map(parsed: &mut ParsedBlock, key: &str, value: &str) {
    let tags = &mut parsed.tags;
    let tag_key = match key {
        "TITLE" => TagKey::Title,
        "ARTIST" => TagKey::Artist,
        "ALBUM" => TagKey::Album,
        "ALBUMARTIST" | "ALBUM ARTIST" | "ALBUM_ARTIST" => TagKey::AlbumArtist,
        "TRACKNUMBER" => {
            push_pair(tags, TagKey::TrackNumber, TagKey::TrackTotal, value);
            return;
        }
        "TRACKTOTAL" | "TOTALTRACKS" => TagKey::TrackTotal,
        "DISCNUMBER" => {
            push_pair(tags, TagKey::DiscNumber, TagKey::DiscTotal, value);
            return;
        }
        "DISCTOTAL" | "TOTALDISCS" => TagKey::DiscTotal,
        "DATE" => TagKey::Date,
        "GENRE" => TagKey::Genre,
        "COMPOSER" => TagKey::Composer,
        "COMMENT" | "DESCRIPTION" => TagKey::Comment,
        "LYRICS" | "UNSYNCEDLYRICS" => TagKey::Lyrics,
        "COMPILATION" => TagKey::Compilation,
        "BPM" => TagKey::Bpm,
        "ISRC" => TagKey::Isrc,
        "COPYRIGHT" => TagKey::Copyright,
        "ORGANIZATION" | "LABEL" | "PUBLISHER" => TagKey::Publisher,
        "ENCODER" => TagKey::Encoder,
        _ => return,
    };
    push(tags, tag_key, value);
}

/// The fields of a FLAC `PICTURE` block before the picture data.
#[derive(Debug)]
pub(crate) struct PictureHeader {
    pub(crate) picture_type: PictureType,
    pub(crate) mime_type: String,
    pub(crate) description: String,
    /// The offset of the picture data in the block.
    pub(crate) data_offset: usize,
    /// The size of the picture data.
    pub(crate) data_len: u32,
}

/// Parses the fields of a FLAC `PICTURE` block before the picture data.
pub(crate) fn picture_header(block: &[u8]) -> Option<PictureHeader> {
    let mut reader = Reader::new(block);
    let picture_type = PictureType::from_number(reader.u32_be()?);
    let mime_len = reader.u32_be()? as usize;
    let mime_type = utf8(reader.bytes(mime_len)?);
    let description_len = reader.u32_be()? as usize;
    let description = utf8(reader.bytes(description_len)?);
    // Width, height, color depth, and number of colors.
    reader.skip(16)?;
    let data_len = reader.u32_be()?;
    let data_offset = block.len() - reader.rest().len();
    Some(PictureHeader {
        picture_type,
        mime_type,
        description,
        data_offset,
        data_len,
    })
}

/// Parses a whole FLAC `PICTURE` block.
pub(crate) fn picture_block(block: &[u8], mode: PictureMode) -> Option<Picture> {
    let header = picture_header(block)?;
    let end = header.data_offset.checked_add(header.data_len as usize)?;
    let data = block.get(header.data_offset..end)?;
    Some(Picture::new(
        header.picture_type,
        header.mime_type,
        header.description,
        data,
        mode == PictureMode::Data,
    ))
}

/// Parses a `METADATA_BLOCK_PICTURE` comment: a FLAC `PICTURE` block in
/// base64. When `mode` does not ask for the picture data, decodes only the
/// fields and the first bytes of the data. The pictures that both modes
/// accept are the same.
fn base64_picture(text: &[u8], mode: PictureMode) -> Option<Picture> {
    if mode == PictureMode::Data {
        return picture_block(&base64(text)?, mode);
    }
    // Check all the text, as `base64` does.
    let len = base64_len(text)?;
    let decode = |limit: usize| base64_prefix(text, limit.min(len));
    // Decode more of the block until it has all the fields.
    let mut limit = 256;
    let (mut block, header) = loop {
        let block = decode(limit)?;
        if let Some(header) = picture_header(&block) {
            break (block, header);
        }
        if limit >= len {
            return None;
        }
        limit = limit.saturating_mul(2);
    };
    let data_len = header.data_len as usize;
    if header.data_offset.checked_add(data_len)? > len {
        return None;
    }
    // Decode the first bytes of the data to detect a missing MIME type.
    let mut sniff_len = 64;
    loop {
        let end = header.data_offset + sniff_len.min(data_len);
        if block.len() < end {
            block = decode(end)?;
        }
        let sniff = block.get(header.data_offset..end)?;
        let needed = anyfiles::image::detect_prefix_len(sniff);
        if needed <= sniff_len || sniff_len >= data_len {
            break;
        }
        sniff_len = needed;
    }
    let end = header.data_offset + sniff_len.min(data_len);
    let mut picture = Picture::new(
        header.picture_type,
        header.mime_type,
        header.description,
        block.get(header.data_offset..end)?,
        false,
    );
    picture.size = u64::from(header.data_len);
    Some(picture)
}

/// The value of each byte in base64: the 6-bit value of a base64 character,
/// [`B64_SKIP`] for a line break, [`B64_END`] for padding, and
/// [`B64_INVALID`] for other bytes.
const B64: [u8; 256] = {
    let mut table = [B64_INVALID; 256];
    let chars = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut i = 0;
    while i < chars.len() {
        table[chars[i] as usize] = i as u8;
        i += 1;
    }
    table[b'\r' as usize] = B64_SKIP;
    table[b'\n' as usize] = B64_SKIP;
    table[b'=' as usize] = B64_END;
    table
};
const B64_SKIP: u8 = 64;
const B64_END: u8 = 65;
const B64_INVALID: u8 = 255;

/// Decodes standard base64 with optional padding. Ignores line breaks and
/// the text after the first `=`. Returns `None` for a character that is not
/// base64.
pub(crate) fn base64(text: &[u8]) -> Option<Vec<u8>> {
    if text.len() >= 64 {
        let decoder = if text.ends_with(b"=") {
            base64_simd::STANDARD
        } else {
            base64_simd::STANDARD_NO_PAD
        };
        if let Ok(data) = decoder.decode_to_vec(text) {
            return Some(data);
        }
    }
    // The scalar path accepts line breaks and noncanonical padding and
    // trailing bits.
    base64_prefix(text, usize::MAX)
}

/// Decodes base64 like [`base64`], but stops after `limit` bytes of output.
/// Checks only the text that it decodes.
fn base64_prefix(text: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((text.len() / 4 * 3).min(limit));
    let mut acc = 0u32;
    let mut bits = 0;
    for &c in text {
        if out.len() >= limit {
            break;
        }
        let value = B64[usize::from(c)];
        match value {
            B64_SKIP => continue,
            B64_END => break,
            B64_INVALID => return None,
            _ => {}
        }
        acc = (acc << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Returns the size of the data that [`base64`] decodes from `text`, without
/// decoding it. Returns `None` when [`base64`] returns `None`.
fn base64_len(text: &[u8]) -> Option<usize> {
    let mut chars = 0usize;
    for chunk in text.chunks(128) {
        // Count with no branch, so that the compiler can vectorize the loop.
        let mut valid = 0u8;
        let mut breaks = 0u8;
        for &c in chunk {
            // `c | 0x20` is a lowercase letter when `c` is a letter.
            let letter = (c | 0x20).wrapping_sub(b'a') < 26;
            let digit = c.wrapping_sub(b'0') < 10;
            valid += u8::from(letter | digit | (c == b'+') | (c == b'/'));
            breaks += u8::from((c == b'\r') | (c == b'\n'));
        }
        if usize::from(valid) + usize::from(breaks) == chunk.len() {
            chars += usize::from(valid);
            continue;
        }
        // The chunk has padding or a character that is not base64.
        for &c in chunk {
            match B64[usize::from(c)] {
                B64_SKIP => {}
                B64_END => return Some(decoded_len(chars)),
                B64_INVALID => return None,
                _ => chars += 1,
            }
        }
    }
    Some(decoded_len(chars))
}

/// Returns the number of bytes that `chars` base64 characters give. Each
/// character has 6 bits. [`base64`] drops the bits of an incomplete byte at
/// the end.
fn decoded_len(chars: usize) -> usize {
    chars / 4 * 3 + chars % 4 * 6 / 8
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Makes a Vorbis comment.
    pub(crate) fn comment(comments: &[&str]) -> Vec<u8> {
        let vendor = b"test vendor";
        let mut out = (vendor.len() as u32).to_le_bytes().to_vec();
        out.extend(vendor);
        out.extend((comments.len() as u32).to_le_bytes());
        for comment in comments {
            out.extend((comment.len() as u32).to_le_bytes());
            out.extend(comment.as_bytes());
        }
        out
    }

    /// Makes a FLAC `PICTURE` block without its block header.
    pub(crate) fn picture(mime: &str, data: &[u8]) -> Vec<u8> {
        let mut out = 3u32.to_be_bytes().to_vec();
        out.extend((mime.len() as u32).to_be_bytes());
        out.extend(mime.as_bytes());
        out.extend(4u32.to_be_bytes());
        out.extend(b"desc");
        out.extend([0; 16]);
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(data);
        out
    }

    pub(crate) fn encode_base64(data: &[u8]) -> String {
        const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |acc, (i, &b)| acc | u32::from(b) << (16 - 8 * i));
            for i in 0..=chunk.len() {
                out.push(char::from(CHARS[(n >> (18 - 6 * i)) as usize & 63]));
            }
            for _ in chunk.len()..3 {
                out.push('=');
            }
        }
        out
    }

    #[test]
    fn parses_many_keys() {
        let comments: Vec<String> = (0..100_000).map(|i| format!("KEY{i}=v")).collect();
        let comments: Vec<&str> = comments.iter().map(String::as_str).collect();
        let parsed = parse(&comment(&comments), PictureMode::Data);
        assert_eq!(parsed.block.entries.len(), 100_000);
        assert_eq!(parsed.block.entries[99_999].key, "KEY99999");
    }

    #[test]
    fn decodes_base64() {
        assert_eq!(base64(b"aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64(b"aGVsbG8").unwrap(), b"hello");
        assert_eq!(base64(b"aGVs\nbG8h").unwrap(), b"hell\x6f!");
        assert!(base64(b"a*").is_none());
        let data: Vec<u8> = (0..=255).collect();
        assert_eq!(base64(encode_base64(&data).as_bytes()).unwrap(), data);
    }

    #[test]
    fn preserves_base64_decoding_for_long_inputs() {
        let prefix = b"YWJj".repeat(40);
        for suffix in [
            &b""[..],
            b"Z",
            b"ZA",
            b"ZGU",
            b"ZA==",
            b"ZGU=",
            b"ZB==",
            b"ZGV=",
            b"==",
            b"ZA=",
            b"ZA=*garbage",
            b"Z\r\nA==\r\n",
        ] {
            let text = [prefix.as_slice(), suffix].concat();
            assert_eq!(
                base64(&text),
                base64_prefix(&text, usize::MAX),
                "suffix {suffix:?}"
            );
        }

        for at in [0, 31, 32, prefix.len() - 1] {
            for byte in [b'\n', b'=', b' ', b'*', 0, 0xff] {
                let mut text = prefix.clone();
                text[at] = byte;
                assert_eq!(
                    base64(&text),
                    base64_prefix(&text, usize::MAX),
                    "byte {byte} at {at}"
                );
            }
        }
    }

    #[test]
    fn counts_base64_len() {
        for text in [
            &b""[..],
            b"a",
            b"aG",
            b"aGV",
            b"aGVs",
            b"aGVsbG8=",
            b"aGVs\r\nbG8h",
            b"aGVsbG8=*garbage",
            b"a*",
            b"aGVs bG8h",
        ] {
            assert_eq!(base64_len(text), base64(text).map(|d| d.len()), "{text:?}");
        }
        let long = encode_base64(&vec![7; 10_000]);
        assert_eq!(base64_len(long.as_bytes()), Some(10_000));
        let mut bad = long.into_bytes();
        bad[9_000] = b'*';
        assert_eq!(base64_len(&bad), None);
    }

    #[test]
    fn reads_base64_picture_info_like_data() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
        let mut blocks = vec![
            picture("image/png", b"PNG"),
            picture("image/jpeg", &vec![1; 100_000]),
            // A missing MIME type: detected from the data.
            picture("", png),
            picture("", &[png.as_slice(), &[0; 5000]].concat()),
            picture("", b""),
            // A long MIME type: more than the first decode.
            picture(&"x".repeat(1000), b"data"),
        ];
        // The data is shorter than the block says.
        let mut short = picture("image/png", b"PNG");
        short.pop();
        blocks.push(short);
        // Fields that end early.
        blocks.push(picture("image/png", b"PNG")[..10].to_vec());
        let mut texts: Vec<Vec<u8>> = blocks
            .iter()
            .map(|block| encode_base64(block).into_bytes())
            .collect();
        // A character that is not base64 near the end.
        let mut bad = encode_base64(&picture("image/png", &[2; 3000])).into_bytes();
        let at = bad.len() - 10;
        bad[at] = b'*';
        texts.push(bad);
        // Line breaks.
        let wrapped = encode_base64(&picture("image/png", &[3; 3000]));
        let wrapped: Vec<u8> = wrapped
            .as_bytes()
            .chunks(76)
            .flat_map(|line| [line, b"\r\n"].concat())
            .collect();
        texts.push(wrapped);
        for text in &texts {
            let data = base64_picture(text, PictureMode::Data);
            let info = base64_picture(text, PictureMode::Info);
            match (data, info) {
                (None, None) => {}
                (Some(mut data), Some(info)) => {
                    assert!(data.data.take().is_some());
                    assert_eq!(data, info);
                }
                (data, info) => panic!("data: {data:?}, info: {info:?}"),
            }
        }
        let info = base64_picture(&texts[1], PictureMode::Info).unwrap();
        assert_eq!(info.size, 100_000);
        assert_eq!(info.data, None);
        let info = base64_picture(&texts[2], PictureMode::Info).unwrap();
        assert_eq!(info.mime_type, "image/png");
        assert!(base64_picture(&texts[6], PictureMode::Info).is_none());
        assert!(base64_picture(&texts[8], PictureMode::Info).is_none());
    }

    #[test]
    fn parses_comments() {
        let picture = encode_base64(&picture("image/png", b"PNG"));
        let block = format!("METADATA_BLOCK_PICTURE={picture}");
        let data = comment(&[
            "TITLE=Song",
            "artist=A",
            "ARTIST=B",
            "TRACKNUMBER=4/10",
            "DISCTOTAL=2",
            "YEAR=2001",
            "no equals sign",
            &block,
        ]);
        let parsed = parse(&data, PictureMode::Data);
        let tags = &parsed.tags;
        assert_eq!(tags[&TagKey::Title], ["Song"]);
        assert_eq!(tags[&TagKey::Artist], ["A", "B"]);
        assert_eq!(tags[&TagKey::TrackNumber], ["4"]);
        assert_eq!(tags[&TagKey::TrackTotal], ["10"]);
        assert_eq!(tags[&TagKey::DiscTotal], ["2"]);
        assert_eq!(tags[&TagKey::Date], ["2001"]);
        let keys: Vec<&str> = parsed
            .block
            .entries
            .iter()
            .map(|e| e.key.as_str())
            .collect();
        assert_eq!(
            keys,
            [
                "TITLE",
                "artist",
                "ARTIST",
                "TRACKNUMBER",
                "DISCTOTAL",
                "YEAR"
            ]
        );
        assert_eq!(parsed.pictures[0].data.as_deref(), Some(&b"PNG"[..]));
        assert_eq!(parsed.pictures[0].description, "desc");
        for len in 0..data.len() {
            let _ = parse(&data[..len], PictureMode::Data);
        }
    }
}
