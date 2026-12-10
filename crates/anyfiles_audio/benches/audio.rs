//! Benchmarks of reading audio info and tags.
//!
//! Run them with `cargo bench -p anyfiles_audio`. CI runs them on CodSpeed.
//!
//! The inputs are synthetic files that the benchmark makes at startup. Their
//! audio data is silence, because `read_info` does not decode audio.

use std::sync::LazyLock;

use anyfiles_audio::{
    AudioFormat, DurationMode, PictureMode, ReadInfoOptions, read_info, read_info_source,
};
use anyfiles_malloc as _;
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

/// Makes an ID3v2.3 frame (plain big-endian size).
fn id3v23_frame(id: &str, data: &[u8]) -> Vec<u8> {
    let mut out = id.as_bytes().to_vec();
    out.extend((data.len() as u32).to_be_bytes());
    out.extend([0, 0]);
    out.extend(data);
    out
}

/// Makes an ID3v2.3 UTF-16LE with BOM text frame.
fn id3v23_utf16(id: &str, text: &str) -> Vec<u8> {
    let mut data = vec![1, 0xff, 0xfe];
    for unit in text.encode_utf16() {
        data.extend(unit.to_le_bytes());
    }
    id3v23_frame(id, &data)
}

/// Makes an ID3v2.4 tag with the standard benchmark frames and a cover picture.
fn id3v24_tag() -> Vec<u8> {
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
    data
}

/// Makes the Vorbis comment body of `comments`.
fn vorbis_comment(comments: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    let vendor = b"anyfiles bench";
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

/// Makes a FLAC PICTURE block payload.
fn flac_picture_body(data: &[u8]) -> Vec<u8> {
    let mut picture = Vec::new();
    picture.extend(3u32.to_be_bytes());
    let mime = b"image/png";
    picture.extend((mime.len() as u32).to_be_bytes());
    picture.extend(mime);
    picture.extend(0u32.to_be_bytes());
    picture.extend([0; 16]);
    picture.extend((data.len() as u32).to_be_bytes());
    picture.extend(data);
    picture
}

/// Base64-encodes `bytes` with standard alphabet and padding.
fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Makes a FLAC STREAMINFO block body (44.1 kHz, 2 channels, 16 bits, 10 seconds).
fn flac_stream_info(total_samples: u64) -> Vec<u8> {
    let rate = 44100u32;
    let mut stream_info = vec![0x10, 0x00, 0x10, 0x00, 0, 0, 0, 0, 0, 0];
    stream_info.push((rate >> 12) as u8);
    stream_info.push((rate >> 4) as u8);
    stream_info.push((((rate & 0x0f) as u8) << 4) | (1 << 1));
    stream_info.push(0xf0 | ((total_samples >> 32) as u8 & 0x0f));
    stream_info.extend((total_samples as u32).to_be_bytes());
    stream_info.extend([0xab; 16]);
    stream_info
}

fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(body);
    out
}

fn mp4_data_box(type_code: u32, value: &[u8]) -> Vec<u8> {
    let mut body = type_code.to_be_bytes().to_vec();
    body.extend([0; 4]);
    body.extend(value);
    mp4_box(b"data", &body)
}

fn mp4_mdhd(timescale: u32, duration: u32) -> Vec<u8> {
    let mut body = vec![0; 12];
    body.extend(timescale.to_be_bytes());
    body.extend(duration.to_be_bytes());
    body.extend([0; 4]);
    mp4_box(b"mdhd", &body)
}

fn mp4_mp4a(average_bitrate: u32) -> Vec<u8> {
    let mut entry = vec![0; 16];
    entry.extend(2u16.to_be_bytes());
    entry.extend(16u16.to_be_bytes());
    entry.extend([0; 4]);
    entry.extend((44100u32 << 16).to_be_bytes());
    let mut config = vec![0x40, 0x15, 0, 0, 0];
    config.extend(160_000u32.to_be_bytes());
    config.extend(average_bitrate.to_be_bytes());
    config.extend([0x05, 0x80, 0x80, 0x80, 0x02, 0x12, 0x10]);
    let mut es = vec![0, 1, 0, 0x04, config.len() as u8];
    es.extend(config);
    let mut esds = vec![0; 4];
    esds.extend([0x03, es.len() as u8]);
    esds.extend(es);
    entry.extend(mp4_box(b"esds", &esds));
    mp4_box(b"mp4a", &entry)
}

/// Makes an Ogg page containing `packets` (splitting packets across multiple
/// pages when a packet exceeds a single page's 255-segment limit).
fn ogg_pages(header_type: u8, granule: u64, serial: u32, packets: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut segments = Vec::new();
    let mut body = Vec::new();
    let mut first_page = true;

    let flush = |out: &mut Vec<u8>, ht: u8, gr: u64, segs: &mut Vec<u8>, data: &mut Vec<u8>| {
        out.extend_from_slice(b"OggS\0");
        out.push(ht);
        out.extend(gr.to_le_bytes());
        out.extend(serial.to_le_bytes());
        out.extend([0; 8]);
        out.push(segs.len() as u8);
        out.append(segs);
        out.append(data);
    };

    for packet in packets {
        let mut offset = 0;
        loop {
            let chunk_len = (packet.len() - offset).min(255);
            if segments.len() == 255 {
                let ht = if first_page {
                    header_type & !0x04
                } else {
                    0x01
                };
                first_page = false;
                flush(&mut out, ht, u64::MAX, &mut segments, &mut body);
            }
            segments.push(chunk_len as u8);
            body.extend_from_slice(&packet[offset..offset + chunk_len]);
            offset += chunk_len;
            if chunk_len < 255 {
                break;
            }
        }
    }
    let ht = if first_page {
        header_type
    } else {
        (header_type & 0x04) | 0x01
    };
    flush(&mut out, ht, granule, &mut segments, &mut body);
    out
}

/// An MP3 file with an ID3v2.4 tag that has text frames and a cover picture,
/// and constant-bitrate frames without a Xing header.
static MP3: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut data = id3v24_tag();
    // MPEG-1 Layer III, 128 kbit/s, 44.1 kHz, joint stereo: 417 bytes per
    // frame without padding.
    let mut frame = vec![0xff, 0xfb, 0x90, 0x44];
    frame.resize(417, 0);
    data.extend(frame.repeat(MP3_FRAMES));
    data
});

/// An MP3 file with leading data and an ID3v2 tag between frame groups.
static MP3_GAPPED: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut data = id3v24_tag();
    data.resize(data.len() + 64 * 1024 - 1, 0);
    let mut frame = vec![0xff, 0xfb, 0x90, 0x44];
    frame.resize(417, 0);
    let frames = frame.repeat(64);
    data.extend_from_slice(&frames);
    data.extend(id3v24_tag());
    data.extend(frames);
    data
});

/// An MP3 file with an ID3v2.4 tag and a Xing VBR header in the first frame.
static MP3_XING: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut data = id3v24_tag();
    let mut first = vec![0xff, 0xfb, 0x90, 0x44];
    first.resize(36, 0);
    first.extend_from_slice(b"Xing");
    // Frames + bytes flags.
    first.extend(0x0000_0003u32.to_be_bytes());
    first.extend((MP3_FRAMES as u32).to_be_bytes());
    first.extend(((MP3_FRAMES * 417) as u32).to_be_bytes());
    first.resize(417, 0);
    data.extend(first);
    let mut frame = vec![0xff, 0xfb, 0x90, 0x44];
    frame.resize(417, 0);
    data.extend(frame.repeat(64));
    data
});

/// An MP3 file with a 64 KiB cover picture in an unsynchronised ID3v2.4 frame.
static MP3_UNSYNC_PICTURE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut picture = cover();
    for offset in (256..picture.len()).step_by(256) {
        picture[offset] = 0xff;
    }
    let mut apic = vec![3];
    apic.extend(b"image/png\0\x03Cover\0");
    for &byte in &picture {
        apic.push(byte);
        if byte == 0xff {
            apic.push(0);
        }
    }
    let mut frame = id3_frame("APIC", &apic);
    frame[9] = 0x02;
    let mut data = b"ID3\x04\0\0".to_vec();
    data.extend(synchsafe(frame.len()));
    data.extend(frame);
    let mut frame = vec![0xff, 0xfb, 0x90, 0x44];
    frame.resize(417, 0);
    data.extend(frame.repeat(64));
    let mut options = ReadInfoOptions::default();
    options.pictures = PictureMode::Data;
    let info = read_info(&data, &options).unwrap();
    assert_eq!(info.pictures[0].data.as_deref(), Some(picture.as_slice()));
    data
});

/// An MP3 file with APEv2 and ID3v1.1 footer tags (no leading ID3v2).
static MP3_ID3V1_APE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut frame = vec![0xff, 0xfb, 0x90, 0x44];
    frame.resize(417, 0);
    let mut data = frame.repeat(256);

    // APEv2 tag items.
    let mut items = Vec::new();
    let ape_entries = [
        ("Title", "Benchmark song"),
        ("Artist", "Benchmark artist"),
        ("Album", "Benchmark album"),
        ("Year", "2026"),
        ("Genre", "Jazz"),
        ("Track", "3/12"),
    ];
    for (key, value) in ape_entries {
        items.extend((value.len() as u32).to_le_bytes());
        items.extend(0u32.to_le_bytes());
        items.extend(key.as_bytes());
        items.push(0);
        items.extend(value.as_bytes());
    }
    let size = (items.len() + 32) as u32;
    let count = ape_entries.len() as u32;
    // APEv2 header (flags: has header + is header).
    data.extend_from_slice(b"APETAGEX");
    data.extend(2000u32.to_le_bytes());
    data.extend(size.to_le_bytes());
    data.extend(count.to_le_bytes());
    data.extend(0xa000_0000u32.to_le_bytes());
    data.extend([0; 8]);
    data.extend(items);
    // APEv2 footer (flags: has header).
    data.extend_from_slice(b"APETAGEX");
    data.extend(2000u32.to_le_bytes());
    data.extend(size.to_le_bytes());
    data.extend(count.to_le_bytes());
    data.extend(0x8000_0000u32.to_le_bytes());
    data.extend([0; 8]);

    // ID3v1.1 footer (128 bytes).
    let mut v1 = b"TAG".to_vec();
    let mut push_field = |s: &str, len: usize| {
        let mut b = s.as_bytes().to_vec();
        b.resize(len, 0);
        v1.extend(b);
    };
    push_field("Benchmark song", 30);
    push_field("Benchmark artist", 30);
    push_field("Benchmark album", 30);
    push_field("2026", 4);
    push_field("Benchmark comment", 28);
    v1.extend([0, 3, 8]); // track 3, genre 8 (Jazz)
    assert_eq!(v1.len(), 128);
    data.extend(v1);
    data
});

/// An MP3 file with an ID3v2.3 tag using UTF-16LE text frames.
static MP3_ID3V23_UTF16: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let frames = [
        id3v23_utf16("TIT2", "Benchmark song — 日本語"),
        id3v23_utf16("TPE1", "Benchmark artist"),
        id3v23_utf16("TALB", "Benchmark album"),
        id3v23_utf16("TRCK", "3/12"),
        id3v23_utf16("TYER", "2026"),
        id3v23_utf16("TCON", "(8)Jazz"),
    ]
    .concat();
    let mut data = b"ID3\x03\0\0".to_vec();
    data.extend(synchsafe(frames.len()));
    data.extend(frames);
    let mut frame = vec![0xff, 0xfb, 0x90, 0x44];
    frame.resize(417, 0);
    data.extend(frame.repeat(256));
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

    let stream_info = flac_stream_info(441_000);
    let comment = vorbis_comment(&[
        "TITLE=Benchmark song",
        "ARTIST=Benchmark artist",
        "ALBUM=Benchmark album",
        "TRACKNUMBER=3",
        "DATE=2026",
        "GENRE=Jazz",
    ]);
    let picture = flac_picture_body(&cover());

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

/// An M4A file with AAC audio metadata, iTunes `ilst` tags, and a 64 KiB cover picture.
static M4A: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend(mp4_mp4a(128_000));
    let stbl = mp4_box(b"stbl", &mp4_box(b"stsd", &stsd));
    let minf = mp4_box(b"minf", &stbl);
    let mut hdlr = vec![0; 8];
    hdlr.extend(b"soun");
    hdlr.extend([0; 12]);
    let mdia = mp4_box(
        b"mdia",
        &[mp4_mdhd(44100, 441_000), mp4_box(b"hdlr", &hdlr), minf].concat(),
    );
    let trak = mp4_box(b"trak", &mdia);

    let mut freeform = mp4_box(b"mean", b"\0\0\0\0com.apple.iTunes");
    freeform.extend(mp4_box(b"name", b"\0\0\0\0ISRC"));
    freeform.extend(mp4_data_box(1, b"USRC17607839"));
    let items = [
        mp4_box(b"\xa9nam", &mp4_data_box(1, b"Benchmark song")),
        mp4_box(b"\xa9ART", &mp4_data_box(1, b"Benchmark artist")),
        mp4_box(b"\xa9alb", &mp4_data_box(1, b"Benchmark album")),
        mp4_box(b"\xa9day", &mp4_data_box(1, b"2026")),
        mp4_box(b"trkn", &mp4_data_box(0, &[0, 0, 0, 3, 0, 12, 0, 0])),
        mp4_box(b"gnre", &mp4_data_box(0, &[0, 9])),
        mp4_box(b"tmpo", &mp4_data_box(21, &[0, 120])),
        mp4_box(b"covr", &mp4_data_box(14, &cover())),
        mp4_box(b"----", &freeform),
    ]
    .concat();
    let ilst = mp4_box(b"ilst", &items);
    let mut meta = vec![0; 4];
    let mut meta_hdlr = vec![0; 8];
    meta_hdlr.extend(b"mdir");
    meta_hdlr.extend([0; 12]);
    meta.extend(mp4_box(b"hdlr", &meta_hdlr));
    meta.extend(ilst);
    let udta = mp4_box(b"udta", &mp4_box(b"meta", &meta));
    let moov = mp4_box(b"moov", &[trak, udta].concat());

    let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
    data.extend(mp4_box(b"mdat", &vec![0; 64 << 10]));
    data.extend(moov);
    data
});

/// An M4A file with audio and metadata tracks. Its AAC config has no average
/// bitrate, so the reader uses the sizes of the 65,536 audio samples.
static M4A_SAMPLE_SIZES: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let count = 65_536u32;
    let sample_frames = count * 1024;
    let mut sizes = vec![0; 8];
    sizes.extend(count.to_be_bytes());
    let mut bytes = 0;
    for i in 0..count {
        let size = 160 + i % 64;
        sizes.extend(size.to_be_bytes());
        bytes += size;
    }

    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend(mp4_mp4a(0));
    let stbl = mp4_box(
        b"stbl",
        &[mp4_box(b"stsd", &stsd), mp4_box(b"stsz", &sizes)].concat(),
    );
    let audio = mp4_box(
        b"mdia",
        &[
            mp4_mdhd(44_100, sample_frames),
            mp4_box(b"hdlr", b"\0\0\0\0\0\0\0\0soun"),
            mp4_box(b"minf", &stbl),
        ]
        .concat(),
    );
    let meta = mp4_box(b"mdia", &mp4_box(b"hdlr", b"\0\0\0\0\0\0\0\0meta"));
    let moov = mp4_box(
        b"moov",
        &[mp4_box(b"trak", &audio), mp4_box(b"trak", &meta)].concat(),
    );
    let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A mp42isom");
    data.extend(moov);
    data.extend(mp4_box(b"mdat", &vec![0; bytes as usize + 64 * 1024]));

    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    let bitrate = (f64::from(bytes) * 8.0 * 44_100.0 / f64::from(sample_frames)).round();
    assert_eq!(info.bitrate, Some(bitrate as u32));
    data
});

/// A fragmented M4A file with 200 `moof` + `mdat` fragments.
static M4A_FRAGMENTED: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
    stsd.extend(mp4_mp4a(128_000));
    let stbl = mp4_box(b"stbl", &mp4_box(b"stsd", &stsd));
    let mut hdlr = vec![0; 8];
    hdlr.extend(b"soun");
    hdlr.extend([0; 12]);
    let mdia = mp4_box(
        b"mdia",
        &[
            mp4_mdhd(44100, 0),
            mp4_box(b"hdlr", &hdlr),
            mp4_box(b"minf", &stbl),
        ]
        .concat(),
    );
    let mut tkhd = vec![0; 12];
    tkhd.extend(1u32.to_be_bytes());
    tkhd.extend([0; 68]);
    let trak = mp4_box(b"trak", &[mp4_box(b"tkhd", &tkhd), mdia].concat());
    let mut trex = vec![0; 4];
    trex.extend(1u32.to_be_bytes());
    trex.extend(1u32.to_be_bytes());
    trex.extend(1024u32.to_be_bytes());
    trex.extend(256u32.to_be_bytes());
    trex.extend([0; 4]);
    let mvex = mp4_box(b"mvex", &mp4_box(b"trex", &trex));
    let moov = mp4_box(b"moov", &[trak, mvex].concat());

    let mut tfhd = vec![0, 0, 0, 0];
    tfhd.extend(1u32.to_be_bytes());
    let mut trun = 0x0000_0001u32.to_be_bytes().to_vec();
    trun.extend(40u32.to_be_bytes());
    trun.extend(0u32.to_be_bytes());
    let traf = mp4_box(
        b"traf",
        &[mp4_box(b"tfhd", &tfhd), mp4_box(b"trun", &trun)].concat(),
    );
    let moof = mp4_box(b"moof", &traf);
    let mdat = mp4_box(b"mdat", &[0; 512]);

    let mut data = mp4_box(b"ftyp", b"M4A \0\0\0\0M4A iso6");
    data.extend(moov);
    for _ in 0..200 {
        data.extend(&moof);
        data.extend(&mdat);
    }
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.format, AudioFormat::M4a);
    assert!(info.duration.unwrap() > 180.0);
    data
});

/// An Ogg Vorbis file with Vorbis comments and a base64 `METADATA_BLOCK_PICTURE`.
static OGG_VORBIS: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut ident = b"\x01vorbis\0\0\0\0\x02".to_vec();
    ident.extend(44100u32.to_le_bytes());
    ident.extend(0u32.to_le_bytes());
    ident.extend(192_000u32.to_le_bytes());
    ident.extend([0; 6]);
    let pic_comment = format!(
        "METADATA_BLOCK_PICTURE={}",
        base64_encode(&flac_picture_body(&cover()))
    );
    let mut tags = b"\x03vorbis".to_vec();
    tags.extend(vorbis_comment(&[
        "TITLE=Benchmark song",
        "ARTIST=Benchmark artist",
        "ALBUM=Benchmark album",
        "TRACKNUMBER=3/12",
        "DATE=2026",
        "GENRE=Jazz",
        &pic_comment,
    ]));
    tags.push(1);
    let mut data = ogg_pages(0x02, 0, 1, &[&ident]);
    data.extend(ogg_pages(0, 0, 1, &[&tags, b"\x05vorbis setup"]));
    data.extend(ogg_pages(0, 44100 * 5, 1, &[&[0; 4096]]));
    data.extend(ogg_pages(0x04, 44100 * 10, 1, &[&[0; 4096]]));
    data
});

/// An Ogg Opus file with `OpusTags`.
static OPUS: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut head = b"OpusHead\x01\x02".to_vec();
    head.extend(312u16.to_le_bytes());
    head.extend(48_000u32.to_le_bytes());
    head.extend([0, 0, 0]);
    let mut tags = b"OpusTags".to_vec();
    tags.extend(vorbis_comment(&[
        "TITLE=Benchmark song",
        "ARTIST=Benchmark artist",
        "ALBUM=Benchmark album",
        "TRACKNUMBER=3",
        "DATE=2026",
        "GENRE=Jazz",
    ]));
    let mut data = ogg_pages(0x02, 0, 7, &[&head]);
    data.extend(ogg_pages(0, 0, 7, &[&tags]));
    data.extend(ogg_pages(0, 48_000 * 5, 7, &[&[0; 4096]]));
    data.extend(ogg_pages(0x04, 48_000 * 10 + 312, 7, &[&[0; 4096]]));
    data
});

/// A chained Ogg Opus file with 3 logical streams.
static OGG_CHAINED: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut data = Vec::new();
    for serial in [10u32, 11, 12] {
        let mut head = b"OpusHead\x01\x02".to_vec();
        head.extend(312u16.to_le_bytes());
        head.extend(48_000u32.to_le_bytes());
        head.extend([0, 0, 0]);
        let title = format!("TITLE=Track {serial}");
        let mut tags = b"OpusTags".to_vec();
        tags.extend(vorbis_comment(&[&title, "ARTIST=Benchmark artist"]));
        data.extend(ogg_pages(0x02, 0, serial, &[&head]));
        data.extend(ogg_pages(0, 0, serial, &[&tags]));
        data.extend(ogg_pages(0, 48_000 * 2, serial, &[&[0; 2048]]));
        data.extend(ogg_pages(0x04, 48_000 * 4 + 312, serial, &[&[0; 2048]]));
    }
    let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
    assert_eq!(info.format, AudioFormat::Opus);
    assert_eq!(info.tag_blocks.len(), 3);
    data
});

/// An Ogg FLAC file with Vorbis comments and a FLAC picture block.
static OGG_FLAC: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut head = b"\x7fFLAC\x01\x00\x00\x02fLaC\x00\x00\x00\x22".to_vec();
    head.extend(flac_stream_info(0));
    let mut tags = vec![0x04, 0, 0, 0];
    tags.extend(vorbis_comment(&[
        "TITLE=Benchmark song",
        "ARTIST=Benchmark artist",
        "ALBUM=Benchmark album",
        "DATE=2026",
        "GENRE=Jazz",
    ]));
    let mut picture = vec![0x86, 0, 0, 0];
    picture.extend(flac_picture_body(&cover()));
    let mut data = ogg_pages(0x02, 0, 3, &[&head]);
    data.extend(ogg_pages(0, 0, 3, &[&tags, &picture]));
    data.extend(ogg_pages(0x04, 441_000, 3, &[&[0; 4096]]));
    data
});

/// An AIFF file with `COMM`, text chunks, an embedded `ID3 ` chunk, and `SSND`.
static AIFF: LazyLock<Vec<u8>> = LazyLock::new(|| {
    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    let mut comm = 2u16.to_be_bytes().to_vec();
    comm.extend(441_000u32.to_be_bytes());
    comm.extend(16u16.to_be_bytes());
    // 44100 Hz as 80-bit IEEE 754 extended float.
    comm.extend([0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);

    let mut body = b"AIFF".to_vec();
    body.extend(chunk(b"COMM", &comm));
    body.extend(chunk(b"NAME", b"Benchmark song"));
    body.extend(chunk(b"AUTH", b"Benchmark artist"));
    body.extend(chunk(b"ANNO", b"Benchmark note"));
    body.extend(chunk(b"ID3 ", &id3v24_tag()));
    body.extend(chunk(b"SSND", &vec![0; 44100 * 4]));
    let mut out = b"FORM".to_vec();
    out.extend((body.len() as u32).to_be_bytes());
    out.extend(body);
    out
});

/// The inputs of the benchmarks.
#[derive(Clone, Copy, Debug)]
enum Input {
    Mp3,
    Flac,
    Wav,
    M4a,
    OggVorbis,
    Opus,
    OggFlac,
    Aiff,
}

impl Input {
    const ALL: [Self; 8] = [
        Self::Mp3,
        Self::Flac,
        Self::Wav,
        Self::M4a,
        Self::OggVorbis,
        Self::Opus,
        Self::OggFlac,
        Self::Aiff,
    ];

    fn data(self) -> &'static [u8] {
        let (data, format) = match self {
            Self::Mp3 => (&*MP3, AudioFormat::Mp3),
            Self::Flac => (&*FLAC, AudioFormat::Flac),
            Self::Wav => (&*WAV, AudioFormat::Wav),
            Self::M4a => (&*M4A, AudioFormat::M4a),
            Self::OggVorbis => (&*OGG_VORBIS, AudioFormat::Ogg),
            Self::Opus => (&*OPUS, AudioFormat::Opus),
            Self::OggFlac => (&*OGG_FLAC, AudioFormat::Ogg),
            Self::Aiff => (&*AIFF, AudioFormat::Aiff),
        };
        let info = read_info(data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, format);
        assert!(!info.tags.is_empty(), "{self:?} has no tags");
        data
    }
}

/// Inputs that contain embedded cover artwork.
#[derive(Clone, Copy, Debug)]
enum PictureInput {
    Mp3,
    Flac,
    M4a,
    OggVorbis,
}

impl PictureInput {
    const ALL: [Self; 4] = [Self::Mp3, Self::Flac, Self::M4a, Self::OggVorbis];

    fn data(self) -> &'static [u8] {
        let data = match self {
            Self::Mp3 => &*MP3,
            Self::Flac => &*FLAC,
            Self::M4a => &*M4A,
            Self::OggVorbis => &*OGG_VORBIS,
        };
        let mut options = ReadInfoOptions::default();
        options.pictures = PictureMode::Data;
        let info = read_info(data, &options).unwrap();
        assert_eq!(info.pictures.len(), 1, "{self:?} picture count");
        assert_eq!(
            info.pictures[0].data.as_deref().map(<[u8]>::len),
            Some(64 << 10)
        );
        data
    }
}

/// MP3 tag and header variants.
#[derive(Clone, Copy, Debug)]
enum Mp3Variant {
    Xing,
    Id3v1Ape,
    Id3v23Utf16,
}

impl Mp3Variant {
    const ALL: [Self; 3] = [Self::Xing, Self::Id3v1Ape, Self::Id3v23Utf16];

    fn data(self) -> &'static [u8] {
        let data = match self {
            Self::Xing => &*MP3_XING,
            Self::Id3v1Ape => &*MP3_ID3V1_APE,
            Self::Id3v23Utf16 => &*MP3_ID3V23_UTF16,
        };
        let info = read_info(data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::Mp3);
        assert!(!info.tags.is_empty(), "{self:?} has no tags");
        data
    }
}

/// Reads the stream properties, the tags, and the picture info.
#[divan::bench(name = "audio/read_info_default", args = Input::ALL)]
fn read_info_default(bencher: Bencher, input: Input) {
    let data = input.data();
    let options = ReadInfoOptions::default();
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Reads the stream properties only.
#[divan::bench(name = "audio/read_info_without_tags", args = Input::ALL)]
fn read_info_without_tags(bencher: Bencher, input: Input) {
    let data = input.data();
    let mut options = ReadInfoOptions::default();
    options.tags = false;
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Reads the stream properties and tags with full picture bytes.
#[divan::bench(name = "audio/read_info_picture_data", args = PictureInput::ALL)]
fn read_info_picture_data(bencher: Bencher, input: PictureInput) {
    let data = input.data();
    let mut options = ReadInfoOptions::default();
    options.pictures = PictureMode::Data;
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Reads the full cover picture from an unsynchronised ID3v2.4 frame.
#[divan::bench(name = "audio/read_info_mp3_unsync_picture")]
fn read_info_mp3_unsync_picture(bencher: Bencher) {
    let data = &*MP3_UNSYNC_PICTURE;
    let mut options = ReadInfoOptions::default();
    options.pictures = PictureMode::Data;
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Reads the stream properties and tags while skipping pictures.
#[divan::bench(name = "audio/read_info_picture_none", args = PictureInput::ALL)]
fn read_info_picture_none(bencher: Bencher, input: PictureInput) {
    let data = input.data();
    let mut options = ReadInfoOptions::default();
    options.pictures = PictureMode::None;
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Reads MP3 files with Xing VBR headers, APEv2/ID3v1 footers, or UTF-16 ID3v2.3 tags.
#[divan::bench(name = "audio/read_info_mp3_variant", args = Mp3Variant::ALL)]
fn read_info_mp3_variant(bencher: Bencher, variant: Mp3Variant) {
    let data = variant.data();
    let options = ReadInfoOptions::default();
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Finds MPEG audio frames across data outside the audio stream.
#[divan::bench(name = "audio/read_info_mp3_gapped_exact_duration")]
fn read_info_mp3_gapped_exact_duration(bencher: Bencher) {
    let data = &*MP3_GAPPED;
    let mut options = ReadInfoOptions::default();
    options.tags = false;
    options.duration = DurationMode::Exact;
    assert_eq!(
        read_info(data, &options).unwrap().sample_frames,
        Some(128 * 1152)
    );
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Counts every MPEG audio frame to find the exact duration.
#[divan::bench(name = "audio/read_info_mp3_exact_duration")]
fn read_info_mp3_exact_duration(bencher: Bencher) {
    let data = Input::Mp3.data();
    let mut options = ReadInfoOptions::default();
    options.duration = DurationMode::Exact;
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Sums the variable sample sizes of an AAC track to calculate its bitrate.
#[divan::bench(name = "audio/read_info_m4a_sample_sizes")]
fn read_info_m4a_sample_sizes(bencher: Bencher) {
    let data = &*M4A_SAMPLE_SIZES;
    let options = ReadInfoOptions::default();
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Reads a fragmented M4A file across 200 `moof` fragments.
#[divan::bench(name = "audio/read_info_m4a_fragmented")]
fn read_info_m4a_fragmented(bencher: Bencher) {
    let data = &*M4A_FRAGMENTED;
    let options = ReadInfoOptions::default();
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Reads a chained Ogg Opus file with 3 logical streams.
#[divan::bench(name = "audio/read_info_ogg_chained")]
fn read_info_ogg_chained(bencher: Bencher) {
    let data = &*OGG_CHAINED;
    let options = ReadInfoOptions::default();
    bencher.bench(|| read_info(black_box(data), &options).unwrap());
}

/// Reads audio info through the random-access `ByteSource` interface.
#[divan::bench(name = "audio/read_info_source_default", args = Input::ALL)]
fn read_info_source_default(bencher: Bencher, input: Input) {
    let data = input.data();
    let options = ReadInfoOptions::default();
    bencher.bench(|| {
        let mut slice = black_box(data);
        read_info_source(&mut slice, &options).unwrap().unwrap()
    });
}
