use super::sample_entry::{SampleEntry, audio_specific_config, sample_entry};
use super::*;
use crate::tags::TagKey;
use crate::{AudioFormat, ReadInfoOptions, read_info};

fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(body);
    out
}

fn data_box(type_code: u32, value: &[u8]) -> Vec<u8> {
    let mut body = type_code.to_be_bytes().to_vec();
    body.extend([0; 4]);
    body.extend(value);
    mp4_box(b"data", &body)
}

fn mdhd(timescale: u32, duration: u32) -> Vec<u8> {
    let mut body = vec![0; 12];
    body.extend(timescale.to_be_bytes());
    body.extend(duration.to_be_bytes());
    body.extend([0; 4]);
    mp4_box(b"mdhd", &body)
}

fn mp4a() -> Vec<u8> {
    let mut entry = vec![0; 8];
    entry.extend([0; 8]);
    entry.extend(2u16.to_be_bytes());
    entry.extend(16u16.to_be_bytes());
    entry.extend([0; 4]);
    entry.extend((44100u32 << 16).to_be_bytes());
    // An ES descriptor with a decoder config: AAC, 128 kbit/s average,
    // and an AudioSpecificConfig of AAC LC, 44.1 kHz, 2 channels.
    let mut config = vec![0x40, 0x15, 0, 0, 0];
    config.extend(160_000u32.to_be_bytes());
    config.extend(128_000u32.to_be_bytes());
    config.extend([0x05, 0x80, 0x80, 0x80, 0x02, 0x12, 0x10]);
    let mut es = vec![0, 1, 0, 0x04, config.len() as u8];
    es.extend(config);
    let mut esds = vec![0; 4];
    esds.extend([0x03, es.len() as u8]);
    esds.extend(es);
    entry.extend(mp4_box(b"esds", &esds));
    mp4_box(b"mp4a", &entry)
}

fn file(items: &[Vec<u8>], full_meta: bool) -> Vec<u8> {
    file_with_entry(mp4a(), items, full_meta)
}

fn file_with_entry(entry: Vec<u8>, items: &[Vec<u8>], full_meta: bool) -> Vec<u8> {
    file_with(entry, &[], &[], items, full_meta)
}

/// Makes a file with a sound track that has `entry` and the boxes
/// `stbl_extra` in its sample table, after the tracks `other_tracks`.
fn file_with(
    entry: Vec<u8>,
    stbl_extra: &[u8],
    other_tracks: &[u8],
    items: &[Vec<u8>],
    full_meta: bool,
) -> Vec<u8> {
    let mut stsd = vec![0; 4];
    stsd.extend((inner_boxes(&entry).count() as u32).to_be_bytes());
    stsd.extend(entry);
    let stbl = mp4_box(b"stbl", &[&mp4_box(b"stsd", &stsd), stbl_extra].concat());
    let minf = mp4_box(b"minf", &stbl);
    let mut hdlr = vec![0; 8];
    hdlr.extend(b"soun");
    hdlr.extend([0; 12]);
    let mdia = mp4_box(
        b"mdia",
        &[mdhd(44100, 441_000), mp4_box(b"hdlr", &hdlr), minf].concat(),
    );
    let trak = mp4_box(b"trak", &mdia);
    let ilst = mp4_box(b"ilst", &items.concat());
    let mut meta = if full_meta { vec![0; 4] } else { Vec::new() };
    let mut meta_hdlr = vec![0; 8];
    meta_hdlr.extend(b"mdir");
    meta_hdlr.extend([0; 12]);
    meta.extend(mp4_box(b"hdlr", &meta_hdlr));
    meta.extend(ilst);
    let udta = mp4_box(b"udta", &mp4_box(b"meta", &meta));
    let moov = mp4_box(b"moov", &[other_tracks, &trak, &udta].concat());
    let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
    data.extend(mp4_box(b"mdat", &[0; 1000]));
    data.extend(moov);
    data
}

fn items() -> Vec<Vec<u8>> {
    let mut freeform = mp4_box(b"mean", b"\0\0\0\0com.apple.iTunes");
    freeform.extend(mp4_box(b"name", b"\0\0\0\0ISRC"));
    freeform.extend(data_box(1, b"USRC17607839"));
    vec![
        mp4_box(b"\xa9nam", &data_box(1, b"M4A song")),
        mp4_box(b"\xa9ART", &data_box(1, b"Artist")),
        mp4_box(b"trkn", &data_box(0, &[0, 0, 0, 5, 0, 12, 0, 0])),
        mp4_box(b"gnre", &data_box(0, &[0, 18])),
        mp4_box(b"cpil", &data_box(21, &[1])),
        mp4_box(b"tmpo", &data_box(21, &[0, 120])),
        mp4_box(b"covr", &data_box(13, b"\xff\xd8\xff\xe0JPEG")),
        mp4_box(b"----", &freeform),
    ]
}

#[test]
fn reads_files() {
    for full_meta in [true, false] {
        let data = file(&items(), full_meta);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::M4a);
        assert_eq!(info.codec, Some(Codec::Aac));
        assert_eq!(info.sample_rate, Some(44100));
        assert_eq!(info.channels, Some(2));
        assert_eq!(info.sample_frames, Some(441_000));
        assert_eq!(info.duration, Some(10.0));
        assert_eq!(info.bitrate, Some(128_000));
        let tags = &info.tags;
        assert_eq!(tags[&TagKey::Title], ["M4A song"]);
        assert_eq!(tags[&TagKey::TrackNumber], ["5"]);
        assert_eq!(tags[&TagKey::TrackTotal], ["12"]);
        assert_eq!(tags[&TagKey::Genre], ["Rock"]);
        assert_eq!(tags[&TagKey::Compilation], ["1"]);
        assert_eq!(tags[&TagKey::Bpm], ["120"]);
        assert_eq!(tags[&TagKey::Isrc], ["USRC17607839"]);
        let keys: Vec<&str> = info.tag_blocks[0]
            .entries
            .iter()
            .map(|e| e.key.as_str())
            .collect();
        assert_eq!(
            keys,
            [
                "©nam",
                "©ART",
                "trkn",
                "gnre",
                "cpil",
                "tmpo",
                "----:com.apple.iTunes:ISRC"
            ]
        );
        assert_eq!(info.tag_blocks[0].entries[2].values, ["5/12"]);
        assert_eq!(info.pictures[0].mime_type, "image/jpeg");
        assert_eq!(info.pictures[0].size, 8);
        let selected = ReadInfoOptions {
            picture_index: Some(0),
            tags: false,
            ..Default::default()
        };
        let info = read_info(&data, &selected).unwrap();
        assert_eq!(
            info.pictures[0].data.as_deref(),
            Some(b"\xff\xd8\xff\xe0JPEG".as_slice())
        );
    }
}

#[test]
fn reads_keyed_metadata() {
    // A QuickTime meta box in moov with an mdta handler, a keys box,
    // and items whose types are the indexes of the keys. An iTunes
    // item can also be in the list.
    let mut hdlr = vec![0; 8];
    hdlr.extend(b"mdta");
    hdlr.extend([0; 12]);
    let mut keys = vec![0, 0, 0, 0, 0, 0, 0, 3];
    for name in ["com.apple.quicktime.title", "artist", "com.example.mood"] {
        keys.extend((name.len() as u32 + 8).to_be_bytes());
        keys.extend(b"mdta");
        keys.extend(name.as_bytes());
    }
    let ilst = [
        mp4_box(&1u32.to_be_bytes(), &data_box(1, b"Keyed song")),
        mp4_box(&2u32.to_be_bytes(), &data_box(1, b"Keyed artist")),
        mp4_box(&3u32.to_be_bytes(), &data_box(1, b"calm")),
        mp4_box(b"\xa9alb", &data_box(1, b"Album")),
    ]
    .concat();
    let meta = mp4_box(
        b"meta",
        &[
            mp4_box(b"hdlr", &hdlr),
            mp4_box(b"keys", &keys),
            mp4_box(b"ilst", &ilst),
        ]
        .concat(),
    );
    // The file also has an iTunes block in udta.
    let itunes = [mp4_box(b"\xa9too", &data_box(1, b"Encoder"))];
    let data = file_with(mp4a(), &[], &meta, &itunes, false);
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.tags[&TagKey::Title], ["Keyed song"]);
    assert_eq!(info.tags[&TagKey::Artist], ["Keyed artist"]);
    assert_eq!(info.tags[&TagKey::Album], ["Album"]);
    assert_eq!(info.tags[&TagKey::Encoder], ["Encoder"]);
    assert_eq!(info.tag_blocks.len(), 2);
    let keys: Vec<&str> = info.tag_blocks[1]
        .entries
        .iter()
        .map(|e| e.key.as_str())
        .collect();
    assert_eq!(
        keys,
        [
            "com.apple.quicktime.title",
            "artist",
            "com.example.mood",
            "\u{a9}alb"
        ]
    );
}

#[test]
fn limits_the_size_of_the_tag_block() {
    let items = [
        mp4_box(b"\xa9nam", &data_box(1, b"0123456789")),
        mp4_box(b"\xa9ART", &data_box(1, b"0123456789")),
    ];
    let data = file(&items, true);
    let options = |max_tag_bytes| ReadInfoOptions {
        max_tag_bytes,
        ..ReadInfoOptions::default()
    };
    // Each value fits in the limit, but the two values do not.
    let err = read_info(&data, &options(15)).unwrap_err();
    assert_eq!(err.code(), "ERR_AUDIO_LIMIT");
    assert!(read_info(&data, &options(20)).is_ok());
    // The free-form names count too.
    let mut freeform = mp4_box(b"mean", &[b"\0\0\0\0".as_slice(), &[b'x'; 20]].concat());
    freeform.extend(mp4_box(b"name", b"\0\0\0\0ISRC"));
    freeform.extend(data_box(1, b"1"));
    let data = file(&[mp4_box(b"----", &freeform)], true);
    let err = read_info(&data, &options(20)).unwrap_err();
    assert_eq!(err.code(), "ERR_AUDIO_LIMIT");
}

/// An ALAC sample entry with the PCM bitrate in the average bitrate
/// field of its configuration: 16 bits, 2 channels.
fn alac() -> Vec<u8> {
    let mut config = vec![0; 9];
    config.push(16);
    config.extend([0; 3]);
    config.push(2);
    config.extend([0; 6]);
    config.extend(1_411_200u32.to_be_bytes());
    config.extend(44_100u32.to_be_bytes());
    let mut entry = vec![0; 16];
    entry.extend(2u16.to_be_bytes());
    entry.extend(16u16.to_be_bytes());
    entry.extend([0; 4]);
    entry.extend((44100u32 << 16).to_be_bytes());
    entry.extend(mp4_box(b"alac", &config));
    mp4_box(b"alac", &entry)
}

#[test]
fn counts_the_alac_bitrate() {
    let data = file_with_entry(alac(), &[], true);
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.codec, Some(Codec::Alac));
    assert_eq!(info.bits_per_sample, Some(16));
    // 1000 bytes of audio data in 10 seconds.
    assert_eq!(info.bitrate, Some(800));
}

#[test]
fn reads_the_configuration_in_a_quicktime_wave_box() {
    // A QuickTime sound description version 1 with the ALAC
    // configuration in a wave box: 24 bits, 2 channels.
    let config = &alac()[36..];
    assert_eq!(&config[4..8], b"alac");
    let mut config = config.to_vec();
    config[8 + 9] = 24;
    let mut body = vec![0; 8];
    body.extend(1u16.to_be_bytes());
    body.extend([0; 6]);
    body.extend(2u16.to_be_bytes());
    body.extend(16u16.to_be_bytes());
    body.extend([0; 4]);
    body.extend((44100u32 << 16).to_be_bytes());
    body.extend([0; 16]);
    let wave = [
        mp4_box(b"frma", b"alac"),
        config,
        vec![0, 0, 0, 8, 0, 0, 0, 0],
    ]
    .concat();
    body.extend(mp4_box(b"wave", &wave));
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend(mp4_box(b"alac", &body));
    let entry = sample_entry(&stsd, 1).unwrap();
    assert_eq!(entry.codec, Some(Codec::Alac));
    assert_eq!(entry.bits_per_sample, Some(24));
    assert_eq!(entry.channels, Some(2));
    assert_eq!(entry.sample_rate, Some(44_100));
}

#[test]
fn reads_the_first_chunks_sample_description() {
    let pcm = |rate: u32, channels: u16, bits: u16| {
        let mut body = [0; 28];
        body[16..18].copy_from_slice(&channels.to_be_bytes());
        body[18..20].copy_from_slice(&bits.to_be_bytes());
        body[24..28].copy_from_slice(&(rate << 16).to_be_bytes());
        mp4_box(b"sowt", &body)
    };
    let descriptions = [pcm(44_100, 1, 16), pcm(48_000, 2, 24)].concat();
    for (index, rate, channels, bits) in [(1u32, 44_100, 1, 16), (2, 48_000, 2, 24)] {
        let mut body = vec![0; 4];
        for field in [1, 1, rate, index] {
            body.extend(field.to_be_bytes());
        }
        let data = file_with(
            descriptions.clone(),
            &mp4_box(b"stsc", &body),
            &[],
            &[],
            true,
        );
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.duration, Some(10.0));
        assert_eq!(info.sample_rate, Some(rate));
        assert_eq!(info.channels, Some(channels));
        assert_eq!(info.bits_per_sample, Some(bits));
        assert_eq!(info.sample_frames, Some(u64::from(rate) * 10));
    }
}

#[test]
fn counts_the_samples_of_the_sound_track() {
    // A video track before the sound track. The mdat box has the
    // samples of both tracks.
    let mut hdlr = vec![0; 8];
    hdlr.extend(b"vide");
    hdlr.extend([0; 12]);
    let video = mp4_box(b"trak", &mp4_box(b"mdia", &mp4_box(b"hdlr", &hdlr)));
    let stsz = |size: u32, sizes: &[u32]| {
        let mut body = vec![0; 4];
        body.extend(size.to_be_bytes());
        body.extend(if size > 0 { 10 } else { sizes.len() as u32 }.to_be_bytes());
        for s in sizes {
            body.extend(s.to_be_bytes());
        }
        mp4_box(b"stsz", &body)
    };
    // 500 bytes of audio samples in 10 seconds: 400 bit/s.
    for table in [stsz(50, &[]), stsz(0, &[100, 200, 200])] {
        let data = file_with(alac(), &table, &video, &[], true);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.codec, Some(Codec::Alac));
        assert_eq!(info.bitrate, Some(400));
    }
    // Without a sample size table, use the nominal bitrate.
    let data = file_with(alac(), &[], &video, &[], true);
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.bitrate, Some(1_411_200));
}

#[test]
fn sums_full_width_sample_sizes_across_parts() {
    let sizes = [0x8123_4567, 0xfedc_ba98, u32::MAX, 7];
    let repeats = 4097;
    let count = sizes.len() as u32 * repeats;
    let mut data = vec![0; 8];
    data.extend((count + 1).to_be_bytes());
    for _ in 0..repeats {
        for size in sizes {
            data.extend(size.to_be_bytes());
        }
    }
    // The final sample size is incomplete.
    data.extend([0xff; 3]);
    let stsz = BoxHeader {
        kind: *b"stsz",
        body: 0,
        end: data.len() as u64,
    };
    let mut source = data.as_slice();
    let mut input = crate::input::Input::new(&mut source);
    let mut cx = Context {
        input: &mut input,
        options: &ReadInfoOptions::default(),
        format: AudioFormat::M4a,
        guess: false,
        blocks: Vec::new(),
        id3v2_budget: None,
        picture_bytes: 0,
        leading_blocks: 0,
        leading_unread: false,
    };
    let expected = sizes.into_iter().map(u64::from).sum::<u64>() * u64::from(repeats);
    assert_eq!(sample_bytes(&mut cx, &[stsz]).unwrap(), expected);
}

#[test]
fn skips_the_sample_table_when_the_bitrate_is_known() {
    // An AAC track with a bitrate in its decoder configuration, after a
    // video track. The sample size table has 100,000 entries.
    let mut hdlr = vec![0; 8];
    hdlr.extend(b"vide");
    hdlr.extend([0; 12]);
    let video = mp4_box(b"trak", &mp4_box(b"mdia", &mp4_box(b"hdlr", &hdlr)));
    let mut stsz = vec![0; 8];
    stsz.extend(100_000u32.to_be_bytes());
    stsz.resize(stsz.len() + 400_000, 1);
    let data = file_with(mp4a(), &mp4_box(b"stsz", &stsz), &video, &[], true);
    let mut source = anyfiles::source::CountingSource::new(data.as_slice());
    let info = crate::read_info_source(&mut source, &ReadInfoOptions::default())
        .unwrap()
        .unwrap();
    assert_eq!(info.bitrate, Some(128_000));
    assert!(source.bytes_read() < 100_000, "{}", source.bytes_read());
}

#[test]
fn reads_the_mpeg_audio_layer() {
    // An mp4a entry with the object type of MPEG-1 audio.
    let mut entry = mp4a();
    let at = entry.windows(2).position(|w| w == [0x40, 0x15]).unwrap();
    entry[at] = 0x6b;
    let mut stco = vec![0; 4];
    stco.extend(1u32.to_be_bytes());
    // The body of the mdat box, after the ftyp box.
    stco.extend(36u32.to_be_bytes());
    let stco = mp4_box(b"stco", &stco);
    for (second, codec) in [
        (0xfd, Some(Codec::Mp2)),
        (0xfb, Some(Codec::Mp3)),
        (0xff, None),
    ] {
        let mut data = file_with(entry.clone(), &stco, &[], &[], true);
        assert_eq!(&data[32..36], b"mdat");
        data[36..38].copy_from_slice(&[0xff, second]);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.codec, codec);
    }
    // Without a chunk offset, the reader cannot see the layer.
    let data = file_with(entry, &[], &[], &[], true);
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.codec, Some(Codec::Mp3));
}

#[test]
fn reads_pcm_sample_entries() {
    let entry = |kind: &[u8; 4], sample_size: u16, children: &[u8]| {
        let mut body = vec![0; 16];
        body.extend(2u16.to_be_bytes());
        body.extend(sample_size.to_be_bytes());
        body.extend([0; 4]);
        body.extend((48_000u32 << 16).to_be_bytes());
        body.extend(children);
        let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stsd.extend(mp4_box(kind, &body));
        sample_entry(&stsd, 1).unwrap()
    };
    let twos = entry(b"twos", 16, &[]);
    assert_eq!(twos.codec, Some(Codec::Pcm));
    assert_eq!(twos.bits_per_sample, Some(16));
    let raw = entry(b"raw ", 8, &[]);
    assert_eq!(raw.codec, Some(Codec::Pcm));
    assert_eq!(raw.bits_per_sample, Some(8));
    // The sample size of pcmC replaces the one of the sample entry.
    let ipcm = entry(b"ipcm", 16, &mp4_box(b"pcmC", &[0, 0, 0, 0, 1, 24]));
    assert_eq!(ipcm.codec, Some(Codec::Pcm));
    assert_eq!(ipcm.bits_per_sample, Some(24));
    assert_eq!(ipcm.sample_rate, Some(48_000));
    // The QuickTime types set the sample size.
    let in24 = entry(b"in24", 16, &[]);
    assert_eq!(in24.codec, Some(Codec::Pcm));
    assert_eq!(in24.bits_per_sample, Some(24));
    assert_eq!(entry(b"in32", 16, &[]).bits_per_sample, Some(32));
    let fl64 = entry(b"fl64", 16, &[]);
    assert_eq!(fl64.codec, Some(Codec::PcmFloat));
    assert_eq!(fl64.bits_per_sample, Some(64));
    let fpcm = entry(b"fpcm", 32, &[]);
    assert_eq!(fpcm.codec, Some(Codec::PcmFloat));
    assert_eq!(fpcm.bits_per_sample, Some(32));
    // AAC has no bit depth.
    assert_eq!(entry(b"mp4a", 16, &[]).bits_per_sample, None);
    // An AudioSampleEntryV1 at 192 kHz: the rate is in an srat box.
    let v1 = |kind: &[u8; 4]| {
        let mut body = vec![0; 8];
        body.extend(1u16.to_be_bytes());
        body.extend([0; 6]);
        body.extend(2u16.to_be_bytes());
        body.extend(32u16.to_be_bytes());
        body.extend([0; 4]);
        body.extend((48_000u32 << 16).to_be_bytes());
        body.extend(mp4_box(
            b"srat",
            &[[0; 4], 192_000u32.to_be_bytes()].concat(),
        ));
        body.extend(mp4_box(b"pcmC", &[0, 0, 0, 0, 1, 32]));
        let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stsd.extend(mp4_box(kind, &body));
        sample_entry(&stsd, 1).unwrap()
    };
    for (kind, codec) in [(b"fpcm", Codec::PcmFloat), (b"ipcm", Codec::Pcm)] {
        let entry = v1(kind);
        assert_eq!(entry.codec, Some(codec));
        assert_eq!(entry.sample_rate, Some(192_000));
        assert_eq!(entry.bits_per_sample, Some(32));
    }
    // A version 2 lpcm entry: the bits of each channel and the format
    // flags come after the sample rate and the channel count.
    let lpcm = |bits: u32, flags: u32| {
        let mut body = vec![0; 8];
        body.extend(2u16.to_be_bytes());
        body.extend([0; 6]);
        body.extend(3u16.to_be_bytes());
        body.extend(16u16.to_be_bytes());
        body.extend([0xff, 0xfe, 0, 0]);
        body.extend(0x0001_0000u32.to_be_bytes());
        body.extend(72u32.to_be_bytes());
        body.extend(192_000f64.to_bits().to_be_bytes());
        body.extend(6u32.to_be_bytes());
        body.extend(0x7f00_0000u32.to_be_bytes());
        body.extend(bits.to_be_bytes());
        body.extend(flags.to_be_bytes());
        body.extend([0; 8]);
        let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stsd.extend(mp4_box(b"lpcm", &body));
        sample_entry(&stsd, 1).unwrap()
    };
    let float = lpcm(32, 0x09);
    assert_eq!(float.codec, Some(Codec::PcmFloat));
    assert_eq!(float.bits_per_sample, Some(32));
    assert_eq!(float.sample_rate, Some(192_000));
    assert_eq!(float.channels, Some(6));
    let int = lpcm(24, 0x0c);
    assert_eq!(int.codec, Some(Codec::Pcm));
    assert_eq!(int.bits_per_sample, Some(24));
}

#[test]
fn parses_audio_specific_config() {
    let mut entry = SampleEntry::default();
    // AAC LC, sample rate index 12 (7350 Hz), 1 channel.
    audio_specific_config(&mut entry, &[0x16, 0x08]);
    assert_eq!(entry.sample_rate, Some(7350));
    assert_eq!(entry.channels, Some(1));

    // AAC LC at 96 kHz. The sample entry has 48 kHz.
    let mut entry = SampleEntry {
        sample_rate: Some(48_000),
        ..SampleEntry::default()
    };
    audio_specific_config(&mut entry, &[0x10, 0x08]);
    assert_eq!(entry.sample_rate, Some(96_000));

    // HE-AAC with explicit signaling: SBR, 24 kHz core, 1 channel, and
    // an extension rate of 48 kHz.
    let mut entry = SampleEntry::default();
    audio_specific_config(&mut entry, &[0x2b, 0x09, 0x80]);
    assert_eq!(entry.sample_rate, Some(48_000));

    // HE-AAC with implicit signaling: the configuration has the core
    // rate, and the sample entry has the output rate.
    let mut entry = SampleEntry {
        sample_rate: Some(44_100),
        ..SampleEntry::default()
    };
    audio_specific_config(&mut entry, &[0x13, 0x90]);
    assert_eq!(entry.sample_rate, Some(44_100));

    // HE-AAC v2: Parametric Stereo makes two channels from one.
    let config = |fields: &[(u32, u32)]| {
        let mut bytes = Vec::new();
        let mut pos = 0;
        for &(value, n) in fields {
            for i in (0..n).rev() {
                if pos % 8 == 0 {
                    bytes.push(0);
                }
                *bytes.last_mut().unwrap() |= (((value >> i) & 1) as u8) << (7 - pos % 8);
                pos += 1;
            }
        }
        bytes
    };
    // Explicit hierarchical signaling: object type 29, 22.05 kHz, 1
    // channel, an extension rate of 44.1 kHz, then AAC LC.
    let explicit = config(&[(29, 5), (7, 4), (1, 4), (4, 4), (2, 5), (0, 3)]);
    // Backward-compatible signaling: AAC LC at 22.05 kHz, 1 channel,
    // the GASpecificConfig, the SBR extension at 44.1 kHz, and the PS
    // extension.
    let compatible = config(&[
        (2, 5),
        (7, 4),
        (1, 4),
        (0, 3),
        (0x2b7, 11),
        (5, 5),
        (1, 1),
        (4, 4),
        (0x548, 11),
        (1, 1),
    ]);
    for data in [explicit, compatible] {
        let mut entry = SampleEntry::default();
        audio_specific_config(&mut entry, &data);
        assert_eq!(entry.channels, Some(2), "{data:x?}");
        assert_eq!(entry.sample_rate, Some(44_100), "{data:x?}");
    }
    // Without the PS extension, the stream has one channel.
    let sbr = config(&[
        (2, 5),
        (7, 4),
        (1, 4),
        (0, 3),
        (0x2b7, 11),
        (5, 5),
        (1, 1),
        (4, 4),
    ]);
    let mut entry = SampleEntry::default();
    audio_specific_config(&mut entry, &sbr);
    assert_eq!(entry.channels, Some(1));
    assert_eq!(entry.sample_rate, Some(44_100));
}

fn edit(duration: u64, media_time: i64) -> Edit {
    Edit {
        duration,
        media_time,
        rate: 0x1_0000,
    }
}

#[test]
fn applies_edit_lists() {
    // AAC priming of 1024 samples, and the movie time scale of the
    // media.
    assert_eq!(
        edited_units(&[edit(48_000, 1024)], 48_000, 48_000, 49_024),
        48_000
    );
    // A movie time scale of 1000.
    assert_eq!(
        edited_units(&[edit(1000, 1024)], 1000, 48_000, 50_000),
        48_000
    );
    // An empty edit, then the rest of the media.
    assert_eq!(
        edited_units(&[edit(500, -1), edit(0, 2112)], 1000, 44_100, 46_212),
        44_100
    );
    // The edit cannot present more than the media has.
    assert_eq!(
        edited_units(&[edit(2000, 1024)], 1000, 48_000, 49_024),
        48_000
    );
    // No edit list, and an edit at another speed.
    assert_eq!(edited_units(&[], 1000, 48_000, 49_024), 49_024);
    let slow = Edit {
        rate: 0x8000,
        ..edit(1000, 0)
    };
    assert_eq!(edited_units(&[slow], 1000, 48_000, 49_024), 49_024);

    let mut elst = vec![0, 0, 0, 0, 0, 0, 0, 2];
    for (duration, media_time) in [(500u32, -1i32), (1000, 1024)] {
        elst.extend(duration.to_be_bytes());
        elst.extend(media_time.to_be_bytes());
        elst.extend(0x1_0000u32.to_be_bytes());
    }
    let edits = parse_elst(&elst);
    assert_eq!(edits.len(), 2);
    assert_eq!(edits[0].media_time, -1);
    assert_eq!(edits[1].duration, 1000);
    assert_eq!(edits[1].media_time, 1024);
}

/// Makes a fragmented file with one sound track (ID 1) and a video
/// track (ID 2): 1024 samples of each track in the moof boxes.
fn fragmented_file() -> Vec<u8> {
    fragmented_file_with(0, 0)
}

/// A fragmented file, then `extra` fragments of 40 samples with
/// `extra_len` bytes of audio data each.
fn fragmented_file_with(extra: usize, extra_len: usize) -> Vec<u8> {
    fragmented_movie(mp4a(), &[], extra, extra_len)
}

/// A trun with the sample durations and a size of 100 for each sample,
/// or a trun with the default duration of trex or of tfhd.
fn traf(id: u32, tfhd_duration: Option<u32>, durations: Option<&[u32]>, count: u32) -> Vec<u8> {
    let mut tfhd = vec![0, 0, 0, if tfhd_duration.is_some() { 0x0a } else { 0 }];
    tfhd.extend(id.to_be_bytes());
    if let Some(duration) = tfhd_duration {
        tfhd.extend(1u32.to_be_bytes());
        tfhd.extend(duration.to_be_bytes());
    }
    let flags: u32 = if durations.is_some() { 0x301 } else { 0x001 };
    let mut trun = flags.to_be_bytes().to_vec();
    trun.extend(count.to_be_bytes());
    trun.extend(0u32.to_be_bytes());
    for duration in durations.unwrap_or(&[]) {
        trun.extend(duration.to_be_bytes());
        trun.extend(100u32.to_be_bytes());
    }
    mp4_box(
        b"traf",
        &[mp4_box(b"tfhd", &tfhd), mp4_box(b"trun", &trun)].concat(),
    )
}

/// Makes a fragmented file with a sound track that has `entry`, after
/// the tracks `other_tracks`. The trex box of the sound track has a
/// default sample size of 10.
fn fragmented_movie(
    entry: Vec<u8>,
    other_tracks: &[u8],
    extra: usize,
    extra_len: usize,
) -> Vec<u8> {
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend(entry);
    let stbl = mp4_box(b"stbl", &mp4_box(b"stsd", &stsd));
    let mut hdlr = vec![0; 8];
    hdlr.extend(b"soun");
    hdlr.extend([0; 12]);
    let mdia = mp4_box(
        b"mdia",
        &[
            mdhd(44100, 0),
            mp4_box(b"hdlr", &hdlr),
            mp4_box(b"minf", &stbl),
        ]
        .concat(),
    );
    let mut tkhd = vec![0; 12];
    tkhd.extend(1u32.to_be_bytes());
    tkhd.extend([0; 68]);
    let trak = mp4_box(b"trak", &[mp4_box(b"tkhd", &tkhd), mdia].concat());
    let mut mvex = Vec::new();
    for (id, duration, size) in [(2u32, 512u32, 20u32), (1, 1024, 10)] {
        let mut trex = vec![0; 4];
        trex.extend(id.to_be_bytes());
        trex.extend(1u32.to_be_bytes());
        trex.extend(duration.to_be_bytes());
        trex.extend(size.to_be_bytes());
        trex.extend([0; 4]);
        mvex.extend(mp4_box(b"trex", &trex));
    }
    let moov = mp4_box(
        b"moov",
        &[other_tracks, &trak, &mp4_box(b"mvex", &mvex)].concat(),
    );
    let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A iso6");
    data.extend(moov);
    let moofs = [
        [
            traf(1, None, Some(&[1024, 1024, 512]), 3),
            traf(2, None, None, 50),
        ]
        .concat(),
        traf(1, None, None, 40).to_vec(),
        traf(1, Some(2048), None, 2),
    ];
    for moof in moofs {
        data.extend(mp4_box(b"moof", &moof));
        data.extend(mp4_box(b"mdat", &[0; 100]));
    }
    let moof = mp4_box(b"moof", &traf(1, None, None, 40));
    let mdat = mp4_box(b"mdat", &vec![0; extra_len]);
    for _ in 0..extra {
        data.extend(&moof);
        data.extend(&mdat);
    }
    data
}

#[test]
fn reads_fragmented_files() {
    let data = fragmented_file();
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.sample_frames, Some(2560 + 40 * 1024 + 2 * 2048));
    assert_eq!(info.sample_rate, Some(44100));
    for len in 0..data.len() {
        let _ = read_info(&data[..len], &ReadInfoOptions::default());
    }

    // The reader reads the headers of the fragments, not their data.
    let data = fragmented_file_with(200, 40_000);
    let mut source = anyfiles::source::CountingSource::new(data.as_slice());
    let info = crate::read_info_source(&mut source, &ReadInfoOptions::default())
        .unwrap()
        .unwrap();
    assert_eq!(
        info.sample_frames,
        Some(2560 + 40 * 1024 + 2 * 2048 + 200 * 40 * 1024)
    );
    assert!(
        source.bytes_read() < data.len() as u64 / 4,
        "{}",
        source.bytes_read()
    );

    // More top-level boxes than `children` lists: 60,000 fragments,
    // each a moof box and an mdat box.
    let data = fragmented_file_with(60_000, 1);
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(
        info.sample_frames,
        Some(2560 + 40 * 1024 + 2 * 2048 + 60_000 * 40 * 1024)
    );
}

#[test]
fn reads_long_fragments() {
    // A trun with 150,000 samples: a table of 1.2 MB.
    let count = 150_000u32;
    let mut data = fragmented_file();
    let durations = vec![1024; count as usize];
    data.extend(mp4_box(b"moof", &traf(1, None, Some(&durations), count)));
    data.extend(mp4_box(b"mdat", &[0; 100]));
    let frames = 2560 + 40 * 1024 + 2 * 2048 + u64::from(count) * 1024;
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.sample_frames, Some(frames));
    assert!(info.duration_exact);

    // A file that ends in the table has only an estimate.
    data.truncate(data.len() - 108 - 1000);
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.sample_frames, None);
    assert!(!info.duration_exact);
    let duration = info.duration.unwrap();
    assert!(duration > 3000.0 && duration < frames as f64 / 44100.0);
}

#[test]
fn counts_the_samples_of_the_sound_track_in_fragments() {
    // A video track before the sound track.
    let mut hdlr = vec![0; 8];
    hdlr.extend(b"vide");
    hdlr.extend([0; 12]);
    let video = mp4_box(b"trak", &mp4_box(b"mdia", &mp4_box(b"hdlr", &hdlr)));
    let data = fragmented_movie(alac(), &video, 0, 0);
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.codec, Some(Codec::Alac));
    // Three samples of 100 bytes, then 42 samples of the default size
    // of trex, 10 bytes.
    let frames = 2560 + 40 * 1024 + 2 * 2048;
    assert_eq!(info.sample_frames, Some(frames));
    let bitrate = (720.0 * 8.0 * 44100.0 / frames as f64).round() as u32;
    assert_eq!(info.bitrate, Some(bitrate));
}

#[test]
fn reads_files_with_another_brand() {
    // FFmpeg can write an audio file with the brand isom.
    let mut data = file(&items(), true);
    data[8..12].copy_from_slice(b"isom");
    assert_eq!(anyfiles::audio::detect(&data), None);
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.format, AudioFormat::M4a);
    assert_eq!(info.duration, Some(10.0));
    assert_eq!(info.tags[&TagKey::Title], ["M4A song"]);
    // A file with a video track is not an audio file.
    let mut hdlr = vec![0; 8];
    hdlr.extend(b"vide");
    hdlr.extend([0; 12]);
    let video = mp4_box(b"trak", &mp4_box(b"mdia", &mp4_box(b"hdlr", &hdlr)));
    let mut data = file_with(mp4a(), &[], &video, &[], true);
    data[8..12].copy_from_slice(b"isom");
    let err = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
    assert_eq!(err, crate::AudioError::UnsupportedFormat { format: None });
}

#[test]
fn reads_files_after_an_id3v2_tag() {
    let mut data = crate::id3v2::tests::tag(4, &[], 100);
    data.extend(file(&items(), true));
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.format, AudioFormat::M4a);
    assert_eq!(info.duration, Some(10.0));
    assert_eq!(info.tags[&TagKey::Title], ["M4A song"]);
}

#[test]
fn rejects_box_headers_past_the_parent() {
    // A box with a 64-bit size whose header goes past the end of its
    // parent, then more data.
    let mut mvhd = 1u32.to_be_bytes().to_vec();
    mvhd.extend(b"mvhd");
    mvhd.extend(100u64.to_be_bytes());
    let mut moov = 20u32.to_be_bytes().to_vec();
    moov.extend(b"moov");
    moov.extend(&mvhd);
    let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
    data.extend(moov);
    data.extend([0; 100]);
    // The reader finds no sound track in the moov box.
    let err = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
    assert_eq!(err.code(), "ERR_AUDIO_DECODE");
}

#[test]
fn rejects_files_without_a_sound_track() {
    // A complete movie header, and no track.
    let mut mvhd = vec![0; 12];
    mvhd.extend(1000u32.to_be_bytes());
    mvhd.extend(1000u32.to_be_bytes());
    mvhd.extend([0; 80]);
    let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
    data.extend(mp4_box(b"moov", &mp4_box(b"mvhd", &mvhd)));
    data.extend(mp4_box(b"mdat", &[0; 100]));
    let err = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
    assert_eq!(err.code(), "ERR_AUDIO_DECODE");
    assert!(err.to_string().contains("no sound track"), "{err}");
}

#[test]
fn rejects_sound_tracks_without_a_sample_entry() {
    // The sample description ends after its entry count, or in the
    // fields of its entry.
    let mut cut = mp4a();
    cut.truncate(20);
    cut[..4].copy_from_slice(&20u32.to_be_bytes());
    for entry in [Vec::new(), cut] {
        let data = file_with_entry(entry, &[], true);
        assert_eq!(
            read_info(&data, &ReadInfoOptions::default())
                .unwrap_err()
                .code(),
            "ERR_AUDIO_DECODE"
        );
    }
}

#[test]
fn survives_truncation() {
    let data = file(&items(), true);
    for len in 0..data.len() {
        let _ = read_info(&data[..len], &ReadInfoOptions::default());
    }
    // The ftyp and mdat boxes, without the moov box.
    let mut data = file(&items(), true);
    data.truncate(1036);
    assert_eq!(
        read_info(&data, &ReadInfoOptions::default())
            .unwrap_err()
            .code(),
        "ERR_AUDIO_DECODE"
    );
}
