//! ID3v2 frame text decoding, tag normalization, and picture parsing.

use crate::PictureMode;
use crate::tags::{ParsedBlock, Picture, PictureType, TagKey, push, push_pair};
use crate::text::{latin1, trim_end, utf8, utf16, visit_id3_genres};

use super::{Budget, TooLarge};

/// Returns the ID3v2.3 name of an ID3v2.2 frame, or `id` itself.
fn normalize_id(id: &str) -> &str {
    match id {
        "TT1" => "TIT1",
        "TT2" => "TIT2",
        "TT3" => "TIT3",
        "TP1" => "TPE1",
        "TP2" => "TPE2",
        "TP3" => "TPE3",
        "TP4" => "TPE4",
        "TAL" => "TALB",
        "TRK" => "TRCK",
        "TPA" => "TPOS",
        "TYE" => "TYER",
        "TDA" => "TDAT",
        "TCO" => "TCON",
        "TCM" => "TCOM",
        "TCR" => "TCOP",
        "TEN" => "TENC",
        "TSS" => "TSSE",
        "TBP" => "TBPM",
        "TRC" => "TSRC",
        "TPB" => "TPUB",
        "TCP" => "TCMP",
        "TXT" => "TEXT",
        "TXX" => "TXXX",
        "COM" => "COMM",
        "ULT" => "USLT",
        "WXX" => "WXXX",
        "PIC" => "APIC",
        _ => id,
    }
}

/// Decodes text of an ID3v2 text encoding: 0 ISO-8859-1, 1 UTF-16 with a
/// byte order mark, 2 UTF-16BE, 3 UTF-8.
fn decode(encoding: u8, data: &[u8]) -> String {
    match encoding {
        1 => utf16(data, false),
        2 => utf16(data, true),
        3 => utf8(data),
        _ => latin1(data),
    }
}

/// Splits `data` at the first terminator of `encoding`: two zero bytes at
/// an even offset for UTF-16, one zero byte otherwise. Returns the text
/// before the terminator and the bytes after it.
fn split_terminated(encoding: u8, data: &[u8]) -> (&[u8], &[u8]) {
    if matches!(encoding, 1 | 2) {
        let mut i = 0;
        while i + 1 < data.len() {
            if data[i] == 0 && data[i + 1] == 0 {
                return (&data[..i], &data[i + 2..]);
            }
            i += 2;
        }
        (data, &[])
    } else {
        match data.iter().position(|&b| b == 0) {
            Some(i) => (&data[..i], &data[i + 1..]),
            None => (data, &[]),
        }
    }
}

/// Decodes a list of terminated strings. Skips the empty strings, so that
/// a run of terminators makes no values.
fn text_values(encoding: u8, mut data: &[u8]) -> impl Iterator<Item = String> {
    std::iter::from_fn(move || {
        while !data.is_empty() {
            let (value, rest) = split_terminated(encoding, data);
            data = rest;
            let value = decode(encoding, value);
            if !trim_end(&value).is_empty() {
                return Some(value);
            }
        }
        None
    })
}

/// Charges for the bytes and String slots before retaining each value.
fn bounded_text_values(
    encoding: u8,
    data: &[u8],
    copies: u64,
    budget: &mut Budget,
) -> std::result::Result<Vec<String>, TooLarge> {
    let mut values = Vec::new();
    for value in text_values(encoding, data) {
        charge_value(budget, &value, copies)?;
        values.push(value);
    }
    Ok(values)
}

/// Charges for `copies` of the bytes and the String slot of `value`.
fn charge_value(
    budget: &mut Budget,
    value: &String,
    copies: u64,
) -> std::result::Result<(), TooLarge> {
    let size = value.capacity() as u64 + size_of::<String>() as u64;
    budget.charge_text(size.saturating_mul(copies))
}

/// Charges for the key of a native entry. The entry and its lookup index
/// both own the key.
fn charge_key(budget: &mut Budget, key: &str) -> std::result::Result<(), TooLarge> {
    budget.charge_text(2 * (key.len() as u64 + size_of::<String>() as u64))
}

/// The frames that need the other frames of the tag.
#[derive(Default)]
pub(super) struct State {
    major: u8,
    has_date: bool,
    year: Option<String>,
    day_month: Option<String>,
    has_encoder: bool,
    encoded_by: Option<String>,
}

impl State {
    pub(super) fn new(major: u8) -> Self {
        Self {
            major,
            ..Self::default()
        }
    }
    /// Parses a frame. `native` is the frame ID of the file, and the
    /// entries use it; the mapping uses the ID3v2.3 name.
    pub(super) fn frame(
        &mut self,
        parsed: &mut ParsedBlock,
        native: &str,
        data: &[u8],
        pictures: PictureMode,
        budget: &mut Budget,
    ) -> std::result::Result<(), TooLarge> {
        let id = normalize_id(native);
        let Some((&encoding, rest)) = data.split_first() else {
            return Ok(());
        };
        match id {
            "TXXX" => {
                let (description, value) = split_terminated(encoding, rest);
                let values = bounded_text_values(encoding, value, 1, budget)?;
                if !values.is_empty() {
                    let key = format!("{native}:{}", decode(encoding, description));
                    charge_key(budget, &key)?;
                    parsed.push_entry(&key, values);
                }
            }
            "TCON" => {
                let mut values = Vec::new();
                for value in text_values(encoding, rest) {
                    // The decoded value and its native entry each own the
                    // text. The normalized genres have their own budget.
                    charge_value(budget, &value, 2)?;
                    visit_id3_genres(&value, |name| add_genre(parsed, budget, name))?;
                    values.push(value);
                }
                parsed.push_entry(native, values);
            }
            _ if id.starts_with('T') => {
                // The native block, normalized block and merged tags can
                // each own the value.
                let values = bounded_text_values(encoding, rest, 3, budget)?;
                self.text(parsed, id, &values);
                parsed.push_entry(native, values);
            }
            "COMM" | "USLT" => {
                // Encoding, language, description, text.
                let Some(rest) = rest.get(3..) else {
                    return Ok(());
                };
                let (description, text) = split_terminated(encoding, rest);
                let description = decode(encoding, description);
                let text = decode(encoding, text);
                let key = if description.is_empty() {
                    native.to_owned()
                } else {
                    format!("{native}:{description}")
                };
                if !trim_end(&text).is_empty() {
                    charge_key(budget, &key)?;
                    // The native block, normalized block and merged tags can
                    // each own the value.
                    charge_value(budget, &text, 3)?;
                }
                if id == "USLT" {
                    push(&mut parsed.tags, TagKey::Lyrics, &text);
                } else if !description.starts_with("iTun") {
                    push(&mut parsed.tags, TagKey::Comment, &text);
                }
                parsed.push_entry(&key, [text]);
            }
            "WXXX" => {
                let (description, url) = split_terminated(encoding, rest);
                let key = format!("{native}:{}", decode(encoding, description));
                let url = latin1(split_terminated(0, url).0);
                if !trim_end(&url).is_empty() {
                    charge_key(budget, &key)?;
                    // The decoded value and its native entry each own the
                    // text.
                    charge_value(budget, &url, 2)?;
                }
                parsed.push_entry(&key, [url]);
            }
            _ if id.starts_with('W') => {
                let url = latin1(split_terminated(0, data).0);
                if !trim_end(&url).is_empty() {
                    charge_key(budget, native)?;
                    charge_value(budget, &url, 2)?;
                }
                parsed.push_entry(native, [url]);
            }
            "APIC" if pictures != PictureMode::None => {
                if let Some(picture) = picture(encoding, rest, self.major > 2, pictures) {
                    parsed.pictures.push(picture);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn text(&mut self, parsed: &mut ParsedBlock, id: &str, values: &[String]) {
        let tags = &mut parsed.tags;
        for value in values {
            match id {
                "TIT2" => push(tags, TagKey::Title, value),
                "TPE1" => push(tags, TagKey::Artist, value),
                "TALB" => push(tags, TagKey::Album, value),
                "TPE2" => push(tags, TagKey::AlbumArtist, value),
                "TRCK" => push_pair(tags, TagKey::TrackNumber, TagKey::TrackTotal, value),
                "TPOS" => push_pair(tags, TagKey::DiscNumber, TagKey::DiscTotal, value),
                "TDRC" => {
                    self.has_date = true;
                    push(tags, TagKey::Date, value);
                }
                "TYER" => {
                    self.year.get_or_insert_with(|| value.clone());
                }
                "TDAT" => {
                    self.day_month.get_or_insert_with(|| value.clone());
                }
                "TCOM" => push(tags, TagKey::Composer, value),
                "TCMP" => push(tags, TagKey::Compilation, value),
                "TBPM" => push(tags, TagKey::Bpm, value),
                "TSRC" => push(tags, TagKey::Isrc, value),
                "TCOP" => push(tags, TagKey::Copyright, value),
                "TPUB" => push(tags, TagKey::Publisher, value),
                "TSSE" => {
                    self.has_encoder = true;
                    push(tags, TagKey::Encoder, value);
                }
                "TENC" => {
                    self.encoded_by.get_or_insert_with(|| value.clone());
                }
                _ => {}
            }
        }
    }

    /// Adds the values that depend on more than one frame.
    pub(super) fn finish(self, parsed: &mut ParsedBlock) {
        if !self.has_date
            && let Some(year) = self.year
        {
            // TDAT has the form DDMM.
            let date = match self.day_month {
                Some(dm) if dm.len() == 4 && dm.bytes().all(|b| b.is_ascii_digit()) => {
                    format!("{}-{}-{}", year.trim(), &dm[2..], &dm[..2])
                }
                _ => year,
            };
            push(&mut parsed.tags, TagKey::Date, &date);
        }
        if !self.has_encoder
            && let Some(encoded_by) = self.encoded_by
        {
            push(&mut parsed.tags, TagKey::Encoder, &encoded_by);
        }
    }
}

/// Accounts for each normalized genre before allocating its string.
fn add_genre(
    parsed: &mut ParsedBlock,
    budget: &mut Budget,
    name: &str,
) -> std::result::Result<(), TooLarge> {
    let name = trim_end(name);
    if !name.is_empty() {
        let size = name.len() as u64 + size_of::<String>() as u64;
        let Some(left) = budget.genre_left.checked_sub(size) else {
            return Err(TooLarge(
                (budget.max - budget.genre_left).saturating_add(size),
            ));
        };
        budget.genre_left = left;
        push(&mut parsed.tags, TagKey::Genre, name);
    }
    Ok(())
}

/// Parses the data of an `APIC` frame after its encoding byte. `apic` is
/// false for an ID3v2.2 `PIC` frame, which has a 3-byte image format in
/// place of a MIME type.
pub(super) fn picture(encoding: u8, data: &[u8], apic: bool, mode: PictureMode) -> Option<Picture> {
    let (mime_type, rest) = if apic {
        let (mime, rest) = split_terminated(0, data);
        (latin1(mime), rest)
    } else {
        (latin1(data.get(..3)?), data.get(3..)?)
    };
    let (&picture_type, rest) = rest.split_first()?;
    let (description, image) = split_terminated(encoding, rest);
    Some(Picture::new(
        PictureType::from_number(u32::from(picture_type)),
        mime_type,
        crate::text::trim_end(&decode(encoding, description)).to_owned(),
        image,
        mode == PictureMode::Data,
    ))
}
