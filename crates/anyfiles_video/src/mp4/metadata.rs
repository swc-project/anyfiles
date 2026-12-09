//! The metadata boxes of the FFmpeg MOV demuxer: the `udta` strings, the
//! iTunes `ilst` items, the QuickTime `keys`, `loci`, Nero `chpl`
//! chapters, and `covr` pictures. As in FFmpeg 7.0, the strings of every
//! `udta` box, also of a track, go to the tags of the container.

use super::boxes::{Atoms, FourCc, c_string, full};
use crate::info::Location;
use crate::input::Reader;
use crate::tags::{Tags, decode_text};

/// The most tags, chapters, or pictures of one block.
pub(super) const MAX_ENTRIES: usize = 1024;

/// A `covr` picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Cover {
    /// The FFmpeg codec: `mjpeg`, `png`, or `bmp`.
    pub(super) codec: &'static str,
    /// The size of the picture in bytes.
    pub(super) size: u64,
    /// The picture, when the options ask for attachment data.
    pub(super) data: Option<Vec<u8>>,
    /// The size of the picture from its header.
    pub(super) width: Option<u32>,
    /// The height of the picture from its header.
    pub(super) height: Option<u32>,
    /// The FFmpeg pixel format of a PNG picture.
    pub(super) pixel_format: Option<&'static str>,
    /// The number of tracks that come before the picture: FFmpeg adds the
    /// stream of the picture when it reads the box.
    pub(super) position: usize,
}

/// What the metadata boxes give.
#[derive(Clone, Debug, Default)]
pub(super) struct Metadata {
    /// The tags of the container.
    pub(super) tags: Tags,
    /// The major brand is not `qt  `.
    pub(super) isom: bool,
    /// A `meta` box outside a track has an `mdta` handler.
    pub(super) found_hdlr_mdta: bool,
    /// The QuickTime metadata keys; index 0 is not used.
    pub(super) keys: Vec<Option<String>>,
    /// The Nero chapters: the start in units of 100 ns and the title.
    pub(super) chpl: Vec<(i64, String)>,
    /// The `covr` pictures.
    pub(super) covers: Vec<Cover>,
    /// The number of tracks so far, for [`Cover::position`].
    pub(super) tracks: usize,
    /// Keep the data of pictures.
    pub(super) attachment_data: bool,
    /// A block has more than [`MAX_ENTRIES`] entries.
    pub(super) over_limit: bool,
}

impl Metadata {
    /// Adds a tag of the container. The first value of a key is kept.
    fn insert(&mut self, key: &str, value: String) {
        if self.tags.len() >= MAX_ENTRIES && self.tags.get(key).is_none() {
            self.over_limit = true;
            return;
        }
        self.tags.insert(key, value);
    }
}

/// How the value of a `udta` item is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Parse {
    /// A string or a number of the `data` type.
    Text,
    /// `trkn` and `disk`: `current` or `current/total`.
    TrackOrDisc,
    /// One byte after three bytes of padding.
    Int8Padded,
    /// One byte.
    Int8,
    /// An ID3v1 genre number.
    Genre,
}

/// The key of a `udta` or `ilst` item (`mov_read_udta_string`), whether
/// it is read raw, and how its value is read.
fn key_of(kind: &FourCc) -> (Option<&'static str>, bool, Parse) {
    use Parse::*;
    let (key, raw, parse) = match kind {
        b"@PRM" => ("premiere_version", true, Text),
        b"@PRQ" => ("quicktime_version", true, Text),
        b"aART" => ("album_artist", false, Text),
        b"akID" => ("account_type", false, Int8),
        b"apID" => ("account_id", false, Text),
        b"catg" => ("category", false, Text),
        b"cpil" => ("compilation", false, Int8),
        b"cprt" => ("copyright", false, Text),
        b"desc" => ("description", false, Text),
        b"disk" => ("disc", false, TrackOrDisc),
        b"egid" => ("episode_uid", false, Int8),
        b"FIRM" => ("firmware", true, Text),
        b"gnre" => ("genre", false, Genre),
        b"hdvd" => ("hd_video", false, Int8),
        b"keyw" => ("keywords", false, Text),
        b"ldes" => ("synopsis", false, Text),
        b"manu" => ("make", false, Text),
        b"modl" => ("model", false, Text),
        b"pcst" => ("podcast", false, Int8),
        b"pgap" => ("gapless_playback", false, Int8),
        b"purd" => ("purchase_date", false, Text),
        b"rtng" => ("rating", false, Int8),
        b"soaa" => ("sort_album_artist", false, Text),
        b"soal" => ("sort_album", false, Text),
        b"soar" => ("sort_artist", false, Text),
        b"soco" => ("sort_composer", false, Text),
        b"sonm" => ("sort_name", false, Text),
        b"sosn" => ("sort_show", false, Text),
        b"stik" => ("media_type", false, Int8),
        b"trkn" => ("track", false, TrackOrDisc),
        b"tven" => ("episode_id", false, Text),
        b"tves" => ("episode_sort", false, Int8Padded),
        b"tvnn" => ("network", false, Text),
        b"tvsh" => ("show", false, Text),
        b"tvsn" => ("season_number", false, Int8Padded),
        b"\xa9ART" => ("artist", false, Text),
        b"\xa9PRD" => ("producer", false, Text),
        b"\xa9alb" => ("album", false, Text),
        b"\xa9aut" => ("artist", false, Text),
        b"\xa9chp" => ("chapter", false, Text),
        b"\xa9cmt" => ("comment", false, Text),
        b"\xa9com" => ("composer", false, Text),
        b"\xa9cpy" => ("copyright", false, Text),
        b"\xa9day" => ("date", false, Text),
        b"\xa9dir" => ("director", false, Text),
        b"\xa9dis" => ("disclaimer", false, Text),
        b"\xa9ed1" => ("edit_date", false, Text),
        b"\xa9enc" => ("encoder", false, Text),
        b"\xa9fmt" => ("original_format", false, Text),
        b"\xa9gen" => ("genre", false, Text),
        b"\xa9grp" => ("grouping", false, Text),
        b"\xa9hst" => ("host_computer", false, Text),
        b"\xa9inf" => ("comment", false, Text),
        b"\xa9lyr" => ("lyrics", false, Text),
        b"\xa9mak" => ("make", false, Text),
        b"\xa9mod" => ("model", false, Text),
        b"\xa9nam" => ("title", false, Text),
        b"\xa9ope" => ("original_artist", false, Text),
        b"\xa9prd" => ("producer", false, Text),
        b"\xa9prf" => ("performers", false, Text),
        b"\xa9req" => ("playback_requirements", false, Text),
        b"\xa9src" => ("original_source", false, Text),
        b"\xa9st3" => ("subtitle", false, Text),
        b"\xa9swr" => ("encoder", false, Text),
        b"\xa9too" => ("encoder", false, Text),
        b"\xa9trk" => ("track", false, Text),
        b"\xa9url" => ("URL", false, Text),
        b"\xa9wrn" => ("warning", false, Text),
        b"\xa9wrt" => ("composer", false, Text),
        b"\xa9xyz" => ("location", false, Text),
        _ => return (None, false, Parse::Text),
    };
    (Some(key), raw, parse)
}

/// Reads the children of a `udta` box.
pub(super) fn read_udta(md: &mut Metadata, body: &[u8]) {
    for atom in Atoms::new(body) {
        match &atom.kind {
            b"chpl" => read_chpl(md, atom.body),
            b"meta" => read_meta(md, atom.body, false),
            // Boxes that FFmpeg reads with another function, or skips.
            b"kind" | b"free" | b"hdlr" | b"udta" | b"trak" | b"mdat" | b"moov" | b"uuid"
            | b"SA3D" | b"SAND" | b"XMP_" | b"HMMT" => {}
            b"loci" => read_loci(md, atom.body),
            kind => read_string(md, kind, atom.body, false),
        }
    }
}

/// Reads a `meta` box: FFmpeg looks for its `hdlr` box four bytes at a
/// time, so the version and flags of an ISO `meta` box and the QuickTime
/// form without them both work. Inside a track, only the items count.
pub(super) fn read_meta(md: &mut Metadata, body: &[u8], in_track: bool) {
    let mut pos = 0usize;
    let start = loop {
        if body.len().saturating_sub(pos) <= 8 {
            return;
        }
        let Some(tag) = body.get(pos + 4..pos + 8) else {
            return;
        };
        if tag == b"hdlr" {
            break pos;
        }
        pos += 4;
    };
    let Some(children) = body.get(start..) else {
        return;
    };
    for atom in Atoms::new(children) {
        match &atom.kind {
            b"hdlr" => {
                if !in_track
                    && let Some((_, _, rest)) = full(atom.body)
                    && rest.get(4..8) == Some(b"mdta")
                {
                    md.found_hdlr_mdta = true;
                }
            }
            b"keys" if md.found_hdlr_mdta && md.keys.is_empty() => read_keys(md, atom.body),
            b"ilst" => read_ilst(md, atom.body),
            _ => {}
        }
    }
}

/// Reads the QuickTime metadata keys (`mov_read_keys`).
fn read_keys(md: &mut Metadata, body: &[u8]) {
    let mut r = Reader::new(body);
    if r.skip(4).is_none() {
        return;
    }
    let Some(count) = r.u32_be() else {
        return;
    };
    let count = (count as usize).min(r.remaining() / 8);
    md.keys = vec![None; count + 1];
    for i in 1..=count {
        let (Some(size), Some(kind)) = (r.u32_be(), r.array::<4>()) else {
            break;
        };
        let size = size as usize;
        if size < 8 || size - 8 > r.remaining() {
            break;
        }
        let Some(key) = r.bytes(size - 8) else {
            break;
        };
        if &kind == b"mdta"
            && let Some(slot) = md.keys.get_mut(i)
        {
            *slot = Some(decode_text(c_string(key)));
        }
    }
}

/// Reads the items of an `ilst` box.
fn read_ilst(md: &mut Metadata, body: &[u8]) {
    for atom in Atoms::new(body) {
        if &atom.kind == b"----" {
            read_custom(md, atom.body);
        } else {
            read_string(md, &atom.kind, atom.body, true);
        }
    }
}

/// Reads a `----` item: `mean`, `name`, and `data` (`mov_read_custom`).
fn read_custom(md: &mut Metadata, body: &[u8]) {
    let mut r = Reader::new(body);
    let (mut mean, mut name, mut value) = (None, None, None);
    for _ in 0..3 {
        if r.remaining() <= 12 {
            break;
        }
        let (Some(len), Some(tag), Some(_)) = (r.u32_be(), r.array::<4>(), r.skip(4)) else {
            break;
        };
        let len = len as usize;
        if len < 12 || len - 12 > r.remaining() {
            break;
        }
        let mut len = len - 12;
        let slot = match &tag {
            b"mean" => &mut mean,
            b"name" => &mut name,
            b"data" if len > 4 => {
                r.skip(4);
                len -= 4;
                &mut value
            }
            _ => break,
        };
        if slot.is_some() {
            break;
        }
        let Some(bytes) = r.bytes(len) else {
            break;
        };
        *slot = Some(c_string(bytes));
    }
    if let (Some(_), Some(name), Some(value)) = (mean, name, value)
        && name != b"cdec"
    {
        md.insert(&decode_text(name), decode_text(value));
    }
}

/// Reads a `udta` string or an `ilst` item (`mov_read_udta_string`).
pub(super) fn read_string(md: &mut Metadata, kind: &FourCc, body: &[u8], itunes: bool) {
    let (key, mut raw, parse) = key_of(kind);
    let mut key = key.map(str::to_owned);
    let mut r = Reader::new(body);
    let mut data_type = 0u32;
    let mut langcode = 0u16;
    let mut language = None;
    let value: &[u8];
    loop {
        if itunes && r.remaining() > 8 {
            let mut peek = Reader::new(r.rest());
            let (Some(data_size), Some(tag)) = (peek.u32_be(), peek.array::<4>()) else {
                return;
            };
            let data_size = data_size as usize;
            if &tag != b"data" || data_size > r.remaining() || data_size < 16 {
                return;
            }
            r.skip(8);
            data_type = r.u32_be().unwrap_or(0);
            r.skip(4);
            let size = data_size - 16;
            if key.is_none() && md.found_hdlr_mdta && !md.keys.is_empty() {
                let index = u32::from_be_bytes(*kind) as usize;
                if index > 0 {
                    key = md.keys.get(index).cloned().flatten();
                }
            }
            if kind == b"covr" || key.as_deref() == Some("com.apple.quicktime.artwork") {
                let Some(data) = r.bytes(size.min(r.remaining())) else {
                    return;
                };
                read_cover(md, data_type, data);
                if r.remaining() > 8 {
                    continue;
                }
                return;
            }
            value = r.bytes(size.min(r.remaining())).unwrap_or(&[]);
        } else if r.remaining() > 4 && key.is_some() && !itunes && !raw {
            let mut peek = Reader::new(r.rest());
            let size = usize::from(peek.u16_be().unwrap_or(0));
            if size > r.remaining() {
                raw = true;
                continue;
            }
            r.skip(2);
            langcode = r.u16_be().unwrap_or(0);
            language = mov_language(langcode);
            value = r.bytes(size.min(r.remaining())).unwrap_or(&[]);
        } else {
            value = r.rest();
        }
        break;
    }
    let Some(key) = key else {
        return;
    };
    let text = match parse {
        Parse::TrackOrDisc => {
            let mut r = Reader::new(value);
            r.skip(2);
            let current = r.i16_be().unwrap_or(0);
            let total = if value.len() >= 6 {
                r.i16_be().unwrap_or(0)
            } else {
                0
            };
            Some(if total == 0 {
                current.to_string()
            } else {
                format!("{current}/{total}")
            })
        }
        Parse::Int8Padded => value.get(3).map(|v| v.to_string()),
        Parse::Int8 => value.first().map(|v| v.to_string()),
        Parse::Genre => value
            .get(1)
            .filter(|&&g| (1..=GENRES.len()).contains(&usize::from(g)))
            .and_then(|&g| GENRES.get(usize::from(g) - 1))
            .map(|g| (*g).to_owned()),
        Parse::Text => {
            if !raw
                && (data_type == 3 || (data_type == 0 && (langcode < 0x400 || langcode == 0x7fff)))
            {
                Some(mac_string(c_string(value)))
            } else if data_type == 21 {
                let v = match *value {
                    [a] => i32::from(a as i8),
                    [a, b] => i32::from(i16::from_be_bytes([a, b])),
                    [a, b, c] => i32::from_be_bytes([a, b, c, 0]) >> 8,
                    [a, b, c, d] => i32::from_be_bytes([a, b, c, d]),
                    _ => 0,
                };
                Some(v.to_string())
            } else if data_type == 22 {
                let v = match *value {
                    [a] => u32::from(a),
                    [a, b] => u32::from(u16::from_be_bytes([a, b])),
                    [a, b, c] => u32::from_be_bytes([0, a, b, c]),
                    [a, b, c, d] => u32::from_be_bytes([a, b, c, d]),
                    _ => 0,
                };
                Some(v.to_string())
            } else if data_type == 23 && value.len() >= 4 {
                let v = f32::from_be_bytes([value[0], value[1], value[2], value[3]]);
                Some(format!("{:.6}", f64::from(v)))
            } else if data_type > 1 && data_type != 4 {
                None
            } else {
                Some(decode_text(c_string(value)))
            }
        }
    };
    let Some(text) = text else {
        return;
    };
    if parse != Parse::Text {
        language = None;
    }
    md.insert(&key, text.clone());
    if let Some(language) = language.filter(|l| l != "und") {
        md.insert(&format!("{key}-{language}"), text);
    }
}

/// Reads a `covr` picture (`mov_read_covr`).
fn read_cover(md: &mut Metadata, data_type: u32, data: &[u8]) {
    let mut codec = match data_type {
        0xd => "mjpeg",
        0xe => "png",
        0x1b => "bmp",
        _ => return,
    };
    if data.len() >= 8 && codec != "bmp" {
        codec = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "png"
        } else {
            "mjpeg"
        };
    }
    if md.covers.len() >= MAX_ENTRIES {
        md.over_limit = true;
        return;
    }
    let (width, height, pixel_format) = picture_size(codec, data);
    md.covers.push(Cover {
        codec,
        size: data.len() as u64,
        data: md.attachment_data.then(|| data.to_vec()),
        width,
        height,
        pixel_format,
        position: md.tracks,
    });
}

/// The size of a PNG, JPEG, or BMP picture from its header, and the pixel
/// format of a PNG picture as the FFmpeg PNG decoder gives it.
pub(super) fn picture_size(
    codec: &str,
    data: &[u8],
) -> (Option<u32>, Option<u32>, Option<&'static str>) {
    match codec {
        "png" => {
            let mut r = Reader::new(data.get(16..).unwrap_or(&[]));
            let (Some(w), Some(h), Some(depth), Some(color)) =
                (r.u32_be(), r.u32_be(), r.u8(), r.u8())
            else {
                return (None, None, None);
            };
            let format = match (color, depth) {
                (0, 1) => Some("monob"),
                (0, 2 | 4 | 8) => Some("gray"),
                (0, 16) => Some("gray16be"),
                (2, 8) => Some("rgb24"),
                (2, 16) => Some("rgb48be"),
                (3, _) => Some("pal8"),
                (4, 8) => Some("ya8"),
                (4, 16) => Some("ya16be"),
                (6, 8) => Some("rgba"),
                (6, 16) => Some("rgba64be"),
                _ => None,
            };
            (Some(w), Some(h), format)
        }
        "mjpeg" => {
            let mut r = Reader::new(data.get(2..).unwrap_or(&[]));
            while let (Some(0xFF), Some(marker), Some(len)) = (r.u8(), r.u8(), r.u16_be()) {
                if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
                    r.skip(1);
                    let (Some(h), Some(w)) = (r.u16_be(), r.u16_be()) else {
                        break;
                    };
                    return (Some(u32::from(w)), Some(u32::from(h)), None);
                }
                if r.skip(usize::from(len).saturating_sub(2)).is_none() {
                    break;
                }
            }
            (None, None, None)
        }
        "bmp" => {
            let mut r = Reader::new(data.get(18..).unwrap_or(&[]));
            let (Some(w), Some(h)) = (r.u32_le(), r.u32_le()) else {
                return (None, None, None);
            };
            (Some(w), Some((h as i32).unsigned_abs()), None)
        }
        _ => (None, None, None),
    }
}

/// Reads the Nero chapters of a `chpl` box (`mov_read_chpl`).
fn read_chpl(md: &mut Metadata, body: &[u8]) {
    let Some(mut size) = body.len().checked_sub(5) else {
        return;
    };
    let mut r = Reader::new(body);
    let version = r.u8().unwrap_or(0);
    r.skip(3);
    if version != 0 {
        r.skip(4);
    }
    let count = r.u8().unwrap_or(0);
    for _ in 0..count {
        if size < 9 {
            return;
        }
        let (Some(start), Some(len)) = (r.u64_be(), r.u8()) else {
            return;
        };
        let Some(rest) = size.checked_sub(9 + usize::from(len)) else {
            return;
        };
        size = rest;
        let Some(title) = r.bytes(usize::from(len)) else {
            return;
        };
        if md.chpl.len() >= MAX_ENTRIES {
            md.over_limit = true;
            return;
        }
        md.chpl.push((start as i64, decode_text(c_string(title))));
    }
}

/// Reads a 3GPP `loci` box (`mov_metadata_loci`).
fn read_loci(md: &mut Metadata, body: &[u8]) {
    if body.len() < 4 + 2 + 1 + 1 + 4 + 4 + 4 {
        return;
    }
    let mut r = Reader::new(body);
    r.skip(4);
    let language = mov_language(r.u16_be().unwrap_or(0));
    let rest = r.rest();
    let place_end = rest.iter().position(|&b| b == 0);
    let Some(place_end) = place_end else {
        return;
    };
    let place = &rest[..place_end];
    let mut r = Reader::new(&rest[place_end + 1..]);
    if r.skip(1).is_none() || r.remaining() < 12 {
        return;
    }
    let fixed = |v: Option<i32>| v.unwrap_or(0) as f32 / 65536.0;
    let longitude = fixed(r.i32_be());
    let latitude = fixed(r.i32_be());
    let altitude = fixed(r.i32_be());
    let mut text = format!(
        "{:+08.4}{:+09.4}",
        f64::from(latitude),
        f64::from(longitude)
    );
    if altitude != 0.0 {
        text.push_str(&format!("{:+.6}", f64::from(altitude)));
    }
    text.push('/');
    text.push_str(&decode_text(&place[..place.len().min(99)]));
    if let Some(language) = language.filter(|l| l != "und") {
        md.insert(&format!("location-{language}"), text.clone());
    }
    md.insert("location", text);
}

/// The ISO 639-2 code of an `mdhd` or `udta` language code
/// (`ff_mov_lang_to_iso639`): the packed form, or a Macintosh language
/// code.
pub(super) fn mov_language(code: u16) -> Option<String> {
    if code >= 0x400 && code != 0x7fff {
        let chars = [
            0x60 + ((code >> 10) & 0x1f) as u8,
            0x60 + ((code >> 5) & 0x1f) as u8,
            0x60 + (code & 0x1f) as u8,
        ];
        return Some(String::from_utf8_lossy(&chars).into_owned());
    }
    MAC_LANGUAGES
        .get(usize::from(code))
        .filter(|code| !code.is_empty())
        .map(|code| (*code).to_owned())
}

/// Converts a Mac Roman string to UTF-8 (`mov_read_mac_string`).
pub(super) fn mac_string(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&c| {
            if c < 0x80 {
                char::from(c)
            } else {
                char::from_u32(u32::from(MAC_TO_UNICODE[usize::from(c - 0x80)])).unwrap_or('?')
            }
        })
        .collect()
}

/// Formats a time in seconds since the Unix epoch as ffprobe prints
/// `creation_time`: `2024-01-02T03:04:05.000000Z`.
pub(super) fn format_time(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let secs = seconds.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000000Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// The seconds between 1904-01-01 and the Unix epoch.
const EPOCH_1904: i64 = 2_082_844_800;

/// The Unix time of an `mvhd` or `mdhd` time, as
/// `mov_metadata_creation_time`: a version-0 time before 1970 is read as
/// a Unix time; 0 means no time.
pub(super) fn mov_time(version: u8, time: u64) -> Option<i64> {
    let mut time = if version == 1 {
        i64::try_from(time).ok()?
    } else {
        let time = i64::try_from(time).ok()?;
        if time > 0 && time < EPOCH_1904 {
            time + EPOCH_1904
        } else {
            time
        }
    };
    if time == 0 {
        return None;
    }
    time -= EPOCH_1904;
    time.checked_mul(1_000_000)?;
    Some(time)
}

/// Parses an ISO 6709 location such as `+48.8584+002.2945/` or
/// `+37.7858-122.4064+010.000/`. Degrees may also be written as
/// `DDMM.MM` or `DDMMSS.SS`.
pub(super) fn parse_iso6709(text: &str) -> Option<Location> {
    let text = text.trim();
    let mut parts = Vec::new();
    let bytes = text.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() && parts.len() < 3 {
        let sign = match bytes[pos] {
            b'+' => 1.0,
            b'-' => -1.0,
            _ => break,
        };
        let start = pos + 1;
        let mut end = start;
        while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
            end += 1;
        }
        parts.push((sign, text.get(start..end)?));
        pos = end;
    }
    let angle = |(sign, digits): (f64, &str), degree_digits: usize| -> Option<f64> {
        let int_len = digits.find('.').unwrap_or(digits.len());
        let value: f64 = digits.parse().ok()?;
        let degrees = if int_len <= degree_digits {
            value
        } else if int_len <= degree_digits + 2 {
            let d = (value / 100.0).trunc();
            d + (value - d * 100.0) / 60.0
        } else {
            let d = (value / 10_000.0).trunc();
            let m = ((value - d * 10_000.0) / 100.0).trunc();
            d + m / 60.0 + (value - d * 10_000.0 - m * 100.0) / 3600.0
        };
        Some(sign * degrees)
    };
    let latitude = angle(*parts.first()?, 2)?;
    let longitude = angle(*parts.get(1)?, 3)?;
    let altitude = parts
        .get(2)
        .and_then(|&(sign, digits)| digits.parse::<f64>().ok().map(|v| sign * v));
    if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
        return None;
    }
    Some(Location {
        latitude,
        longitude,
        altitude,
    })
}

/// The Macintosh language codes of `mdhd` (`mov_mdhd_language_map`).
const MAC_LANGUAGES: [&str; 139] = [
    "eng", "fra", "ger", "ita", "dut", "sve", "spa", "dan", "por", "nor", "heb", "jpn", "ara",
    "fin", "gre", "ice", "mlt", "tur", "hr ", "chi", "urd", "hin", "tha", "kor", "lit", "pol",
    "hun", "est", "lav", "smi", "fo ", "per", "rus", "chi", "", "iri", "alb", "ron", "ces", "slk",
    "slv", "yid", "sr ", "mac", "bul", "ukr", "bel", "uzb", "kaz", "aze", "aze", "arm", "geo",
    "mol", "kir", "tgk", "tuk", "mon", "", "pus", "kur", "kas", "snd", "tib", "nep", "san", "mar",
    "ben", "asm", "guj", "pa ", "ori", "mal", "kan", "tam", "tel", "sin", "bur", "khm", "lao",
    "vie", "ind", "tgl", "may", "may", "amh", "tir", "orm", "som", "swa", "kin", "run", "nya",
    "mlg", "epo", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "", "",
    "", "", "", "", "", "", "", "", "", "", "", "", "", "wel", "baq", "cat", "lat", "que", "grn",
    "aym", "tat", "uig", "dzo", "jav",
];

/// The ID3v1 genres (`ff_id3v1_genre_str`).
const GENRES: [&str; 192] = [
    "Blues",
    "Classic Rock",
    "Country",
    "Dance",
    "Disco",
    "Funk",
    "Grunge",
    "Hip-Hop",
    "Jazz",
    "Metal",
    "New Age",
    "Oldies",
    "Other",
    "Pop",
    "R&B",
    "Rap",
    "Reggae",
    "Rock",
    "Techno",
    "Industrial",
    "Alternative",
    "Ska",
    "Death Metal",
    "Pranks",
    "Soundtrack",
    "Euro-Techno",
    "Ambient",
    "Trip-Hop",
    "Vocal",
    "Jazz+Funk",
    "Fusion",
    "Trance",
    "Classical",
    "Instrumental",
    "Acid",
    "House",
    "Game",
    "Sound Clip",
    "Gospel",
    "Noise",
    "AlternRock",
    "Bass",
    "Soul",
    "Punk",
    "Space",
    "Meditative",
    "Instrumental Pop",
    "Instrumental Rock",
    "Ethnic",
    "Gothic",
    "Darkwave",
    "Techno-Industrial",
    "Electronic",
    "Pop-Folk",
    "Eurodance",
    "Dream",
    "Southern Rock",
    "Comedy",
    "Cult",
    "Gangsta",
    "Top 40",
    "Christian Rap",
    "Pop/Funk",
    "Jungle",
    "Native American",
    "Cabaret",
    "New Wave",
    "Psychedelic",
    "Rave",
    "Showtunes",
    "Trailer",
    "Lo-Fi",
    "Tribal",
    "Acid Punk",
    "Acid Jazz",
    "Polka",
    "Retro",
    "Musical",
    "Rock & Roll",
    "Hard Rock",
    "Folk",
    "Folk-Rock",
    "National Folk",
    "Swing",
    "Fast Fusion",
    "Bebop",
    "Latin",
    "Revival",
    "Celtic",
    "Bluegrass",
    "Avantgarde",
    "Gothic Rock",
    "Progressive Rock",
    "Psychedelic Rock",
    "Symphonic Rock",
    "Slow Rock",
    "Big Band",
    "Chorus",
    "Easy Listening",
    "Acoustic",
    "Humour",
    "Speech",
    "Chanson",
    "Opera",
    "Chamber Music",
    "Sonata",
    "Symphony",
    "Booty Bass",
    "Primus",
    "Porn Groove",
    "Satire",
    "Slow Jam",
    "Club",
    "Tango",
    "Samba",
    "Folklore",
    "Ballad",
    "Power Ballad",
    "Rhythmic Soul",
    "Freestyle",
    "Duet",
    "Punk Rock",
    "Drum Solo",
    "A Cappella",
    "Euro-House",
    "Dance Hall",
    "Goa",
    "Drum & Bass",
    "Club-House",
    "Hardcore Techno",
    "Terror",
    "Indie",
    "BritPop",
    "Negerpunk",
    "Polsk Punk",
    "Beat",
    "Christian Gangsta Rap",
    "Heavy Metal",
    "Black Metal",
    "Crossover",
    "Contemporary Christian",
    "Christian Rock",
    "Merengue",
    "Salsa",
    "Thrash Metal",
    "Anime",
    "Jpop",
    "Synthpop",
    "Abstract",
    "Art Rock",
    "Baroque",
    "Bhangra",
    "Big Beat",
    "Breakbeat",
    "Chillout",
    "Downtempo",
    "Dub",
    "EBM",
    "Eclectic",
    "Electro",
    "Electroclash",
    "Emo",
    "Experimental",
    "Garage",
    "Global",
    "IDM",
    "Illbient",
    "Industro-Goth",
    "Jam Band",
    "Krautrock",
    "Leftfield",
    "Lounge",
    "Math Rock",
    "New Romantic",
    "Nu-Breakz",
    "Post-Punk",
    "Post-Rock",
    "Psytrance",
    "Shoegaze",
    "Space Rock",
    "Trop Rock",
    "World Music",
    "Neoclassical",
    "Audiobook",
    "Audio Theatre",
    "Neue Deutsche Welle",
    "Podcast",
    "Indie Rock",
    "G-Funk",
    "Dubstep",
    "Garage Rock",
    "Psybient",
];

/// Mac Roman to Unicode for the bytes 0x80 to 0xFF.
const MAC_TO_UNICODE: [u16; 128] = [
    0x00C4, 0x00C5, 0x00C7, 0x00C9, 0x00D1, 0x00D6, 0x00DC, 0x00E1, 0x00E0, 0x00E2, 0x00E4, 0x00E3,
    0x00E5, 0x00E7, 0x00E9, 0x00E8, 0x00EA, 0x00EB, 0x00ED, 0x00EC, 0x00EE, 0x00EF, 0x00F1, 0x00F3,
    0x00F2, 0x00F4, 0x00F6, 0x00F5, 0x00FA, 0x00F9, 0x00FB, 0x00FC, 0x2020, 0x00B0, 0x00A2, 0x00A3,
    0x00A7, 0x2022, 0x00B6, 0x00DF, 0x00AE, 0x00A9, 0x2122, 0x00B4, 0x00A8, 0x2260, 0x00C6, 0x00D8,
    0x221E, 0x00B1, 0x2264, 0x2265, 0x00A5, 0x00B5, 0x2202, 0x2211, 0x220F, 0x03C0, 0x222B, 0x00AA,
    0x00BA, 0x03A9, 0x00E6, 0x00F8, 0x00BF, 0x00A1, 0x00AC, 0x221A, 0x0192, 0x2248, 0x2206, 0x00AB,
    0x00BB, 0x2026, 0x00A0, 0x00C0, 0x00C3, 0x00D5, 0x0152, 0x0153, 0x2013, 0x2014, 0x201C, 0x201D,
    0x2018, 0x2019, 0x00F7, 0x25CA, 0x00FF, 0x0178, 0x2044, 0x20AC, 0x2039, 0x203A, 0xFB01, 0xFB02,
    0x2021, 0x00B7, 0x201A, 0x201E, 0x2030, 0x00C2, 0x00CA, 0x00C1, 0x00CB, 0x00C8, 0x00CD, 0x00CE,
    0x00CF, 0x00CC, 0x00D3, 0x00D4, 0xF8FF, 0x00D2, 0x00DA, 0x00DB, 0x00D9, 0x0131, 0x02C6, 0x02DC,
    0x00AF, 0x02D8, 0x02D9, 0x02DA, 0x00B8, 0x02DD, 0x02DB, 0x02C7,
];

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    fn data(kind: u32, value: &[u8]) -> Vec<u8> {
        let mut body = kind.to_be_bytes().to_vec();
        body.extend_from_slice(&[0; 4]);
        body.extend_from_slice(value);
        boxed(b"data", &body)
    }

    #[test]
    fn reads_quicktime_strings() {
        let mut md = Metadata::default();
        // A udta string: length, language (packed "fra"), text.
        let lang: u16 =
            ((b'f' - 0x60) as u16) << 10 | ((b'r' - 0x60) as u16) << 5 | (b'a' - 0x60) as u16;
        let mut body = 5u16.to_be_bytes().to_vec();
        body.extend_from_slice(&lang.to_be_bytes());
        body.extend_from_slice(b"Titre");
        let mut udta = boxed(b"\xa9nam", &body);
        // A Mac Roman string with the language code 0 (English).
        udta.extend(boxed(b"\xa9cmt", b"\0\x04\0\0caf\x8e"));
        udta.extend(boxed(b"\xa9cmt", b"\0\x01\0\0x"));
        read_udta(&mut md, &udta);
        assert_eq!(
            md.tags.iter().collect::<Vec<_>>(),
            [
                ("title", "Titre"),
                ("title-fra", "Titre"),
                ("comment", "caf\u{e9}"),
                ("comment-eng", "caf\u{e9}"),
            ]
        );
    }

    #[test]
    fn reads_itunes_and_quicktime_keys() {
        let mut md = Metadata::default();
        let mut keys = vec![0, 0, 0, 0, 0, 0, 0, 2];
        for key in [
            &b"com.apple.quicktime.make"[..],
            b"com.apple.quicktime.location.ISO6709",
        ] {
            keys.extend_from_slice(&((key.len() + 8) as u32).to_be_bytes());
            keys.extend_from_slice(b"mdta");
            keys.extend_from_slice(key);
        }
        let mut ilst = boxed(&1u32.to_be_bytes(), &data(1, b"Apple"));
        ilst.extend(boxed(
            &2u32.to_be_bytes(),
            &data(1, b"+37.7858-122.4064+010.000/"),
        ));
        let mut hdlr = vec![0u8; 8];
        hdlr.extend_from_slice(b"mdta");
        hdlr.extend_from_slice(&[0; 13]);
        let meta = [
            boxed(b"hdlr", &hdlr),
            boxed(b"keys", &keys),
            boxed(b"ilst", &ilst),
        ]
        .concat();
        read_meta(&mut md, &meta, false);
        assert_eq!(md.tags.get("com.apple.quicktime.make"), Some("Apple"));
        let location = md.tags.get("com.apple.quicktime.location.ISO6709").unwrap();
        let location = parse_iso6709(location).unwrap();
        assert_eq!(
            (location.latitude, location.longitude, location.altitude),
            (37.7858, -122.4064, Some(10.0))
        );

        // iTunes items: numbers, track numbers, genres, and a JPEG cover.
        let mut md = Metadata {
            tracks: 2,
            ..Metadata::default()
        };
        let mut ilst = boxed(b"trkn", &data(0, &[0, 0, 0, 3, 0, 10, 0, 0]));
        ilst.extend(boxed(b"gnre", &data(0, &[0, 14])));
        ilst.extend(boxed(b"tmpo", &data(21, &[0, 120])));
        ilst.extend(boxed(b"cpil", &data(21, &[1])));
        ilst.extend(boxed(
            b"covr",
            &data(13, b"\xff\xd8\xff\xc0\0\x11\x08\0\x20\0\x30\x03"),
        ));
        let mut meta = vec![0u8; 4];
        meta.extend(boxed(
            b"hdlr",
            b"\0\0\0\0\0\0\0\0mdirappl\0\0\0\0\0\0\0\0\0",
        ));
        meta.extend(boxed(b"ilst", &ilst));
        read_udta(&mut md, &boxed(b"meta", &meta));
        assert_eq!(md.tags.get("track"), Some("3/10"));
        assert_eq!(md.tags.get("genre"), Some("Pop"));
        assert_eq!(md.tags.get("compilation"), Some("1"));
        assert_eq!(md.covers.len(), 1);
        let cover = &md.covers[0];
        assert_eq!(
            (cover.codec, cover.width, cover.height),
            ("mjpeg", Some(48), Some(32))
        );
        assert_eq!(cover.position, 2);
    }

    #[test]
    fn reads_locations_and_chapters() {
        let mut md = Metadata::default();
        let mut loci = vec![0, 0, 0, 0];
        loci.extend_from_slice(&0x15c7u16.to_be_bytes());
        loci.extend_from_slice(b"Home\0\0");
        for v in [
            (2.2945f64 * 65536.0) as i32,
            (48.8584f64 * 65536.0) as i32,
            35 << 16,
        ] {
            loci.extend_from_slice(&v.to_be_bytes());
        }
        loci.extend_from_slice(b"earth\0\0");
        let mut chpl = vec![1, 0, 0, 0, 0, 0, 0, 0, 2];
        chpl.extend_from_slice(&0u64.to_be_bytes());
        chpl.extend_from_slice(b"\x05Intro");
        chpl.extend_from_slice(&5_000_000u64.to_be_bytes());
        chpl.extend_from_slice(b"\x04Main");
        read_udta(
            &mut md,
            &[boxed(b"loci", &loci), boxed(b"chpl", &chpl)].concat(),
        );
        assert_eq!(
            md.tags.get("location"),
            Some("+48.8584+002.2945+35.000000/Home")
        );
        assert_eq!(md.tags.get("location-eng"), md.tags.get("location"));
        assert_eq!(
            md.chpl,
            [(0, "Intro".to_owned()), (5_000_000, "Main".to_owned())]
        );
    }

    #[test]
    fn formats_times_and_languages() {
        assert_eq!(format_time(0), "1970-01-01T00:00:00.000000Z");
        assert_eq!(format_time(1_709_251_199), "2024-02-29T23:59:59.000000Z");
        assert_eq!(mov_time(0, 0), None);
        assert_eq!(mov_time(0, 2_082_844_800), Some(0));
        // A version-0 time before 1970 is a Unix time.
        assert_eq!(mov_time(0, 1000), Some(1000));
        assert_eq!(mov_language(0x55c4).as_deref(), Some("und"));
        assert_eq!(mov_language(0).as_deref(), Some("eng"));
        assert_eq!(mov_language(2).as_deref(), Some("ger"));
        assert_eq!(mov_language(0x7fff), None);
        assert_eq!(mov_language(200), None);
        assert_eq!(mac_string(b"\x8e\xa5"), "\u{e9}\u{2022}");
        let l = parse_iso6709("+4851.50+00217.67/").unwrap();
        assert!((l.latitude - (48.0 + 51.5 / 60.0)).abs() < 1e-9);
        assert!((l.longitude - (2.0 + 17.67 / 60.0)).abs() < 1e-9);
        assert_eq!(parse_iso6709("garbage"), None);
        assert_eq!(parse_iso6709("+91.0+000.0/"), None);
    }
}
