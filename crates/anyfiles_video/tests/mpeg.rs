//! The MPEG-TS and MPEG-PS demuxers against ffprobe 7.0.2. The fixtures
//! and the commands that made them are in `fixtures/mpeg`.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyfiles_video::{
    FieldOrder, ForwardSource, Rational, ReadVideoInfoOptions, SourceKind, Stream, StreamKind,
    VideoFormat, VideoInfo, VideoSource, read_video_info, read_video_info_file,
    read_video_info_source,
};

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mpeg")
        .join(name)
}

fn data(name: &str) -> Vec<u8> {
    let data = std::fs::read(path(name)).unwrap();
    assert!(
        !data.starts_with(b"version https://git-lfs"),
        "run `git lfs pull` for {name}"
    );
    data
}

/// A random-access source in memory that counts its reads.
struct Remote {
    data: Vec<u8>,
    known_size: bool,
    reads: usize,
}

impl VideoSource for Remote {
    fn size(&self) -> Option<u64> {
        self.known_size.then_some(self.data.len() as u64)
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Remote
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.reads += 1;
        let start = (offset as usize).min(self.data.len());
        let n = buf.len().min(self.data.len() - start);
        buf[..n].copy_from_slice(&self.data[start..start + n]);
        Ok(n)
    }
}

fn q(numerator: i64, denominator: i64) -> Option<Rational> {
    Rational::new(numerator, denominator)
}

/// Reads `name` from bytes, a file, a remote source with and without a
/// size, and a forward-only stream, checks that every input gives the same
/// result, and returns it.
fn read(name: &str, options: &ReadVideoInfoOptions) -> VideoInfo {
    let bytes = data(name);
    let info = read_video_info(&bytes, options).unwrap().unwrap();
    let file = read_video_info_file(path(name), options).unwrap().unwrap();
    assert_eq!(file, info, "{name}: file");
    for known_size in [true, false] {
        let mut remote = Remote {
            data: bytes.clone(),
            known_size,
            reads: 0,
        };
        let from_remote = read_video_info_source(&mut remote, options)
            .unwrap()
            .unwrap();
        assert_eq!(from_remote, info, "{name}: remote, size {known_size}");
    }
    let mut forward = ForwardSource::new(bytes.as_slice()).with_block_size(4096);
    let from_forward = read_video_info_source(&mut forward, options)
        .unwrap()
        .unwrap();
    assert_eq!(from_forward, info, "{name}: forward");
    info
}

fn read_default(name: &str) -> VideoInfo {
    read(name, &ReadVideoInfoOptions::default())
}

/// Reads `bytes` as `read` reads a fixture, from a file named `name` in
/// the temporary directory of the tests.
fn read_bytes(name: &str, bytes: &[u8], options: &ReadVideoInfoOptions) -> VideoInfo {
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&file, bytes).unwrap();
    let info = read_video_info(bytes, options).unwrap().unwrap();
    let from_file = read_video_info_file(&file, options).unwrap().unwrap();
    assert_eq!(from_file, info, "{name}: file");
    for known_size in [true, false] {
        let mut remote = Remote {
            data: bytes.to_vec(),
            known_size,
            reads: 0,
        };
        let from_remote = read_video_info_source(&mut remote, options)
            .unwrap()
            .unwrap();
        assert_eq!(from_remote, info, "{name}: remote, size {known_size}");
    }
    let mut forward = ForwardSource::new(bytes).with_block_size(4096);
    let from_forward = read_video_info_source(&mut forward, options)
        .unwrap()
        .unwrap();
    assert_eq!(from_forward, info, "{name}: forward");
    info
}

/// The values of a stream that every fixture checks: the ID, the codec,
/// `start_pts`, `duration_ts`, and the bitrate.
fn check_stream(
    stream: &Stream,
    id: u64,
    codec: &str,
    start: Option<i64>,
    duration: Option<i64>,
    bitrate: Option<u64>,
) {
    let at = format!("stream {} ({codec})", stream.index);
    assert_eq!(stream.id, Some(id), "{at}");
    assert_eq!(stream.codec.as_deref(), Some(codec), "{at}");
    assert_eq!(stream.time_base, q(1, 90000), "{at}");
    assert_eq!(stream.start_pts, start, "{at}");
    assert_eq!(stream.duration_ts, duration, "{at}");
    assert_eq!(stream.bitrate, bitrate, "{at}");
}

/// The file values: start time, duration, and bitrate.
fn check_file(info: &VideoInfo, format: VideoFormat, start: f64, duration: f64, bitrate: u64) {
    assert_eq!(info.format, format);
    assert_eq!(info.start_time, Some(start));
    assert_eq!(info.duration, Some(duration));
    assert!(!info.duration_exact);
    assert_eq!(info.bitrate, Some(bitrate));
}

/// The frame rates: `avg_frame_rate`, `r_frame_rate`.
fn check_rates(stream: &Stream, average: Option<Rational>, base: Option<Rational>) {
    let video = stream.video().unwrap();
    assert_eq!(video.frame_rate, average, "avg_frame_rate");
    assert_eq!(video.base_frame_rate, base, "r_frame_rate");
}

fn check_size(stream: &Stream, width: u32, height: u32) {
    let video = stream.video().unwrap();
    assert_eq!((video.width, video.height), (Some(width), Some(height)));
    assert_eq!(video.sample_aspect_ratio, q(1, 1));
    assert_eq!(video.pixel_format.as_deref(), Some("yuv420p"));
}

fn check_audio(stream: &Stream, sample_rate: u32, layout: &str) {
    let audio = stream.audio().unwrap();
    assert_eq!(audio.sample_rate, Some(sample_rate));
    assert_eq!(audio.channel_layout.as_deref(), Some(layout));
}

/// The H.264 + AAC fixtures differ only in the packet size and the PIDs.
fn check_h264_aac(info: &VideoInfo, ids: (u64, u64), bitrate: u64) {
    check_file(info, VideoFormat::MpegTs, 1.458667, 1.021333, bitrate);
    assert_eq!(info.streams.len(), 2);
    let video = &info.streams[0];
    // ffprobe: the AAC parser averages the ADTS bit rates (65032); this
    // function gives no AAC bit rate yet.
    check_stream(video, ids.0, "h264", Some(133_200), Some(90_000), None);
    assert_eq!(video.profile.as_deref(), Some("High"));
    assert_eq!(video.level_idc, Some(12));
    assert_eq!(video.codec_string.as_deref(), Some("avc1.64000c"));
    // 25p H.264 in MPEG-TS gives 25 (§5 Frame rates).
    check_rates(video, q(25, 1), q(25, 1));
    check_size(video, 160, 120);
    let details = video.video().unwrap();
    assert_eq!(details.field_order, Some(FieldOrder::Progressive));
    assert_eq!(details.has_b_frames, Some(true));
    // MediaInfo: no container rule; x264 writes fixed_frame_rate_flag 0.
    assert_eq!(details.variable_frame_rate, Some(true));
    let audio = &info.streams[1];
    check_stream(audio, ids.1, "aac", Some(131_280), Some(65_280), None);
    assert_eq!(audio.profile.as_deref(), Some("LC"));
    check_audio(audio, 48000, "stereo");
    assert_eq!(info.codecs.as_deref(), Some("avc1.64000c,mp4a.40.2"));
    assert_eq!(info.video, Some(0));
    assert_eq!(info.audio, Some(1));
    assert!(!info.truncated);
}

#[test]
fn reads_h264_aac() {
    let info = read_default("h264-aac.m2ts");
    check_h264_aac(&info, (0x100, 0x101), 182_600);
    assert_eq!(info.format_long_name, "MPEG-TS (MPEG-2 Transport Stream)");
    assert_eq!(info.mime_type, "video/mp2t");
    assert_eq!(info.streams[0].codec_tag.as_deref(), Some("[27][0][0][0]"));
    assert_eq!(info.streams[1].codec_tag.as_deref(), Some("[15][0][0][0]"));
}

#[test]
fn reads_m2ts_packets() {
    // 192-byte BDAV packets: the program has the registration HDMV, and the
    // AAC stream is private data that FFmpeg identifies from its payload.
    let info = read_default("h264-aac-bdav.m2ts");
    check_h264_aac(&info, (0x1011, 0x1100), 192_501);
    assert_eq!(info.streams[1].codec_tag.as_deref(), Some("[6][0][0][0]"));
}

#[test]
fn reads_204_byte_packets() {
    let info = read_default("h264-aac-rs.m2ts");
    check_h264_aac(&info, (0x100, 0x101), 198_141);
}

/// The CRC-32 of MPEG-TS sections (polynomial 0x04c11db7, no reflection).
fn mpeg_crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in data {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Inserts a copy of the first PMT of a 188-byte MPEG-TS file with the
/// next version number before the PES packet `nth` (from 1) of the first
/// elementary stream.
fn with_pmt_update(data: &[u8], nth: usize) -> Vec<u8> {
    let pid = |packet: &[u8]| (u16::from(packet[1] & 0x1f) << 8) | u16::from(packet[2]);
    let packets: Vec<&[u8]> = data.chunks(188).collect();
    let pat = packets.iter().find(|p| pid(p) == 0).unwrap();
    let pmt_pid = (u16::from(pat[15] & 0x1f) << 8) | u16::from(pat[16]);
    let pmt = packets.iter().find(|p| pid(p) == pmt_pid).unwrap();
    let mut update = pmt.to_vec();
    // The section starts after the pointer field (0).
    let section = &mut update[5..];
    let length = (usize::from(section[1] & 0x0f) << 8) | usize::from(section[2]);
    let version = (section[5] >> 1) & 0x1f;
    section[5] = (section[5] & 0xc1) | (((version + 1) & 0x1f) << 1);
    let crc = mpeg_crc32(&section[..length - 1]);
    section[length - 1..length + 3].copy_from_slice(&crc.to_be_bytes());
    let program_info = (usize::from(section[10] & 0x0f) << 8) | usize::from(section[11]);
    let es = &section[12 + program_info..];
    let es_pid = (u16::from(es[1] & 0x1f) << 8) | u16::from(es[2]);
    let mut out = Vec::with_capacity(data.len() + 188);
    let mut starts = 0;
    for packet in packets {
        if pid(packet) == es_pid && packet[1] & 0x40 != 0 {
            starts += 1;
            if starts == nth {
                out.extend_from_slice(&update);
            }
        }
        out.extend_from_slice(packet);
    }
    out
}

#[test]
fn keeps_streams_across_pmt_updates() {
    // A PMT of a new version that describes the same streams, between the
    // second and the third video PES packets; the PMTs that follow have
    // version 0 again. ffprobe gives the values of h264-aac.m2ts, with
    // 188 more bytes.
    let bytes = with_pmt_update(&data("h264-aac.m2ts"), 3);
    let info = read_bytes("pmt-update.m2ts", &bytes, &ReadVideoInfoOptions::default());
    check_h264_aac(&info, (0x100, 0x101), 184_073);
    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_bytes("pmt-update-scan.m2ts", &bytes, &options);
    assert_eq!(info.streams[0].frame_count, Some(25));
    assert_eq!(info.streams[1].frame_count, Some(48));
}

#[test]
fn reads_hevc_ac3() {
    let info = read_default("hevc-ac3.m2ts");
    check_file(&info, VideoFormat::MpegTs, 1.474667, 1.005333, 219_915);
    let video = &info.streams[0];
    check_stream(video, 0x100, "hevc", Some(133_200), Some(90_000), None);
    assert_eq!(video.codec_tag.as_deref(), Some("HEVC"));
    assert_eq!(video.profile.as_deref(), Some("Main"));
    assert_eq!(video.level_idc, Some(30));
    // 25p HEVC in MPEG-TS gives 25 (§5 Frame rates).
    check_rates(video, q(25, 1), q(25, 1));
    check_size(video, 160, 120);
    let audio = &info.streams[1];
    check_stream(
        audio,
        0x101,
        "ac3",
        Some(132_720),
        Some(83_520),
        Some(96_000),
    );
    assert_eq!(audio.codec_tag.as_deref(), Some("AC-3"));
    check_audio(audio, 48000, "stereo");
    assert_eq!(info.codecs.as_deref(), Some("hvc1.1.6.L30.90,ac-3"));
}

#[test]
fn reads_opus() {
    // The sample rate and the channels come from the DVB extension
    // descriptor of the PMT, as FFmpeg makes the `OpusHead` from it.
    let info = read_default("opus.m2ts");
    check_file(&info, VideoFormat::MpegTs, 1.4, 0.2, 142_880);
    for (stream, id, channels, layout) in [
        (&info.streams[0], 0x100, 2, "stereo"),
        (&info.streams[1], 0x101, 6, "5.1"),
    ] {
        check_stream(stream, id, "opus", Some(126_000), Some(18_000), None);
        assert_eq!(stream.codec_tag.as_deref(), Some("Opus"));
        assert_eq!(stream.audio().unwrap().channels, Some(channels));
        check_audio(stream, 48000, layout);
    }
}

/// Removes the descriptors of the elementary streams from every PMT of a
/// 188-byte MPEG-TS file with one program, except the second PMT, which
/// keeps them and gets version 1. The size of the file stays.
fn with_late_es_descriptors(data: &[u8]) -> Vec<u8> {
    let pid = |packet: &[u8]| (u16::from(packet[1] & 0x1f) << 8) | u16::from(packet[2]);
    let pat = data.chunks(188).find(|p| pid(p) == 0).unwrap();
    let pmt_pid = (u16::from(pat[15] & 0x1f) << 8) | u16::from(pat[16]);
    let pmt = data.chunks(188).find(|p| pid(p) == pmt_pid).unwrap();
    // The section starts after the pointer field (0).
    let section = &pmt[5..];
    let length = (usize::from(section[1] & 0x0f) << 8) | usize::from(section[2]);
    let program_info = (usize::from(section[10] & 0x0f) << 8) | usize::from(section[11]);
    let mut stripped = section[..12 + program_info].to_vec();
    let mut p = 12 + program_info;
    while p < length - 1 {
        let es_info = (usize::from(section[p + 3] & 0x0f) << 8) | usize::from(section[p + 4]);
        stripped.extend_from_slice(&section[p..p + 3]);
        stripped.extend_from_slice(&[0xf0, 0]);
        p += 5 + es_info;
    }
    let stripped_length = stripped.len() + 1;
    stripped[1] = (stripped[1] & 0xf0) | (stripped_length >> 8) as u8;
    stripped[2] = stripped_length as u8;
    let crc = mpeg_crc32(&stripped);
    stripped.extend_from_slice(&crc.to_be_bytes());
    let mut update = section[..length + 3].to_vec();
    update[5] = (update[5] & 0xc1) | (1 << 1);
    let crc = mpeg_crc32(&update[..length - 1]);
    update[length - 1..].copy_from_slice(&crc.to_be_bytes());
    let mut out = Vec::with_capacity(data.len());
    let mut pmts = 0;
    for packet in data.chunks(188) {
        if pid(packet) != pmt_pid {
            out.extend_from_slice(packet);
            continue;
        }
        let mut new = packet[..5].to_vec();
        new.extend_from_slice(if pmts == 1 { &update } else { &stripped });
        new.resize(188, 0xff);
        out.extend_from_slice(&new);
        pmts += 1;
    }
    out
}

#[test]
fn ends_payload_guesses_at_pmt_codecs() {
    // The first PMT gives no codec for the private data streams of
    // opus.m2ts, and the second PMT gives the Opus descriptors. FFmpeg
    // probes the payloads until the registration descriptor gives the
    // codec (`request_probe` 0), and then demuxes the packets that it
    // held: ffprobe gives the values of opus.m2ts. `scan` reads the
    // second PMT; without it, the first-packet step of this file ends
    // before the first PES packet.
    let bytes = with_late_es_descriptors(&data("opus.m2ts"));
    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_bytes("opus-late-descriptors.m2ts", &bytes, &options);
    assert_eq!(info, read("opus.m2ts", &options));
}

#[test]
fn reads_interlaced_mpeg2() {
    let info = read_default("mpeg2-mp2-interlaced.m2ts");
    check_file(&info, VideoFormat::MpegTs, 1.429978, 1.010022, 705_822);
    let video = &info.streams[0];
    check_stream(
        video,
        0x100,
        "mpeg2video",
        Some(129_600),
        Some(90_000),
        None,
    );
    assert_eq!(video.profile.as_deref(), Some("Main"));
    assert_eq!(video.level_idc, Some(8));
    check_rates(video, q(25, 1), q(25, 1));
    check_size(video, 176, 144);
    let details = video.video().unwrap();
    assert_eq!(details.field_order, Some(FieldOrder::Tt));
    assert_eq!(details.interlaced, Some(true));
    // The GOP header of the first GOP (§5 Timecode).
    assert_eq!(info.timecode.as_deref(), Some("01:02:03:04"));
    assert_eq!(video.tags.get("timecode"), Some("01:02:03:04"));
    let audio = &info.streams[1];
    check_stream(
        audio,
        0x101,
        "mp2",
        Some(128_698),
        Some(77_760),
        Some(128_000),
    );
    check_audio(audio, 48000, "mono");
    assert_eq!(info.codecs, None);
}

#[test]
fn reads_languages_and_dispositions() {
    let info = read_default("languages.m2ts");
    check_file(&info, VideoFormat::MpegTs, 1.458667, 1.024, 262_906);
    assert_eq!(info.streams.len(), 3);
    for (stream, id, language, tag) in [
        (&info.streams[1], 0x101, "eng", "en"),
        (&info.streams[2], 0x102, "fre", "fr"),
    ] {
        check_stream(stream, id, "aac", Some(131_280), Some(92_160), None);
        assert_eq!(stream.language.as_deref(), Some(language));
        assert_eq!(stream.language_tag.as_deref(), Some(tag));
        assert_eq!(stream.tags.get("language"), Some(language));
        check_audio(stream, 48000, "mono");
    }
    assert!(!info.streams[1].disposition.visual_impaired);
    let disposition = info.streams[2].disposition;
    assert!(disposition.visual_impaired && disposition.descriptions);
}

#[test]
fn corrects_wrapped_timestamps() {
    // The first timestamps are 0.5 s before 2^33: FFmpeg makes them
    // negative.
    let info = read_default("wrap.m2ts");
    check_file(&info, VideoFormat::MpegTs, -0.539022, 1.021333, 182_600);
    check_stream(
        &info.streams[0],
        0x100,
        "h264",
        Some(-46_592),
        Some(90_000),
        None,
    );
    check_stream(
        &info.streams[1],
        0x101,
        "aac",
        Some(-48_512),
        Some(65_280),
        None,
    );
    check_rates(&info.streams[0], q(25, 1), q(25, 1));
}

#[test]
fn reads_cut_files() {
    let info = read_default("cut.m2ts");
    check_file(&info, VideoFormat::MpegTs, 1.458667, 2.101333, 137_086);
    assert!(info.truncated);
    check_stream(
        &info.streams[0],
        0x100,
        "h264",
        Some(133_200),
        Some(187_200),
        None,
    );
    check_stream(
        &info.streams[1],
        0x101,
        "aac",
        Some(131_280),
        Some(132_480),
        None,
    );
}

#[test]
fn reads_program_streams_cut_in_a_packet() {
    // The first PES packet declares 31032 bytes, and the file ends after
    // 12000 bytes. A source without a size finds the end only while it
    // reads the payload.
    let info = read_default("cut-pes.mpg");
    check_file(&info, VideoFormat::MpegPs, 0.54, 0.02, 4_800_000);
    assert!(info.truncated);
    let video = &info.streams[0];
    check_stream(video, 0x1e0, "mpeg1video", Some(48_600), Some(1_800), None);
    check_size(video, 160, 120);
}

#[test]
fn reads_mpeg1_video_cd() {
    let info = read_default("vcd.mpg");
    check_file(&info, VideoFormat::MpegPs, 0.469089, 1.018778, 1_350_449);
    assert_eq!(info.format_long_name, "MPEG-PS (MPEG-2 Program Stream)");
    let video = &info.streams[0];
    // ffprobe: bit_rate 1150000 from the MPEG-1 sequence header, which the
    // MPEG video parser of this crate does not read yet.
    check_stream(video, 0x1e0, "mpeg1video", Some(43_200), Some(88_200), None);
    // An MPEG-1 VCD gives 25 (§5 Frame rates).
    check_rates(video, q(25, 1), q(50, 1));
    check_size(video, 352, 288);
    assert_eq!(video.codec_tag, None);
    let audio = &info.streams[1];
    check_stream(
        audio,
        0x1c0,
        "mp2",
        Some(42_218),
        Some(91_690),
        Some(224_000),
    );
    check_audio(audio, 44100, "stereo");
}

#[test]
fn reads_dvd_files() {
    let info = read_default("dvd.vob");
    check_file(&info, VideoFormat::MpegPs, 0.528033, 1.024, 1_328_000);
    assert_eq!(info.streams.len(), 3);
    // The navigation packets have no timestamps: FFmpeg gives the stream
    // the start and the duration of the file.
    let nav = &info.streams[0];
    check_stream(
        nav,
        0x1bf,
        "dvd_nav_packet",
        Some(47_523),
        Some(92_160),
        None,
    );
    assert_eq!(nav.kind(), StreamKind::Data);
    let video = &info.streams[1];
    check_stream(video, 0x1e0, "mpeg2video", Some(48_003), Some(90_090), None);
    check_rates(video, q(30000, 1001), q(30000, 1001));
    assert_eq!(
        video.video().unwrap().field_order,
        Some(FieldOrder::Progressive)
    );
    let audio = &info.streams[2];
    check_stream(
        audio,
        0x80,
        "ac3",
        Some(47_523),
        Some(92_160),
        Some(448_000),
    );
    check_audio(audio, 48000, "stereo");
    assert_eq!(info.video, Some(1));
    assert_eq!(info.audio, Some(2));
}

#[test]
fn measures_soft_telecine() {
    // Soft-telecine MPEG-2 gives 30000/1001 (§5 Frame rates).
    let info = read_default("soft-telecine.mpg");
    check_file(&info, VideoFormat::MpegPs, 0.550056, 0.850844, 288_842);
    let video = &info.streams[0];
    check_stream(video, 0x1e0, "mpeg2video", Some(49_505), Some(76_576), None);
    check_rates(video, q(30000, 1001), q(60000, 1001));
    assert_eq!(video.video().unwrap().guessed_frame_rate, q(30000, 1001));
    assert_eq!(
        video.video().unwrap().field_order,
        Some(FieldOrder::Progressive)
    );
}

#[test]
fn measures_soft_telecine_without_timestamps() {
    // The same stream without PES timestamps. ffprobe gives 85/3: FFmpeg
    // parses a whole PES packet before its analysis sees the first frame of
    // it, so each frame counts the fields of the last frame of its PES
    // packet. The file has no start time and no duration.
    let info = read_default("soft-telecine-no-pts.mpg");
    assert_eq!(info.start_time, None);
    assert_eq!(info.duration, None);
    assert_eq!(info.bitrate, None);
    let video = &info.streams[0];
    check_stream(video, 0x1e0, "mpeg2video", None, None, None);
    check_rates(video, q(85, 3), q(60000, 1001));
}

#[test]
fn scans_whole_files() {
    // ffprobe -count_packets: 25 video and 48 AAC frames.
    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let info = read("h264-aac.m2ts", &options);
    assert!(info.duration_exact);
    assert_eq!(info.duration, Some(1.021333));
    assert_eq!(info.streams[0].frame_count, Some(25));
    assert_eq!(info.streams[1].frame_count, Some(48));
    let info = read("vcd.mpg", &options);
    assert_eq!(info.streams[0].frame_count, Some(25));
    assert_eq!(info.streams[1].frame_count, Some(39));
    check_rates(&info.streams[0], q(25, 1), q(50, 1));
}

#[test]
fn reads_without_first_packets() {
    let options = ReadVideoInfoOptions {
        first_packets: false,
        ..ReadVideoInfoOptions::default()
    };
    let info = read("h264-aac-bdav.m2ts", &options);
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("h264"));
    assert_eq!(video.video().unwrap().width, None);
    assert_eq!(video.video().unwrap().frame_rate, None);
    assert_eq!(video.start_pts, Some(133_200));
    // The codec of the private data stream still comes from its payload.
    assert_eq!(info.streams[1].codec.as_deref(), Some("aac"));
    assert_eq!(info.streams[1].audio().unwrap().sample_rate, None);
    let info = read("vcd.mpg", &options);
    assert_eq!(info.streams[0].codec.as_deref(), Some("mpeg1video"));
}

#[test]
fn needs_few_reads() {
    // One block holds the whole file; the end pass reads it again from the
    // cache.
    let mut remote = Remote {
        data: data("hevc-ac3.m2ts"),
        known_size: true,
        reads: 0,
    };
    let options = ReadVideoInfoOptions::default();
    read_video_info_source(&mut remote, &options)
        .unwrap()
        .unwrap();
    assert!(remote.reads <= 3, "{} reads", remote.reads);
}

#[test]
fn honors_the_probe_size() {
    let options = ReadVideoInfoOptions {
        probe_size: 2000,
        ..ReadVideoInfoOptions::default()
    };
    let info = read("h264-aac.m2ts", &options);
    assert_eq!(info.streams.len(), 2);
    assert_eq!(info.streams[0].video().unwrap().frame_rate, None);
}

#[test]
fn rejects_other_data() {
    let options = ReadVideoInfoOptions {
        formats: Some(vec![VideoFormat::MpegPs]),
        ..ReadVideoInfoOptions::default()
    };
    let error = read_video_info(&data("h264-aac.m2ts"), &options)
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code(), "ERR_UNSUPPORTED_FORMAT");
    let info = read_video_info(
        &data("h264-aac.m2ts")[..1000],
        &ReadVideoInfoOptions::default(),
    )
    .unwrap()
    .unwrap();
    assert!(info.streams.len() <= 2);
}

/// A pseudo-random number generator for the robustness test.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn survives_cut_and_damaged_files() {
    let names = [
        "h264-aac.m2ts",
        "h264-aac-bdav.m2ts",
        "hevc-ac3.m2ts",
        "mpeg2-mp2-interlaced.m2ts",
        "languages.m2ts",
        "vcd.mpg",
        "dvd.vob",
        "soft-telecine.mpg",
    ];
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    let options = ReadVideoInfoOptions {
        scan: false,
        ..ReadVideoInfoOptions::default()
    };
    let scan = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    for name in names {
        let original = data(name);
        let len = original.len();
        for step in 0..40 {
            let started = Instant::now();
            let cut = len * step / 40 + (random.next() as usize % 97);
            let mut bytes = original[..cut.min(len)].to_vec();
            let _ = read_video_info(&bytes, &options).unwrap();
            for _ in 0..(1 + step % 8) {
                if bytes.is_empty() {
                    break;
                }
                let at = random.next() as usize % bytes.len();
                bytes[at] = random.next() as u8;
            }
            // Keep the start so the detector sees the format.
            let keep = bytes.len().min(400);
            bytes[..keep].copy_from_slice(&original[..keep]);
            let _ = read_video_info(&bytes, &options).unwrap();
            let _ = read_video_info(&bytes, &scan).unwrap();
            let mut forward = ForwardSource::new(bytes.as_slice()).with_block_size(1000);
            let _ = read_video_info_source(&mut forward, &options).unwrap();
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "{name} at {cut} took {:?}",
                started.elapsed()
            );
        }
    }
}
