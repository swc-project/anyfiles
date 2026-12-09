//! Text decoding and the genre names of ID3.

/// Decodes ISO-8859-1 text.
pub(crate) fn latin1(data: &[u8]) -> String {
    data.iter().map(|&b| char::from(b)).collect()
}

/// Decodes UTF-8 text. Replaces invalid sequences with U+FFFD.
pub(crate) fn utf8(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

/// Decodes text that is UTF-8 when it is valid UTF-8, and ISO-8859-1
/// otherwise. Old RIFF and AIFF files use an 8-bit code page.
pub(crate) fn utf8_or_latin1(data: &[u8]) -> String {
    match std::str::from_utf8(data) {
        Ok(text) => text.to_owned(),
        Err(_) => latin1(data),
    }
}

/// Decodes UTF-16 text. A byte order mark selects the byte order and is
/// removed. Without a mark, `big_endian` selects the byte order.
pub(crate) fn utf16(data: &[u8], big_endian: bool) -> String {
    let (data, big_endian) = match data {
        [0xfe, 0xff, rest @ ..] => (rest, true),
        [0xff, 0xfe, rest @ ..] => (rest, false),
        _ => (data, big_endian),
    };
    let units = data.as_chunks::<2>().0.iter().map(|&pair| {
        if big_endian {
            u16::from_be_bytes(pair)
        } else {
            u16::from_le_bytes(pair)
        }
    });
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// Removes the NUL characters and the white space at the end of `text`.
pub(crate) fn trim_end(text: &str) -> &str {
    text.trim_end_matches(|c: char| c == '\0' || c.is_whitespace())
}

/// Parses the leading decimal digits of `text`, after white space. Returns
/// `None` when there is no digit.
pub(crate) fn leading_number(text: &str) -> Option<u32> {
    let text = text.trim_start();
    let end = text
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit())
        .map_or(text.len(), |(i, _)| i);
    text[..end].parse().ok()
}

/// The genre names of ID3v1, with the extensions of Winamp. The index is the
/// genre number.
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
    "Alternative Rock",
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
    "Afro-Punk",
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
    "JPop",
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

/// Returns the name of an ID3v1 genre number.
pub(crate) fn genre_name(number: u32) -> Option<&'static str> {
    GENRES.get(usize::try_from(number).ok()?).copied()
}

/// Resolves the genre references of an ID3v2 `TCON` value: `"(13)"`,
/// `"(13)Pop"`, `"13"`, `"RX"`, and `"CR"`. Visits each genre name in order.
pub(crate) fn visit_id3_genres<'a, E>(
    value: &'a str,
    mut visit: impl FnMut(&'a str) -> Result<(), E>,
) -> Result<(), E> {
    let value = value.trim();
    if let Some(name) = special_genre(value) {
        return visit(name);
    }
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        return visit(leading_number(value).and_then(genre_name).unwrap_or(value));
    }
    // ID3v2.3: references in parentheses, then an optional refinement. "(("
    // starts a name that begins with "(".
    // Hold the first reference until we know whether a refinement replaces it.
    let mut first = None;
    let mut multiple = false;
    let mut rest = value;
    while let Some(inner) = rest.strip_prefix('(') {
        if inner.starts_with('(') {
            rest = inner;
            break;
        }
        let Some(end) = inner.find(')') else {
            break;
        };
        let reference = &inner[..end];
        let name = special_genre(reference).or_else(|| {
            reference
                .bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| leading_number(reference).and_then(genre_name))
                .flatten()
        });
        let Some(name) = name else { break };
        if multiple {
            visit(name)?;
        } else if let Some(first) = first.take() {
            visit(first)?;
            visit(name)?;
            multiple = true;
        } else {
            first = Some(name);
        }
        rest = &inner[end + 1..];
    }
    let rest = rest.trim();
    if !rest.is_empty() {
        visit(rest)?;
    } else if let Some(name) = first {
        visit(name)?;
    }
    Ok(())
}

fn special_genre(value: &str) -> Option<&'static str> {
    match value {
        "RX" => Some("Remix"),
        "CR" => Some("Cover"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_text() {
        assert_eq!(latin1(b"caf\xe9"), "café");
        assert_eq!(utf8_or_latin1(b"caf\xc3\xa9"), "café");
        assert_eq!(utf8_or_latin1(b"caf\xe9"), "café");
        assert_eq!(utf16(b"\xff\xfeh\0i\0", true), "hi");
        assert_eq!(utf16(b"\xfe\xff\0h\0i", false), "hi");
        assert_eq!(utf16(b"\0h\0i\0", true), "hi");
        assert_eq!(utf16(b"\x00\xd8", false), "\u{fffd}");
        assert_eq!(trim_end("abc \0\0"), "abc");
    }

    #[test]
    fn parses_numbers() {
        assert_eq!(leading_number(" 3/12"), Some(3));
        assert_eq!(leading_number("07"), Some(7));
        assert_eq!(leading_number("x"), None);
        assert_eq!(leading_number("99999999999"), None);
    }

    #[test]
    fn resolves_genres() {
        let resolve_id3_genre = |value| {
            let mut names = Vec::new();
            visit_id3_genres(value, |name| {
                names.push(name);
                Ok::<_, std::convert::Infallible>(())
            })
            .unwrap();
            names
        };
        assert_eq!(genre_name(0), Some("Blues"));
        assert_eq!(genre_name(191), Some("Psybient"));
        assert_eq!(genre_name(192), None);
        assert_eq!(resolve_id3_genre("(17)"), ["Rock"]);
        assert_eq!(resolve_id3_genre("17"), ["Rock"]);
        assert_eq!(resolve_id3_genre("(17)(13)"), ["Rock", "Pop"]);
        assert_eq!(resolve_id3_genre("(4)Eurodisco"), ["Eurodisco"]);
        assert_eq!(resolve_id3_genre("(RX)"), ["Remix"]);
        assert_eq!(resolve_id3_genre("CR"), ["Cover"]);
        assert_eq!(resolve_id3_genre("((Name)"), ["(Name)"]);
        assert_eq!(resolve_id3_genre("Shoegaze"), ["Shoegaze"]);
        assert_eq!(resolve_id3_genre("200"), ["200"]);
        assert!(resolve_id3_genre("").is_empty());
    }
}
