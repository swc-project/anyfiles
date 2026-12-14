//! APEv1 and APEv2 tags at the end of a file.

use crate::PictureMode;
use crate::input::Reader;
use crate::tags::{ParsedBlock, Picture, PictureType, TagBlockKind, TagKey, push, push_pair};
use crate::text::{trim_end, utf8};

/// The size of the header and of the footer of an APE tag.
pub(crate) const FOOTER_LEN: u64 = 32;

/// The location of an APE tag that ends at a known offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Footer {
    /// The version: 1000 or 2000.
    pub(crate) version: u32,
    /// The offset of the first byte of the tag, including its header.
    pub(crate) start: u64,
    /// The offset of the first item.
    pub(crate) items_start: u64,
    /// The size of the items.
    pub(crate) items_len: u64,
    /// The number of items.
    pub(crate) item_count: u32,
}

/// Parses the 32-byte footer of an APE tag that ends at `end`.
pub(crate) fn footer(data: &[u8], end: u64) -> Option<Footer> {
    let mut reader = Reader::new(data);
    if reader.bytes(8)? != b"APETAGEX" {
        return None;
    }
    let version = reader.u32_le()?;
    // The size includes the items and the footer, not the header.
    let size = u64::from(reader.u32_le()?);
    let item_count = reader.u32_le()?;
    let flags = reader.u32_le()?;
    let items_len = size.checked_sub(FOOTER_LEN)?;
    let items_start = end.checked_sub(size)?;
    let has_header = version >= 2000 && flags & 0x8000_0000 != 0;
    let start = if has_header {
        items_start.checked_sub(FOOTER_LEN)?
    } else {
        items_start
    };
    Some(Footer {
        version,
        start,
        items_start,
        items_len,
        item_count,
    })
}

/// The error of [`parse`]: the text that the tag retains exceeds the limit.
/// Holds the size that exceeded the limit.
#[derive(Debug, PartialEq)]
pub(crate) struct TooLarge(pub(crate) u64);

/// The bytes that the retained text of a tag can still use.
struct Budget {
    max: u64,
    left: u64,
}

impl Budget {
    fn new(max: u64) -> Self {
        Self { max, left: max }
    }

    fn charge(&mut self, size: u64) -> std::result::Result<(), TooLarge> {
        self.left = self
            .left
            .checked_sub(size)
            .ok_or_else(|| TooLarge((self.max - self.left).saturating_add(size)))?;
        Ok(())
    }
}

/// Parses the items of an APE tag. The text values, their copies, and the
/// keys of the entries count for `max_tag_bytes`.
pub(crate) fn parse(
    footer: &Footer,
    items: &[u8],
    pictures: PictureMode,
    max_tag_bytes: u64,
) -> std::result::Result<ParsedBlock, TooLarge> {
    let version = if footer.version >= 2000 { "2" } else { "1" };
    let mut parsed = ParsedBlock::new(TagBlockKind::Ape, Some(version.to_owned()));
    let mut budget = Budget::new(max_tag_bytes);
    let mut reader = Reader::new(items);
    for _ in 0..footer.item_count {
        let Some(item) = item(&mut reader) else {
            break;
        };
        let (key, flags, value) = item;
        match (flags >> 1) & 0b11 {
            0 => {
                let values = text_values(value, is_pair(&key), &mut budget)?;
                if !values.is_empty() {
                    // The native entry and its lookup index both own the key.
                    budget.charge(2 * (key.len() as u64 + size_of::<String>() as u64))?;
                }
                map(&mut parsed, &key, &values);
                parsed.push_entry(&key, values);
            }
            1 if pictures != PictureMode::None
                && key.to_ascii_lowercase().starts_with("cover art") =>
            {
                // The file name, a zero byte, and the image data.
                let (name, data) = match value.iter().position(|&b| b == 0) {
                    Some(i) => (&value[..i], &value[i + 1..]),
                    None => (&[][..], value),
                };
                let picture_type = match key.to_ascii_lowercase().as_str() {
                    "cover art (front)" => PictureType::FrontCover,
                    "cover art (back)" => PictureType::BackCover,
                    _ => PictureType::Other,
                };
                parsed.pictures.push(Picture::new(
                    picture_type,
                    String::new(),
                    utf8(name),
                    data,
                    pictures == PictureMode::Data,
                ));
            }
            _ => {}
        }
    }
    Ok(parsed)
}

/// Whether the values of the key are a number and a total, as in `3/12`,
/// which the normalized tags keep as two values.
fn is_pair(key: &str) -> bool {
    key.eq_ignore_ascii_case("track") || key.eq_ignore_ascii_case("disc")
}

/// Decodes the values that can appear in the normalized or native tags.
/// Charges for each value before it allocates the value. `pair` tells that
/// the key is a number and a total.
fn text_values(
    value: &[u8],
    pair: bool,
    budget: &mut Budget,
) -> std::result::Result<Vec<String>, TooLarge> {
    let mut values = Vec::new();
    for bytes in value.split(|&byte| byte == 0) {
        let text = String::from_utf8_lossy(bytes);
        let text = trim_end(&text);
        if !text.is_empty() {
            // The decoded value, the normalized tags, and the native entry
            // each own the text. The merged tags own one more copy. A pair
            // with a total makes two normalized values, and the merged tags
            // own both of them.
            let copies = if pair && text.contains('/') { 5 } else { 3 };
            let size = text.len() as u64 + size_of::<String>() as u64;
            budget.charge(size.saturating_mul(copies))?;
            values.push(text.to_owned());
        }
    }
    Ok(values)
}

/// Reads one item: the key, the flags, and the value.
fn item<'a>(reader: &mut Reader<'a>) -> Option<(String, u32, &'a [u8])> {
    let len = reader.u32_le()? as usize;
    let flags = reader.u32_le()?;
    let rest = reader.rest();
    let key_len = rest.iter().position(|&b| b == 0)?;
    let key = rest.get(..key_len)?;
    if key.is_empty() || !key.iter().all(|b| (0x20..0x7f).contains(b)) {
        return None;
    }
    let key = String::from_utf8(key.to_vec()).ok()?;
    reader.skip(key_len + 1)?;
    let value = reader.bytes(len)?;
    Some((key, flags, value))
}

fn map(parsed: &mut ParsedBlock, key: &str, values: &[String]) {
    let tags = &mut parsed.tags;
    let tag_key = match key.to_ascii_lowercase().as_str() {
        "title" => TagKey::Title,
        "artist" => TagKey::Artist,
        "album" => TagKey::Album,
        "album artist" | "albumartist" => TagKey::AlbumArtist,
        "year" => TagKey::Date,
        "genre" => TagKey::Genre,
        "composer" => TagKey::Composer,
        "comment" => TagKey::Comment,
        "lyrics" => TagKey::Lyrics,
        "compilation" => TagKey::Compilation,
        "bpm" => TagKey::Bpm,
        "isrc" => TagKey::Isrc,
        "copyright" => TagKey::Copyright,
        "publisher" | "label" => TagKey::Publisher,
        "encoder" => TagKey::Encoder,
        "track" => {
            for value in values {
                push_pair(tags, TagKey::TrackNumber, TagKey::TrackTotal, value);
            }
            return;
        }
        "disc" => {
            for value in values {
                push_pair(tags, TagKey::DiscNumber, TagKey::DiscTotal, value);
            }
            return;
        }
        _ => return,
    };
    for value in values {
        push(tags, tag_key, value);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Makes an APEv2 tag with a header and a footer. `items` are text
    /// items, except a key that starts with "Cover Art", which is binary.
    pub(crate) fn tag(items: &[(&str, &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        for (key, value) in items {
            let binary = key.starts_with("Cover Art");
            body.extend((value.len() as u32).to_le_bytes());
            body.extend((u32::from(binary) << 1).to_le_bytes());
            body.extend(key.as_bytes());
            body.push(0);
            body.extend(*value);
        }
        let size = body.len() as u32 + 32;
        let block = |flags: u32| {
            let mut out = b"APETAGEX".to_vec();
            out.extend(2000u32.to_le_bytes());
            out.extend(size.to_le_bytes());
            out.extend((items.len() as u32).to_le_bytes());
            out.extend(flags.to_le_bytes());
            out.extend([0; 8]);
            out
        };
        let mut out = block(0xa000_0000);
        out.extend(body);
        out.extend(block(0x8000_0000));
        out
    }

    #[test]
    fn does_not_collect_empty_text_values() {
        let mut value = vec![0; 256];
        value.extend_from_slice(" \t\0　\0".as_bytes());
        let empty = text_values(&value, false, &mut Budget::new(1 << 20)).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.capacity(), 0);
        value.extend_from_slice(b"A  \0\0B\0");
        assert_eq!(
            text_values(&value, false, &mut Budget::new(1 << 20)).unwrap(),
            ["A", "B"]
        );
    }

    #[test]
    fn parses_tag() {
        let data = tag(&[
            ("Title", b"Song"),
            ("Artist", b"A\0B"),
            ("Track", b"2/9"),
            ("Cover Art (Front)", b"cover.jpg\0\xff\xd8\xff\xe0"),
        ]);
        let end = data.len() as u64 + 1000;
        let footer = footer(&data[data.len() - 32..], end).unwrap();
        assert_eq!(footer.start, 1000);
        assert_eq!(footer.items_start, 1032);
        let start = (footer.items_start - 1000) as usize;
        let items = &data[start..start + footer.items_len as usize];
        let parsed = parse(&footer, items, PictureMode::Info, 1 << 20).unwrap();
        assert_eq!(parsed.tags[&TagKey::Title], ["Song"]);
        assert_eq!(parsed.tags[&TagKey::Artist], ["A", "B"]);
        assert_eq!(parsed.tags[&TagKey::TrackTotal], ["9"]);
        assert_eq!(parsed.block.entries.len(), 3);
        assert_eq!(parsed.pictures[0].mime_type, "image/jpeg");
        assert_eq!(parsed.pictures[0].description, "cover.jpg");
        for len in 0..items.len() {
            let _ = parse(&footer, &items[..len], PictureMode::Data, 1 << 20);
        }
    }

    #[test]
    fn bounds_the_storage_of_text_values() {
        let data = tag(&[("Artist", b"A\0B\0C"), ("Title", b"")]);
        let end = data.len() as u64;
        let footer = footer(&data[data.len() - 32..], end).unwrap();
        let start = (footer.items_start) as usize;
        let items = &data[start..start + footer.items_len as usize];
        // Three values with three copies each, and the key of the entry
        // twice.
        let size =
            (3 * 3 * (1 + size_of::<String>()) + 2 * ("Artist".len() + size_of::<String>())) as u64;
        let parsed = parse(&footer, items, PictureMode::Info, size).unwrap();
        assert_eq!(parsed.tags[&TagKey::Artist], ["A", "B", "C"]);
        assert_eq!(parsed.block.entries[0].values, ["A", "B", "C"]);
        assert_eq!(
            parse(&footer, items, PictureMode::Info, size - 1).unwrap_err(),
            TooLarge(size)
        );
    }

    #[test]
    fn charges_both_normalized_values_of_a_pair() {
        let data = tag(&[("Track", b"2/9"), ("disc", b"1")]);
        let end = data.len() as u64;
        let footer = footer(&data[data.len() - 32..], end).unwrap();
        let items = &data[footer.items_start as usize..][..footer.items_len as usize];
        // The native value and the two normalized values with their merged
        // copies, and the value without a total with three copies. Each key
        // counts twice.
        let slot = size_of::<String>();
        let size = (5 * (3 + slot)
            + 3 * (1 + slot)
            + 2 * ("Track".len() + slot)
            + 2 * ("disc".len() + slot)) as u64;
        let parsed = parse(&footer, items, PictureMode::Info, size).unwrap();
        assert_eq!(parsed.tags[&TagKey::TrackNumber], ["2"]);
        assert_eq!(parsed.tags[&TagKey::TrackTotal], ["9"]);
        assert_eq!(parsed.tags[&TagKey::DiscNumber], ["1"]);
        assert_eq!(
            parse(&footer, items, PictureMode::Info, size - 1).unwrap_err(),
            TooLarge(size)
        );
    }

    #[test]
    fn rejects_bad_footers() {
        assert_eq!(footer(b"APETAGEX", 100), None);
        let data = tag(&[]);
        assert_eq!(footer(&data[32..], 10), None);
    }
}
