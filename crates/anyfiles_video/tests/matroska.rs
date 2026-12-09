//! Tests of the Matroska and WebM demuxer with the fixtures of
//! `tests/fixtures/matroska`. See its README for how the files were made.
//! The expected values come from ffprobe 7.0.2, and the
//! `variable_frame_rate` values from MediaInfo, unless a comment says
//! otherwise.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyfiles_video::{
    ChromaSubsampling, ColorRange, ContainerDetails, FieldOrder, ForwardSource, HdrFormat,
    LocalSource, Rational, ReadVideoInfoOptions, SourceKind, Stream, StreamKind, VideoFormat,
    VideoInfo, VideoSource, read_video_info, read_video_info_file, read_video_info_source,
};

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/matroska")
        .join(name)
}

fn data(name: &str) -> Vec<u8> {
    let data = std::fs::read(path(name)).unwrap();
    assert!(
        !data.starts_with(b"version https://git-lfs"),
        "run `git lfs pull` to fetch {name}"
    );
    data
}

fn q(numerator: i64, denominator: i64) -> Option<Rational> {
    Rational::new(numerator, denominator)
}

/// A remote source in memory that counts its reads.
struct Remote<'a> {
    data: &'a [u8],
    reads: u32,
}

impl VideoSource for Remote<'_> {
    fn size(&self) -> Option<u64> {
        Some(self.data.len() as u64)
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Remote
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

fn read_with(name: &str, options: &ReadVideoInfoOptions) -> VideoInfo {
    read_video_info(&data(name), options).unwrap().unwrap()
}

fn read(name: &str) -> VideoInfo {
    read_with(name, &ReadVideoInfoOptions::default())
}

/// Reads `name` from bytes, from a file, from a remote source, and from a
/// forward-only stream, checks that every input gives the same result,
/// and returns it with the number of remote reads.
fn read_all(name: &str, options: &ReadVideoInfoOptions) -> (VideoInfo, u32) {
    let bytes = data(name);
    let info = read_video_info(&bytes, options).unwrap().unwrap();
    let file = read_video_info_file(path(name), options).unwrap().unwrap();
    assert_eq!(file, info, "{name}: file");
    let mut local = LocalSource(anyfiles::source::FileSource::open(path(name)).unwrap());
    let local = read_video_info_source(&mut local, options)
        .unwrap()
        .unwrap();
    assert_eq!(local, info, "{name}: local source");
    let mut remote = Remote {
        data: &bytes,
        reads: 0,
    };
    let from_remote = read_video_info_source(&mut remote, options)
        .unwrap()
        .unwrap();
    assert_eq!(from_remote, info, "{name}: remote");
    for block_size in [4096, 1 << 18] {
        let mut forward = ForwardSource::new(bytes.as_slice()).with_block_size(block_size);
        let mut from_forward = read_video_info_source(&mut forward, options)
            .unwrap()
            .unwrap();
        // A forward-only stream knows its size only at its end.
        if from_forward.size.is_none() {
            from_forward.size = info.size;
            from_forward.bitrate = info.bitrate;
        }
        assert_eq!(from_forward, info, "{name}: forward {block_size}");
    }
    (info, remote.reads)
}

fn tags(stream: &Stream) -> Vec<(&str, &str)> {
    stream.tags.iter().collect()
}

#[test]
fn reads_vp9_opus_webm() {
    let (info, reads) = read_all("vp9-opus.webm", &ReadVideoInfoOptions::default());
    assert_eq!(reads, 1);
    assert_eq!(info.format, VideoFormat::Webm);
    assert_eq!(info.format_long_name, "Matroska / WebM");
    assert_eq!(info.mime_type, "video/webm");
    assert_eq!(info.size, Some(22553));
    assert_eq!(info.duration, Some(1.008));
    assert!(info.duration_exact);
    assert_eq!(info.start_time, Some(-0.007));
    assert_eq!(info.bitrate, Some(178_992));
    assert!(!info.truncated);
    assert_eq!(info.codecs.as_deref(), Some("vp09.00.10.08,opus"));
    assert_eq!(
        info.details,
        ContainerDetails::Matroska(anyfiles_video::MatroskaDetails {
            doc_type: "webm".into(),
            doc_type_version: 4,
            muxing_app: Some("Lavf61.1.100".into()),
            writing_app: Some("Lavf61.1.100".into()),
        })
    );
    assert_eq!(
        info.tags.iter().collect::<Vec<_>>(),
        [("ENCODER", "Lavf61.1.100")]
    );
    assert_eq!(info.creation_time, None);

    let video = &info.streams[0];
    assert_eq!((video.index, video.id), (0, Some(1)));
    assert_eq!(video.codec.as_deref(), Some("vp9"));
    assert_eq!(video.codec_long_name, Some("Google VP9"));
    assert_eq!(video.codec_tag.as_deref(), Some("V_VP9"));
    assert_eq!(video.profile.as_deref(), Some("Profile 0"));
    assert_eq!(video.level, None);
    assert_eq!(video.time_base, q(1, 1000));
    assert_eq!((video.start_time, video.start_pts), (Some(0.0), Some(0)));
    // The DURATION tag (§5: ffprobe gives no stream duration).
    assert_eq!(video.duration, Some(1.0));
    assert_eq!(video.language, None);
    assert!(!video.disposition.default);
    assert_eq!(
        tags(video),
        [
            ("ENCODER", "Lavc61.3.100 libvpx-vp9"),
            ("DURATION", "00:00:01.000000000")
        ]
    );
    let v = video.video().unwrap();
    assert_eq!((v.width, v.height), (Some(160), Some(120)));
    assert_eq!(v.sample_aspect_ratio, q(1, 1));
    assert_eq!(v.display_aspect_ratio, q(4, 3));
    assert_eq!(v.frame_rate, q(25, 1));
    assert_eq!(v.base_frame_rate, q(25, 1));
    assert_eq!(v.variable_frame_rate, Some(false));
    assert_eq!(v.bit_depth, Some(8));
    assert_eq!(v.chroma_subsampling, Some(ChromaSubsampling::Yuv420));
    assert_eq!(v.pixel_format.as_deref(), Some("yuv420p"));
    assert_eq!(v.color_range, Some(ColorRange::Tv));
    assert_eq!(v.has_b_frames, Some(false));
    assert_eq!(v.field_order, Some(FieldOrder::Progressive));

    let audio = &info.streams[1];
    assert_eq!((audio.index, audio.id), (1, Some(2)));
    assert_eq!(audio.codec.as_deref(), Some("opus"));
    assert_eq!(audio.codec_tag.as_deref(), Some("A_OPUS"));
    assert_eq!(audio.codec_string.as_deref(), Some("opus"));
    assert_eq!(
        (audio.start_time, audio.start_pts),
        (Some(-0.007), Some(-7))
    );
    assert_eq!(audio.duration, Some(1.008));
    let a = audio.audio().unwrap();
    assert_eq!(a.sample_rate, Some(48000));
    assert_eq!(a.channels, Some(2));
    assert_eq!(a.channel_layout.as_deref(), Some("stereo"));
    assert_eq!(a.bits_per_sample, None);
    assert_eq!(info.video, Some(0));
    assert_eq!(info.audio, Some(1));
}

#[test]
fn reads_vp8_vorbis_webm() {
    let (info, _) = read_all("vp8-vorbis.webm", &ReadVideoInfoOptions::default());
    assert_eq!(info.duration, Some(1.003));
    assert_eq!(info.start_time, Some(0.0));
    assert_eq!(info.bitrate, Some(216_239));
    assert_eq!(info.codecs.as_deref(), Some("vp8,vorbis"));
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("vp8"));
    assert_eq!(video.profile.as_deref(), Some("0"));
    assert_eq!(video.start_pts, Some(3));
    let v = video.video().unwrap();
    assert_eq!((v.frame_rate, v.base_frame_rate), (q(25, 1), q(25, 1)));
    assert_eq!(v.variable_frame_rate, Some(false));
    assert_eq!(v.color_range, None);
    let audio = &info.streams[1];
    assert_eq!(audio.codec.as_deref(), Some("vorbis"));
    assert_eq!(audio.start_pts, Some(0));
    let a = audio.audio().unwrap();
    assert_eq!((a.sample_rate, a.channels), (Some(48000), Some(2)));
}

#[test]
fn reads_subtitles_chapters_and_attachments() {
    let (info, _) = read_all("h264-aac-subs.mkv", &ReadVideoInfoOptions::default());
    assert_eq!(info.format, VideoFormat::Matroska);
    assert_eq!(info.mime_type, "video/x-matroska");
    assert_eq!(info.duration, Some(1.021));
    assert_eq!(info.start_time, Some(-0.021));
    assert_eq!(info.bitrate, Some(137_128));
    assert_eq!(
        info.tags.iter().collect::<Vec<_>>(),
        [
            ("title", "Matroska sample"),
            ("ARTIST", "anyfiles"),
            ("ENCODER", "Lavf61.1.100")
        ]
    );
    assert_eq!(info.chapters.len(), 2);
    let chapter = &info.chapters[1];
    assert_eq!(chapter.id, 2);
    assert_eq!((chapter.start, chapter.end), (0.4, 1.0));
    assert_eq!(chapter.title.as_deref(), Some("Main part"));
    assert_eq!(
        chapter.tags.iter().collect::<Vec<_>>(),
        [("title", "Main part")]
    );

    let kinds: Vec<_> = info.streams.iter().map(Stream::kind).collect();
    assert_eq!(
        kinds,
        [
            StreamKind::Video,
            StreamKind::Audio,
            StreamKind::Subtitle,
            StreamKind::Subtitle,
            StreamKind::Attachment,
            StreamKind::Video
        ]
    );
    let video = &info.streams[0];
    assert_eq!(video.codec_tag.as_deref(), Some("V_MPEG4/ISO/AVC"));
    assert_eq!(video.codec_string.as_deref(), Some("avc1.64000b"));
    assert_eq!(video.profile.as_deref(), Some("High"));
    assert_eq!(video.level_idc, Some(11));
    let v = video.video().unwrap();
    assert_eq!(v.has_b_frames, Some(true));
    assert_eq!((v.frame_rate, v.base_frame_rate), (q(25, 1), q(25, 1)));
    assert_eq!(v.variable_frame_rate, Some(false));

    let audio = &info.streams[1];
    assert_eq!(audio.codec_string.as_deref(), Some("mp4a.40.2"));
    assert_eq!(audio.profile.as_deref(), Some("LC"));
    assert_eq!(audio.language.as_deref(), Some("fre"));
    assert_eq!(audio.language_tag.as_deref(), Some("fr"));
    assert_eq!(audio.title.as_deref(), Some("French audio"));
    assert_eq!(audio.start_pts, Some(-21));
    assert_eq!(
        tags(audio)[..2],
        [("language", "fre"), ("title", "French audio")]
    );

    let srt = &info.streams[2];
    assert_eq!(srt.codec.as_deref(), Some("subrip"));
    assert_eq!(srt.codec_long_name, Some("SubRip subtitle"));
    assert_eq!(srt.codec_tag.as_deref(), Some("S_TEXT/UTF8"));
    assert_eq!(srt.codec_string, None);
    assert_eq!(srt.language.as_deref(), Some("eng"));
    assert!(srt.disposition.default);
    // ffprobe: no packet before the end of the probe; the start of the file.
    assert_eq!(srt.start_pts, Some(-21));
    assert_eq!(srt.duration, Some(0.9));
    let ass = &info.streams[3];
    assert_eq!(ass.codec.as_deref(), Some("ass"));
    assert_eq!(ass.language.as_deref(), Some("ger"));

    let font = &info.streams[4];
    assert_eq!(font.codec.as_deref(), Some("ttf"));
    assert_eq!(font.time_base, q(1, 90000));
    assert_eq!(
        tags(font),
        [
            ("filename", "sample.ttf"),
            ("mimetype", "application/x-truetype-font")
        ]
    );
    let attachment = font.attachment.as_ref().unwrap();
    assert_eq!(attachment.file_name.as_deref(), Some("sample.ttf"));
    assert_eq!(attachment.mime_type, "application/x-truetype-font");
    assert_eq!(attachment.size, 46);
    assert_eq!(attachment.data, None);

    let cover = &info.streams[5];
    assert_eq!(cover.codec.as_deref(), Some("mjpeg"));
    assert!(cover.disposition.attached_picture);
    let c = cover.video().unwrap();
    assert_eq!((c.width, c.height), (Some(64), Some(48)));
    assert_eq!(cover.attachment.as_ref().unwrap().size, 1979);
    assert_eq!(info.video, Some(0));

    let options = ReadVideoInfoOptions {
        attachment_data: true,
        ..ReadVideoInfoOptions::default()
    };
    let with_data = read_with("h264-aac-subs.mkv", &options);
    let font = with_data.streams[4].attachment.as_ref().unwrap();
    assert!(font.data.as_ref().unwrap().starts_with(b"\0\x01\0\0"));
    let cover = with_data.streams[5].attachment.as_ref().unwrap();
    assert!(cover.data.as_ref().unwrap().starts_with(&[0xFF, 0xD8]));

    let options = ReadVideoInfoOptions {
        tags: false,
        chapters: false,
        ..ReadVideoInfoOptions::default()
    };
    let bare = read_with("h264-aac-subs.mkv", &options);
    assert!(bare.tags.is_empty() && bare.chapters.is_empty());
    assert!(bare.streams.iter().all(|s| s.tags.is_empty()));
    // The statistics tags still give the durations.
    assert_eq!(bare.streams[1].duration, Some(1.021));
}

#[test]
fn reads_hdr10() {
    let (info, _) = read_all("hevc-hdr10.mkv", &ReadVideoInfoOptions::default());
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("hevc"));
    assert_eq!(video.profile.as_deref(), Some("Main 10"));
    assert_eq!(video.level_idc, Some(30));
    let v = video.video().unwrap();
    assert_eq!(v.pixel_format.as_deref(), Some("yuv420p10le"));
    assert_eq!(v.color_primaries, Some("bt2020"));
    assert_eq!(v.color_transfer, Some("smpte2084"));
    assert_eq!(v.color_space, Some("bt2020nc"));
    assert_eq!(v.color_range, Some(ColorRange::Tv));
    let md = v.mastering_display.unwrap();
    assert_eq!(md.red, (0.68, 0.32));
    assert_eq!(md.green, (0.265, 0.69));
    assert_eq!(md.blue, (0.15, 0.06));
    assert_eq!(md.white_point, (0.3127, 0.329));
    assert_eq!((md.min_luminance, md.max_luminance), (0.0001, 1000.0));
    let cll = v.content_light_level.unwrap();
    assert_eq!((cll.max_cll, cll.max_fall), (1000, 400));
    assert_eq!(v.hdr_formats, [HdrFormat::Hdr10]);
    assert_eq!((v.frame_rate, v.base_frame_rate), (q(25, 1), q(25, 1)));
    assert_eq!(v.variable_frame_rate, Some(false));
}

#[test]
fn reads_flags_and_rates_without_default_duration() {
    let (info, _) = read_all("flags.mkv", &ReadVideoInfoOptions::default());
    assert_eq!(info.duration, Some(1.023));
    assert_eq!(info.start_time, Some(-0.023));
    let video = &info.streams[0];
    assert!(video.disposition.default);
    // `Language` und: no language.
    assert_eq!(video.language, None);
    let v = video.video().unwrap();
    // §5 test case: 30000/1001 H.264 in Matroska without DefaultDuration.
    assert_eq!(v.frame_rate, q(1000, 33));
    assert_eq!(v.base_frame_rate, q(30000, 1001));
    assert_eq!(v.guessed_frame_rate, q(30000, 1001));
    assert_eq!(v.variable_frame_rate, Some(false));

    let first = &info.streams[1];
    assert!(first.disposition.default && first.disposition.original);
    assert_eq!(first.language.as_deref(), Some("eng"));
    let second = &info.streams[2];
    let d = second.disposition;
    assert!(!d.default && d.dub && d.comment && d.visual_impaired && !d.original);
    assert_eq!(second.language.as_deref(), Some("jpn"));
    assert_eq!(second.language_tag.as_deref(), Some("ja"));
    assert_eq!(second.audio().unwrap().sample_rate, Some(44100));
    assert_eq!(second.start_pts, Some(-23));
    let subtitle = &info.streams[3];
    let d = subtitle.disposition;
    assert!(d.forced && d.hearing_impaired && d.descriptions && !d.default);
    // The analysis window reads past the first subtitle packet.
    assert_eq!(subtitle.start_pts, Some(100));
}

#[test]
fn reads_hevc_without_default_duration() {
    let (info, _) = read_all("hevc-2997.mkv", &ReadVideoInfoOptions::default());
    let v = info.streams[0].video().unwrap();
    // §5 test case: HEVC blocks without DefaultDuration get 1/F from the
    // VPS/SPS timing, with no parser.
    assert_eq!(v.frame_rate, q(1000, 33));
    assert_eq!(v.base_frame_rate, q(30000, 1001));
    assert_eq!(v.variable_frame_rate, Some(false));
    assert_eq!(v.has_b_frames, Some(true));
}

#[test]
fn reads_vfw_and_acm_tracks() {
    let (info, _) = read_all("vfw-acm.mkv", &ReadVideoInfoOptions::default());
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("msmpeg4v2"));
    assert_eq!(video.codec_tag.as_deref(), Some("V_MS/VFW/FOURCC"));
    let v = video.video().unwrap();
    assert_eq!((v.width, v.height), (Some(160), Some(120)));
    assert_eq!((v.frame_rate, v.base_frame_rate), (q(25, 1), q(25, 1)));
    let audio = &info.streams[1];
    assert_eq!(audio.codec.as_deref(), Some("adpcm_ms"));
    assert_eq!(audio.codec_tag.as_deref(), Some("A_MS/ACM"));
    // The bit rate of the WAVEFORMATEX header.
    assert_eq!(audio.bitrate, Some(128_000));
    let a = audio.audio().unwrap();
    assert_eq!((a.sample_rate, a.channels), (Some(22050), Some(2)));
    // ffprobe: channel_layout unknown.
    assert_eq!(a.channel_layout, None);
}

#[test]
fn reads_content_encodings() {
    let (info, _) = read_all("encodings.mkv", &ReadVideoInfoOptions::default());
    let video = &info.streams[0];
    // The frames lack their first two bytes; the SPS comes from the
    // CodecPrivate and the B-frames from the frames.
    assert_eq!(video.profile.as_deref(), Some("High"));
    assert_eq!(video.video().unwrap().has_b_frames, Some(true));
    assert_eq!(video.video().unwrap().frame_rate, q(30000, 1001));
    // The zlib CodecPrivate gives the AAC profile.
    let audio = &info.streams[1];
    assert_eq!(audio.profile.as_deref(), Some("LC"));
    assert_eq!(audio.codec_string.as_deref(), Some("mp4a.40.2"));
    assert_eq!(
        audio.audio().unwrap().channel_layout.as_deref(),
        Some("mono")
    );
    assert!(!audio.encrypted);
}

#[test]
fn reads_mkvmerge_features() {
    let (info, _) = read_all("features.mkv", &ReadVideoInfoOptions::default());
    // ffprobe gives no duration: the file has no Info Duration. §5: the
    // DURATION statistics tags.
    assert_eq!(info.duration, Some(1.021));
    assert!(info.duration_exact);
    // 2024-05-06T07:08:09.123Z.
    assert_eq!(info.creation_time, Some(1_714_979_289_123));
    assert_eq!(info.timecode.as_deref(), Some("01:00:00:00"));
    assert_eq!(
        info.tags.iter().collect::<Vec<_>>(),
        [
            ("title", "Matroska sample"),
            ("ARTIST", "anyfiles"),
            ("creation_time", "2024-05-06T07:08:09.123000Z"),
            ("ENCODER", "Lavf61.1.100"),
            ("MOVIE/TITLE-fre", "Le titre"),
            ("MOVIE/TITLE-fre/SORT_WITH-fre", "Titre"),
            ("TIMECODE", "01:00:00:00"),
        ]
    );
    let ContainerDetails::Matroska(details) = &info.details else {
        panic!("{:?}", info.details);
    };
    assert_eq!(
        details.writing_app.as_deref(),
        Some("mkvmerge v80.0 ('Roundabout') 64-bit")
    );
    assert_eq!(
        info.chapters[0].tags.iter().collect::<Vec<_>>(),
        [("title", "Intro"), ("ARTIST", "Chapter artist")]
    );

    let video = &info.streams[0];
    assert_eq!(video.frame_count, Some(25));
    assert_eq!(video.size, Some(5011));
    assert_eq!(video.bitrate, Some(40088));
    assert_eq!(video.duration, Some(1.0));
    let t = tags(video);
    assert_eq!(
        t[..3],
        [
            ("stereo_mode", "left_right"),
            ("BPS", "40088"),
            ("BPS-eng", "40088")
        ]
    );
    let v = video.video().unwrap();
    // StereoMode left_right doubles the display width (ffprobe 2:1, 8:3).
    assert_eq!(v.sample_aspect_ratio, q(2, 1));
    assert_eq!(v.display_aspect_ratio, q(8, 3));
    let stereo = v.stereo3d.as_ref().unwrap();
    assert_eq!((stereo.kind, stereo.inverted), ("side by side", false));
    // ProjectionPoseRoll 90: ffprobe rotation 90 (counterclockwise).
    assert_eq!(v.rotation, 270);
    assert_eq!((v.display_width, v.display_height), (Some(120), Some(320)));
    let dv = v.dolby_vision.unwrap();
    assert_eq!((dv.profile, dv.level), (9, 1));
    assert!(dv.rpu_present && dv.bl_present && !dv.el_present);
    assert_eq!(dv.bl_signal_compatibility_id, 2);
    assert_eq!(v.hdr_formats, [HdrFormat::DolbyVision]);
    // MediaInfo: CFR (the statistics tags are verified and agree).
    assert_eq!(v.variable_frame_rate, Some(false));

    let audio = &info.streams[1];
    assert_eq!(audio.language.as_deref(), Some("por"));
    assert_eq!(audio.language_tag.as_deref(), Some("pt-BR"));
    assert_eq!(audio.frame_count, Some(48));
    assert_eq!(audio.bitrate, Some(62597));

    let cover = &info.streams[5];
    assert_eq!(
        tags(cover),
        [
            ("filename", "cover.jpg"),
            ("mimetype", "image/jpeg"),
            ("title", "The cover"),
            ("COMMENT", "Front"),
        ]
    );
    assert_eq!(
        cover.attachment.as_ref().unwrap().description.as_deref(),
        Some("The cover")
    );
    // ffprobe: no Info Duration, so FFmpeg does not give the streams
    // without packets the start of the file.
    assert_eq!(info.streams[2].start_pts, None);
}

#[test]
fn reads_media_recorder_webm() {
    let (info, _) = read_all("media-recorder.webm", &ReadVideoInfoOptions::default());
    let ContainerDetails::Matroska(details) = &info.details else {
        panic!("{:?}", info.details);
    };
    assert_eq!(details.muxing_app.as_deref(), Some("Chrome"));
    assert_eq!(
        info.tags.iter().collect::<Vec<_>>(),
        [("encoder", "Chrome")]
    );
    // ffprobe gives no duration. §5: the end of the last Cluster, not
    // exact: the last Opus block at 1.494 s minus the start.
    assert_eq!(info.duration, Some(1.501));
    assert!(!info.duration_exact);
    assert_eq!(info.start_time, Some(-0.007));
    assert!(!info.truncated);
    let video = &info.streams[0];
    assert_eq!(video.duration, None);
    let v = video.video().unwrap();
    assert_eq!((v.frame_rate, v.base_frame_rate), (q(30, 1), q(30, 1)));
    // MediaInfo: VFR (the timestamps jitter by up to 8 ms).
    assert_eq!(v.variable_frame_rate, Some(true));

    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let (scanned, _) = read_all("media-recorder.webm", &options);
    assert!(scanned.duration_exact);
    // ffprobe -count_packets: 45 and 76; -show_packets sizes.
    assert_eq!(scanned.streams[0].frame_count, Some(45));
    assert_eq!(scanned.streams[0].size, Some(27313));
    assert_eq!(scanned.streams[1].frame_count, Some(76));
    assert_eq!(scanned.streams[1].size, Some(7385));
}

#[test]
fn scans_packets() {
    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let (info, _) = read_all("h264-aac-subs.mkv", &options);
    assert_eq!(info.duration, Some(1.021));
    assert!(info.duration_exact);
    // ffprobe -count_packets and the sums of -show_packets sizes.
    let counts: Vec<_> = info.streams[..4]
        .iter()
        .map(|s| (s.frame_count, s.size))
        .collect();
    assert_eq!(
        counts,
        [
            (Some(25), Some(5011)),
            (Some(48), Some(7989)),
            (Some(2), Some(10)),
            (Some(1), Some(27))
        ]
    );
    // The subtitle packets: 100 to 900 ms.
    assert_eq!(info.streams[2].duration, Some(0.8));
    // scan does not change a rate from the container.
    assert_eq!(info.streams[0].video().unwrap().frame_rate, q(25, 1));
}

#[test]
fn scans_laced_blocks_without_the_lacing_header() {
    fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
        let size = u16::try_from(body.len()).unwrap();
        assert!(size < 0x3FFF);
        let mut out = id.to_vec();
        out.extend((0x4000 | size).to_be_bytes());
        out.extend(body);
        out
    }
    fn block(timestamp: u8, flags: u8, data: &[u8]) -> Vec<u8> {
        let mut body = vec![0x81, 0, timestamp, flags];
        body.extend(data);
        element(&[0xA3], &body)
    }
    // Xiph lacing: 3 frames of 2, 256, and 1 bytes.
    let mut xiph = vec![2, 2, 0xFF, 1];
    xiph.extend([b'a'; 259]);
    // EBML lacing: 3 frames of 2, 3, and 1 bytes.
    let mut ebml_laced = vec![2, 0x82, 0xC0];
    ebml_laced.extend([b'b'; 6]);
    let mut cluster = element(&[0xE7], &[0]);
    cluster.extend(block(0, 0x82, &xiph));
    cluster.extend(block(100, 0x80, b"plain"));
    cluster.extend(block(200, 0x86, &ebml_laced));
    // Xiph sizes that are larger than the block: FFmpeg drops the block.
    cluster.extend(block(250, 0x82, &[2, 0xFF, 0xFF]));
    let mut track = element(&[0xD7], &[1]);
    track.extend(element(&[0x73, 0xC5], &[1]));
    track.extend(element(&[0x83], &[0x11]));
    track.extend(element(&[0x86], b"S_TEXT/UTF8"));
    let mut segment = element(&[0x2A, 0xD7, 0xB1], &[0x0F, 0x42, 0x40]);
    segment = element(&[0x15, 0x49, 0xA9, 0x66], &segment);
    segment.extend(element(
        &[0x16, 0x54, 0xAE, 0x6B],
        &element(&[0xAE], &track),
    ));
    segment.extend(element(&[0x1F, 0x43, 0xB6, 0x75], &cluster));
    let mut file = element(
        &[0x1A, 0x45, 0xDF, 0xA3],
        &element(&[0x42, 0x82], b"matroska"),
    );
    file.extend(element(&[0x18, 0x53, 0x80, 0x67], &segment));

    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_video_info(&file, &options).unwrap().unwrap();
    // ffprobe -count_packets: 7 packets of 2, 256, 1, 5, 2, 3, and 1 bytes.
    assert_eq!(info.streams[0].frame_count, Some(7));
    assert_eq!(info.streams[0].size, Some(270));
    for block_size in [4096, 1 << 18] {
        let mut forward = ForwardSource::new(file.as_slice()).with_block_size(block_size);
        let from_forward = read_video_info_source(&mut forward, &options)
            .unwrap()
            .unwrap();
        assert_eq!(from_forward.streams, info.streams, "forward {block_size}");
    }
}

#[test]
fn scans_a_laced_block_group_larger_than_a_megabyte() {
    fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
        let size = u32::try_from(body.len()).unwrap();
        assert!(size < 0x0FFF_FFFF);
        let mut out = id.to_vec();
        out.extend((0x1000_0000 | size).to_be_bytes());
        out.extend(body);
        out
    }
    // A BlockGroup of more than 1 MiB whose BlockDuration comes after the
    // Block, with fixed-size lacing: 2 frames of 600000 bytes.
    let mut block = vec![0x81, 0, 0, 0x04, 1];
    block.resize(5 + 1_200_000, b'x');
    let mut group = element(&[0xA1], &block);
    group.extend(element(&[0x9B], &[0x64]));
    let mut cluster = element(&[0xE7], &[0]);
    cluster.extend(element(&[0xA0], &group));
    let mut track = element(&[0xD7], &[1]);
    track.extend(element(&[0x73, 0xC5], &[1]));
    track.extend(element(&[0x83], &[0x11]));
    track.extend(element(&[0x86], b"S_TEXT/UTF8"));
    let mut segment = element(
        &[0x15, 0x49, 0xA9, 0x66],
        &element(&[0x2A, 0xD7, 0xB1], &[0x0F, 0x42, 0x40]),
    );
    segment.extend(element(
        &[0x16, 0x54, 0xAE, 0x6B],
        &element(&[0xAE], &track),
    ));
    segment.extend(element(&[0x1F, 0x43, 0xB6, 0x75], &cluster));
    let mut file = element(
        &[0x1A, 0x45, 0xDF, 0xA3],
        &element(&[0x42, 0x82], b"matroska"),
    );
    file.extend(element(&[0x18, 0x53, 0x80, 0x67], &segment));

    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_video_info(&file, &options).unwrap().unwrap();
    // ffprobe -count_packets: 2 packets of 600000 bytes.
    assert_eq!(info.streams[0].frame_count, Some(2));
    assert_eq!(info.streams[0].size, Some(1_200_000));
    for block_size in [4096, 1 << 18] {
        let mut forward = ForwardSource::new(file.as_slice()).with_block_size(block_size);
        let from_forward = read_video_info_source(&mut forward, &options)
            .unwrap()
            .unwrap();
        assert_eq!(from_forward.streams, info.streams, "forward {block_size}");
    }
}

#[test]
fn scans_a_large_laced_simple_block_that_the_probe_reads() {
    fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
        let size = u32::try_from(body.len()).unwrap();
        assert!(size < 0x0FFF_FFFF);
        let mut out = id.to_vec();
        out.extend((0x1000_0000 | size).to_be_bytes());
        out.extend(body);
        out
    }
    // A video SimpleBlock with fixed-size lacing: 2 frames of 2000000
    // bytes. The first-packet step reads its data for the codec.
    let mut block = vec![0x81, 0, 0, 0x84, 1];
    block.resize(5 + 4_000_000, 0);
    let mut cluster = element(&[0xE7], &[0]);
    cluster.extend(element(&[0xA3], &block));
    let mut video = element(&[0xB0], &[0x40]);
    video.extend(element(&[0xBA], &[0x40]));
    let mut track = element(&[0xD7], &[1]);
    track.extend(element(&[0x73, 0xC5], &[1]));
    track.extend(element(&[0x83], &[1]));
    track.extend(element(&[0x86], b"V_MPEG4/ISO/ASP"));
    track.extend(element(&[0xE0], &video));
    let mut segment = element(
        &[0x15, 0x49, 0xA9, 0x66],
        &element(&[0x2A, 0xD7, 0xB1], &[0x0F, 0x42, 0x40]),
    );
    segment.extend(element(
        &[0x16, 0x54, 0xAE, 0x6B],
        &element(&[0xAE], &track),
    ));
    segment.extend(element(&[0x1F, 0x43, 0xB6, 0x75], &cluster));
    let mut file = element(
        &[0x1A, 0x45, 0xDF, 0xA3],
        &element(&[0x42, 0x82], b"matroska"),
    );
    file.extend(element(&[0x18, 0x53, 0x80, 0x67], &segment));

    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_video_info(&file, &options).unwrap().unwrap();
    // ffprobe -count_packets: 2 packets of 2000000 bytes.
    assert_eq!(info.streams[0].frame_count, Some(2));
    assert_eq!(info.streams[0].size, Some(4_000_000));
    for block_size in [4096, 1 << 18] {
        let mut forward = ForwardSource::new(file.as_slice()).with_block_size(block_size);
        let from_forward = read_video_info_source(&mut forward, &options)
            .unwrap()
            .unwrap();
        assert_eq!(from_forward.streams, info.streams, "forward {block_size}");
    }
}

#[test]
fn skips_the_first_packets() {
    let options = ReadVideoInfoOptions {
        first_packets: false,
        ..ReadVideoInfoOptions::default()
    };
    let (info, _) = read_all("flags.mkv", &options);
    let v = info.streams[0].video().unwrap();
    assert_eq!((v.frame_rate, v.base_frame_rate), (None, None));
    assert_eq!(v.variable_frame_rate, None);
    assert_eq!(info.streams[0].start_pts, None);
    assert_eq!(info.start_time, None);
    // The SPS of the CodecPrivate still gives the profile.
    assert_eq!(info.streams[0].profile.as_deref(), Some("High"));

    let (info, _) = read_all("vp9-opus.webm", &options);
    let v = info.streams[0].video().unwrap();
    assert_eq!((v.frame_rate, v.base_frame_rate), (q(25, 1), q(25, 1)));
}

/// Replaces each `from` in `data` with `to`, which has the same length.
fn patch_all(data: &mut [u8], from: &[u8], to: &[u8]) -> usize {
    assert_eq!(from.len(), to.len());
    let mut count = 0;
    let mut at = 0;
    while let Some(pos) = data[at..].windows(from.len()).position(|w| w == from) {
        data[at + pos..at + pos + to.len()].copy_from_slice(to);
        at += pos + to.len();
        count += 1;
    }
    count
}

/// Replaces the first `from` after `after` in `data` with `to`.
fn patch_first(data: &mut [u8], after: &[u8], from: &[u8], to: &[u8]) {
    let start = data.windows(after.len()).position(|w| w == after).unwrap();
    let pos = start
        + data[start..]
            .windows(from.len())
            .position(|w| w == from)
            .unwrap();
    data[pos..pos + to.len()].copy_from_slice(to);
}

#[test]
fn finds_the_last_cluster() {
    let mut bytes = data("vp8-vorbis.webm");
    // Replace the Info Duration (ID 0x4489, size 8) with a Void element of
    // the same length, and rename the DURATION tags.
    let info = [0x15, 0x49, 0xA9, 0x66];
    patch_first(&mut bytes, &info, &[0x44, 0x89, 0x88], &[0xEC, 0x89, 0x00]);
    assert_eq!(patch_all(&mut bytes, b"DURATION", b"DURATIOX"), 2);
    let options = ReadVideoInfoOptions::default();
    let from_cues = read_video_info(&bytes, &options).unwrap().unwrap();
    // The last video block at 963 ms plus DefaultDuration (40 ms); the
    // Vorbis blocks have no duration.
    assert_eq!(from_cues.duration, Some(1.003));
    assert!(!from_cues.duration_exact);

    // Without Cues: the backward search.
    // The SeekHead entry and the element.
    assert_eq!(
        patch_all(
            &mut bytes,
            &[0x1C, 0x53, 0xBB, 0x6B],
            &[0x1A, 0x00, 0x00, 0x01]
        ),
        2
    );
    let searched = read_video_info(&bytes, &options).unwrap().unwrap();
    assert_eq!(searched.duration, Some(1.003));
    let mut remote = Remote {
        data: &bytes,
        reads: 0,
    };
    let info = read_video_info_source(&mut remote, &options)
        .unwrap()
        .unwrap();
    assert_eq!(info, searched);
    let mut forward = ForwardSource::new(bytes.as_slice()).with_block_size(4096);
    let info = read_video_info_source(&mut forward, &options)
        .unwrap()
        .unwrap();
    assert_eq!(info.duration, Some(1.003));
}

#[test]
fn reads_to_the_end_for_duration_tags_that_give_no_duration() {
    fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
        let size = u16::try_from(body.len()).unwrap();
        assert!(size < 0x3FFF);
        let mut out = id.to_vec();
        out.extend((0x4000 | size).to_be_bytes());
        out.extend(body);
        out
    }
    fn track(uid: u8, codec: &[u8]) -> Vec<u8> {
        let mut track = element(&[0xD7], &[uid]);
        track.extend(element(&[0x73, 0xC5], &[uid]));
        track.extend(element(&[0x83], &[0x11]));
        track.extend(element(&[0x86], codec));
        element(&[0xAE], &track)
    }
    // A DURATION tag of the track `uid`, and no Info Duration.
    fn file(uid: u8, duration: &[u8]) -> Vec<u8> {
        let mut segment = element(
            &[0x15, 0x49, 0xA9, 0x66],
            &element(&[0x2A, 0xD7, 0xB1], &[0x0F, 0x42, 0x40]),
        );
        // FFmpeg makes no stream of the track 2: its CodecID does not fit
        // its type.
        let mut tracks = track(1, b"S_TEXT/UTF8");
        tracks.extend(track(2, b"V_UNKNOWN"));
        segment.extend(element(&[0x16, 0x54, 0xAE, 0x6B], &tracks));
        let mut simple = element(&[0x45, 0xA3], b"DURATION");
        simple.extend(element(&[0x44, 0x87], duration));
        let mut tag = element(&[0x63, 0xC0], &element(&[0x63, 0xC5], &[uid]));
        tag.extend(element(&[0x67, 0xC8], &simple));
        segment.extend(element(
            &[0x12, 0x54, 0xC3, 0x67],
            &element(&[0x73, 0x73], &tag),
        ));
        // Clusters at 0, 1, and 2 s with a block of 500 ms each.
        for second in 0..3u32 {
            let mut cluster = element(&[0xE7], &(second * 1000).to_be_bytes());
            let mut group = element(&[0xA1], &[0x81, 0, 0, 0, b'x']);
            group.extend(element(&[0x9B], &[0x01, 0xF4]));
            cluster.extend(element(&[0xA0], &group));
            segment.extend(element(&[0x1F, 0x43, 0xB6, 0x75], &cluster));
        }
        let mut file = element(
            &[0x1A, 0x45, 0xDF, 0xA3],
            &element(&[0x42, 0x82], b"matroska"),
        );
        file.extend(element(&[0x18, 0x53, 0x80, 0x67], &segment));
        file
    }

    let options = ReadVideoInfoOptions::default();
    // A value that is not a duration, and a tag of a track without a
    // stream.
    for file in [file(1, b"garbage"), file(2, b"00:00:09.000000000")] {
        let info = read_video_info(&file, &options).unwrap().unwrap();
        // The last Cluster at 2 s plus the block duration.
        assert_eq!(info.duration, Some(2.5));
        for block_size in [4096, 1 << 18] {
            let mut forward = ForwardSource::new(file.as_slice()).with_block_size(block_size);
            let from_forward = read_video_info_source(&mut forward, &options)
                .unwrap()
                .unwrap();
            assert_eq!(from_forward.duration, info.duration, "forward {block_size}");
        }
    }
}

#[test]
fn reads_only_indexed_elements_after_the_clusters() {
    fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
        let size = u16::try_from(body.len()).unwrap();
        assert!(size < 0x3FFF);
        let mut out = id.to_vec();
        out.extend((0x4000 | size).to_be_bytes());
        out.extend(body);
        out
    }
    // Tags after the Clusters, listed in the SeekHead or not.
    fn file(indexed: bool) -> Vec<u8> {
        let mut body = element(
            &[0x15, 0x49, 0xA9, 0x66],
            &element(&[0x2A, 0xD7, 0xB1], &[0x0F, 0x42, 0x40]),
        );
        let mut track = element(&[0xD7], &[1]);
        track.extend(element(&[0x73, 0xC5], &[1]));
        track.extend(element(&[0x83], &[0x11]));
        track.extend(element(&[0x86], b"S_TEXT/UTF8"));
        body.extend(element(
            &[0x16, 0x54, 0xAE, 0x6B],
            &element(&[0xAE], &track),
        ));
        for second in 0..3u32 {
            let mut cluster = element(&[0xE7], &(second * 1000).to_be_bytes());
            cluster.extend(element(&[0xA3], &[0x81, 0, 0, 0x80, b'x']));
            body.extend(element(&[0x1F, 0x43, 0xB6, 0x75], &cluster));
        }
        // The SeekHead has the same size in both files: an entry for the
        // Tags, or a Cues entry for their position, which FFmpeg does not
        // parse.
        let seek_head_len = 30;
        let position = (seek_head_len + body.len()) as u64;
        let id: &[u8] = if indexed {
            &[0x12, 0x54, 0xC3, 0x67]
        } else {
            &[0x1C, 0x53, 0xBB, 0x6B]
        };
        let mut seek = element(&[0x53, 0xAB], id);
        seek.extend(element(&[0x53, 0xAC], &position.to_be_bytes()));
        let mut segment = element(&[0x11, 0x4D, 0x9B, 0x74], &element(&[0x4D, 0xBB], &seek));
        assert_eq!(segment.len(), seek_head_len);
        segment.extend(body);
        let mut simple = element(&[0x45, 0xA3], b"FOO");
        simple.extend(element(&[0x44, 0x87], b"bar"));
        let mut tag = element(&[0x63, 0xC0], &[]);
        tag.extend(element(&[0x67, 0xC8], &simple));
        segment.extend(element(
            &[0x12, 0x54, 0xC3, 0x67],
            &element(&[0x73, 0x73], &tag),
        ));
        let mut file = element(
            &[0x1A, 0x45, 0xDF, 0xA3],
            &element(&[0x42, 0x82], b"matroska"),
        );
        file.extend(element(&[0x18, 0x53, 0x80, 0x67], &segment));
        file
    }

    // ffprobe 7.0.2 shows FOO for the indexed file only. A forward-only
    // input gives the result of a seekable one.
    for indexed in [true, false] {
        let file = file(indexed);
        for scan in [false, true] {
            let options = ReadVideoInfoOptions {
                scan,
                ..ReadVideoInfoOptions::default()
            };
            let info = read_video_info(&file, &options).unwrap().unwrap();
            assert_eq!(info.tags.get("FOO").is_some(), indexed, "{indexed} {scan}");
            for block_size in [4096, 1 << 18] {
                let mut forward = ForwardSource::new(file.as_slice()).with_block_size(block_size);
                let from_forward = read_video_info_source(&mut forward, &options)
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    from_forward.tags, info.tags,
                    "{indexed} {scan} forward {block_size}"
                );
            }
        }
    }
}

#[test]
fn reports_errors_and_limits() {
    let options = ReadVideoInfoOptions {
        max_header_bytes: 64,
        ..ReadVideoInfoOptions::default()
    };
    let error = read_video_info(&data("vp9-opus.webm"), &options)
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code(), "ERR_VIDEO_LIMIT");
    assert_eq!(error.format(), Some(VideoFormat::Webm));

    // An EBML header without a Segment.
    let header = &data("vp9-opus.webm")[..40];
    let error = read_video_info(header, &ReadVideoInfoOptions::default())
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code(), "ERR_VIDEO_DECODE");

    let options = ReadVideoInfoOptions {
        formats: Some(vec![VideoFormat::Matroska]),
        ..ReadVideoInfoOptions::default()
    };
    let error = read_video_info(&data("vp9-opus.webm"), &options)
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code(), "ERR_UNSUPPORTED_FORMAT");
}

#[test]
fn marks_cut_files() {
    let bytes = data("h264-aac-subs.mkv");
    let cut = &bytes[..bytes.len() * 2 / 3];
    let info = read_video_info(cut, &ReadVideoInfoOptions::default())
        .unwrap()
        .unwrap();
    assert!(info.truncated);
    assert_eq!(info.streams.len(), 6);
    assert!(!read("h264-aac-subs.mkv").truncated);
}

#[test]
fn survives_cut_and_damaged_files() {
    let names = [
        "vp9-opus.webm",
        "vp8-vorbis.webm",
        "h264-aac-subs.mkv",
        "hevc-hdr10.mkv",
        "hevc-2997.mkv",
        "flags.mkv",
        "encodings.mkv",
        "features.mkv",
        "vfw-acm.mkv",
        "media-recorder.webm",
    ];
    let options = [
        ReadVideoInfoOptions::default(),
        ReadVideoInfoOptions {
            scan: true,
            attachment_data: true,
            ..ReadVideoInfoOptions::default()
        },
    ];
    for name in names {
        let bytes = data(name);
        let start = Instant::now();
        let step = (bytes.len() / 150).max(1);
        for len in (0..bytes.len()).step_by(step) {
            for options in &options {
                let _ = read_video_info(&bytes[..len], options).unwrap();
            }
        }
        // Flip bytes, mostly in the headers.
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        for round in 0..300 {
            let mut damaged = bytes.clone();
            for _ in 0..1 + round % 4 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let limit = if round % 2 == 0 {
                    2048.min(damaged.len())
                } else {
                    damaged.len()
                };
                let at = (state % limit as u64) as usize;
                damaged[at] ^= (state >> 32) as u8 | 1;
            }
            for options in &options {
                let _ = read_video_info(&damaged, options).unwrap();
            }
            let mut forward = ForwardSource::new(damaged.as_slice()).with_block_size(4096);
            if let Err(error) = read_video_info_source(&mut forward, &options[0]) {
                panic!("{name} round {round}: {error}");
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "{name}: {:?}",
            start.elapsed()
        );
    }
}
