//! Tests of the FLV demuxer. The expected values come from ffprobe 7.0.2
//! (`ffprobe -show_streams -show_format -count_packets -of json`) and,
//! for `variable_frame_rate`, from MediaInfo. The fixtures and the
//! commands that made them are in `tests/fixtures/flv`.

use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyfiles_video::{
    ForwardSource, Rational, ReadVideoInfoOptions, SourceKind, StreamKind, VideoFormat, VideoInfo,
    VideoSource, read_video_info, read_video_info_file, read_video_info_source,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/flv")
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
/// stream, and checks that they give the same result.
fn read_all(name: &str, options: &ReadVideoInfoOptions) -> VideoInfo {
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
    assert!(remote.reads <= 3, "{} reads", remote.reads);
    let mut forward = ForwardSource::new(data.as_slice()).with_block_size(4096);
    let mut forward = read_video_info_source(&mut forward, options)
        .unwrap()
        .unwrap();
    // The size of a forward-only stream is known once the end is read.
    if forward.size.is_none() {
        forward.size = bytes.size;
        forward.bitrate = bytes.bitrate;
    }
    assert_eq!(bytes, forward);
    bytes
}

#[test]
fn reads_h264_and_aac() {
    let info = read_all("h264-aac.flv", &ReadVideoInfoOptions::default());
    assert_eq!(info.format, VideoFormat::Flv);
    assert_eq!(info.format_long_name, "FLV (Flash Video)");
    close(info.duration, 1.08);
    assert!(info.duration_exact);
    close(info.start_time, 0.057);
    assert_eq!(info.size, Some(11103));
    assert_eq!(info.bitrate, Some(82244));
    assert_eq!(info.tags.get("encoder"), Some("Lavf61.1.100"));
    assert_eq!(info.tags.len(), 1);
    assert_eq!(info.codecs.as_deref(), Some("avc1.64000b,mp4a.40.2"));

    let video = &info.streams[0];
    assert_eq!(video.id, None);
    assert_eq!(video.codec.as_deref(), Some("h264"));
    assert_eq!(video.codec_tag, None);
    assert_eq!(video.profile.as_deref(), Some("High"));
    assert_eq!(video.level_idc, Some(11));
    assert_eq!(video.time_base, q(1, 1000));
    assert_eq!(video.start_pts, Some(80));
    assert_eq!(video.duration, None);
    // onMetaData.videodatarate is 0.
    assert_eq!(video.bitrate, None);
    assert_eq!(video.frame_count, None);
    let details = video.video().unwrap();
    assert_eq!((details.width, details.height), (Some(160), Some(120)));
    assert_eq!(details.frame_rate, q(25, 1));
    assert_eq!(details.base_frame_rate, q(25, 1));
    assert_eq!(details.has_b_frames, Some(true));
    assert_eq!(details.pixel_format.as_deref(), Some("yuv420p"));
    // MediaInfo: CFR (onMetaData has a frame rate).
    assert_eq!(details.variable_frame_rate, Some(false));

    let audio = &info.streams[1];
    assert_eq!(audio.codec.as_deref(), Some("aac"));
    assert_eq!(audio.profile.as_deref(), Some("LC"));
    assert_eq!(audio.start_pts, Some(57));
    assert_eq!(audio.bitrate, Some(48000));
    let details = audio.audio().unwrap();
    assert_eq!(details.sample_rate, Some(44100));
    assert_eq!(details.channels, Some(1));
    assert_eq!(details.channel_layout.as_deref(), Some("mono"));
}

#[test]
fn reads_files_without_metadata() {
    let info = read_all("h264-aac-nometa.flv", &ReadVideoInfoOptions::default());
    // The timestamp of the last tag.
    close(info.duration, 1.491);
    assert!(!info.duration_exact);
    close(info.start_time, 0.0);
    assert!(info.tags.is_empty());
    let video = &info.streams[0];
    assert_eq!(video.profile.as_deref(), Some("Constrained Baseline"));
    assert_eq!(video.start_pts, Some(23));
    let details = video.video().unwrap();
    // §5: 29.97 H.264 in FLV without `framerate` gives 1000/33.
    assert_eq!(details.frame_rate, q(1000, 33));
    assert_eq!(details.base_frame_rate, q(30000, 1001));
    // MediaInfo: VFR. The AVC sequence header has timestamp 0 and the
    // first frame 23.
    assert_eq!(details.variable_frame_rate, Some(true));
    let audio = &info.streams[1];
    assert_eq!(audio.bitrate, None);
    assert_eq!(audio.start_pts, Some(0));
}

#[test]
fn reads_23976_without_metadata() {
    let info = read_all("h264-23976-nometa.flv", &ReadVideoInfoOptions::default());
    close(info.duration, 1.96);
    let video = info.streams[0].video().unwrap();
    // §5: 23.976 H.264 in FLV without `framerate` gives 293/12.
    assert_eq!(video.frame_rate, q(293, 12));
    assert_eq!(video.base_frame_rate, q(24000, 1001));
    // MediaInfo: CFR.
    assert_eq!(video.variable_frame_rate, Some(false));
}

#[test]
fn reads_sorenson_and_mp3() {
    let info = read_all("flv1-mp3.flv", &ReadVideoInfoOptions::default());
    close(info.duration, 1.05);
    close(info.start_time, 0.0);
    assert_eq!(info.bitrate, Some(143001));
    // The first tag is an audio tag, so the audio stream comes first.
    let audio = &info.streams[0];
    assert_eq!(audio.kind(), StreamKind::Audio);
    assert_eq!(audio.codec.as_deref(), Some("mp3"));
    assert_eq!(audio.bitrate, Some(32000));
    let details = audio.audio().unwrap();
    assert_eq!(details.sample_rate, Some(22050));
    assert_eq!(details.channels, Some(1));
    let video = &info.streams[1];
    assert_eq!(video.codec.as_deref(), Some("flv1"));
    assert_eq!(
        video.codec_long_name,
        Some("FLV / Sorenson Spark / Sorenson H.263 (Flash Video)")
    );
    assert_eq!(video.bitrate, Some(200000));
    assert_eq!(video.start_pts, Some(50));
    let details = video.video().unwrap();
    assert_eq!((details.width, details.height), (Some(160), Some(120)));
    assert_eq!(details.frame_rate, q(25, 1));
    assert_eq!(details.base_frame_rate, q(25, 1));
    assert_eq!(details.pixel_format.as_deref(), Some("yuv420p"));
    assert_eq!(details.variable_frame_rate, Some(false));
}

#[test]
fn reads_enhanced_hevc() {
    let info = read_all("hevc.flv", &ReadVideoInfoOptions::default());
    close(info.duration, 1.08);
    close(info.start_time, 0.08);
    assert_eq!(info.bitrate, Some(57170));
    assert_eq!(info.streams.len(), 1);
    let video = &info.streams[0];
    assert_eq!(video.codec.as_deref(), Some("hevc"));
    assert_eq!(video.codec_tag, None);
    assert_eq!(video.codec_string.as_deref(), Some("hvc1.1.6.L30.90"));
    assert_eq!(video.profile.as_deref(), Some("Main"));
    assert_eq!(video.level_idc, Some(30));
    assert_eq!(video.start_pts, Some(80));
    let details = video.video().unwrap();
    assert_eq!((details.width, details.height), (Some(160), Some(120)));
    assert_eq!(details.frame_rate, q(25, 1));
    assert_eq!(details.base_frame_rate, q(25, 1));
    assert_eq!(details.has_b_frames, Some(true));
    assert_eq!(details.color_range.map(|r| r.as_str()), Some("tv"));
    assert_eq!(details.variable_frame_rate, Some(false));
}

#[test]
fn reads_without_first_packets() {
    let options = ReadVideoInfoOptions {
        first_packets: false,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_all("flv1-mp3.flv", &options);
    assert_eq!(info.streams.len(), 2);
    let video = info.streams[1].video().unwrap();
    assert_eq!(video.width, None);
    // onMetaData values stay.
    assert_eq!(video.frame_rate, q(25, 1));
    assert_eq!(video.variable_frame_rate, Some(false));

    let info = read_all("h264-aac-nometa.flv", &options);
    let video = info.streams[0].video().unwrap();
    assert_eq!(video.frame_rate, None);
    assert_eq!(video.base_frame_rate, None);
    // The sequence header is codec configuration, as an MP4 `avcC`.
    assert_eq!(video.width, Some(160));
}

#[test]
fn scans() {
    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_all("h264-aac-nometa.flv", &options);
    assert!(info.duration_exact);
    // ffprobe -count_packets and the sum of the packet sizes.
    assert_eq!(info.streams[0].frame_count, Some(45));
    assert_eq!(info.streams[0].size, Some(8348));
    assert_eq!(info.streams[1].frame_count, Some(66));
    assert_eq!(info.streams[1].size, Some(9299));
    // `scan` does not change the measured rate.
    let video = info.streams[0].video().unwrap();
    assert_eq!(video.frame_rate, q(1000, 33));
}

#[test]
fn scans_forward_tags_that_earlier_walks_read() {
    // The header announces audio that never comes, so discovery reads up
    // to `probe_size`: to the end of 3.75 MB, or past 4 MiB of 5.5 MB.
    let counts = |info: &VideoInfo| {
        let streams: Vec<_> = info
            .streams
            .iter()
            .map(|s| (s.frame_count, s.size))
            .collect();
        (streams, info.duration)
    };
    for (frames, size) in [(150, 3_749_850), (220, 5_499_780)] {
        let mut data = b"FLV\x01\x05\0\0\0\x09\0\0\0\0".to_vec();
        let mut metadata = vec![2, 0, 10];
        metadata.extend(b"onMetaData");
        metadata.extend([8, 0, 0, 0, 1, 0, 8]);
        metadata.extend(b"duration");
        metadata.push(0);
        metadata.extend(9.0f64.to_be_bytes());
        metadata.extend([0, 0, 9]);
        tag(&mut data, 18, 0, &metadata);
        let mut frame = vec![0x22, 0x00, 0x00, 0x80, 0x03, 0x00];
        frame.resize(25000, 0);
        for n in 0..frames {
            tag(&mut data, 9, n * 40, &frame);
        }
        let options = ReadVideoInfoOptions {
            scan: true,
            ..ReadVideoInfoOptions::default()
        };
        let info = read_video_info(&data, &options).unwrap().unwrap();
        // ffprobe -count_packets and the sum of the packet sizes.
        assert_eq!(info.streams[0].frame_count, Some(u64::from(frames)));
        assert_eq!(info.streams[0].size, Some(size));
        close(info.duration, f64::from(frames - 1) * 0.04);
        for block_size in [4096, 1 << 18] {
            let mut forward = ForwardSource::new(data.as_slice()).with_block_size(block_size);
            let from_forward = read_video_info_source(&mut forward, &options)
                .unwrap()
                .unwrap();
            assert_eq!(
                counts(&from_forward),
                counts(&info),
                "{frames} forward {block_size}"
            );
        }
    }
}

#[test]
fn scans_forward_after_a_damaged_tag_size() {
    // The first video tag has a wrong `PreviousTagSize` and junk follows
    // it. Discovery stops after that tag, so the scan resumes there and
    // must resync to the next tags as `flv_read_packet`.
    let frame = [0x22, 0x00, 0x00, 0x80, 0x03, 0x00];
    let mut data = b"FLV\x01\x01\0\0\0\x09\0\0\0\0".to_vec();
    tag(&mut data, 9, 0, &frame);
    let len = data.len();
    data[len - 4..].copy_from_slice(&0x1234_5678u32.to_be_bytes());
    data.extend([0xff; 64]);
    for n in 1..=10 {
        tag(&mut data, 9, n * 40, &frame);
    }
    let options = ReadVideoInfoOptions {
        scan: true,
        first_packets: false,
        ..ReadVideoInfoOptions::default()
    };
    let counts = |info: &VideoInfo| {
        let streams: Vec<_> = info
            .streams
            .iter()
            .map(|s| (s.frame_count, s.size))
            .collect();
        (streams, info.duration)
    };
    let info = read_video_info(&data, &options).unwrap().unwrap();
    // ffprobe: duration 0.4.
    close(info.duration, 0.4);
    for block_size in [4096, 1 << 18] {
        let mut forward = ForwardSource::new(data.as_slice()).with_block_size(block_size);
        let from_forward = read_video_info_source(&mut forward, &options)
            .unwrap()
            .unwrap();
        assert_eq!(counts(&from_forward), counts(&info), "forward {block_size}");
    }
}

#[test]
fn scans_forward_a_truncated_last_tag() {
    let frame = [0x22, 0x00, 0x00, 0x80, 0x03, 0x00];
    let mut body = vec![0; 5000];
    body[..6].copy_from_slice(&frame);
    // The header announces audio and video, and the only video tag ends
    // after the input: discovery reads the tag before the input size is
    // known. ffprobe -count_packets and the size of the packet: 1, 4975.
    let mut walked = b"FLV\x01\x05\0\0\0\x09\0\0\0\0".to_vec();
    tag(&mut walked, 9, 0, &body);
    walked.truncate(5000);
    // Video only, so discovery stops after the first tag: the scan reads
    // the last tag before the input size is known. ffprobe: 4, 4527.
    let mut scanned = b"FLV\x01\x01\0\0\0\x09\0\0\0\0".to_vec();
    for n in 0..3 {
        tag(&mut scanned, 9, n * 40, &frame);
    }
    tag(&mut scanned, 9, 120, &body);
    scanned.truncate(4600);
    let options = ReadVideoInfoOptions {
        scan: true,
        first_packets: false,
        ..ReadVideoInfoOptions::default()
    };
    for (data, frames, size) in [(&walked, 1, 4975), (&scanned, 4, 4527)] {
        let info = read_video_info(data, &options).unwrap().unwrap();
        let stream = &info.streams[0];
        assert_eq!(
            (stream.frame_count, stream.size),
            (Some(frames), Some(size))
        );
        assert!(info.truncated);
        for block_size in [4096, 1 << 18] {
            let mut forward = ForwardSource::new(data.as_slice()).with_block_size(block_size);
            let from_forward = read_video_info_source(&mut forward, &options)
                .unwrap()
                .unwrap();
            let stream = &from_forward.streams[0];
            assert_eq!(
                (stream.frame_count, stream.size),
                (Some(frames), Some(size)),
                "{frames} forward {block_size}"
            );
            assert!(from_forward.truncated);
        }
    }
}

#[test]
fn scans_forward_a_tag_body_in_a_skipped_block() {
    // The header of the second tag ends at 4096, so its body starts in a
    // block that reading its trailing `PreviousTagSize` skips.
    let frame = [0x22, 0x00, 0x00, 0x80, 0x03, 0x00];
    let mut data = b"FLV\x01\x01\0\0\0\x09\0\0\0\0".to_vec();
    for (timestamp, len) in [(0, 4057), (40, 5000)] {
        let mut body = vec![0; len];
        body[..6].copy_from_slice(&frame);
        tag(&mut data, 9, timestamp, &body);
    }
    let options = ReadVideoInfoOptions {
        scan: true,
        first_packets: false,
        ..ReadVideoInfoOptions::default()
    };
    let info = read_video_info(&data, &options).unwrap().unwrap();
    // ffprobe -count_packets and the sum of the packet sizes.
    let stream = &info.streams[0];
    assert_eq!((stream.frame_count, stream.size), (Some(2), Some(9055)));
    close(info.duration, 0.04);
    for block_size in [4096, 1 << 18] {
        let mut forward = ForwardSource::new(data.as_slice()).with_block_size(block_size);
        let from_forward = read_video_info_source(&mut forward, &options)
            .unwrap()
            .unwrap();
        let stream = &from_forward.streams[0];
        assert_eq!(
            (stream.frame_count, stream.size, from_forward.duration),
            (Some(2), Some(9055), info.duration),
            "forward {block_size}"
        );
    }
}

/// An FLV tag.
fn tag(out: &mut Vec<u8>, kind: u8, timestamp: u32, body: &[u8]) {
    out.push(kind);
    out.extend(&(body.len() as u32).to_be_bytes()[1..]);
    out.extend(&timestamp.to_be_bytes()[1..]);
    out.push((timestamp >> 24) as u8);
    out.extend([0, 0, 0]);
    out.extend(body);
    out.extend((body.len() as u32 + 11).to_be_bytes());
}

/// An FLV file with Sorenson H.263 video tags at `timestamps`.
fn sorenson(timestamps: &[u32]) -> Vec<u8> {
    let mut out = b"FLV\x01\x01\0\0\0\x09\0\0\0\0".to_vec();
    for &timestamp in timestamps {
        tag(
            &mut out,
            9,
            timestamp,
            &[0x22, 0x00, 0x00, 0x80, 0x03, 0x00],
        );
    }
    out
}

#[test]
fn detects_variable_frame_rates() {
    let constant: Vec<u32> = (0..40).map(|i| i * 40).collect();
    let info = read_video_info(&sorenson(&constant), &ReadVideoInfoOptions::default())
        .unwrap()
        .unwrap();
    let video = info.streams[0].video().unwrap();
    assert_eq!(video.variable_frame_rate, Some(false));
    assert_eq!(video.frame_rate, q(25, 1));
    assert_eq!((video.width, video.height), (Some(160), Some(120)));
    close(info.duration, 1.56);
    assert!(!info.duration_exact);

    let variable: Vec<u32> = (0..40).map(|i| i * 40 + (i % 3) * 15).collect();
    let info = read_video_info(&sorenson(&variable), &ReadVideoInfoOptions::default())
        .unwrap()
        .unwrap();
    let video = info.streams[0].video().unwrap();
    assert_eq!(video.variable_frame_rate, Some(true));
}

#[test]
fn reads_truncated_files() {
    let data = load("h264-aac.flv");
    let info = read_video_info(&data[..data.len() - 100], &ReadVideoInfoOptions::default())
        .unwrap()
        .unwrap();
    assert!(info.truncated);
    assert_eq!(info.streams.len(), 2);
    let data = load("h264-aac-nometa.flv");
    let info = read_video_info(&data[..data.len() - 100], &ReadVideoInfoOptions::default())
        .unwrap()
        .unwrap();
    assert!(info.truncated);
    assert_eq!(info.duration, None);
}

#[test]
fn ignores_a_trailing_tag_size_past_the_start() {
    // No metadata duration, and a last `PreviousTagSize` that is smaller
    // than the file but points before its start.
    let mut data = sorenson(&[0, 40, 80]);
    let len = data.len();
    let size = u32::try_from(len - 2).unwrap();
    data[len - 4..].copy_from_slice(&size.to_be_bytes());
    let options = ReadVideoInfoOptions::default();
    let info = read_video_info(&data, &options).unwrap().unwrap();
    assert_eq!(info.duration, None);
    assert!(info.truncated);
    let mut forward = ForwardSource::new(data.as_slice()).with_block_size(4096);
    let from_forward = read_video_info_source(&mut forward, &options)
        .unwrap()
        .unwrap();
    assert_eq!(from_forward.duration, None);
}

#[test]
fn survives_damaged_files() {
    let options = ReadVideoInfoOptions {
        scan: true,
        ..ReadVideoInfoOptions::default()
    };
    for name in [
        "h264-aac.flv",
        "h264-aac-nometa.flv",
        "h264-23976-nometa.flv",
        "flv1-mp3.flv",
        "hevc.flv",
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
            let _ = read_video_info(&damaged, &ReadVideoInfoOptions::default());
        }
        assert!(started.elapsed() < Duration::from_secs(30), "{name}");
    }
}

#[test]
fn limits_script_tags() {
    let mut data = b"FLV\x01\x05\0\0\0\x09\0\0\0\0".to_vec();
    let mut body = vec![2, 0, 10];
    body.extend(b"onMetaData");
    body.extend(vec![0u8; 200]);
    tag(&mut data, 18, 0, &body);
    let options = ReadVideoInfoOptions {
        max_header_bytes: 100,
        ..ReadVideoInfoOptions::default()
    };
    let error = read_video_info(&data, &options).unwrap().unwrap_err();
    assert_eq!(error.code(), "ERR_VIDEO_LIMIT");
}
