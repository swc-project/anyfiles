//! iTunes `ilst` and QuickTime keyed metadata parsing for MP4 files.

use crate::PictureMode;
use crate::info::Context;
use crate::input::{Reader, Result};
use crate::tags::{ParsedBlock, Picture, PictureType, TagBlockKind, TagKey, push, push_pair};
use crate::text::{genre_name, latin1, utf8, utf16};

use super::{BoxHeader, children, find, read_body};

/// Reads the iTunes `udta`/`meta` and QuickTime `moov`/`meta` tag blocks.
pub(super) fn read_metadata(cx: &mut Context<'_, '_>, moov: &[BoxHeader]) -> Result<()> {
    // iTunes writes its metadata in udta. QuickTime, and FFmpeg for
    // keyed metadata, write a meta box in moov. Read both.
    let mut metas = Vec::new();
    if let Some(udta) = find(moov, b"udta") {
        metas.extend(find(&children(cx, udta.body, udta.end)?, b"meta"));
    }
    metas.extend(find(moov, b"meta"));
    for meta in metas {
        // The ISO meta box is a full box; the QuickTime meta box is not.
        let is_full_box = cx.input.peek(meta.body + 4, 4)? != b"hdlr";
        let start = meta.body + if is_full_box { 4 } else { 0 };
        let boxes = children(cx, start, meta.end)?;
        if let Some(ilst) = find(&boxes, b"ilst") {
            let keys = match find(&boxes, b"keys") {
                Some(keys) => {
                    cx.check_limit(keys.end - keys.body)?;
                    parse_keys(&read_body(cx, &keys)?)
                }
                None => Vec::new(),
            };
            let block = read_ilst(cx, &ilst, &keys)?;
            cx.blocks.push(block);
        }
    }
    Ok(())
}

/// Parses a QuickTime `keys` box: the names of the items of keyed
/// metadata. The type of an `ilst` item is the index of its name, from 1.
fn parse_keys(body: &[u8]) -> Vec<String> {
    let mut reader = Reader::new(body);
    let Some(count) = reader.skip(4).and_then(|()| reader.u32_be()) else {
        return Vec::new();
    };
    // Each entry has a size, a namespace, and the name.
    std::iter::from_fn(|| {
        let size = reader.u32_be()? as usize;
        reader.skip(4)?;
        Some(utf8(reader.bytes(size.checked_sub(8)?)?))
    })
    .take(count as usize)
    .collect()
}

/// Reads an `ilst` box. `keys` has the names of keyed metadata, or is
/// empty.
fn read_ilst(cx: &mut Context<'_, '_>, ilst: &BoxHeader, keys: &[String]) -> Result<ParsedBlock> {
    let mut parsed = ParsedBlock::new(TagBlockKind::Mp4Ilst, None);
    // The tag limit applies to the whole block: the bytes of the values and
    // the free-form names that the reader keeps. A picture has its own
    // limit.
    let mut used = 0u64;
    for item in children(cx, ilst.body, ilst.end)? {
        let boxes = children(cx, item.body, item.end)?;
        // The key, and whether it is a name of keyed metadata.
        let (key, keyed) = if &item.kind == b"----" {
            let mut text = |cx: &mut Context<'_, '_>, kind: &[u8; 4]| -> Result<String> {
                Ok(match find(&boxes, kind) {
                    Some(b) => {
                        used = used.saturating_add(b.end - b.body);
                        cx.check_limit(used)?;
                        utf8(read_body(cx, &b)?.get(4..).unwrap_or(&[]))
                    }
                    None => String::new(),
                })
            };
            let mean = text(cx, b"mean")?;
            let name = text(cx, b"name")?;
            (format!("----:{mean}:{name}"), false)
        } else if let Some(name) = (u32::from_be_bytes(item.kind) as usize)
            .checked_sub(1)
            .and_then(|i| keys.get(i))
        {
            (name.clone(), true)
        } else {
            (latin1(&item.kind), false)
        };
        for data in boxes.iter().filter(|b| &b.kind == b"data") {
            let value_start = data.body + 8;
            let value_len = data.end.saturating_sub(value_start);
            let head = cx.input.peek(data.body, 8)?;
            let Some(type_code) = Reader::new(head).u32_be().map(|t| t & 0x00ff_ffff) else {
                continue;
            };
            if &item.kind == b"covr" || matches!(type_code, 13 | 14 | 27) {
                if cx.pictures() != PictureMode::None {
                    let picture = read_cover(cx, type_code, value_start, value_len)?;
                    parsed.pictures.push(picture);
                }
                continue;
            }
            used = used.saturating_add(value_len);
            cx.check_limit(used)?;
            let value = cx.read_tag(value_start, value_len)?;
            if let Some(text) = decode_value(&item.kind, type_code, &value) {
                if keyed {
                    map_keyed(&mut parsed, &key, &text);
                } else {
                    map(&mut parsed, &key, &text);
                }
                parsed.push_entry(&key, [text]);
            }
        }
    }
    Ok(parsed)
}

fn read_cover(cx: &mut Context<'_, '_>, type_code: u32, offset: u64, len: u64) -> Result<Picture> {
    let mime_type = match type_code {
        13 => "image/jpeg",
        14 => "image/png",
        27 => "image/bmp",
        _ => "",
    }
    .to_owned();
    let deferred = cx.options.picture_index.is_some();
    let mode = if deferred {
        PictureMode::Info
    } else {
        cx.pictures()
    };
    let data = if mode == PictureMode::Data {
        cx.read_tag(offset, len)?
    } else {
        cx.input.peek(offset, len.min(32) as usize)?.to_vec()
    };
    let mut picture = Picture::new(
        PictureType::FrontCover,
        mime_type,
        String::new(),
        &data,
        mode == PictureMode::Data,
    );
    picture.size = len;
    if deferred {
        picture.payload_offset = Some(offset);
    }
    Ok(picture)
}

/// Decodes the value of a `data` box as text.
fn decode_value(kind: &[u8; 4], type_code: u32, value: &[u8]) -> Option<String> {
    match (kind, type_code) {
        (b"trkn" | b"disk", _) => {
            let mut reader = Reader::new(value);
            reader.skip(2)?;
            let number = reader.u16_be()?;
            let total = reader.u16_be().unwrap_or(0);
            Some(if total > 0 {
                format!("{number}/{total}")
            } else {
                number.to_string()
            })
        }
        (b"gnre", _) => {
            let number = Reader::new(value).u16_be()?;
            genre_name(u32::from(number).checked_sub(1)?).map(str::to_owned)
        }
        (_, 1) => Some(utf8(value)),
        (_, 2) => Some(utf16(value, true)),
        (_, 21) => {
            let n: i64 = match value.len() {
                1 => i64::from(value[0] as i8),
                2 => i64::from(i16::from_be_bytes(value.try_into().ok()?)),
                4 => i64::from(i32::from_be_bytes(value.try_into().ok()?)),
                8 => i64::from_be_bytes(value.try_into().ok()?),
                _ => return None,
            };
            Some(n.to_string())
        }
        (_, 0 | 22) => {
            let n: u64 = match value.len() {
                1 => u64::from(value[0]),
                2 => u64::from(u16::from_be_bytes(value.try_into().ok()?)),
                4 => u64::from(u32::from_be_bytes(value.try_into().ok()?)),
                8 => u64::from_be_bytes(value.try_into().ok()?),
                _ => return None,
            };
            Some(n.to_string())
        }
        _ => None,
    }
}

/// Maps a name of keyed metadata, with or without the prefix
/// `com.apple.quicktime.`, to a normalized key.
fn map_keyed(parsed: &mut ParsedBlock, name: &str, value: &str) {
    let tags = &mut parsed.tags;
    let name = name.strip_prefix("com.apple.quicktime.").unwrap_or(name);
    let tag_key = match name.to_ascii_lowercase().as_str() {
        "title" => TagKey::Title,
        "artist" => TagKey::Artist,
        "album" => TagKey::Album,
        "album_artist" | "albumartist" => TagKey::AlbumArtist,
        "track" => {
            push_pair(tags, TagKey::TrackNumber, TagKey::TrackTotal, value);
            return;
        }
        "disc" => {
            push_pair(tags, TagKey::DiscNumber, TagKey::DiscTotal, value);
            return;
        }
        "date" | "year" | "creationdate" => TagKey::Date,
        "genre" => TagKey::Genre,
        "composer" => TagKey::Composer,
        "comment" | "description" => TagKey::Comment,
        "copyright" => TagKey::Copyright,
        "publisher" => TagKey::Publisher,
        "encoder" | "software" => TagKey::Encoder,
        _ => return,
    };
    push(tags, tag_key, value);
}

fn map(parsed: &mut ParsedBlock, key: &str, value: &str) {
    let tags = &mut parsed.tags;
    let tag_key = match key {
        "\u{a9}nam" => TagKey::Title,
        "\u{a9}ART" => TagKey::Artist,
        "\u{a9}alb" => TagKey::Album,
        "aART" => TagKey::AlbumArtist,
        "trkn" => {
            push_pair(tags, TagKey::TrackNumber, TagKey::TrackTotal, value);
            return;
        }
        "disk" => {
            push_pair(tags, TagKey::DiscNumber, TagKey::DiscTotal, value);
            return;
        }
        "\u{a9}day" => TagKey::Date,
        "\u{a9}gen" | "gnre" => TagKey::Genre,
        "\u{a9}wrt" => TagKey::Composer,
        "\u{a9}cmt" => TagKey::Comment,
        "\u{a9}lyr" => TagKey::Lyrics,
        "cpil" => TagKey::Compilation,
        "tmpo" => TagKey::Bpm,
        "cprt" => TagKey::Copyright,
        "\u{a9}too" => TagKey::Encoder,
        "\u{a9}pub" => TagKey::Publisher,
        _ => match key
            .strip_prefix("----:com.apple.iTunes:")
            .map(str::to_ascii_uppercase)
            .as_deref()
        {
            Some("ISRC") => TagKey::Isrc,
            Some("LABEL" | "PUBLISHER") => TagKey::Publisher,
            _ => return,
        },
    };
    push(tags, tag_key, value);
}
