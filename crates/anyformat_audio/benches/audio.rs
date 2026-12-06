//! Benchmarks of reading audio info and tags.
//!
//! Run them with `cargo bench -p anyformat_audio`. CI runs them on CodSpeed.
//!
//! The inputs are synthetic files that the benchmark makes at startup. Their
//! audio data is silence, because `read_info` does not decode audio.

use std::sync::LazyLock;

use anyformat_audio::{AudioFormat, DurationMode, ReadInfoOptions, read_info};
use divan::{Bencher, black_box};

fn main() {
    divan::main();
}

/// The number of MPEG audio frames in the MP3 input: about 5 minutes.
const MP3_FRAMES: usize = 11_500;

fn synchsafe(n: usize) -> [u8; 4] {
    [3, 2, 1, 0].map(|i| ((n >> (7 * i)) & 0x7f) as u8)
}

/// Makes an ID3v2.4 frame.
fn id3_frame(id: &str, data: &[u8]) -> Vec<u8> {
    let mut out = id.as_bytes().to_vec();
    out.extend(synchsafe(data.len()));
    out.extend([0, 0]);
    out.extend(data);
    out
}

/// Makes an ID3v2.4 text frame with UTF-8 text.
fn id3_text(id: &str, text: &str) -> Vec<u8> {
    let mut data = vec![3];
    data.extend(text.as_bytes());
    id3_frame(id, &data)
}

/// Makes the Vorbis comment body of `comments`.
fn vorbis_comment(comments: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    let vendor = b"anyformat bench";
    out.extend((vendor.len() as u32).to_le_bytes());
    out.extend(vendor);
    out.extend((comments.len() as u32).to_le_bytes());
    for comment in comments {
        out.extend((comment.len() as u32).to_le_bytes());
        out.extend(comment.as_bytes());
    }
    out
}

/// A cover picture of 64 KiB: a PNG signature and zeros.
fn cover() -> Vec<u8> {
    let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
    data.resize(64 << 10, 0);
    data
}

/// An MP3 file with an ID3v2.4 tag that has text frames and a cover picture,
/// and constant-bitrate frames without a Xing header.
static MP3: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut apic = vec![3];
    apic.extend(b"image/png\0\x03Cover\0");
    apic.extend(cover());
    let frames = [
        id3_text("TIT2", "Benchmark song"),
        id3_text("TPE1", "Benchmark artist"),
        id3_text("TALB", "Benchmark album"),
        id3_text("TRCK", "3/12"),
        id3_text("TDRC", "2026-12-06"),
        id3_text("TCON", "Jazz"),
        id3_frame("APIC", &apic),
    ]
    .concat();
    let mut data = b"ID3\x04\0\0".to_vec();
    data.extend(synchsafe(frames.len()));
    data.extend(frames);
    // MPEG-1 Layer III, 128 kbit/s, 44.1 kHz, joint stereo: 417 bytes per
    // frame without padding.
    let mut frame = vec![0xff, 0xfb, 0x90, 0x44];
    frame.resize(417, 0);
    data.extend(frame.repeat(MP3_FRAMES));
    data
});

/// A FLAC file with a Vorbis comment and a picture block.
static FLAC: LazyLock<Vec<u8>> = LazyLock::new(|| {
    fn block(kind: u8, last: bool, body: &[u8]) -> Vec<u8> {
        let mut out = vec![kind | if last { 0x80 } else { 0 }];
        out.extend(&(body.len() as u32).to_be_bytes()[1..]);
        out.extend(body);
        out
    }

    // STREAMINFO: 44.1 kHz, 2 channels, 16 bits, 10 seconds.
    let rate = 44100u32;
    let total_samples = 441_000u64;
    let mut stream_info = vec![0x10, 0x00, 0x10, 0x00, 0, 0, 0, 0, 0, 0];
    stream_info.push((rate >> 12) as u8);
    stream_info.push((rate >> 4) as u8);
    stream_info.push((((rate & 0x0f) as u8) << 4) | (1 << 1));
    stream_info.push(0xf0 | ((total_samples >> 32) as u8 & 0x0f));
    stream_info.extend((total_samples as u32).to_be_bytes());
    stream_info.extend([0xab; 16]);

    let comment = vorbis_comment(&[
        "TITLE=Benchmark song",
        "ARTIST=Benchmark artist",
        "ALBUM=Benchmark album",
        "TRACKNUMBER=3",
        "DATE=2026",
        "GENRE=Jazz",
    ]);

    let mut picture = Vec::new();
    picture.extend(3u32.to_be_bytes());
    let mime = b"image/png";
    picture.extend((mime.len() as u32).to_be_bytes());
    picture.extend(mime);
    picture.extend(0u32.to_be_bytes());
    picture.extend([0; 16]);
    let cover = cover();
    picture.extend((cover.len() as u32).to_be_bytes());
    picture.extend(cover);

    let mut data = b"fLaC".to_vec();
    data.extend(block(0, false, &stream_info));
    data.extend(block(4, false, &comment));
    data.extend(block(6, true, &picture));
    data.resize(data.len() + 4096, 0);
    data
});

/// A WAV file with PCM data and a `LIST` `INFO` chunk.
static WAV: LazyLock<Vec<u8>> = LazyLock::new(|| {
    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    let mut fmt = Vec::new();
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(2u16.to_le_bytes());
    fmt.extend(44100u32.to_le_bytes());
    fmt.extend((44100u32 * 4).to_le_bytes());
    fmt.extend(4u16.to_le_bytes());
    fmt.extend(16u16.to_le_bytes());

    let mut info = b"INFO".to_vec();
    info.extend(chunk(b"INAM", b"Benchmark song\0"));
    info.extend(chunk(b"IART", b"Benchmark artist\0"));
    info.extend(chunk(b"IPRD", b"Benchmark album\0"));
    info.extend(chunk(b"IGNR", b"Jazz\0"));

    let mut body = b"WAVE".to_vec();
    body.extend(chunk(b"fmt ", &fmt));
    body.extend(chunk(b"LIST", &info));
    body.extend(chunk(b"data", &vec![0; 44100 * 4]));
    let mut data = b"RIFF".to_vec();
    data.extend((body.len() as u32).to_le_bytes());
    data.extend(body);
    data
});

/// The inputs of the benchmarks.
#[derive(Clone, Copy, Debug)]
enum Input {
    Mp3,
    Flac,
    Wav,
}

impl Input {
    const ALL: [Self; 3] = [Self::Mp3, Self::Flac, Self::Wav];

    fn data(self) -> &'static [u8] {
        let (data, format) = match self {
            Self::Mp3 => (&*MP3, AudioFormat::Mp3),
            Self::Flac => (&*FLAC, AudioFormat::Flac),
            Self::Wav => (&*WAV, AudioFormat::Wav),
        };
        let info = read_info(data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, format);
        assert!(!info.tags.is_empty(), "{self:?} has no tags");
        data
    }
}

/// Reads the stream properties, the tags, and the picture info.
#[divan::bench(args = Input::ALL)]
fn read_info_default(bencher: Bencher, input: Input) {
    let data = input.data();
    let options = ReadInfoOptions::default();
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Reads the stream properties only.
#[divan::bench(args = Input::ALL)]
fn read_info_without_tags(bencher: Bencher, input: Input) {
    let data = input.data();
    let mut options = ReadInfoOptions::default();
    options.tags = false;
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Counts every MPEG audio frame to find the exact duration.
#[divan::bench]
fn read_info_mp3_exact_duration(bencher: Bencher) {
    let data = Input::Mp3.data();
    let mut options = ReadInfoOptions::default();
    options.duration = DurationMode::Exact;
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}
