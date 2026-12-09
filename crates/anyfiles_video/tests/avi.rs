//! Tests of the AVI demuxer. The expected values come from ffprobe 7.0.2
//! (`ffprobe -show_streams -show_format -count_packets -of json`) and,
//! for `variable_frame_rate`, from MediaInfo. The fixtures and the
//! commands that made them are in `tests/fixtures/avi`.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyfiles_video::{
    ForwardSource, Rational, ReadVideoInfoOptions, SourceKind, StreamKind, VideoFormat, VideoInfo,
    VideoSource, read_video_info, read_video_info_file, read_video_info_source,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/avi")
        .join(name)
}

fn load(name: &str) -> Vec<u8> {
    let data = std::fs::read(fixture(name)).unwrap();
    assert!(
        !data.starts_with(b"version https://git-lfs"),
        "run `git lfs pull` to get {name}"
    );
    data
}

/// A remote source over bytes that counts its reads.
struct Remote {
    data: Vec<u8>,
    reads: u32,
}

impl VideoSource for Remote {
    fn size(&self) -> Option<u64> {
        Some(self.data.len() as u64)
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

fn q(num: i64, den: i64) -> Option<Rational> {
    Rational::new(num, den)
}

fn close(actual: Option<f64>, expected: f64) {
    let actual = actual.expect("a value");
    assert!(
        (actual - expected).abs() < 1e-6,
        "{actual} is not {expected}"
    );
}

/// Reads a fixture from bytes, a file, a remote source, and a forward-only
/// stream. Checks that the first three give the same result, and returns
/// it with the forward-only result.
fn read_all(name: &str, options: &ReadVideoInfoOptions) -> (VideoInfo, VideoInfo) {
    let data = load(name);
    let bytes = read_video_info(&data, options).unwrap().unwrap();
    let file = read_video_info_file(fixture(name), options)
        .unwrap()
        .unwrap();
    assert_eq!(bytes, file);
    let mut remote = Remote {
        data: data.clone(),
        reads: 0,
    };
    let from_remote = read_video_info_source(&mut remote, options)
        .unwrap()
        .unwrap();
    assert_eq!(bytes, from_remote);
    assert!(remote.reads <= 4, "{} reads", remote.reads);
    let mut forward = ForwardSource::new(data.as_slice()).with_block_size(4096);
    let forward = read_video_info_source(&mut forward, options)
        .unwrap()
        .unwrap();
    (bytes, forward)
}

#[test]
fn reads_mpeg4_and_mp3() {
    let (info, forward) = read_all("mpeg4-mp3.avi", &ReadVideoInfoOptions::default());
    assert_eq!(info.format, VideoFormat::Avi);
    assert_eq!(info.format_long_name, "AVI (Audio Video Interleaved)");
    close(info.duration, 1.044898);
    assert!(info.duration_exact);
    close(info.start_time, 0.0);
    assert_eq!(info.size, Some(34732));
    assert_eq!(info.bitrate, Some(265916));
    assert!(!info.truncated);
    assert_eq!(info.tags.get("software"), Some("Lavf61.1.100"));
    assert_eq!(info.streams.len(), 2);
    assert_eq!(info.video, Some(0));
    assert_eq!(info.audio, Some(1));

    let video = &info.streams[0];
    assert_eq!(video.id, None);
    assert_eq!(video.codec.as_deref(), Some("mpeg4"));
    assert_eq!(video.codec_long_name, Some("MPEG-4 part 2"));
    assert_eq!(video.codec_tag.as_deref(), Some("xvid"));
    assert_eq!(video.profile.as_deref(), Some("Simple Profile"));
    assert_eq!(video.level_idc, Some(1));
    assert_eq!(video.time_base, q(1, 25));
    assert_eq!(video.start_pts, Some(0));
    assert_eq!(video.duration_ts, Some(26));
    close(video.duration, 1.04);
    // ffprobe nb_frames is 26 (strh), nb_read_packets 25: one chunk is
    // empty. frameCount counts the index entries.
    assert_eq!(video.frame_count, Some(25));
    assert_eq!(video.size, Some(14735));
    let details = video.video().unwrap();
    assert_eq!((details.width, details.height), (Some(160), Some(120)));
    assert_eq!(details.sample_aspect_ratio, q(1, 1));
    assert_eq!(details.display_aspect_ratio, q(4, 3));
    assert_eq!(details.frame_rate, q(25, 1));
    assert_eq!(details.base_frame_rate, q(25, 1));
    assert_eq!(details.pixel_format.as_deref(), Some("yuv420p"));
    // MediaInfo: no frame rate mode.
    assert_eq!(details.variable_frame_rate, None);

    let audio = &info.streams[1];
    assert_eq!(audio.codec.as_deref(), Some("mp3"));
    assert_eq!(audio.codec_tag.as_deref(), Some("U[0][0][0]"));
    assert_eq!(audio.time_base, q(32, 1225));
    assert_eq!(audio.duration_ts, Some(40));
    close(audio.duration, 1.044898);
    assert_eq!(audio.bitrate, Some(64000));
    assert_eq!(audio.frame_count, Some(40));
    let details = audio.audio().unwrap();
    assert_eq!(details.sample_rate, Some(44100));
    assert_eq!(details.channels, Some(2));
    assert_eq!(details.channel_layout.as_deref(), Some("stereo"));

    // A forward-only stream has no index, as FFmpeg on a pipe.
    assert_eq!(forward.streams[0].frame_count, None);
    assert_eq!(forward.streams[0].codec, info.streams[0].codec);
    assert_eq!(forward.duration, info.duration);
}

#[test]
fn reads_h264_and_pcm() {
    let (info, _) = read_all("h264-pcm.avi", &ReadVideoInfoOptions::default());
    close(info.duration, 1.0);
    assert_eq!(info.bitrate, Some(262944));
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("h264"));
    assert_eq!(video.codec_tag.as_deref(), Some("H264"));
    assert_eq!(video.codec_string.as_deref(), Some("avc1.42c00b"));
    assert_eq!(video.profile.as_deref(), Some("Constrained Baseline"));
    assert_eq!(video.level_idc, Some(11));
    assert_eq!(video.duration_ts, Some(25));
    assert_eq!(video.frame_count, Some(25));
    let details = video.video().unwrap();
    assert_eq!(details.frame_rate, q(25, 1));
    assert_eq!(details.base_frame_rate, q(25, 1));
    assert_eq!(details.pixel_format.as_deref(), Some("yuv420p"));
    assert_eq!(details.field_order.map(|f| f.as_str()), Some("progressive"));
    // MediaInfo: VFR, from the H.264 fixed_frame_rate_flag 0 of x264.
    assert_eq!(details.variable_frame_rate, Some(true));

    let audio = &info.streams[1];
    assert_eq!(audio.codec.as_deref(), Some("pcm_s16le"));
    assert_eq!(audio.codec_tag.as_deref(), Some("[1][0][0][0]"));
    assert_eq!(audio.time_base, q(1, 8000));
    assert_eq!(audio.duration, None);
    assert_eq!(audio.bitrate, Some(128000));
    // ffprobe nb_read_packets.
    assert_eq!(audio.frame_count, Some(8));
    let details = audio.audio().unwrap();
    assert_eq!(details.sample_rate, Some(8000));
    assert_eq!(details.channels, Some(1));
    assert_eq!(details.bits_per_sample, Some(16));
}

#[test]
fn reads_mjpeg() {
    let (info, _) = read_all("mjpeg.avi", &ReadVideoInfoOptions::default());
    close(info.duration, 1.0);
    assert_eq!(info.bitrate, Some(294880));
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("mjpeg"));
    assert_eq!(video.codec_tag.as_deref(), Some("MJPG"));
    // calculate_bitrate of FFmpeg: the index covers the file.
    assert_eq!(video.bitrate, Some(274276));
    assert_eq!(video.frame_count, Some(10));
    let details = video.video().unwrap();
    assert_eq!(details.frame_rate, q(10, 1));
    assert_eq!(details.base_frame_rate, q(10, 1));
}

#[test]
fn reads_vfr_at_120_fps() {
    let (info, _) = read_all("mjpeg-120fps.avi", &ReadVideoInfoOptions::default());
    close(info.duration, 0.5);
    let video = &info.streams[0];
    assert_eq!(video.time_base, q(1, 120));
    assert_eq!(video.frame_count, Some(60));
    let details = video.video().unwrap();
    assert_eq!(details.frame_rate, q(120, 1));
    assert_eq!(details.base_frame_rate, q(120, 1));
    // MediaInfo: VFR, the 120 fps convention of AVI.
    assert_eq!(details.variable_frame_rate, Some(true));
}

#[test]
fn reads_without_first_packets() {
    let options = ReadVideoInfoOptions {
        first_packets: false,
        ..ReadVideoInfoOptions::default()
    };
    let (info, _) = read_all("mpeg4-mp3.avi", &options);
    let video = &info.streams[0];
    assert_eq!(video.profile, None);
    let details = video.video().unwrap();
    // The strh values stay.
    assert_eq!(details.frame_rate, q(25, 1));
    assert_eq!(details.base_frame_rate, q(25, 1));
    assert_eq!(details.width, Some(160));
}

#[test]
fn scans() {
    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let (info, forward) = read_all("mpeg4-mp3.avi", &options);
    close(info.duration, 1.044898);
    assert_eq!(info.streams[0].frame_count, Some(25));
    assert_eq!(info.streams[1].frame_count, Some(40));
    assert_eq!(info.streams[0].size, Some(14735));
    // A scan gives the counts for a forward-only stream too.
    assert_eq!(forward.streams[0].frame_count, Some(25));
    assert_eq!(forward.streams[1].size, Some(8359));
}

#[test]
fn scans_forward_streams_after_a_long_first_packet_walk() {
    // An MJPEG stream whose frames give no parameters, so that the
    // first-packet walk reads up to `probe_size`, and a PCM stream whose
    // chunks start after 4.5 MB.
    let mut movi = Vec::new();
    for n in 0..160 {
        chunk(&mut movi, b"00dc", &[0; 30000]);
        if n >= 150 {
            chunk(&mut movi, b"01wb", &[0x80; 800]);
        }
    }
    let data = mjpeg_and_pcm(&movi);

    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let values = |info: &VideoInfo| {
        let streams: Vec<_> = info
            .streams
            .iter()
            .map(|s| (s.frame_count, s.size))
            .collect();
        (info.duration, info.duration_exact, streams)
    };
    let info = read_video_info(&data, &options).unwrap().unwrap();
    // ffprobe -count_packets and the sums of -show_packets sizes.
    assert_eq!(
        values(&info),
        (
            Some(6.4),
            true,
            vec![(Some(160), Some(4_800_000)), (Some(10), Some(8000))]
        )
    );
    for block_size in [4096, 1 << 18] {
        let mut forward = ForwardSource::new(data.as_slice()).with_block_size(block_size);
        let from_forward = read_video_info_source(&mut forward, &options)
            .unwrap()
            .unwrap();
        assert_eq!(values(&from_forward), values(&info), "forward {block_size}");
    }
}

/// An AVI file with an MJPEG stream and a PCM stream (8000 Hz, mono, 8
/// bits), whose `movi` list has the chunks `movi`.
fn mjpeg_and_pcm(movi: &[u8]) -> Vec<u8> {
    let mut avih = vec![0u8; 56];
    avih[..4].copy_from_slice(&40000u32.to_le_bytes());
    avih[16..20].copy_from_slice(&160u32.to_le_bytes());
    avih[24..28].copy_from_slice(&2u32.to_le_bytes());
    let mut strh = vec![0u8; 56];
    strh[..4].copy_from_slice(b"vids");
    strh[4..8].copy_from_slice(b"MJPG");
    strh[20..24].copy_from_slice(&1u32.to_le_bytes());
    strh[24..28].copy_from_slice(&25u32.to_le_bytes());
    strh[32..36].copy_from_slice(&160u32.to_le_bytes());
    let mut strf = vec![0u8; 40];
    strf[..4].copy_from_slice(&40u32.to_le_bytes());
    strf[4..8].copy_from_slice(&16u32.to_le_bytes());
    strf[8..12].copy_from_slice(&16u32.to_le_bytes());
    strf[16..20].copy_from_slice(b"MJPG");
    let mut video = Vec::new();
    chunk(&mut video, b"strh", &strh);
    chunk(&mut video, b"strf", &strf);
    let mut strh = vec![0u8; 56];
    strh[..4].copy_from_slice(b"auds");
    strh[20..24].copy_from_slice(&1u32.to_le_bytes());
    strh[24..28].copy_from_slice(&8000u32.to_le_bytes());
    strh[32..36].copy_from_slice(&8000u32.to_le_bytes());
    strh[44..48].copy_from_slice(&1u32.to_le_bytes());
    // WAVEFORMATEX: PCM, mono, 8000 Hz, 8 bits.
    let strf = [
        1, 0, 1, 0, 0x40, 0x1F, 0, 0, 0x40, 0x1F, 0, 0, 1, 0, 8, 0, 0, 0,
    ];
    let mut audio = Vec::new();
    chunk(&mut audio, b"strh", &strh);
    chunk(&mut audio, b"strf", &strf);
    let mut hdrl = Vec::new();
    chunk(&mut hdrl, b"avih", &avih);
    list(&mut hdrl, b"LIST", b"strl", &video);
    list(&mut hdrl, b"LIST", b"strl", &audio);
    let mut body = Vec::new();
    list(&mut body, b"LIST", b"hdrl", &hdrl);
    list(&mut body, b"LIST", b"movi", movi);
    let mut data = Vec::new();
    list(&mut data, b"RIFF", b"AVI ", &body);
    data
}

/// The packet count and the size of each stream, the duration, and
/// `truncated`.
type ScanValues = (Vec<(Option<u64>, Option<u64>)>, Option<f64>, bool);

/// The `scan` values of `data` from bytes and from forward-only streams,
/// which must be the same.
fn scan_everywhere(data: &[u8]) -> ScanValues {
    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let values = |info: &VideoInfo| {
        let streams: Vec<_> = info
            .streams
            .iter()
            .map(|s| (s.frame_count, s.size))
            .collect();
        (streams, info.duration, info.truncated)
    };
    let info = values(&read_video_info(data, &options).unwrap().unwrap());
    for block_size in [4096, 1 << 18] {
        let mut forward = ForwardSource::new(data).with_block_size(block_size);
        let from_forward = read_video_info_source(&mut forward, &options)
            .unwrap()
            .unwrap();
        assert_eq!(values(&from_forward), info, "forward {block_size}");
    }
    info
}

#[test]
fn scans_a_forward_chunk_that_the_input_cuts() {
    // The last PCM chunk declares 30000 bytes, and the file ends after
    // 10000 of them.
    let mut movi = Vec::new();
    for _ in 0..5 {
        chunk(&mut movi, b"00dc", &[0; 1000]);
    }
    chunk(&mut movi, b"01wb", &[0x80; 30000]);
    let mut data = mjpeg_and_pcm(&movi);
    data.truncate(data.len() - 20000);
    let (streams, _, truncated) = scan_everywhere(&data);
    // ffprobe -count_packets and the sums of -show_packets sizes.
    assert_eq!(streams, [(Some(5), Some(5000)), (Some(1), Some(10000))]);
    assert!(truncated);
}

#[test]
fn scans_forward_after_a_failed_resync() {
    // Damaged data after the chunks, longer than the resync search and
    // than the blocks that a forward-only stream keeps.
    let mut movi = Vec::new();
    for _ in 0..3 {
        chunk(&mut movi, b"00dc", &[0; 1000]);
    }
    movi.extend(vec![0xAA; 1_200_000]);
    let (streams, _, _) = scan_everywhere(&mjpeg_and_pcm(&movi));
    // ffprobe -count_packets and the sum of -show_packets sizes.
    assert_eq!(streams[0], (Some(3), Some(3000)));
}

/// Writes a RIFF chunk.
fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], body: &[u8]) {
    out.extend(tag);
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

/// Writes a LIST or RIFF chunk.
fn list(out: &mut Vec<u8>, tag: &[u8; 4], kind: &[u8; 4], body: &[u8]) {
    let mut inner = kind.to_vec();
    inner.extend(body);
    chunk(out, tag, &inner);
}

/// An OpenDML file with one MJPEG stream: 3 frames in the `RIFF AVI ` part
/// and 2 in a `RIFF AVIX` part, an `indx` super index with one `ix00`
/// standard index per part, a stream name, and an INFO list.
fn opendml() -> Vec<u8> {
    let frame = |n: u8| vec![n; 10 + usize::from(n)];
    // Offsets are patched after the layout is known.
    let build = |ix_offsets: [u64; 2], frame_offsets: &[u64]| -> Vec<u8> {
        let mut avih = vec![0u8; 56];
        avih[..4].copy_from_slice(&40000u32.to_le_bytes());
        avih[16..20].copy_from_slice(&3u32.to_le_bytes());
        avih[24..28].copy_from_slice(&1u32.to_le_bytes());
        let mut strh = vec![0u8; 56];
        strh[..4].copy_from_slice(b"vids");
        strh[4..8].copy_from_slice(b"MJPG");
        strh[20..24].copy_from_slice(&1u32.to_le_bytes());
        strh[24..28].copy_from_slice(&25u32.to_le_bytes());
        strh[32..36].copy_from_slice(&5u32.to_le_bytes());
        let mut strf = vec![0u8; 40];
        strf[..4].copy_from_slice(&40u32.to_le_bytes());
        strf[4..8].copy_from_slice(&16u32.to_le_bytes());
        strf[8..12].copy_from_slice(&16u32.to_le_bytes());
        strf[16..20].copy_from_slice(b"MJPG");
        let mut indx = vec![4, 0, 0, 0];
        indx.extend(2u32.to_le_bytes());
        indx.extend(b"00dc");
        indx.extend([0u8; 12]);
        for (offset, duration) in ix_offsets.iter().zip([3u32, 2]) {
            indx.extend(offset.to_le_bytes());
            indx.extend(32u32.to_le_bytes());
            indx.extend(duration.to_le_bytes());
        }
        let mut strl = Vec::new();
        chunk(&mut strl, b"strh", &strh);
        chunk(&mut strl, b"strf", &strf);
        chunk(&mut strl, b"strn", b"camera\0");
        chunk(&mut strl, b"indx", &indx);
        let mut hdrl = Vec::new();
        chunk(&mut hdrl, b"avih", &avih);
        list(&mut hdrl, b"LIST", b"strl", &strl);
        let mut info = Vec::new();
        chunk(&mut info, b"INAM", b"OpenDML test\0");
        chunk(&mut info, b"ICRD", b"2024-01-02\0");
        let mut body = Vec::new();
        list(&mut body, b"LIST", b"hdrl", &hdrl);
        list(&mut body, b"LIST", b"INFO", &info);
        let standard = |frames: &[u64], base: u64, sizes: &[usize]| {
            let mut ix = vec![2, 0, 0, 1];
            ix.extend((frames.len() as u32).to_le_bytes());
            ix.extend(b"00dc");
            ix.extend(base.to_le_bytes());
            ix.extend(0u32.to_le_bytes());
            for (offset, size) in frames.iter().zip(sizes) {
                ix.extend(((offset - base + 8) as u32).to_le_bytes());
                ix.extend((*size as u32).to_le_bytes());
            }
            ix
        };
        let mut movi = Vec::new();
        for n in 0..3 {
            chunk(&mut movi, b"00dc", &frame(n));
        }
        chunk(
            &mut movi,
            b"ix00",
            &standard(&frame_offsets[..3], 0, &[10, 11, 12]),
        );
        list(&mut body, b"LIST", b"movi", &movi);
        let mut out = Vec::new();
        list(&mut out, b"RIFF", b"AVI ", &body);
        let mut movi = Vec::new();
        for n in 3..5 {
            chunk(&mut movi, b"00dc", &frame(n));
        }
        chunk(
            &mut movi,
            b"ix00",
            &standard(&frame_offsets[3..], 0, &[13, 14]),
        );
        let mut part = Vec::new();
        list(&mut part, b"LIST", b"movi", &movi);
        list(&mut out, b"RIFF", b"AVIX", &part);
        out
    };
    let find_all = |data: &[u8], tag: &[u8]| -> Vec<u64> {
        data.windows(4)
            .enumerate()
            .filter(|(_, w)| *w == tag)
            .map(|(i, _)| i as u64)
            .collect()
    };
    let draft = build([0, 0], &[0; 5]);
    let frames: Vec<u64> = find_all(&draft, b"00dc")
        .into_iter()
        .filter(|&p| draft[p as usize + 4] >= 10)
        .collect();
    let ix: Vec<u64> = find_all(&draft, b"ix00");
    build([ix[0], ix[1]], &frames)
}

#[test]
fn reads_opendml_indexes() {
    let data = opendml();
    let options = ReadVideoInfoOptions::default();
    let info = read_video_info(&data, &options).unwrap().unwrap();
    assert_eq!(info.streams.len(), 1);
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("mjpeg"));
    assert_eq!(video.frame_count, Some(5));
    assert_eq!(video.size, Some(10 + 11 + 12 + 13 + 14));
    assert_eq!(video.duration_ts, Some(5));
    assert_eq!(video.title.as_deref(), Some("camera"));
    assert_eq!(video.tags.get("title"), Some("camera"));
    assert_eq!(info.tags.get("title"), Some("OpenDML test"));
    assert_eq!(info.tags.get("date"), Some("2024-01-02"));
    close(info.duration, 0.2);

    let scan = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_video_info(&data, &scan).unwrap().unwrap();
    assert_eq!(info.streams[0].frame_count, Some(5));
    assert_eq!(info.streams[0].size, Some(60));
}

#[test]
fn reads_truncated_files() {
    let data = load("mpeg4-mp3.avi");
    let cut = &data[..data.len() / 2];
    let info = read_video_info(cut, &ReadVideoInfoOptions::default())
        .unwrap()
        .unwrap();
    assert!(info.truncated);
    assert_eq!(info.streams.len(), 2);
    assert_eq!(info.streams[0].kind(), StreamKind::Video);
}

#[test]
fn survives_damaged_files() {
    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    for name in [
        "mpeg4-mp3.avi",
        "h264-pcm.avi",
        "mjpeg.avi",
        "mjpeg-120fps.avi",
    ] {
        let data = load(name);
        let started = Instant::now();
        let step = (data.len() / 300).max(1);
        for len in (0..data.len()).step_by(step) {
            let _ = read_video_info(&data[..len], &options);
        }
        let mut seed = 0x2545_f491_u32;
        for _ in 0..300 {
            let mut damaged = data.clone();
            for _ in 0..8 {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let index = seed as usize % damaged.len();
                damaged[index] ^= (seed >> 24) as u8 | 1;
            }
            let _ = read_video_info(&damaged, &options);
        }
        assert!(started.elapsed() < Duration::from_secs(30), "{name}");
    }
    let data = opendml();
    for len in 0..data.len() {
        let _ = read_video_info(&data[..len], &options);
    }
}

#[test]
fn rejects_bad_headers() {
    let mut data = b"RIFF\0\0\0\0AVI LIST\x04\0\0\0hdrl".to_vec();
    let error = read_video_info(&data, &ReadVideoInfoOptions::default())
        .unwrap()
        .unwrap_err();
    assert_eq!(error.code(), "ERR_VIDEO_DECODE");
    // A header chunk larger than max_header_bytes.
    data.truncate(12);
    data.extend(b"strh");
    data.extend(56u32.to_le_bytes());
    data.extend(b"vids");
    data.extend([0u8; 52]);
    data.extend(b"strf");
    data.extend(1000u32.to_le_bytes());
    data.extend([0u8; 1000]);
    let options = ReadVideoInfoOptions {
        max_header_bytes: 100,
        ..ReadVideoInfoOptions::default()
    };
    let error = read_video_info(&data, &options).unwrap().unwrap_err();
    assert_eq!(error.code(), "ERR_VIDEO_LIMIT");
}
