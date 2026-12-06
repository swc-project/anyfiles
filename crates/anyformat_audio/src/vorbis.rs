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
                && let Some(picture) =
                    base64(value).and_then(|block| picture_block(&block, pictures))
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

/// Decodes standard base64 with optional padding. Returns `None` for a
/// character that is not base64.
pub(crate) fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for &c in text {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b'\r' | b'\n' => continue,
            _ => return None,
        };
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
