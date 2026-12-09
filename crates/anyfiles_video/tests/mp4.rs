//! Tests of the ISO BMFF demuxer (MP4, M4A, MOV, 3GP). The fixtures are in
//! `tests/fixtures/mp4`; `README.md` there tells how they were made. The
//! expected values come from ffprobe 7.0.2 unless a comment says
//! otherwise.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyfiles_video::{
    ContainerDetails, ForwardSource, LocalSource, Mp4Details, Rational, ReadVideoInfoOptions,
    SourceKind, StreamKind, VideoFormat, VideoInfo, VideoSource, read_video_info,
    read_video_info_file, read_video_info_source,
};

/// The path of a fixture.
fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mp4")
        .join(name)
}

/// The bytes of a fixture.
fn data(name: &str) -> Vec<u8> {
    let data = std::fs::read(path(name)).unwrap();
    assert!(
        !data.starts_with(b"version https://git-lfs"),
        "{name} is a Git LFS pointer: run `git lfs pull`"
    );
    data
}

/// A remote source in memory with 4 KiB blocks that counts its reads.
struct Remote<'a> {
    data: &'a [u8],
    size: Option<u64>,
    reads: usize,
}

impl VideoSource for Remote<'_> {
    fn size(&self) -> Option<u64> {
        self.size
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Remote
    }

    fn block_size(&self) -> usize {
        4096
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.reads += 1;
        let start = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(self.data.len());
        let n = buf.len().min(self.data.len() - start);
        buf[..n].copy_from_slice(&self.data[start..start + n]);
        Ok(n)
    }
}

fn read(name: &str) -> VideoInfo {
    read_with(name, &ReadVideoInfoOptions::default())
}

fn read_with(name: &str, options: &ReadVideoInfoOptions) -> VideoInfo {
    read_video_info_file(path(name), options).unwrap().unwrap()
}

/// Reads a fixture as a remote source and returns the result and the
/// number of reads.
fn read_remote(name: &str, options: &ReadVideoInfoOptions) -> (VideoInfo, usize) {
    let data = data(name);
    let mut remote = Remote {
        data: &data,
        size: Some(data.len() as u64),
        reads: 0,
    };
    let info = read_video_info_source(&mut remote, options)
        .unwrap()
        .unwrap();
    (info, remote.reads)
}

fn read_forward(name: &str, options: &ReadVideoInfoOptions) -> VideoInfo {
    let data = data(name);
    let mut source = ForwardSource::new(data.as_slice()).with_block_size(4096);
    read_video_info_source(&mut source, options)
        .unwrap()
        .unwrap()
}

fn mp4(info: &VideoInfo) -> &Mp4Details {
    match &info.details {
        ContainerDetails::Mp4(details) => details,
        other => panic!("not an MP4 file: {other:?}"),
    }
}

fn q(num: i64, den: i64) -> Option<Rational> {
    Rational::new(num, den)
}

const FIXTURES: &[&str] = &[
    "h264-aac-faststart.mp4",
    "moov-at-end-tmcd.mov",
    "rotated.mp4",
    "fragmented.mp4",
    "fragmented-sidx.mp4",
    "init.mp4",
    "cover.m4a",
    "h263-amr.3gp",
    "hevc-hdr10.mp4",
    "av1.mp4",
    "vp9.mp4",
    "opus-flac.mp4",
    "encrypted.mp4",
    "vfr.mp4",
    "mpeg4-mp3-text.mp4",
    "alac.m4a",
];

#[test]
fn every_input_gives_the_same_result() {
    let options = ReadVideoInfoOptions::default();
    for &name in FIXTURES {
        let file = read(name);
        let bytes = read_video_info(&data(name), &options).unwrap().unwrap();
        assert_eq!(bytes, file, "{name}: bytes");
        let bytes_of_file = data(name);
        let mut local = LocalSource(bytes_of_file.as_slice());
        let local = read_video_info_source(&mut local, &options)
            .unwrap()
            .unwrap();
        assert_eq!(local, file, "{name}: local source");
        let (remote, reads) = read_remote(name, &options);
        let forward = read_forward(name, &options);
        assert!(reads <= 12, "{name}: {reads} reads");
        if name.starts_with("fragmented") {
            // A source and a stream read only the first fragment.
            for info in [&remote, &forward] {
                assert!(!mp4(info).all_fragments_read, "{name}");
            }
            continue;
        }
        assert_eq!(remote, file, "{name}: remote");
        if !mp4(&file).fast_start {
            // The samples have passed when the forward-only stream reaches
            // the `moov` box: the values of the first packets can be
            // missing.
            assert_eq!(forward.duration, file.duration, "{name}");
            assert_eq!(forward.streams.len(), file.streams.len(), "{name}");
            continue;
        }
        assert_eq!(forward, file, "{name}: forward");
    }
}

#[test]
fn reads_a_fast_start_mp4() {
    let info = read("h264-aac-faststart.mp4");
    assert_eq!(info.format, VideoFormat::Mp4);
    assert_eq!(info.format_long_name, "QuickTime / MOV");
    assert_eq!(info.mime_type, "video/mp4");
    assert_eq!(info.codecs.as_deref(), Some("avc1.64000b,mp4a.40.2"));
    assert_eq!(info.size, Some(15857));
    assert!(!info.truncated);
    assert_eq!(info.duration, Some(1.0));
    assert!(info.duration_exact);
    assert_eq!(info.start_time, Some(0.0));
    assert_eq!(info.bitrate, Some(126_856));
    assert_eq!(info.creation_time, Some(1_714_566_896_000));
    let location = info.location.unwrap();
    assert_eq!((location.latitude, location.longitude), (48.8584, 2.2945));
    assert_eq!(info.timecode, None);
    let details = mp4(&info);
    assert_eq!(details.major_brand.as_deref(), Some("isom"));
    assert_eq!(details.minor_version, Some(512));
    assert_eq!(details.compatible_brands, ["isom", "iso2", "avc1", "mp41"]);
    assert!(details.fast_start && !details.fragmented && details.all_fragments_read);
    assert_eq!(details.timescale, 1000);
    assert_eq!(
        info.tags.iter().collect::<Vec<_>>(),
        [
            ("major_brand", "isom"),
            ("minor_version", "512"),
            ("compatible_brands", "isomiso2avc1mp41"),
            ("creation_time", "2024-05-01T12:34:56.000000Z"),
            ("title", "anyfiles test"),
            ("artist", "Some Artist"),
            ("date", "2024"),
            ("comment", "A comment"),
            ("location-eng", "+48.8584+002.2945/"),
            ("location", "+48.8584+002.2945/"),
        ]
    );
    // The QuickTime chapter track replaces the Nero chapters with the
    // same IDs.
    let chapters: Vec<_> = info
        .chapters
        .iter()
        .map(|c| (c.id, c.start, c.end, c.title.as_deref().unwrap()))
        .collect();
    assert_eq!(chapters, [(0, 0.0, 0.5, "Intro"), (1, 0.5, 1.0, "Main")]);
    assert_eq!(info.chapters[0].tags.get("title"), Some("Intro"));

    assert_eq!(info.streams.len(), 3);
    let video = &info.streams[0];
    assert_eq!(info.video, Some(0));
    assert_eq!(info.audio, Some(1));
    assert_eq!(video.id, Some(1));
    assert_eq!(video.codec.as_deref(), Some("h264"));
    assert_eq!(video.codec_tag.as_deref(), Some("avc1"));
    assert_eq!(video.profile.as_deref(), Some("High"));
    assert_eq!(video.level_idc, Some(11));
    assert_eq!(video.time_base, q(1, 12800));
    assert_eq!((video.start_pts, video.duration_ts), (Some(0), Some(12800)));
    assert_eq!(video.bitrate, Some(40088));
    assert_eq!(video.frame_count, Some(25));
    assert_eq!(video.size, Some(5011));
    assert_eq!(video.language.as_deref(), Some("und"));
    assert_eq!(video.language_tag, None);
    assert!(video.disposition.default);
    assert_eq!(
        video.tags.iter().collect::<Vec<_>>(),
        [
            ("creation_time", "2024-05-01T12:34:56.000000Z"),
            ("language", "und"),
            ("handler_name", "VideoHandler"),
            ("vendor_id", "[0][0][0][0]"),
            ("encoder", "Lavc libx264"),
        ]
    );
    let v = video.video().unwrap();
    assert_eq!((v.width, v.height), (Some(160), Some(120)));
    assert_eq!(v.sample_aspect_ratio, q(1, 1));
    assert_eq!(v.display_aspect_ratio, q(4, 3));
    assert_eq!(v.frame_rate, q(25, 1));
    assert_eq!(v.base_frame_rate, q(25, 1));
    assert_eq!(v.variable_frame_rate, Some(false));
    assert_eq!(v.pixel_format.as_deref(), Some("yuv420p"));
    assert_eq!(v.has_b_frames, Some(true));
    assert_eq!(v.rotation, 0);

    let audio = &info.streams[1];
    assert_eq!(audio.codec.as_deref(), Some("aac"));
    assert_eq!(audio.profile.as_deref(), Some("LC"));
    assert_eq!(audio.time_base, q(1, 48000));
    assert_eq!((audio.start_pts, audio.duration_ts), (Some(0), Some(48000)));
    assert_eq!(audio.bitrate, Some(62577));
    assert_eq!(audio.frame_count, Some(48));
    // ffprobe 7.0 prints `deu`; the API gives the bibliographic code.
    assert_eq!(audio.language.as_deref(), Some("ger"));
    assert_eq!(audio.language_tag.as_deref(), Some("de"));
    assert_eq!(audio.tags.get("language"), Some("deu"));
    let a = audio.audio().unwrap();
    assert_eq!(a.sample_rate, Some(48000));
    assert_eq!(a.channels, Some(2));
    assert_eq!(a.channel_layout.as_deref(), Some("stereo"));

    // The chapter text track: a data stream (`mov_read_chapters`).
    let chapter = &info.streams[2];
    assert_eq!(chapter.kind(), StreamKind::Data);
    assert_eq!(chapter.codec.as_deref(), Some("bin_data"));
    assert_eq!(chapter.codec_tag.as_deref(), Some("text"));
    assert_eq!(chapter.time_base, q(1, 1000));
    assert_eq!(
        (chapter.duration_ts, chapter.bitrate),
        (Some(1000), Some(296))
    );
    assert_eq!(chapter.frame_count, Some(2));
    assert!(!chapter.disposition.default);
    assert_eq!(chapter.tags.get("handler_name"), Some("SubtitleHandler"));
}

#[test]
fn reads_a_mov_with_the_movie_at_the_end() {
    let info = read("moov-at-end-tmcd.mov");
    assert_eq!(info.format, VideoFormat::Mov);
    assert_eq!(info.mime_type, "video/quicktime");
    assert_eq!(info.codecs.as_deref(), Some("avc1.64000b,sowt"));
    assert_eq!(info.bitrate, Some(315_624));
    assert_eq!(info.duration, Some(1.0));
    assert_eq!(info.timecode.as_deref(), Some("01:00:00:00"));
    assert!(!mp4(&info).fast_start);
    // The video track references the tmcd track: no timecode tag in the
    // container (`export_orphan_timecode`).
    assert_eq!(info.tags.get("timecode"), None);
    assert_eq!(info.tags.get("major_brand"), Some("qt  "));
    let video = &info.streams[0];
    assert_eq!(video.tags.get("timecode"), Some("01:00:00:00"));
    assert_eq!(video.tags.get("vendor_id"), Some("FFMP"));
    assert_eq!(video.language.as_deref(), Some("eng"));
    let audio = &info.streams[1];
    assert_eq!(audio.codec.as_deref(), Some("pcm_s16le"));
    assert_eq!(audio.codec_tag.as_deref(), Some("sowt"));
    assert_eq!(audio.codec_string.as_deref(), Some("sowt"));
    assert_eq!(audio.time_base, q(1, 16000));
    assert_eq!(audio.bitrate, Some(256_000));
    assert_eq!(audio.frame_count, Some(16000));
    assert_eq!(audio.language, None);
    let a = audio.audio().unwrap();
    assert_eq!((a.sample_rate, a.channels), (Some(16000), Some(1)));
    assert_eq!(a.channel_layout.as_deref(), Some("mono"));
    assert_eq!(a.bits_per_sample, Some(16));
    let tmcd = &info.streams[2];
    assert_eq!(tmcd.kind(), StreamKind::Data);
    assert_eq!(tmcd.codec, None);
    assert_eq!(tmcd.codec_tag.as_deref(), Some("tmcd"));
    assert_eq!(tmcd.tags.get("timecode"), Some("01:00:00:00"));
    assert_eq!(tmcd.frame_count, Some(1));
    assert_eq!(tmcd.bitrate, Some(32));

    // Without the first packets there is no tmcd sample.
    let options = ReadVideoInfoOptions {
        first_packets: false,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_with("moov-at-end-tmcd.mov", &options);
    assert_eq!(info.timecode, None);
}

#[test]
fn a_forward_stream_cannot_read_samples_before_the_movie() {
    // Put 200 KiB of padding at the start of `mdat`, more than the
    // forward-only input keeps, and move the chunk offsets: the samples
    // have passed when the `moov` box comes.
    let mut data = data("moov-at-end-tmcd.mov");
    let shift = 200u32 << 10;
    let mdat = data.windows(4).position(|w| w == b"mdat").unwrap() - 4;
    let size = u32::from_be_bytes(data[mdat..mdat + 4].try_into().unwrap()) + shift;
    data[mdat..mdat + 4].copy_from_slice(&size.to_be_bytes());
    data.splice(mdat + 8..mdat + 8, vec![0u8; shift as usize]);
    let mut pos = 0;
    while let Some(found) = data[pos..].windows(4).position(|w| w == b"stco") {
        let start = pos + found + 4;
        let count = u32::from_be_bytes(data[start + 4..start + 8].try_into().unwrap()) as usize;
        for i in 0..count {
            let at = start + 8 + i * 4;
            let value = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) + shift;
            data[at..at + 4].copy_from_slice(&value.to_be_bytes());
        }
        pos = start;
    }
    let mut source = ForwardSource::new(data.as_slice()).with_block_size(4096);
    let options = ReadVideoInfoOptions::default();
    let forward = read_video_info_source(&mut source, &options)
        .unwrap()
        .unwrap();
    let file = read_video_info(&data, &options).unwrap().unwrap();
    assert_eq!(file.timecode.as_deref(), Some("01:00:00:00"));
    assert_eq!(forward.timecode, None);
    let (f, l) = (
        forward.streams[0].video().unwrap(),
        file.streams[0].video().unwrap(),
    );
    // The container values stay; the bitstream values are null.
    assert_eq!(f.width, Some(160));
    assert_eq!(f.frame_rate, q(25, 1));
    assert_eq!(l.closed_captions, Some(false));
    assert_eq!(f.closed_captions, None);
    assert_eq!(forward.size, Some(data.len() as u64));
    assert_eq!(forward.duration, file.duration);
}

#[test]
fn reads_rotation() {
    let info = read("rotated.mp4");
    let v = info.streams[0].video().unwrap();
    // ffprobe: rotation -90 (counterclockwise). MediaInfo: 90.
    assert_eq!(v.rotation, 90);
    assert!(!v.mirrored);
    assert_eq!((v.width, v.height), (Some(160), Some(120)));
    assert_eq!((v.display_width, v.display_height), (Some(120), Some(160)));
    assert_eq!(info.duration, Some(0.4));
    assert_eq!(info.streams[0].bitrate, Some(65480));
}

#[test]
fn reads_every_fragment_of_a_file() {
    let info = read("fragmented.mp4");
    let details = mp4(&info);
    assert!(details.fragmented && details.all_fragments_read && details.fast_start);
    assert_eq!(details.major_brand.as_deref(), Some("iso5"));
    assert_eq!(info.duration, Some(1.08));
    assert!(info.duration_exact);
    assert_eq!(info.start_time, Some(0.0));
    assert_eq!(info.bitrate, Some(140_037));
    let video = &info.streams[0];
    assert_eq!(
        (video.start_pts, video.duration_ts),
        (Some(1024), Some(12800))
    );
    assert_eq!(video.start_time, Some(0.08));
    assert_eq!(video.bitrate, Some(67512));
    // ffprobe gives no nb_frames: it counts the samples of `moov` only.
    assert_eq!(video.frame_count, Some(25));
    assert_eq!(video.size, Some(8439));
    let v = video.video().unwrap();
    assert_eq!((v.frame_rate, v.base_frame_rate), (q(25, 1), q(25, 1)));
    assert_eq!(v.variable_frame_rate, Some(false));
    let audio = &info.streams[1];
    assert_eq!((audio.start_pts, audio.duration_ts), (Some(0), Some(51840)));
    assert_eq!(audio.bitrate, Some(59178));
    assert_eq!((audio.frame_count, audio.size), (Some(48), Some(7989)));
}

#[test]
fn reads_the_first_fragment_of_a_source() {
    let options = ReadVideoInfoOptions::default();
    for name in ["fragmented.mp4", "fragmented-sidx.mp4"] {
        let (info, _) = read_remote(name, &options);
        assert!(!mp4(&info).all_fragments_read, "{name}");
        let video = &info.streams[0];
        assert_eq!(video.frame_count, None, "{name}");
        assert_eq!(video.size, None, "{name}");
        // The duration of the file comes from the mfra box or the sidx
        // box.
        assert_eq!(info.duration, Some(1.08), "{name}");
        assert!(info.duration_exact, "{name}");
        assert_eq!(video.video().unwrap().frame_rate, q(25, 1));

        // With `scan`, every fragment.
        let scan = ReadVideoInfoOptions {
            scan: true,
            ..ReadVideoInfoOptions::default()
        };
        let (info, _) = read_remote(name, &scan);
        assert!(mp4(&info).all_fragments_read, "{name}");
        assert_eq!(info.streams[0].frame_count, Some(25), "{name}");
        assert_eq!(info.streams[1].frame_count, Some(48), "{name}");
        let forward = read_forward(name, &scan);
        assert_eq!(forward.streams[0].frame_count, Some(25), "{name}");
    }
}

#[test]
fn a_forward_stream_scans_after_the_first_samples_of_many_tracks() {
    // 20 fragmented video tracks whose first samples of 8 KiB fill more
    // blocks than the forward-only input keeps. The walk over the boxes
    // must go on after the first `mdat` box without reading its header
    // again.
    const TRACKS: u32 = 20;
    const SAMPLE: u32 = 8 << 10;
    fn fragment(sequence: u32) -> Vec<u8> {
        let traf_len = |id: u32, data_offset: u32| {
            let tfhd = boxed(b"tfhd", &[&[0, 2, 0, 0][..], &id.to_be_bytes()].concat());
            let trun = boxed(
                b"trun",
                &[
                    &[0, 0, 2, 1, 0, 0, 0, 1][..],
                    &data_offset.to_be_bytes(),
                    &SAMPLE.to_be_bytes(),
                ]
                .concat(),
            );
            boxed(b"traf", &[tfhd, trun].concat())
        };
        let mfhd = boxed(b"mfhd", &[&[0; 4][..], &sequence.to_be_bytes()].concat());
        let moof_len = boxed(
            b"moof",
            &[
                mfhd.clone(),
                (1..=TRACKS).flat_map(|id| traf_len(id, 0)).collect(),
            ]
            .concat(),
        )
        .len() as u32;
        let trafs: Vec<u8> = (1..=TRACKS)
            .flat_map(|id| traf_len(id, moof_len + 8 + (id - 1) * SAMPLE))
            .collect();
        let moof = boxed(b"moof", &[mfhd, trafs].concat());
        let mdat = boxed(b"mdat", &vec![sequence as u8; (TRACKS * SAMPLE) as usize]);
        [moof, mdat].concat()
    }
    let empty = [
        boxed(b"stts", &[0; 8]),
        boxed(b"stsc", &[0; 8]),
        boxed(b"stsz", &[0; 12]),
        boxed(b"stco", &[0; 8]),
    ]
    .concat();
    let traks: Vec<u8> = (1..=TRACKS).flat_map(|id| video_trak(id, &empty)).collect();
    let trexs: Vec<u8> = (1..=TRACKS)
        .flat_map(|id| {
            boxed(
                b"trex",
                &[
                    &[0; 4][..],
                    &id.to_be_bytes(),
                    &[0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0],
                ]
                .concat(),
            )
        })
        .collect();
    let data = [
        boxed(b"ftyp", b"isom\0\0\0\0isom"),
        boxed(b"moov", &[traks, boxed(b"mvex", &trexs)].concat()),
        fragment(1),
        fragment(2),
    ]
    .concat();
    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let file = read_video_info(&data, &options).unwrap().unwrap();
    assert!(mp4(&file).all_fragments_read);
    assert_eq!(file.streams.len(), TRACKS as usize);
    assert_eq!(file.streams[0].frame_count, Some(2));
    let mut source = ForwardSource::new(data.as_slice()).with_block_size(4096);
    let forward = read_video_info_source(&mut source, &options)
        .unwrap()
        .unwrap();
    assert_eq!(forward, file);
}

#[test]
fn reads_the_first_fragment_with_a_covering_segment_index() {
    // As FFmpeg: the sidx boxes cover the file, so only the first fragment
    // is read, also from a file.
    let info = read("fragmented-sidx.mp4");
    assert!(!mp4(&info).all_fragments_read);
    assert_eq!(info.duration, Some(1.08));
    assert_eq!(info.bitrate, Some(141_162));
    let video = &info.streams[0];
    assert_eq!(
        (video.start_pts, video.duration_ts),
        (Some(1024), Some(12800))
    );
    // ffprobe: the bytes of the first fragment over the sidx duration.
    assert_eq!(video.bitrate, Some(27592));
    assert_eq!(info.streams[1].bitrate, Some(17889));
    assert_eq!(info.streams[1].duration_ts, Some(51840));
}

#[test]
fn reads_an_init_segment() {
    let info = read("init.mp4");
    assert!(mp4(&info).fragmented);
    assert!(mp4(&info).all_fragments_read);
    assert_eq!(info.duration, None);
    let video = &info.streams[0];
    assert_eq!(video.frame_count, Some(0));
    assert_eq!(video.start_pts, None);
    assert_eq!(video.duration_ts, Some(0));
    assert_eq!(video.profile.as_deref(), Some("High"));
    let audio = &info.streams[1];
    // The esds bit rate, as ffprobe.
    assert_eq!(audio.bitrate, Some(64000));
    assert_eq!(audio.frame_count, Some(0));
}

#[test]
fn reads_an_m4a_with_a_cover() {
    let info = read("cover.m4a");
    assert_eq!(info.format, VideoFormat::Mp4);
    assert_eq!(info.mime_type, "audio/mp4");
    assert_eq!(info.codecs.as_deref(), Some("mp4a.40.2"));
    assert_eq!(info.video, None);
    assert_eq!(info.audio, Some(0));
    for (key, value) in [
        ("major_brand", "M4A "),
        ("title", "Song"),
        ("artist", "Singer"),
        ("album", "Album"),
        ("genre", "Pop"),
        ("track", "3/10"),
    ] {
        assert_eq!(info.tags.get(key), Some(value), "{key}");
    }
    let cover = &info.streams[1];
    assert_eq!(cover.kind(), StreamKind::Video);
    assert!(cover.disposition.attached_picture);
    assert!(!cover.disposition.default);
    assert_eq!(cover.codec.as_deref(), Some("png"));
    assert_eq!(cover.codec_tag, None);
    assert_eq!(cover.time_base, q(1, 90000));
    assert_eq!((cover.start_pts, cover.duration_ts), (Some(0), Some(90000)));
    let v = cover.video().unwrap();
    assert_eq!((v.width, v.height), (Some(32), Some(32)));
    assert_eq!(v.pixel_format.as_deref(), Some("rgb24"));
    assert_eq!(v.base_frame_rate, q(90000, 1));
    let attachment = cover.attachment.as_ref().unwrap();
    assert_eq!(
        (attachment.mime_type.as_str(), attachment.size),
        ("image/png", 119)
    );
    assert_eq!(attachment.data, None);
    let options = ReadVideoInfoOptions {
        attachment_data: true,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_with("cover.m4a", &options);
    let data = info.streams[1]
        .attachment
        .as_ref()
        .unwrap()
        .data
        .as_ref()
        .unwrap();
    assert!(data.starts_with(b"\x89PNG"));
    assert_eq!(
        info.streams[0].audio().unwrap().channel_layout.as_deref(),
        Some("mono")
    );
}

#[test]
fn tells_explicit_parametric_stereo_from_mp3_on_mp4() {
    // Replace the AudioSpecificConfig of the AAC stream (5 bytes) with a
    // config of the same size. ffprobe values of the changed files.
    let original = data("cover.m4a");
    let esds = original.windows(4).position(|w| w == b"esds").unwrap();
    let dsi = esds
        + original[esds..]
            .windows(4)
            .position(|w| w == [5, 0x80, 0x80, 0x80])
            .unwrap()
        + 5;
    assert_eq!(&original[dsi..dsi + 5], b"\x11\x88\x56\xe5\x00");
    let read = |config: &[u8]| {
        let mut data = original.clone();
        data[dsi..dsi + 5].copy_from_slice(config);
        read_video_info(&data, &ReadVideoInfoOptions::default())
            .unwrap()
            .unwrap()
    };
    // Explicit PS (AOT 29) over AAC LC at 24 kHz mono, with SBR to 48 kHz.
    let info = read(b"\xeb\x09\x88\x00\x00");
    let stream = &info.streams[0];
    assert_eq!(stream.codec.as_deref(), Some("aac"));
    let audio = stream.audio().unwrap();
    assert_eq!(audio.sample_rate, Some(48000));
    assert_eq!(audio.channel_layout.as_deref(), Some("stereo"));
    // The old MP3onMP4 draft also uses AOT 29.
    let info = read(b"\xe9\x93\x00\x00\x00");
    assert_eq!(info.streams[0].codec.as_deref(), Some("mp3on4"));
}

#[test]
fn reads_a_3gp() {
    let info = read("h263-amr.3gp");
    assert_eq!(info.format, VideoFormat::ThreeGp);
    assert_eq!(info.mime_type, "video/3gpp");
    assert_eq!(info.codecs.as_deref(), Some("s263,samr"));
    assert_eq!(info.bitrate, Some(264_872));
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("h263"));
    assert_eq!(video.bitrate, Some(240_088));
    let v = video.video().unwrap();
    assert_eq!((v.width, v.height), (Some(176), Some(144)));
    assert_eq!(v.pixel_format.as_deref(), Some("yuv420p"));
    assert_eq!(v.frame_rate, q(15, 1));
    let audio = &info.streams[1];
    assert_eq!(audio.codec.as_deref(), Some("amr_nb"));
    assert_eq!((audio.bitrate, audio.frame_count), (Some(12974), Some(51)));
    let a = audio.audio().unwrap();
    assert_eq!((a.sample_rate, a.channels), (Some(8000), Some(1)));
}

#[test]
fn reads_hdr10_from_the_first_packet() {
    let info = read("hevc-hdr10.mp4");
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("hevc"));
    assert_eq!(video.codec_tag.as_deref(), Some("hvc1"));
    assert_eq!(video.profile.as_deref(), Some("Main 10"));
    assert_eq!(video.codec_string.as_deref(), Some("hvc1.2.4.L30.90"));
    assert_eq!(video.bitrate, Some(44696));
    let v = video.video().unwrap();
    assert_eq!(v.pixel_format.as_deref(), Some("yuv420p10le"));
    assert_eq!(v.color_transfer, Some("smpte2084"));
    assert_eq!(v.color_primaries, Some("bt2020"));
    assert_eq!(v.hdr_formats, [anyfiles_video::HdrFormat::Hdr10]);
    let md = v.mastering_display.unwrap();
    assert_eq!((md.min_luminance, md.max_luminance), (0.0001, 1000.0));
    assert_eq!(
        v.content_light_level.map(|c| (c.max_cll, c.max_fall)),
        Some((1000, 400))
    );
}

#[test]
fn reads_av1_vp9_opus_and_flac() {
    let info = read("av1.mp4");
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("av1"));
    assert_eq!(video.profile.as_deref(), Some("Main"));
    assert_eq!(
        (video.duration_ts, video.bitrate),
        (Some(5120), Some(19120))
    );
    assert_eq!(
        video.video().unwrap().pixel_format.as_deref(),
        Some("yuv420p")
    );

    let info = read("vp9.mp4");
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("vp9"));
    assert_eq!(video.codec_tag.as_deref(), Some("vp09"));
    assert_eq!(video.profile.as_deref(), Some("Profile 0"));
    assert_eq!(video.bitrate, Some(83968));

    let info = read("opus-flac.mp4");
    assert_eq!(info.mime_type, "audio/mp4");
    assert_eq!(info.codecs.as_deref(), Some("opus,flac"));
    let opus = &info.streams[0];
    assert_eq!(opus.codec.as_deref(), Some("opus"));
    assert_eq!(opus.codec_tag.as_deref(), Some("Opus"));
    assert_eq!((opus.bitrate, opus.frame_count), (Some(38271), Some(51)));
    let flac = &info.streams[1];
    assert_eq!(flac.codec.as_deref(), Some("flac"));
    assert_eq!((flac.bitrate, flac.frame_count), (Some(105_848), Some(11)));
    assert!(!flac.disposition.default);
    assert_eq!(
        flac.audio().unwrap().channel_layout.as_deref(),
        Some("mono")
    );
}

#[test]
fn reads_mpeg4_mp3_and_timed_text() {
    let info = read("mpeg4-mp3-text.mp4");
    assert_eq!(info.codecs.as_deref(), Some("mp4v.20.1,mp4a.6B"));
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("mpeg4"));
    assert_eq!(video.profile.as_deref(), Some("Simple Profile"));
    assert_eq!(video.level_idc, Some(1));
    assert_eq!(video.bitrate, Some(236_152));
    let audio = &info.streams[1];
    // objectTypeIndication 0x6B.
    assert_eq!(audio.codec.as_deref(), Some("mp3"));
    assert_eq!(audio.bitrate, Some(64561));
    assert_eq!(audio.frame_count, Some(43));
    // The udta name of the track; ffprobe does not show it.
    assert_eq!(audio.title.as_deref(), Some("Main audio"));
    assert_eq!(audio.tags.get("title"), None);
    let a = audio.audio().unwrap();
    assert_eq!((a.sample_rate, a.channels), (Some(48000), Some(1)));
    let text = &info.streams[2];
    assert_eq!(text.kind(), StreamKind::Subtitle);
    assert_eq!(text.codec.as_deref(), Some("mov_text"));
    assert_eq!(text.codec_tag.as_deref(), Some("tx3g"));
    assert_eq!(text.codec_string, None);
    assert_eq!(text.time_base, q(1, 1_000_000));
    assert_eq!(
        (text.duration_ts, text.bitrate),
        (Some(1_000_000), Some(128))
    );
    assert_eq!(text.frame_count, Some(3));
    assert_eq!(text.language.as_deref(), Some("fre"));
    assert_eq!(text.language_tag.as_deref(), Some("fr"));
    assert_eq!(text.tags.get("language"), Some("fra"));

    let info = read("alac.m4a");
    let audio = &info.streams[0];
    assert_eq!(audio.codec.as_deref(), Some("alac"));
    assert_eq!(audio.codec_string.as_deref(), Some("alac"));
    assert_eq!((audio.bitrate, audio.frame_count), (Some(142_336), Some(6)));
    assert_eq!(audio.duration_ts, Some(22050));
    let a = audio.audio().unwrap();
    assert_eq!((a.sample_rate, a.channels), (Some(44100), Some(1)));
    assert_eq!(a.channel_layout.as_deref(), Some("mono"));
    assert_eq!(a.bits_per_sample, Some(16));
}

#[test]
fn reads_encrypted_streams() {
    let info = read("encrypted.mp4");
    let video = &info.streams[0];
    assert!(video.encrypted);
    assert_eq!(video.codec.as_deref(), Some("h264"));
    // ffprobe prints the `frma` type; the API keeps the sample entry.
    assert_eq!(video.codec_tag.as_deref(), Some("encv"));
    assert_eq!(video.codec_string.as_deref(), Some("avc1.64000b"));
    let audio = &info.streams[1];
    assert!(audio.encrypted);
    assert_eq!(audio.codec.as_deref(), Some("aac"));
    assert_eq!(audio.codec_tag.as_deref(), Some("enca"));
    assert_eq!(audio.codec_string.as_deref(), Some("mp4a.40.2"));
    assert_eq!(
        audio.audio().unwrap().channel_layout.as_deref(),
        Some("mono")
    );
}

#[test]
fn reads_variable_frame_rates() {
    let info = read("vfr.mp4");
    let video = &info.streams[0];
    assert_eq!(video.duration_ts, Some(17408));
    assert_eq!(video.frame_count, Some(24));
    let v = video.video().unwrap();
    // ffprobe: avg_frame_rate 50/3, r_frame_rate 25/1. MediaInfo: VFR.
    assert_eq!(v.frame_rate, q(50, 3));
    assert_eq!(v.base_frame_rate, q(25, 1));
    assert_eq!(v.variable_frame_rate, Some(true));
}

#[test]
fn reads_a_mov_without_ftyp() {
    let mut data = data("moov-at-end-tmcd.mov");
    data[4..8].copy_from_slice(b"free");
    let info = read_video_info(&data, &ReadVideoInfoOptions::default())
        .unwrap()
        .unwrap();
    assert_eq!(info.format, VideoFormat::Mov);
    assert_eq!(mp4(&info).major_brand, None);
    assert_eq!(info.tags.get("major_brand"), None);
    assert_eq!(info.streams.len(), 3);
    // Without `ftyp`, the handler names are Pascal strings
    // (`!c->isom`), so the name loses its length byte only when the byte
    // is the length.
    assert_eq!(
        info.streams[0].tags.get("handler_name"),
        Some("VideoHandler")
    );
}

#[test]
fn reports_files_without_a_movie() {
    let options = ReadVideoInfoOptions::default();
    // A cut upload: ftyp and the start of mdat.
    let data = data("h263-amr.3gp");
    let error = read_video_info(&data[..20_000], &options)
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code(), "ERR_VIDEO_DECODE");
    assert!(error.to_string().contains("moov box not found"), "{error}");

    // A HEIF image: ftyp heic and meta, no moov.
    let mut heif = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic".to_vec();
    heif.extend_from_slice(b"\0\0\0\x0cmeta\0\0\0\0");
    let error = read_video_info(&heif, &options).unwrap().unwrap_err();
    assert_eq!(error.code(), "ERR_UNSUPPORTED_FORMAT");
    assert_eq!(error.format(), None);
    assert_eq!(
        error.detected(),
        Some(anyfiles::Format::Image(anyfiles::ImageFormat::Heic))
    );

    // A file that is too large for max_header_bytes.
    let options = ReadVideoInfoOptions {
        max_header_bytes: 100,
        ..ReadVideoInfoOptions::default()
    };
    let error = read_video_info(&data, &options).unwrap().unwrap_err();
    assert_eq!(error.code(), "ERR_VIDEO_LIMIT");
    assert_eq!(error.format(), Some(VideoFormat::ThreeGp));
    // The limit is smaller than the `ftyp` box: the format comes from the
    // leading bytes.
    let options = ReadVideoInfoOptions {
        max_header_bytes: 16,
        ..ReadVideoInfoOptions::default()
    };
    let error = read_video_info(&data, &options).unwrap().unwrap_err();
    assert_eq!(error.format(), Some(VideoFormat::ThreeGp));
}

#[test]
fn cut_files_are_truncated() {
    let options = ReadVideoInfoOptions::default();
    let data = data("h264-aac-faststart.mp4");
    let info = read_video_info(&data[..12_000], &options).unwrap().unwrap();
    assert!(info.truncated);
    assert_eq!(info.size, Some(12_000));
    assert_eq!(info.streams[0].frame_count, Some(25));
    // With `scan`, the packets in the input, as `ffprobe -count_packets`.
    let scan = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_video_info(&data[..12_000], &scan).unwrap().unwrap();
    assert_eq!(info.streams[0].frame_count, Some(18));
    assert_eq!(info.streams[1].frame_count, Some(30));

    let data = self::data("fragmented.mp4");
    let info = read_video_info(&data[..12_000], &scan).unwrap().unwrap();
    assert!(info.truncated);
    assert_eq!(info.duration, Some(0.88));
    assert_eq!(info.streams[0].frame_count, Some(20));
    assert_eq!(info.streams[1].frame_count, Some(24));
    assert!(!read("fragmented.mp4").truncated);
}

#[test]
fn options_turn_off_tags_chapters_and_first_packets() {
    let options = ReadVideoInfoOptions {
        tags: false,
        chapters: false,
        first_packets: false,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_with("h264-aac-faststart.mp4", &options);
    assert!(info.tags.is_empty());
    assert!(info.chapters.is_empty());
    assert!(info.streams.iter().all(|s| s.tags.is_empty()));
    let v = info.streams[0].video().unwrap();
    // The values of avcC and stts stay.
    assert_eq!((v.width, v.height), (Some(160), Some(120)));
    assert_eq!(v.frame_rate, q(25, 1));
    assert_eq!(v.closed_captions, None);
    let options = ReadVideoInfoOptions {
        formats: Some(vec![VideoFormat::Mov]),
        ..ReadVideoInfoOptions::default()
    };
    let error = read_video_info_file(path("vp9.mp4"), &options)
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code(), "ERR_UNSUPPORTED_FORMAT");
}

/// A box with `kind` and `body`.
fn boxed(kind: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

/// A `trak` box of a video track with ID `id`. `stbl` has the sample
/// table boxes; without them the track is fragmented.
fn video_trak(id: u32, stbl: &[u8]) -> Vec<u8> {
    let hdlr = boxed(
        b"hdlr",
        &[
            0, 0, 0, 0, 0, 0, 0, 0, b'v', b'i', b'd', b'e', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
    );
    let mdhd = boxed(
        b"mdhd",
        &[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 25, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
    );
    let minf = boxed(b"minf", &boxed(b"stbl", stbl));
    let mdia = boxed(b"mdia", &[mdhd, hdlr, minf].concat());
    let mut tkhd = vec![0, 0, 0, 1];
    tkhd.extend_from_slice(&[0; 8]);
    tkhd.extend_from_slice(&id.to_be_bytes());
    tkhd.extend_from_slice(&[0; 68]);
    boxed(b"trak", &[boxed(b"tkhd", &tkhd), mdia].concat())
}

/// A remote source in memory that counts the bytes that it returns.
struct Counting<'a> {
    data: &'a [u8],
    bytes: u64,
}

impl VideoSource for Counting<'_> {
    fn size(&self) -> Option<u64> {
        Some(self.data.len() as u64)
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Remote
    }

    fn block_size(&self) -> usize {
        4096
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(self.data.len());
        let n = buf.len().min(self.data.len() - start);
        buf[..n].copy_from_slice(&self.data[start..start + n]);
        self.bytes += n as u64;
        Ok(n)
    }
}

#[test]
fn the_probe_size_is_one_total_for_all_tracks() {
    // 32 video tracks, each with one sample of 256 KiB in its own part of
    // `mdat`. As ffprobe `-probesize`, the first-packet step reads at most
    // `probe_size` bytes in total, not `probe_size` bytes for each track.
    const TRACKS: u32 = 32;
    const SAMPLE: u32 = 256 << 10;
    let ftyp = boxed(b"ftyp", b"isom\0\0\0\0isom");
    let traks = |base: u32| -> Vec<u8> {
        (0..TRACKS)
            .flat_map(|i| {
                let offset = base + i * SAMPLE;
                let stbl = [
                    boxed(b"stts", &[0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1]),
                    boxed(
                        b"stsc",
                        &[0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1],
                    ),
                    boxed(
                        b"stsz",
                        &[[0; 4], SAMPLE.to_be_bytes(), [0, 0, 0, 1]].concat(),
                    ),
                    boxed(
                        b"stco",
                        &[&[0, 0, 0, 0, 0, 0, 0, 1][..], &offset.to_be_bytes()].concat(),
                    ),
                ]
                .concat();
                video_trak(i + 1, &stbl)
            })
            .collect()
    };
    let moov_len = boxed(b"moov", &traks(0)).len() as u32;
    let base = ftyp.len() as u32 + moov_len + 8;
    let moov = boxed(b"moov", &traks(base));
    let mdat = boxed(b"mdat", &vec![0; (TRACKS * SAMPLE) as usize]);
    let data = [ftyp, moov, mdat].concat();
    let options = ReadVideoInfoOptions {
        probe_size: 64 << 10,
        ..ReadVideoInfoOptions::default()
    };
    let mut source = Counting {
        data: &data,
        bytes: 0,
    };
    let info = read_video_info_source(&mut source, &options)
        .unwrap()
        .unwrap();
    assert_eq!(info.streams.len(), TRACKS as usize);
    // The headers, and one budget of sample data.
    assert!(
        source.bytes <= base as u64 + (64 << 10) + 8192,
        "{} bytes",
        source.bytes
    );
}

#[test]
fn malformed_files_do_not_panic() {
    let options = ReadVideoInfoOptions {
        scan: true,
        attachment_data: true,
        ..ReadVideoInfoOptions::default()
    };
    let start = Instant::now();
    for &name in FIXTURES {
        let data = data(name);
        let step = (data.len() / 97).max(1);
        for cut in (0..data.len()).step_by(step) {
            let _ = read_video_info(&data[..cut], &options);
        }
        // Flip bytes of the headers (the start and the end of the file).
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        for round in 0..300 {
            let mut copy = data.clone();
            for _ in 0..4 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let len = copy.len();
                let window = len.min(4096);
                let pos = (seed as usize) % window;
                let pos = if round % 2 == 0 { pos } else { len - 1 - pos };
                copy[pos] ^= (seed >> 32) as u8 | 1;
            }
            let _ = read_video_info(&copy, &options);
            let mut source = ForwardSource::new(copy.as_slice()).with_block_size(4096);
            let _ = read_video_info_source(&mut source, &options);
        }
    }
    assert!(start.elapsed() < Duration::from_secs(120));
}

#[test]
fn huge_counts_do_not_hang() {
    // A track whose stsz claims 2^32 - 1 samples of 1 byte in one chunk
    // of 2^32 - 1 samples, and a trun of 2^32 - 1 samples without
    // per-sample fields.
    fn boxed(kind: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }
    let stbl = [
        boxed(
            b"stts",
            &[0, 0, 0, 0, 0, 0, 0, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 1],
        ),
        boxed(
            b"stsc",
            &[
                0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 1,
            ],
        ),
        boxed(b"stsz", &[0, 0, 0, 0, 0, 0, 0, 1, 0xFF, 0xFF, 0xFF, 0xFF]),
        boxed(b"stco", &[0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0]),
    ]
    .concat();
    let hdlr = boxed(
        b"hdlr",
        &[
            0, 0, 0, 0, 0, 0, 0, 0, b'v', b'i', b'd', b'e', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
    );
    let mdhd = boxed(
        b"mdhd",
        &[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 25, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
    );
    let minf = boxed(b"minf", &boxed(b"stbl", &stbl));
    let mdia = boxed(b"mdia", &[mdhd, hdlr, minf].concat());
    let mut tkhd = vec![0, 0, 0, 1];
    tkhd.extend_from_slice(&[0; 8]);
    tkhd.extend_from_slice(&1u32.to_be_bytes());
    tkhd.extend_from_slice(&[0; 68]);
    let trak = boxed(b"trak", &[boxed(b"tkhd", &tkhd), mdia].concat());
    let trex = boxed(
        b"trex",
        &[
            0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0,
        ],
    );
    let moov = boxed(b"moov", &[trak, boxed(b"mvex", &trex)].concat());
    let tfhd = boxed(b"tfhd", &[0, 2, 0, 0, 0, 0, 0, 1]);
    let trun = boxed(b"trun", &[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
    let moof = boxed(b"moof", &boxed(b"traf", &[tfhd, trun].concat()));
    let data = [
        boxed(b"ftyp", b"isom\0\0\0\0isom"),
        moov,
        moof,
        boxed(b"mdat", &[0; 64]),
    ]
    .concat();
    let start = Instant::now();
    for scan in [false, true] {
        let options = ReadVideoInfoOptions {
            scan,
            ..ReadVideoInfoOptions::default()
        };
        let info = read_video_info(&data, &options).unwrap().unwrap();
        assert_eq!(info.streams.len(), 1);
    }
    assert!(start.elapsed() < Duration::from_secs(20));
}
