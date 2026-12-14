use super::*;
use crate::id3v2::tests as id3;
use crate::tags::TagKey;
use crate::{AudioFormat, PictureMode, ReadInfoOptions, read_info};

/// MPEG-1 Layer III, 128 kbit/s, 44.1 kHz, joint stereo: 417 bytes per
/// frame without padding.
pub(crate) const HEADER: [u8; 4] = [0xff, 0xfb, 0x90, 0x44];

fn frames(count: usize) -> Vec<u8> {
    let mut frame = HEADER.to_vec();
    frame.resize(417, 0);
    frame.repeat(count)
}

/// An Info frame with a frame count, a byte count, and a LAME tag.
fn info_frame(tag: &[u8; 4], frames: u32, bytes: u32) -> Vec<u8> {
    let mut frame = HEADER.to_vec();
    frame.resize(36, 0);
    frame.extend(tag);
    frame.extend(3u32.to_be_bytes());
    frame.extend(frames.to_be_bytes());
    frame.extend(bytes.to_be_bytes());
    frame.extend(b"LAME3.100");
    frame.extend([0; 12]);
    // Delay 576, padding 1000.
    frame.extend([0x24, 0x03, 0xe8]);
    frame.resize(417, 0);
    frame
}

#[test]
fn parses_headers() {
    let header = FrameHeader::parse(&HEADER).unwrap();
    assert_eq!(header.frame_len, 417);
    assert_eq!(header.bitrate, 128_000);
    assert_eq!(header.sample_rate, 44100);
    assert_eq!(header.samples, 1152);
    // MPEG-2 Layer III, 64 kbit/s, 22.05 kHz, mono, padding.
    let header = FrameHeader::parse(&[0xff, 0xf3, 0x82, 0xc4]).unwrap();
    assert_eq!(header.version, MpegVersion::V2);
    assert_eq!(header.sample_rate, 22050);
    assert_eq!(header.samples, 576);
    assert_eq!(header.frame_len, 72 * 64_000 / 22050 + 1);
    // Layer I.
    let header = FrameHeader::parse(&[0xff, 0xff, 0x10, 0x00]).unwrap();
    assert_eq!(header.frame_len, 12 * 32_000 / 44100 * 4);
    // Free bitrate, bad bitrate, reserved sample rate, reserved version.
    for bytes in [
        [0xff, 0xfb, 0x00, 0],
        [0xff, 0xfb, 0xf0, 0],
        [0xff, 0xfb, 0x9c, 0],
        [0xff, 0xeb, 0x90, 0],
    ] {
        assert_eq!(FrameHeader::parse(&bytes), None);
    }
}

#[test]
fn reads_consecutive_id3v2_tags() {
    let mut data = id3::tag(4, &[id3::text_frame(4, "TIT2", "Song")], 0);
    data.extend(id3::tag(3, &[id3::text_frame(3, "TPE1", "Artist")], 10));
    data.extend(frames(100));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.format, AudioFormat::Mp3);
    assert_eq!(info.tag_blocks.len(), 2);
    assert_eq!(info.tags[&TagKey::Title], ["Song"]);
    assert_eq!(info.tags[&TagKey::Artist], ["Artist"]);
    assert_eq!(info.duration, Some(2.60625));
}

#[test]
fn limits_decoded_text_values_before_merging_tags() {
    let mut data = id3::tag(4, &[id3::text_frame(4, "TPE1", "A\0B\0C\0D\0E\0F")], 0);
    let max_tag_bytes = data.len() as u64;
    data.extend(frames(2));
    let options = ReadInfoOptions {
        max_tag_bytes,
        ..ReadInfoOptions::default()
    };
    assert!(matches!(
        read_info(&data, &options),
        Err(crate::AudioError::Limit { .. })
    ));

    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    let expected = ["A", "B", "C", "D", "E", "F"];
    assert_eq!(info.tags[&TagKey::Artist], expected);
    assert_eq!(info.tag_blocks[0].entries[0].key, "TPE1");
    assert_eq!(info.tag_blocks[0].entries[0].values, expected);
}

/// Makes an ID3v2.4 frame with UTF-8 text: the encoding byte, then `body`.
fn utf8_frame(id: &str, body: &[u8]) -> Vec<u8> {
    let mut data = vec![3];
    data.extend(body);
    id3::frame(4, id, &data)
}

#[test]
fn limits_comment_lyrics_and_url_frames() {
    let text = "la ".repeat(100);
    let lyrics = [b"eng\0".as_slice(), text.as_bytes()].concat();
    let comment = [b"eng\0".as_slice(), "c".repeat(300).as_bytes()].concat();
    let extended = [b"desc\0".as_slice(), b"http://example.com/a"].concat();
    let cases = [
        ("USLT", utf8_frame("USLT", &lyrics)),
        ("COMM", utf8_frame("COMM", &comment)),
        ("WXXX", utf8_frame("WXXX", &extended)),
        ("WOAR", id3::frame(4, "WOAR", b"http://example.com/artist")),
    ];
    for (id, frame) in cases {
        let mut data = id3::tag(4, &[frame], 0);
        // The tag fits, but the retained text does not.
        let max_tag_bytes = data.len() as u64 + 20;
        data.extend(frames(2));
        let small = ReadInfoOptions {
            max_tag_bytes,
            ..ReadInfoOptions::default()
        };
        assert!(
            matches!(
                read_info(&data, &small),
                Err(crate::AudioError::Limit { .. })
            ),
            "{id}"
        );
        assert!(
            read_info(&data, &ReadInfoOptions::default()).is_ok(),
            "{id}"
        );
    }
}

#[test]
fn keeps_comment_lyrics_and_url_values_within_the_limit() {
    let text = "la ".repeat(100);
    let lyrics = [b"eng\0".as_slice(), text.as_bytes()].concat();
    let extended = [b"desc\0".as_slice(), b"http://example.com/a"].concat();
    let mut data = id3::tag(
        4,
        &[
            utf8_frame("USLT", &lyrics),
            utf8_frame("COMM", b"engnote\0a comment"),
            utf8_frame("WXXX", &extended),
            id3::frame(4, "WOAR", b"http://example.com/artist"),
        ],
        0,
    );
    data.extend(frames(2));
    let options = ReadInfoOptions {
        max_tag_bytes: 4096,
        ..ReadInfoOptions::default()
    };
    let info = read_info(&data, &options).unwrap();
    let trimmed = text.trim_end();
    assert_eq!(info.tags[&TagKey::Lyrics], [trimmed]);
    assert_eq!(info.tags[&TagKey::Comment], ["a comment"]);
    let entries: Vec<_> = info.tag_blocks[0]
        .entries
        .iter()
        .map(|entry| (entry.key.as_str(), entry.values.clone()))
        .collect();
    assert_eq!(
        entries,
        [
            ("USLT", vec![trimmed.to_owned()]),
            ("COMM:note", vec!["a comment".to_owned()]),
            ("WXXX:desc", vec!["http://example.com/a".to_owned()]),
            ("WOAR", vec!["http://example.com/artist".to_owned()]),
        ]
    );
}

#[test]
fn limits_the_values_of_ape_text_items() {
    let mut data = frames(100);
    data.extend(crate::ape::tests::tag(&[("Artist", b"A\0B\0C\0D\0E\0F")]));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    let expected = ["A", "B", "C", "D", "E", "F"];
    assert_eq!(info.tags[&TagKey::Artist], expected);
    assert_eq!(info.tag_blocks[0].entries[0].key, "Artist");
    assert_eq!(info.tag_blocks[0].entries[0].values, expected);
    // The tag fits, but its values with their copies do not.
    let options = ReadInfoOptions {
        max_tag_bytes: 100,
        ..ReadInfoOptions::default()
    };
    assert!(matches!(
        read_info(&data, &options),
        Err(crate::AudioError::Limit { .. })
    ));
}

#[test]
fn keeps_ape_cover_art_under_a_small_limit() {
    let mut data = frames(100);
    data.extend(crate::ape::tests::tag(&[(
        "Cover Art (Front)",
        b"cover.jpg\0\xff\xd8\xff\xe0",
    )]));
    let options = ReadInfoOptions {
        max_tag_bytes: 100,
        ..ReadInfoOptions::default()
    };
    let info = read_info(&data, &options).unwrap();
    assert_eq!(
        info.pictures[0].picture_type,
        crate::PictureType::FrontCover
    );
    assert_eq!(info.pictures[0].mime_type, "image/jpeg");
    assert_eq!(info.pictures[0].description, "cover.jpg");
}

#[test]
fn limits_decoded_text_across_leading_id3v2_tags() {
    let tag = |text| id3::tag(4, &[id3::text_frame(4, "TPE1", text)], 0);
    // Four values with three copies each, in each tag.
    let size = (4 * 3 * (1 + size_of::<String>())) as u64;
    let mut one = tag("A\0B\0C\0D");
    one.extend(frames(2));
    let mut two = tag("A\0B\0C\0D");
    two.extend(tag("E\0F\0G\0H"));
    two.extend(frames(2));
    let options = |max_tag_bytes| ReadInfoOptions {
        max_tag_bytes,
        ..ReadInfoOptions::default()
    };
    assert!(read_info(&one, &options(size)).is_ok());
    assert!(matches!(
        read_info(&one, &options(size - 1)),
        Err(crate::AudioError::Limit { .. })
    ));
    // The limit covers all the leading tags of the file.
    assert!(matches!(
        read_info(&two, &options(size)),
        Err(crate::AudioError::Limit { .. })
    ));
    let info = read_info(&two, &options(2 * size)).unwrap();
    assert_eq!(info.tag_blocks.len(), 2);
    assert_eq!(info.tag_blocks[0].entries[0].values, ["A", "B", "C", "D"]);
    assert_eq!(info.tag_blocks[1].entries[0].values, ["E", "F", "G", "H"]);
    assert_eq!(info.tags[&TagKey::Artist], ["A", "B", "C", "D"]);
}

#[test]
fn limits_picture_data_across_leading_id3v2_tags() {
    let mut apic = vec![0];
    apic.extend(b"image/png\0\x03\0");
    apic.extend([0x89; 100]);
    let tag = || id3::tag(4, &[id3::frame(4, "APIC", &apic)], 0);
    let size = tag().len() as u64;
    let mut one = tag();
    one.extend(frames(2));
    let mut two = tag();
    two.extend(tag());
    two.extend(frames(2));
    let options = |max_tag_bytes| ReadInfoOptions {
        max_tag_bytes,
        pictures: PictureMode::Data,
        ..ReadInfoOptions::default()
    };
    let info = read_info(&one, &options(size)).unwrap();
    assert_eq!(info.pictures[0].data.as_deref(), Some(&[0x89; 100][..]));
    assert!(matches!(
        read_info(&two, &options(size)),
        Err(crate::AudioError::Limit { .. })
    ));
    let info = read_info(&two, &options(2 * size)).unwrap();
    assert_eq!(info.pictures.len(), 2);
}

#[test]
fn does_not_charge_unselected_pictures_across_leading_id3v2_tags() {
    let picture = |fill: u8| {
        let mut apic = vec![0];
        apic.extend(b"image/png\0\x03\0");
        apic.extend([fill; 100]);
        id3::tag(4, &[id3::frame(4, "APIC", &apic)], 0)
    };
    let one = picture(0x11);
    let size = one.len() as u64;
    let mut data = one;
    data.extend(picture(0x22));
    data.extend(frames(2));
    let options = |picture_index| ReadInfoOptions {
        max_tag_bytes: size,
        picture_index: Some(picture_index),
        ..ReadInfoOptions::default()
    };
    // Each tag fits the limit, and only the selected picture keeps data.
    let info = read_info(&data, &options(1)).unwrap();
    assert_eq!(info.pictures.len(), 2);
    assert_eq!(info.pictures[0].data, None);
    assert_eq!(info.pictures[1].data.as_deref(), Some(&[0x22; 100][..]));
    let info = read_info(&data, &options(0)).unwrap();
    assert_eq!(info.pictures[0].data.as_deref(), Some(&[0x11; 100][..]));
    assert_eq!(info.pictures[1].data, None);
    let info = read_info(&data, &options(2)).unwrap();
    assert!(info.pictures.iter().all(|picture| picture.data.is_none()));
}

#[test]
fn limits_decoded_tcon_values() {
    let mut data = id3::tag(4, &[id3::text_frame(4, "TCON", "Shoegaze")], 0);
    assert_eq!(data.len(), 29);
    data.extend(frames(2));
    // The encoded tag and the normalized genre fit, but the decoded value
    // and its native entry do not.
    let options = ReadInfoOptions {
        max_tag_bytes: 40,
        ..ReadInfoOptions::default()
    };
    assert!(matches!(
        read_info(&data, &options),
        Err(crate::AudioError::Limit { .. })
    ));

    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.tags[&TagKey::Genre], ["Shoegaze"]);
    assert_eq!(info.tag_blocks[0].entries[0].key, "TCON");
    assert_eq!(info.tag_blocks[0].entries[0].values, ["Shoegaze"]);
}

#[test]
fn reads_data_between_the_tag_and_the_first_frame() {
    let mut data = id3::tag(4, &[id3::text_frame(4, "TIT2", "Song")], 0);
    let tag_len = data.len();
    // The first frame starts at the last byte of the second probe.
    let frame_start = tag_len + SYNC_SEARCH_LENS[1] as usize - 1;
    data.resize(frame_start, 0);
    data.extend(frames(100));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.format, AudioFormat::Mp3);
    assert_eq!(info.duration, Some(2.60625));
    assert_eq!(info.tags[&TagKey::Title], ["Song"]);
    // Without a frame, the format is unknown, even when the tag is
    // larger than the limit.
    data.truncate(frame_start);
    let options = ReadInfoOptions {
        max_tag_bytes: 1,
        ..ReadInfoOptions::default()
    };
    for options in [ReadInfoOptions::default(), options] {
        let err = read_info(&data, &options).unwrap_err();
        assert_eq!(err.code(), "ERR_UNSUPPORTED_FORMAT");
    }
    // A lone frame header at the end, which random data can have, is
    // not enough for a guess.
    let mut lone = data.clone();
    lone.extend(HEADER);
    let err = read_info(&lone, &ReadInfoOptions::default()).unwrap_err();
    assert_eq!(err.code(), "ERR_UNSUPPORTED_FORMAT");
    // The format is a guess, so the formats option without mp3 makes
    // the format unknown.
    let options = ReadInfoOptions {
        formats: Some(vec![AudioFormat::Flac]),
        ..ReadInfoOptions::default()
    };
    let err = read_info(&data, &options).unwrap_err();
    assert_eq!(err, crate::AudioError::UnsupportedFormat { format: None });
}

#[test]
fn skips_picture_data() {
    // A cover of 200,000 bytes between two text frames.
    let mut image = b"\x89PNG\r\n\x1a\n".to_vec();
    image.resize(200_000, 7);
    for major in [2, 3, 4] {
        // ID3v2.2 has 3-character frame IDs, and an image format in
        // place of the MIME type.
        let (ids, mut apic) = if major == 2 {
            (["TT2", "PIC", "TP1"], b"\0PNG\x03cover\0".to_vec())
        } else {
            (
                ["TIT2", "APIC", "TPE1"],
                b"\x03image/png\0\x03cover\0".to_vec(),
            )
        };
        // Leave enough room for the text budget when testing the
        // exact limit on the encoded picture fields.
        apic.pop();
        apic.extend([b' '; 256]);
        apic.push(0);
        apic.extend(&image);
        let mut data = id3::tag(
            major,
            &[
                id3::text_frame(major, ids[0], "Song"),
                id3::frame(major, ids[1], &apic),
                id3::text_frame(major, ids[2], "Artist"),
            ],
            100,
        );
        data.extend(frames(100));
        let read = |pictures: PictureMode, max_tag_bytes: u64| {
            let options = ReadInfoOptions {
                pictures,
                max_tag_bytes,
                ..ReadInfoOptions::default()
            };
            let mut source = anyfiles::source::CountingSource::new(data.as_slice());
            let info = crate::read_info_source(&mut source, &options).unwrap();
            (info, source.bytes_read())
        };
        let (full, _) = read(PictureMode::Data, 1 << 20);
        let full = full.unwrap();
        assert_eq!(full.pictures[0].data.as_deref(), Some(&image[..]));
        let mut selected = ReadInfoOptions {
            picture_index: Some(0),
            ..Default::default()
        };
        assert_eq!(read_info(&data, &selected).unwrap().pictures, full.pictures);
        selected.picture_index = Some(1);
        let mut source = anyfiles::source::CountingSource::new(data.as_slice());
        let info = crate::read_info_source(&mut source, &selected)
            .unwrap()
            .unwrap();
        assert!(info.pictures[0].data.is_none());
        assert!(source.bytes_read() < 100_000);
        for mode in [PictureMode::None, PictureMode::Info] {
            let (info, bytes_read) = read(mode, 1 << 20);
            let info = info.unwrap();
            assert!(bytes_read < 100_000, "{bytes_read}");
            assert_eq!(info.tags, full.tags);
            let block = &info.tag_blocks[0];
            assert_eq!(block.entries, full.tag_blocks[0].entries);
            if mode == PictureMode::None {
                assert!(info.pictures.is_empty());
            } else {
                let picture = &info.pictures[0];
                let expected = &full.pictures[0];
                assert_eq!(picture.picture_type, expected.picture_type);
                assert_eq!(picture.mime_type, expected.mime_type);
                assert_eq!(picture.description, "cover");
                assert_eq!(picture.size, 200_000);
                assert_eq!(picture.data, None);
            }
        }
        // The limit applies to the frames that are read.
        let (info, _) = read(PictureMode::Info, 1000);
        assert_eq!(info.unwrap().tags[&TagKey::Artist], ["Artist"]);
        let (info, _) = read(PictureMode::Info, 10);
        assert_eq!(info.unwrap_err().code(), "ERR_AUDIO_LIMIT");
        // The fields of the picture also count: the text frames with
        // the tag header, and the fields before the image data.
        let text_len = id3::tag(
            major,
            &[
                id3::text_frame(major, ids[0], "Song"),
                id3::text_frame(major, ids[2], "Artist"),
            ],
            0,
        )
        .len() as u64;
        let fields_len = (apic.len() - image.len()) as u64;
        let (info, _) = read(PictureMode::Info, text_len + fields_len);
        assert!(info.is_ok());
        let (info, _) = read(PictureMode::Info, text_len + fields_len - 1);
        assert_eq!(info.unwrap_err().code(), "ERR_AUDIO_LIMIT");
        let (info, _) = read(PictureMode::Data, 1000);
        assert_eq!(info.unwrap_err().code(), "ERR_AUDIO_LIMIT");

        let info_mode = ReadInfoOptions {
            pictures: PictureMode::Info,
            ..ReadInfoOptions::default()
        };
        for len in (0..data.len()).step_by(97) {
            let _ = read_info(&data[..len], &info_mode);
        }
    }
}

#[test]
fn counts_frames_after_data_that_is_not_a_frame() {
    // Two files joined together: the ID3v2 tag of the second file is in
    // the middle of the audio.
    let mut data = frames(100);
    data.extend(id3::tag(3, &[id3::text_frame(3, "TIT2", "Two")], 8192));
    data.extend(frames(100));
    let exact = ReadInfoOptions {
        duration: DurationMode::Exact,
        ..ReadInfoOptions::default()
    };
    let info = read_info(&data, &exact).unwrap();
    assert_eq!(info.sample_frames, Some(200 * 1152));
    assert_eq!(info.duration, Some(200.0 * 1152.0 / 44100.0));
    // The bitrate counts only the frames, not the tag.
    let audio = 2 * frames(100).len();
    assert_eq!(
        info.bitrate,
        bitrate(audio as f64 * 8.0 / info.duration.unwrap())
    );

    // The header of a frame that the end of the file cuts.
    data.extend(HEADER);
    let info = read_info(&data, &exact).unwrap();
    assert_eq!(info.sample_frames, Some(200 * 1152));
}

#[test]
fn reads_free_bitrate_streams() {
    // MPEG-1 Layer III, the free bitrate, 44.1 kHz, joint stereo, with
    // 500 bytes in each frame and 501 bytes with padding.
    let mut data = Vec::new();
    for i in 0..100 {
        let padded = i % 3 == 0;
        let mut frame = vec![0xff, 0xfb, if padded { 0x02 } else { 0 }, 0x44];
        frame.resize(if padded { 501 } else { 500 }, 0);
        data.extend(frame);
    }
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.codec, Some(Codec::Mp3));
    // 500 bytes of 1152 samples at 44.1 kHz.
    assert_eq!(info.bitrate, Some(153_125));
    assert!(!info.duration_exact);
    let exact = ReadInfoOptions {
        duration: DurationMode::Exact,
        ..ReadInfoOptions::default()
    };
    let info = read_info(&data, &exact).unwrap();
    assert_eq!(info.sample_frames, Some(100 * 1152));

    // A Layer I frame with padding whose next header is 4 bytes later:
    // the frame has no data, so it is not a frame.
    let mut data = HEADER.to_vec();
    data.resize(1000, 0);
    data.extend([0xff, 0xff, 0x02, 0x00, 0xff, 0xff, 0x00, 0x00]);
    data.resize(2000, 0);
    for options in [ReadInfoOptions::default(), exact] {
        assert_eq!(
            read_info(&data, &options).unwrap_err().code(),
            "ERR_AUDIO_DECODE"
        );
    }
}

#[test]
fn reads_appended_id3v2_tags() {
    // An ID3v2.4 tag with a footer after the audio, then an ID3v1 tag.
    let mut tag = id3::tag(4, &[id3::text_frame(4, "TIT2", "End")], 0);
    tag[5] |= 0x10;
    let mut footer = tag[..10].to_vec();
    footer[..3].copy_from_slice(b"3DI");
    tag.extend(footer);
    for id3v1 in [false, true] {
        let mut data = frames(100);
        data.extend(&tag);
        if id3v1 {
            data.extend(crate::id3v1::tests::tag("Old", 1, 0));
        }
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.tags[&TagKey::Title], ["End"]);
        assert_eq!(info.tag_blocks[0].kind, crate::TagBlockKind::Id3v2);
        assert_eq!(info.tag_blocks.len(), 1 + usize::from(id3v1));
        // The audio does not include the tag.
        let expected = 41_700.0 * 8.0 / 128_000.0;
        assert!((info.duration.unwrap() - expected).abs() < 1e-9);
    }
}

#[test]
fn selects_pictures_in_file_order_for_a_guessed_stream_with_an_appended_tag() {
    let picture = |fill: u8| {
        let mut apic = vec![0];
        apic.extend(b"image/png\0\x03\0");
        apic.extend([fill; 100]);
        id3::frame(4, "APIC", &apic)
    };
    let mut data = id3::tag(4, &[picture(0x11)], 0);
    let frame_start = data.len() + SYNC_SEARCH_LENS[1] as usize - 1;
    data.resize(frame_start, 0);
    data.extend(frames(100));
    let mut appended = id3::tag(4, &[picture(0x22)], 0);
    appended[5] |= 0x10;
    let mut footer = appended[..10].to_vec();
    footer[..3].copy_from_slice(b"3DI");
    appended.extend(footer);
    data.extend(appended);
    let options = |picture_index| ReadInfoOptions {
        picture_index: Some(picture_index),
        ..ReadInfoOptions::default()
    };
    let info = read_info(&data, &options(1)).unwrap();
    assert_eq!(info.pictures.len(), 2);
    assert_eq!(info.pictures[0].data, None);
    assert_eq!(info.pictures[1].data.as_deref(), Some(&[0x22; 100][..]));
    let info = read_info(&data, &options(0)).unwrap();
    assert_eq!(info.pictures[0].data.as_deref(), Some(&[0x11; 100][..]));
    assert_eq!(info.pictures[1].data, None);
}

#[test]
fn selects_a_picture_of_an_appended_tag_that_follows_an_ape_picture() {
    // [audio][APE with a cover][ID3v2.4 with a footer and a picture]: the APE tag is
    // parsed after the ID3v2 tag, but its picture comes first in the file.
    let mut apic = vec![0];
    apic.extend(b"image/png\0\x03\0");
    apic.extend([0x22; 100]);
    let mut appended = id3::tag(4, &[id3::frame(4, "APIC", &apic)], 0);
    appended[5] |= 0x10;
    let mut footer = appended[..10].to_vec();
    footer[..3].copy_from_slice(b"3DI");
    appended.extend(footer);
    let mut data = frames(100);
    data.extend(crate::ape::tests::tag(&[(
        "Cover Art (Front)",
        b"cover.jpg\0\xff\xd8\xff\xe0",
    )]));
    data.extend(appended);
    let options = |picture_index| ReadInfoOptions {
        picture_index: Some(picture_index),
        ..ReadInfoOptions::default()
    };
    let info = read_info(&data, &options(1)).unwrap();
    assert_eq!(info.pictures.len(), 2);
    assert_eq!(info.pictures[0].data, None);
    assert_eq!(info.pictures[1].data.as_deref(), Some(&[0x22; 100][..]));
    let info = read_info(&data, &options(0)).unwrap();
    assert_eq!(
        info.pictures[0].data.as_deref(),
        Some(&b"\xff\xd8\xff\xe0"[..])
    );
    assert_eq!(info.pictures[1].data, None);
}

#[test]
fn estimates_cbr_duration() {
    let mut data = id3::tag(4, &[id3::text_frame(4, "TIT2", "Song")], 50);
    data.extend(frames(100));
    data.extend(crate::id3v1::tests::tag("Old", 1, 0));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.format, AudioFormat::Mp3);
    assert_eq!(info.codec, Some(Codec::Mp3));
    assert_eq!(info.sample_rate, Some(44100));
    assert_eq!(info.channels, Some(2));
    assert_eq!(info.bitrate, Some(128_000));
    assert!(!info.duration_exact);
    assert_eq!(info.sample_frames, None);
    let expected = 41_700.0 * 8.0 / 128_000.0;
    assert!((info.duration.unwrap() - expected).abs() < 1e-9);
    assert_eq!(info.tags[&TagKey::Title], ["Song"]);
    assert_eq!(info.tags[&TagKey::TrackNumber], ["1"]);
    assert_eq!(info.tag_blocks.len(), 2);

    // The ID3v1 tag has 128 bytes. Without tags, the limit is not used.
    let mut data = frames(100);
    data.extend(crate::id3v1::tests::tag("Old", 1, 0));
    let small = ReadInfoOptions {
        max_tag_bytes: 100,
        ..ReadInfoOptions::default()
    };
    assert_eq!(
        read_info(&data, &small).unwrap_err().code(),
        "ERR_AUDIO_LIMIT"
    );
    let no_tags = ReadInfoOptions {
        tags: false,
        ..small
    };
    assert!(read_info(&data, &no_tags).is_ok());

    let exact = ReadInfoOptions {
        duration: DurationMode::Exact,
        ..ReadInfoOptions::default()
    };
    let info = read_info(&data, &exact).unwrap();
    assert!(info.duration_exact);
    assert_eq!(info.sample_frames, Some(115_200));
}

#[test]
fn reads_xing_and_lame() {
    let mut data = info_frame(b"Xing", 100, 101 * 417);
    data.extend(frames(100));
    data.extend(crate::ape::tests::tag(&[("Album", b"Ape album")]));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert!(info.duration_exact);
    assert_eq!(info.sample_frames, Some(115_200 - 576 - 1000));
    assert_eq!(info.tags[&TagKey::Album], ["Ape album"]);
    let Some(FormatDetails::Mp3(details)) = &info.details else {
        panic!("{:?}", info.details);
    };
    assert_eq!(details.vbr_header, Some(VbrHeader::Xing));
    assert_eq!(details.encoder.as_deref(), Some("LAME3.100"));
    assert_eq!(details.layer, 3);
    let duration = 113_624.0 / 44100.0;
    assert_eq!(info.bitrate, bitrate(41_700.0 * 8.0 / duration));
}

#[test]
fn reads_vbri() {
    let mut frame = HEADER.to_vec();
    frame.resize(36, 0);
    frame.extend(b"VBRI\0\x01\0\0\0\0");
    frame.extend(41_700u32.to_be_bytes());
    frame.extend(100u32.to_be_bytes());
    frame.resize(417, 0);
    frame.extend(frames(100));
    let info = read_info(&frame, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.sample_frames, Some(115_200));
    assert_eq!(info.bitrate, bitrate(41_700.0 * 8.0 * 44100.0 / 115_200.0));
}

#[test]
fn skips_false_syncs() {
    let mut data = vec![0xff, 0xfb, 0x90, 0x44, 0, 0, 0xff];
    data.extend(frames(3));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.bitrate, Some(128_000));
    let error = read_info(&HEADER, &ReadInfoOptions::default());
    assert!(error.is_ok(), "a single frame at the end is valid");
    let mut data = HEADER.to_vec();
    data.resize(500, 0);
    let error = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
    assert_eq!(error.code(), "ERR_AUDIO_DECODE");
}
