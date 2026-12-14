use super::*;
use crate::tags::{PictureType, TagKey};

const OPTIONS: ParseOptions = ParseOptions {
    pictures: PictureMode::Data,
    max_tag_bytes: 1 << 20,
};

fn synchsafe_bytes(n: usize) -> [u8; 4] {
    [3, 2, 1, 0].map(|i| ((n >> (7 * i)) & 0x7f) as u8)
}

/// Makes an ID3v2 frame of version `major`.
pub(crate) fn frame(major: u8, id: &str, data: &[u8]) -> Vec<u8> {
    let mut out = id.as_bytes().to_vec();
    match major {
        2 => out.extend(&(data.len() as u32).to_be_bytes()[1..]),
        3 => out.extend((data.len() as u32).to_be_bytes()),
        _ => out.extend(synchsafe_bytes(data.len())),
    }
    if major != 2 {
        out.extend([0, 0]);
    }
    out.extend(data);
    out
}

/// Makes a text frame with UTF-8 or ISO-8859-1 text.
pub(crate) fn text_frame(major: u8, id: &str, text: &str) -> Vec<u8> {
    let encoding = if major == 4 { 3 } else { 0 };
    let mut data = vec![encoding];
    data.extend(text.as_bytes());
    frame(major, id, &data)
}

/// Makes a tag of version `major` with `frames` and `padding` bytes of
/// padding.
pub(crate) fn tag(major: u8, frames: &[Vec<u8>], padding: usize) -> Vec<u8> {
    let body: Vec<u8> = frames.concat();
    let mut out = vec![b'I', b'D', b'3', major, 0, 0];
    out.extend(synchsafe_bytes(body.len() + padding));
    out.extend(body);
    out.resize(out.len() + padding, 0);
    out
}

#[test]
fn reads_tag_len() {
    assert_eq!(tag_len(b"ID3\x04\0\0\0\0\x01\x00"), Some(138));
    assert_eq!(tag_len(b"ID3\x04\0\x10\0\0\0\x00"), Some(20));
    assert_eq!(tag_len(b"ID3\x04\0\0\0\0\x80\0"), None);
    assert_eq!(tag_len(b"ID3"), None);
}

#[test]
fn removes_only_the_zero_immediately_after_each_ff() {
    let mut data = vec![b'x'; 31];
    data.extend(b"\xff\0\0\xff\xff\0\xff\0\xff");
    data.extend([b'x'; 64]);
    data.extend(b"\xff\0");
    for start in [0, 1, 30, 31, 32] {
        for end in start..=data.len() {
            let input = &data[start..end];
            let expected: Vec<_> = input
                .iter()
                .enumerate()
                .filter_map(|(i, &b)| (b != 0 || i == 0 || input[i - 1] != 0xff).then_some(b))
                .collect();
            assert_eq!(resync(input), expected, "{start}..{end}");
        }
    }
}

#[test]
fn bounds_genre_normalization_across_frames() {
    // Each reference expands to a genre name, so the normalized genres use
    // more storage than the decoded values.
    let refs = "(17)(13)".repeat(4);
    let data = tag(
        4,
        &[
            text_frame(4, "TCON", &refs),
            text_frame(4, "TCON", "(4)Eurodisco"),
        ],
        0,
    );
    let genres = ["Rock", "Pop"].repeat(4).into_iter().chain(["Eurodisco"]);
    let genres: Vec<_> = genres.collect();
    let size = (genres.len() * size_of::<String>()
        + genres.iter().map(|genre| genre.len()).sum::<usize>()) as u64;
    let options = ParseOptions {
        max_tag_bytes: size,
        ..OPTIONS
    };
    let block = parse(&data, options).unwrap().unwrap();
    assert_eq!(block.tags[&TagKey::Genre], genres);
    assert_eq!(
        block.block.entries[0].values,
        [refs.as_str(), "(4)Eurodisco"]
    );
    let options = ParseOptions {
        max_tag_bytes: size - 1,
        ..options
    };
    assert_eq!(parse(&data, options).unwrap_err(), TooLarge(size));
}

#[test]
fn bounds_decoded_tcon_values() {
    let data = tag(4, &[text_frame(4, "TCON", "Shoegaze")], 0);
    // The decoded value and its native entry each own the text.
    let size = (2 * (size_of::<String>() + "Shoegaze".len())) as u64;
    let options = ParseOptions {
        max_tag_bytes: size,
        ..OPTIONS
    };
    let block = parse(&data, options).unwrap().unwrap();
    assert_eq!(block.tags[&TagKey::Genre], ["Shoegaze"]);
    assert_eq!(block.block.entries[0].values, ["Shoegaze"]);
    let options = ParseOptions {
        max_tag_bytes: size - 1,
        ..options
    };
    assert_eq!(parse(&data, options).unwrap_err(), TooLarge(size));
}

#[test]
fn parses_v24() {
    let mut apic = vec![3];
    apic.extend(b"image/png\0\x03cover\0PNGDATA");
    let mut comm = vec![3];
    comm.extend(b"eng\0nice");
    let mut itunes = vec![3];
    itunes.extend(b"engiTunNORM\0 0000");
    let mut txxx = vec![3];
    txxx.extend(b"REPLAYGAIN_TRACK_GAIN\0-6.5 dB");
    let data = tag(
        4,
        &[
            text_frame(4, "TIT2", "Title"),
            text_frame(4, "TPE1", "A\0B"),
            text_frame(4, "TRCK", "3/12"),
            text_frame(4, "TCON", "17"),
            text_frame(4, "TDRC", "2024-05-01"),
            frame(4, "COMM", &comm),
            frame(4, "COMM", &itunes),
            frame(4, "TXXX", &txxx),
            frame(4, "APIC", &apic),
        ],
        100,
    );
    let parsed = parse(&data, OPTIONS).unwrap().unwrap();
    let tags = &parsed.tags;
    assert_eq!(parsed.block.version.as_deref(), Some("2.4"));
    assert_eq!(tags[&TagKey::Title], ["Title"]);
    assert_eq!(tags[&TagKey::Artist], ["A", "B"]);
    assert_eq!(tags[&TagKey::TrackNumber], ["3"]);
    assert_eq!(tags[&TagKey::TrackTotal], ["12"]);
    assert_eq!(tags[&TagKey::Genre], ["Rock"]);
    assert_eq!(tags[&TagKey::Date], ["2024-05-01"]);
    assert_eq!(tags[&TagKey::Comment], ["nice"]);
    let keys: Vec<&str> = parsed
        .block
        .entries
        .iter()
        .map(|e| e.key.as_str())
        .collect();
    assert_eq!(
        keys,
        [
            "TIT2",
            "TPE1",
            "TRCK",
            "TCON",
            "TDRC",
            "COMM",
            "COMM:iTunNORM",
            "TXXX:REPLAYGAIN_TRACK_GAIN"
        ]
    );
    assert_eq!(parsed.block.entries[3].values, ["17"]);
    let picture = &parsed.pictures[0];
    assert_eq!(picture.picture_type, PictureType::FrontCover);
    assert_eq!(picture.mime_type, "image/png");
    assert_eq!(picture.description, "cover");
    assert_eq!(picture.data.as_deref(), Some(&b"PNGDATA"[..]));
}

#[test]
fn parses_v23_with_utf16_and_unsync() {
    // UTF-16 with a byte order mark.
    let mut title = vec![1, 0xff, 0xfe];
    title.extend("Tï".encode_utf16().flat_map(u16::to_le_bytes));
    let mut body = [
        frame(3, "TIT2", &title),
        text_frame(3, "TYER", "1999"),
        text_frame(3, "TDAT", "3112"),
        text_frame(3, "TCON", "(13)"),
        text_frame(3, "TENC", "Someone"),
        frame(3, "TALB", &[0, 0xff]),
    ]
    .concat();
    // Insert a zero byte after each 0xFF byte, and set the flag.
    let mut unsync = Vec::new();
    for &b in &body {
        unsync.push(b);
        if b == 0xff {
            unsync.push(0);
        }
    }
    body = unsync;
    let mut data = tag(3, &[body], 0);
    data[5] = 0x80;
    let parsed = parse(&data, OPTIONS).unwrap().unwrap();
    let tags = &parsed.tags;
    assert_eq!(tags[&TagKey::Title], ["Tï"]);
    assert_eq!(tags[&TagKey::Date], ["1999-12-31"]);
    assert_eq!(tags[&TagKey::Genre], ["Pop"]);
    assert_eq!(tags[&TagKey::Encoder], ["Someone"]);
    assert_eq!(tags[&TagKey::Album], ["ÿ"]);
}

#[test]
fn parses_v22() {
    let mut pic = vec![0];
    pic.extend(b"JPG\x03\0\xff\xd8\xff\xe0");
    let data = tag(2, &[text_frame(2, "TT2", "Old"), frame(2, "PIC", &pic)], 0);
    let parsed = parse(&data, OPTIONS).unwrap().unwrap();
    assert_eq!(parsed.tags[&TagKey::Title], ["Old"]);
    assert_eq!(parsed.block.entries[0].key, "TT2");
    assert_eq!(parsed.pictures[0].mime_type, "image/jpeg");
    assert_eq!(parsed.pictures[0].size, 4);
}

#[test]
fn reads_plain_frame_sizes_in_v24() {
    // A 200-byte title with a plain 32-bit size, as some writers make.
    let title = "x".repeat(199);
    let mut first = text_frame(4, "TIT2", &title);
    first[4..8].copy_from_slice(&200u32.to_be_bytes());
    let data = tag(4, &[first, text_frame(4, "TALB", "Album")], 0);
    let parsed = parse(&data, OPTIONS).unwrap().unwrap();
    assert_eq!(parsed.tags[&TagKey::Title], [title]);
    assert_eq!(parsed.tags[&TagKey::Album], ["Album"]);
}

#[test]
fn reads_compressed_frames() {
    let text = b"\0Compressed title";
    let mut compressed = Vec::new();
    {
        use std::io::Write;
        let mut encoder =
            flate2::write::ZlibEncoder::new(&mut compressed, flate2::Compression::fast());
        encoder.write_all(text).unwrap();
        encoder.finish().unwrap();
    }
    // ID3v2.4: compression and a data length indicator.
    let mut data = synchsafe_bytes(text.len()).to_vec();
    data.extend(&compressed);
    let mut f = frame(4, "TIT2", &data);
    f[9] = 0x08 | 0x01;
    let data = tag(4, &[f.clone()], 0);
    let parsed = parse(&data, OPTIONS).unwrap().unwrap();
    assert_eq!(parsed.tags[&TagKey::Title], ["Compressed title"]);

    // The decompressed data is larger than the limit.
    let small = ParseOptions {
        max_tag_bytes: 10,
        ..OPTIONS
    };
    assert_eq!(parse(&data, small).unwrap_err(), TooLarge(11));
    // Use a non-text frame to isolate the decompression budget.
    f[..4].copy_from_slice(b"PRIV");
    let data = tag(4, &[f.clone()], 0);
    let exact = ParseOptions {
        max_tag_bytes: text.len() as u64,
        ..OPTIONS
    };
    assert!(parse(&data, exact).is_ok());

    // The frames of a tag share the limit.
    // The error has the size of all the frames, so that the caller can
    // compare it with the limit.
    let data = tag(4, &[f.clone(), f], 0);
    assert_eq!(
        parse(&data, exact).unwrap_err(),
        TooLarge(text.len() as u64 + 1)
    );
    let both = ParseOptions {
        max_tag_bytes: text.len() as u64 * 2,
        ..OPTIONS
    };
    assert!(parse(&data, both).is_ok());
}

#[test]
fn skips_pictures_when_asked() {
    let mut apic = vec![0];
    apic.extend(b"image/jpeg\0\x03\0DATA");
    let data = tag(3, &[frame(3, "APIC", &apic)], 0);
    let info = ParseOptions {
        pictures: PictureMode::Info,
        ..OPTIONS
    };
    assert_eq!(parse(&data, info).unwrap().unwrap().pictures[0].data, None);
    let none = ParseOptions {
        pictures: PictureMode::None,
        ..OPTIONS
    };
    assert!(parse(&data, none).unwrap().unwrap().pictures.is_empty());
}

#[test]
fn skips_empty_list_values() {
    let mut body = vec![3];
    body.extend(b"A\0\0\0B\0");
    body.extend([0; 1000]);
    let parsed = parse(&tag(4, &[frame(4, "TPE1", &body)], 0), OPTIONS)
        .unwrap()
        .unwrap();
    assert_eq!(parsed.tags[&TagKey::Artist], ["A", "B"]);
    assert_eq!(parsed.block.entries[0].values, ["A", "B"]);
}

#[test]
fn survives_large_extended_header_sizes() {
    let mut data = b"ID3\x03\x00\x40\0\0\0\x0a".to_vec();
    data.extend([0xff, 0xff, 0xff, 0xf0, 0, 0, 0, 0, 0, 0]);
    let parsed = parse(&data, OPTIONS).unwrap().unwrap();
    assert!(parsed.block.entries.is_empty());
}

#[test]
fn survives_truncation() {
    let data = tag(
        4,
        &[
            text_frame(4, "TIT2", "Title"),
            text_frame(4, "TALB", "Album"),
        ],
        0,
    );
    for len in 0..data.len() {
        let _ = parse(&data[..len], OPTIONS);
    }
}
