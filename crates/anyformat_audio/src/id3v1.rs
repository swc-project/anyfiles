//! ID3v1 and ID3v1.1 tags: the last 128 bytes of a file.

use crate::tags::{ParsedBlock, TagBlockKind, TagKey, push};
use crate::text::{genre_name, latin1};

/// The size of an ID3v1 tag.
pub(crate) const LEN: u64 = 128;

/// Returns `true` when `data`, the last 128 bytes of a file, is an ID3v1 tag.
pub(crate) fn is_tag(data: &[u8]) -> bool {
    data.len() == LEN as usize && data.starts_with(b"TAG")
}

/// Parses an ID3v1 tag: the last 128 bytes of a file.
pub(crate) fn parse(data: &[u8]) -> Option<ParsedBlock> {
    if !is_tag(data) {
        return None;
    }
    // The specification says ISO-8859-1, but many writers use UTF-8. Text
    // that is valid UTF-8 is almost never ISO-8859-1 text with non-ASCII
    // characters.
    let field = |start: usize, len: usize| {
        let bytes = &data[start..start + len];
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(len);
        decode(&bytes[..end])
    };
    // ID3v1.1: a zero byte before the last byte of the comment, and a track
    // number in the last byte.
    let track = (data[125] == 0 && data[126] != 0).then_some(data[126]);
    let comment_len = if track.is_some() { 28 } else { 30 };
    let version = if track.is_some() { "1.1" } else { "1.0" };

    let mut parsed = ParsedBlock::new(TagBlockKind::Id3v1, Some(version.to_owned()));
    let mut text = |key: &str, tag_key: TagKey, value: String| {
        let value = trim(&value);
        parsed.push_entry(key, [value.to_owned()]);
        push(&mut parsed.tags, tag_key, value);
    };
    text("title", TagKey::Title, field(3, 30));
    text("artist", TagKey::Artist, field(33, 30));
    text("album", TagKey::Album, field(63, 30));
    text("year", TagKey::Date, field(93, 4));
    text("comment", TagKey::Comment, field(97, comment_len));
    if let Some(track) = track {
        text("track", TagKey::TrackNumber, track.to_string());
    }
    if let Some(name) = genre_name(u32::from(data[127])) {
        text("genre", TagKey::Genre, name.to_owned());
    }
    Some(parsed)
}

/// Decodes a field as UTF-8 when it is UTF-8, and as ISO-8859-1 otherwise.
/// A writer that stores UTF-8 cuts the text at the size of the field, which
/// can be inside a character. Text with a character of more than one byte
/// before such a cut is UTF-8, and the cut character is removed.
fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(error) => {
            let valid = &bytes[..error.valid_up_to()];
            if error.error_len().is_none() && !valid.is_ascii() {
                String::from_utf8_lossy(valid).into_owned()
            } else {
                latin1(bytes)
            }
        }
    }
}

/// Removes the NUL padding and the space padding of a field. A field ends at
/// its first NUL.
fn trim(value: &str) -> &str {
    value.split('\0').next().unwrap_or("").trim_end()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Makes an ID3v1.1 tag.
    pub(crate) fn tag(title: &str, track: u8, genre: u8) -> Vec<u8> {
        let mut data = b"TAG".to_vec();
        let mut field = |value: &str, len: usize| {
            let mut bytes = value.as_bytes().to_vec();
            bytes.resize(len, 0);
            data.extend(bytes);
        };
        field(title, 30);
        field("Artist", 30);
        field("Album", 30);
        field("1999", 4);
        field("Comment", 28);
        data.extend([0, track, genre]);
        data
    }

    #[test]
    fn parses_id3v11() {
        let parsed = parse(&tag("Title", 7, 17)).unwrap();
        assert_eq!(parsed.block.version.as_deref(), Some("1.1"));
        assert_eq!(parsed.tags[&TagKey::Title], ["Title"]);
        assert_eq!(parsed.tags[&TagKey::TrackNumber], ["7"]);
        assert_eq!(parsed.tags[&TagKey::Genre], ["Rock"]);
        assert_eq!(parsed.tags[&TagKey::Date], ["1999"]);
        assert_eq!(parsed.block.entries[0].key, "title");
    }

    #[test]
    fn decodes_utf8_and_latin1() {
        let mut data = tag("Caf\u{e9}", 1, 0);
        assert_eq!(parse(&data).unwrap().tags[&TagKey::Title], ["Café"]);
        data[6] = 0xe9;
        data[7] = 0;
        assert_eq!(parse(&data).unwrap().tags[&TagKey::Title], ["Café"]);

        // UTF-8 text that the field size cuts inside a character.
        let title = "a".to_owned() + &"가".repeat(10);
        let data = tag(&title, 1, 0);
        assert_eq!(
            parse(&data).unwrap().tags[&TagKey::Title],
            ["a가가가가가가가가가"]
        );
        // ISO-8859-1 text that ends with a byte that starts a UTF-8
        // sequence.
        let mut data = tag("", 1, 0);
        data[3..7].copy_from_slice(b"Caf\xe9");
        assert_eq!(parse(&data).unwrap().tags[&TagKey::Title], ["Café"]);
    }

    #[test]
    fn parses_id3v10() {
        let mut data = tag("Title", 0, 255);
        data[97..127].copy_from_slice(&[b'c'; 30]);
        let parsed = parse(&data).unwrap();
        assert_eq!(parsed.block.version.as_deref(), Some("1.0"));
        assert_eq!(parsed.tags[&TagKey::Comment], ["c".repeat(30)]);
        assert!(!parsed.tags.contains_key(&TagKey::TrackNumber));
        assert!(!parsed.tags.contains_key(&TagKey::Genre));
        assert!(parse(&data[1..]).is_none());
    }
}
