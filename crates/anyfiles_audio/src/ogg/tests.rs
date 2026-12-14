use super::*;
use crate::tags::TagKey;
use crate::vorbis::tests::comment;
use crate::{AudioFormat, ReadInfoOptions, read_info};

#[test]
fn keeps_the_chain_duration_when_the_frame_total_does_not_fit() {
    let mut stream = Stream {
        sample_rate: Some(48_000),
        ..Stream::default()
    };
    let link = |granule| Link {
        start: 0,
        serial: 0,
        sample_rate: 48_000,
        pre_skip: 0,
        granule,
        audio_bytes: 0,
        in_headers: false,
    };
    set_chain_duration(&mut stream, &[link(u64::MAX - 1), link(1)]);
    assert_eq!(stream.sample_frames, Some(u64::MAX));
    set_chain_duration(&mut stream, &[link(u64::MAX), link(1)]);
    assert_eq!(stream.sample_frames, None);
    assert_eq!(stream.duration, Some(u64::MAX as f64 / 48_000.0));
    assert!(stream.duration_exact);
}

/// Makes an Ogg page with one or more packets. A packet of 255 bytes or
/// more is split into segments.
fn page(header_type: u8, granule: u64, serial: u32, packets: &[&[u8]]) -> Vec<u8> {
    let mut segments = Vec::new();
    for packet in packets {
        let mut len = packet.len();
        while len >= 255 {
            segments.push(255);
            len -= 255;
        }
        segments.push(len as u8);
    }
    laced_page(header_type, granule, serial, &segments, packets)
}

fn laced_page(
    header_type: u8,
    granule: u64,
    serial: u32,
    segments: &[u8],
    packets: &[&[u8]],
) -> Vec<u8> {
    let mut out = b"OggS\0".to_vec();
    out.push(header_type);
    out.extend(granule.to_le_bytes());
    out.extend(serial.to_le_bytes());
    out.extend([0; 8]);
    out.push(segments.len() as u8);
    out.extend_from_slice(segments);
    for packet in packets {
        out.extend(*packet);
    }
    out
}

/// Returns the offset of page `n` of `data`.
fn page_offset(data: &[u8], n: usize) -> usize {
    data.windows(4)
        .enumerate()
        .filter(|(_, w)| w == b"OggS")
        .nth(n)
        .unwrap()
        .0
}

fn opus_file() -> Vec<u8> {
    let mut head = b"OpusHead\x01\x02".to_vec();
    head.extend(312u16.to_le_bytes());
    head.extend(44100u32.to_le_bytes());
    head.extend([0, 0, 0]);
    let mut tags = b"OpusTags".to_vec();
    tags.extend(comment(&[
        "TITLE=Opus song",
        &format!("COMMENT={}", "x".repeat(300)),
    ]));
    let mut data = page(0x02, 0, 7, &[&head]);
    data.extend(page(0, 0, 7, &[&tags]));
    // A page of another stream, then the last page.
    data.extend(page(0x02, 0, 8, &[b"other"]));
    data.extend(page(0, 48_000 * 2, 7, &[&[0; 100]]));
    data.extend(page(0x04, 48_000 * 3 + 312, 7, &[&[0; 100]]));
    data
}

#[test]
fn reads_opus() {
    let data = opus_file();
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.format, AudioFormat::Opus);
    assert_eq!(info.codec, Some(Codec::Opus));
    assert_eq!(info.sample_rate, Some(48_000));
    assert_eq!(info.channels, Some(2));
    assert_eq!(info.sample_frames, Some(144_000));
    assert_eq!(info.duration, Some(3.0));
    // The bitrate does not count the two header pages.
    let audio = data.len() - page_offset(&data, 2);
    assert_eq!(info.bitrate, bitrate(audio as f64 * 8.0 / 3.0));
    let no_tags = ReadInfoOptions {
        tags: false,
        ..ReadInfoOptions::default()
    };
    assert_eq!(read_info(&data, &no_tags).unwrap().bitrate, info.bitrate);
    assert_eq!(info.tags[&TagKey::Title], ["Opus song"]);
    assert_eq!(info.tags[&TagKey::Comment][0].len(), 300);
}

#[test]
fn finds_the_last_page_before_a_long_trailer() {
    let mut data = opus_file();
    data.extend(vec![0; TAIL_LENS[0] as usize]);
    // A false capture pattern with an unsupported version, followed by
    // a truncated header. Neither can replace the final Opus page.
    data.extend(b"OggS\x01");
    data.extend([0; PAGE_HEADER_LEN - 5]);
    data.extend(b"OggS");
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.sample_frames, Some(144_000));
    assert_eq!(info.duration, Some(3.0));
}

#[test]
fn ignores_the_granule_of_an_incomplete_last_page() {
    let data = opus_file();
    let last = page_offset(&data, 4);
    let full = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(full.sample_frames, Some(144_000));
    assert!(full.duration_exact);
    // The last page has a 27-byte header, one lacing value, and 100 bytes.
    // Each prefix stops inside the last page, so its audio is not available.
    // The previous page of the stream ends at 2 seconds.
    for cut in [
        last + PAGE_HEADER_LEN,
        last + PAGE_HEADER_LEN + 1,
        last + PAGE_HEADER_LEN + 1 + 50,
        data.len() - 1,
    ] {
        let info = read_info(&data[..cut], &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.sample_frames, Some(48_000 * 2 - 312), "{cut}");
        assert_eq!(info.duration, Some((48_000.0 * 2.0 - 312.0) / 48_000.0));
        assert!(info.duration_exact);
    }
    // When the file ends inside the first audio page, only the header pages
    // are complete, and they have no audio.
    let first_audio = page_offset(&data, 3);
    let info = read_info(&data[..first_audio + 10], &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.sample_frames, Some(0));
}

#[test]
fn reads_the_first_audio_stream() {
    // A video stream before the audio stream.
    let mut data = page(0x02, 0, 5, &[b"\x80theora"]);
    data.extend(opus_file());
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.codec, Some(Codec::Opus));
    assert_eq!(info.duration, Some(3.0));
    assert_eq!(info.tags[&TagKey::Title], ["Opus song"]);

    // A file with no audio stream.
    let mut data = page(0x02, 0, 5, &[b"\x80theora"]);
    data.extend(page(0x04, 100, 5, &[&[0; 100]]));
    let error = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
    assert_eq!(error.code(), "ERR_AUDIO_DECODE");
}

#[test]
fn rejects_short_identification_headers() {
    for (head, len) in [
        (&b"OpusHead\x01\x02\0\0\x44\xac\0\0\0\0"[..], 18),
        // Mapping family 1 needs a mapping table.
        (&b"OpusHead\x01\x02\0\0\x44\xac\0\0\0\0\x01"[..], 19),
    ] {
        assert_eq!(head.len(), len);
        let mut data = page(0x02, 0, 7, &[head]);
        data.extend(page(0x04, 48_000, 7, &[&[0; 100]]));
        let error = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
        assert_eq!(error.code(), "ERR_AUDIO_DECODE");
    }
}

#[test]
fn reads_vorbis() {
    let mut ident = b"\x01vorbis\0\0\0\0\x01".to_vec();
    ident.extend(22050u32.to_le_bytes());
    ident.extend(0u32.to_le_bytes());
    ident.extend(64_000u32.to_le_bytes());
    ident.extend([0; 6]);
    let mut tags = b"\x03vorbis".to_vec();
    tags.extend(comment(&["ARTIST=V"]));
    tags.push(1);
    let mut data = page(0x02, 0, 1, &[&ident]);
    data.extend(page(0, 0, 1, &[&tags, b"\x05vorbis setup"]));
    data.extend(page(0x04, 22050 * 4, 1, &[&[0; 10]]));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.format, AudioFormat::Ogg);
    assert_eq!(info.codec, Some(Codec::Vorbis));
    assert_eq!(info.channels, Some(1));
    assert_eq!(info.duration, Some(4.0));
    assert_eq!(info.tags[&TagKey::Artist], ["V"]);

    // Without audio pages, the duration is 0, and the bitrate is the
    // nominal bitrate.
    let mut data = page(0x02, 0, 1, &[&ident]);
    data.extend(page(0, u64::MAX, 1, &[&tags]));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.duration, Some(0.0));
    assert_eq!(info.bitrate, Some(64_000));

    // An identification header that the end of the file cuts.
    let data = page(0x02, 0, 1, &[&ident]);
    let error = read_info(&data[..data.len() - 10], &ReadInfoOptions::default()).unwrap_err();
    assert_eq!(error.code(), "ERR_AUDIO_DECODE");
}

#[test]
fn reads_ogg_flac() {
    let mut head = b"\x7fFLAC\x01\x00\x00\x01fLaC\x00\x00\x00\x22".to_vec();
    head.extend(flac::tests::stream_info(0, 0));
    let mut tags = vec![0x04, 0, 0, 0];
    tags.extend(comment(&["ALBUM=Ogg FLAC"]));
    // A padding block, then a PICTURE block with the last-block flag.
    let padding = [0x01, 0, 0, 4, 0, 0, 0, 0];
    let mut picture = vec![0x86, 0, 0, 0];
    picture.extend(vorbis::tests::picture("image/png", b"PNG data"));
    let mut data = page(0x02, 0, 3, &[&head]);
    data.extend(page(0, 0, 3, &[&tags, &padding, &picture]));
    data.extend(page(0x04, 44100, 3, &[&[0; 10]]));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.codec, Some(Codec::Flac));
    assert_eq!(info.bits_per_sample, Some(16));
    assert_eq!(info.duration, Some(1.0));
    assert_eq!(info.tags[&TagKey::Album], ["Ogg FLAC"]);
    assert_eq!(info.pictures.len(), 1);
    assert_eq!(info.pictures[0].mime_type, "image/png");
    assert_eq!(info.pictures[0].size, 8);

    let options = ReadInfoOptions {
        pictures: PictureMode::None,
        ..ReadInfoOptions::default()
    };
    let info = read_info(&data, &options).unwrap();
    assert!(info.pictures.is_empty());
    assert_eq!(info.tags[&TagKey::Album], ["Ogg FLAC"]);
}

#[test]
fn reads_ogg_flac_picture_metadata_without_the_bulk_payload() {
    use crate::read_info_source;
    use anyfiles::source::CountingSource;

    let mut head = b"\x7fFLAC\x01\x00\x00\x02fLaC\x00\x00\x00\x22".to_vec();
    head.extend(flac::tests::stream_info(0, 0));
    let mut tags = vec![0x04, 0, 0, 0];
    tags.extend(comment(&["ALBUM=Ogg FLAC"]));
    let mut payload = b"\x89PNG\r\n\x1a\n".to_vec();
    payload.resize(512 * 1024, 0);
    let block = vorbis::tests::picture("", &payload);
    let mut picture = (block.len() as u32).to_be_bytes().to_vec();
    picture[0] = 0x86;
    picture.extend(block);
    let mut data = page(0x02, 0, 3, &[&head]);
    data.extend(page(0, 0, 3, &[&tags]));
    let (parts, remainder) = picture.as_chunks::<{ 255 * 255 }>();
    for (index, part) in parts.iter().enumerate() {
        let flags = u8::from(index != 0);
        data.extend(laced_page(flags, u64::MAX, 3, &[255; 255], &[part]));
    }
    data.extend(page(0x01, 0, 3, &[remainder]));
    data.extend(page(0x04, 44100, 3, &[&[0; 10]]));

    let options = ReadInfoOptions {
        max_tag_bytes: picture.len() as u64,
        ..ReadInfoOptions::default()
    };
    let mut source = CountingSource::new(data.as_slice());
    let info = read_info_source(&mut source, &options).unwrap().unwrap();
    assert_eq!(info.tags[&TagKey::Album], ["Ogg FLAC"]);
    assert_eq!(info.pictures.len(), 1);
    assert_eq!(info.pictures[0].mime_type, "image/png");
    assert_eq!(info.pictures[0].size, payload.len() as u64);
    assert_eq!(info.pictures[0].data, None);
    assert!(
        source.bytes_read() < (payload.len() / 2) as u64,
        "{}",
        source.bytes_read()
    );

    let with_data = ReadInfoOptions {
        pictures: PictureMode::Data,
        ..options.clone()
    };
    let picture_data = &read_info(&data, &with_data).unwrap().pictures[0];
    assert_eq!(picture_data.data.as_deref(), Some(payload.as_slice()));
    assert_eq!(picture_data.description, info.pictures[0].description);
    assert_eq!(picture_data.picture_type, info.pictures[0].picture_type);

    let no_pictures = ReadInfoOptions {
        pictures: PictureMode::None,
        ..options.clone()
    };
    assert!(read_info(&data, &no_pictures).unwrap().pictures.is_empty());
    let no_tags = ReadInfoOptions {
        tags: false,
        ..options.clone()
    };
    assert!(read_info(&data, &no_tags).unwrap().pictures.is_empty());
    let over_limit = ReadInfoOptions {
        max_tag_bytes: options.max_tag_bytes - 1,
        ..options
    };
    assert_eq!(
        read_info(&data, &over_limit).unwrap_err().code(),
        "ERR_AUDIO_LIMIT"
    );
}

#[test]
fn reads_chained_files() {
    // Two Opus links: 3 seconds, then 2 seconds with a pre-skip of 100.
    let mut data = opus_file();
    let mut head = b"OpusHead\x01\x01".to_vec();
    head.extend(100u16.to_le_bytes());
    head.extend([0; 7]);
    data.extend(page(0x02, 0, 9, &[&head]));
    let mut tags = b"OpusTags".to_vec();
    tags.extend(comment(&["TITLE=Second", "ARTIST=Second artist"]));
    data.extend(page(0, 0, 9, &[&tags]));
    data.extend(page(0x04, 48_000 * 2 + 100, 9, &[&[0; 100]]));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.sample_frames, Some(48_000 * 5));
    assert_eq!(info.duration, Some(5.0));
    // The bitrate does not count the header pages of either link, or
    // the page of the other stream.
    let first_audio = page_offset(&data, 5) - page_offset(&data, 3);
    let audio = first_audio + data.len() - page_offset(&data, 7);
    assert_eq!(info.bitrate, bitrate(audio as f64 * 8.0 / 5.0));
    // The normalized tags come from the first link. Each link has a
    // tag block.
    assert_eq!(info.tags[&TagKey::Title], ["Opus song"]);
    assert!(!info.tags.contains_key(&TagKey::Artist));
    assert_eq!(info.common().artist, None);
    assert_eq!(info.tag_blocks.len(), 2);
    assert_eq!(info.tag_blocks[1].entries[0].key, "TITLE");
    assert_eq!(info.tag_blocks[1].entries[0].values, ["Second"]);

    // A Vorbis link at another sample rate: the duration is exact, but
    // there is no one number of samples.
    let mut ident = b"\x01vorbis\0\0\0\0\x01".to_vec();
    ident.extend(24_000u32.to_le_bytes());
    ident.extend([0; 16]);
    data.extend(page(0x02, 0, 10, &[&ident]));
    data.extend(page(0x04, 24_000, 10, &[&[0; 10]]));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.sample_frames, None);
    assert_eq!(info.duration, Some(6.0));
    assert!(info.duration_exact);
}

#[test]
fn reads_multiplexed_files() {
    // Two Vorbis streams that begin together. The second one continues
    // for more than 1 MiB after the last page of the first one.
    let vorbis = |serial: u32, title: &str| {
        let mut ident = b"\x01vorbis\0\0\0\0\x01".to_vec();
        ident.extend(44_100u32.to_le_bytes());
        ident.extend([0; 16]);
        let mut tags = b"\x03vorbis".to_vec();
        tags.extend(comment(&[&format!("TITLE={title}")]));
        (
            page(0x02, 0, serial, &[&ident]),
            page(0, 0, serial, &[&tags, b"\x05vorbis"]),
        )
    };
    let (ident_a, tags_a) = vorbis(1, "A");
    let (ident_b, tags_b) = vorbis(2, "B");
    let mut data = [ident_a, ident_b, tags_a, tags_b].concat();
    data.extend(page(0, 44_100, 1, &[&[0; 100]]));
    data.extend(page(0, 44_100, 2, &[&[0; 300]]));
    data.extend(page(0x04, 88_200, 1, &[&[0; 100]]));
    for i in 0..20 {
        data.extend(page(0, 88_200 * (i + 2), 2, &[&[0; 60_000]]));
    }
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.sample_frames, Some(88_200));
    assert_eq!(info.duration, Some(2.0));
    // The two audio pages of the first stream: 128 bytes each.
    assert_eq!(info.bitrate, Some(256 * 8 / 2));
    assert_eq!(info.tags[&TagKey::Title], ["A"]);
    assert_eq!(info.tag_blocks.len(), 1);
}

#[test]
fn limits_only_the_comment_packets() {
    let data = opus_file();
    let options = ReadInfoOptions {
        tags: false,
        max_tag_bytes: 0,
        ..ReadInfoOptions::default()
    };
    assert_eq!(read_info(&data, &options).unwrap().duration, Some(3.0));
    let options = ReadInfoOptions {
        max_tag_bytes: 100,
        ..ReadInfoOptions::default()
    };
    assert_eq!(
        read_info(&data, &options).unwrap_err().code(),
        "ERR_AUDIO_LIMIT"
    );

    // Ogg FLAC: the limit applies to each metadata block, as in a
    // native FLAC file.
    let mut head = b"\x7fFLAC\x01\x00\x00\x01fLaC\x00\x00\x00\x22".to_vec();
    head.extend(flac::tests::stream_info(0, 0));
    let mut tags = vec![0x04, 0, 0, 0];
    tags.extend(comment(&["ALBUM=Ogg FLAC"]));
    let mut picture = vec![0x86, 0, 0, 0];
    picture.extend(vorbis::tests::picture("image/png", b"PNG data"));
    let mut data = page(0x02, 0, 3, &[&head]);
    data.extend(page(0, 0, 3, &[&tags, &picture]));
    let largest = tags.len().max(picture.len()) as u64;
    let options = ReadInfoOptions {
        max_tag_bytes: largest,
        ..ReadInfoOptions::default()
    };
    assert_eq!(read_info(&data, &options).unwrap().pictures.len(), 1);
    let options = ReadInfoOptions {
        max_tag_bytes: largest - 1,
        ..ReadInfoOptions::default()
    };
    assert_eq!(
        read_info(&data, &options).unwrap_err().code(),
        "ERR_AUDIO_LIMIT"
    );
}

#[test]
fn survives_truncation() {
    let data = opus_file();
    for len in 0..data.len() {
        let _ = read_info(&data[..len], &ReadInfoOptions::default());
    }
}
