//! Benchmarks of format detection.
//!
//! Run them with `cargo bench -p anyfiles`. CI runs them on CodSpeed.

use std::fmt;
use std::sync::LazyLock;

use anyfiles::{Family, Format};
use anyfiles_malloc as _;
use divan::black_box;

fn main() {
    divan::main();
}

/// A named input of the detection benchmarks.
struct Sample {
    name: &'static str,
    data: Vec<u8>,
    expected: Option<Format>,
}

impl fmt::Display for Sample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name)
    }
}

/// Returns `head` padded with zeros to 4 KiB, the size that a caller
/// usually reads before it calls `detect`.
fn padded(head: &[u8]) -> Vec<u8> {
    let mut data = head.to_vec();
    data.resize(data.len().max(4096), 0);
    data
}

/// Makes a ZIP archive with stored entries, as an OOXML file starts.
fn zip_archive(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, content) in entries {
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let size = u32::try_from(content.len()).unwrap().to_le_bytes();
        out.extend_from_slice(&size);
        out.extend_from_slice(&size);
        out.extend_from_slice(&u16::try_from(name.len()).unwrap().to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(name);
        out.extend_from_slice(content);
    }
    out
}

static SAMPLES: LazyLock<Vec<Sample>> = LazyLock::new(|| {
    use anyfiles::{
        ArchiveFormat, AudioFormat, FontFormat, ImageFormat, OfficeFormat, PdfFormat, VideoFormat,
    };

    let sample = |name, data, expected| Sample {
        name,
        data,
        expected,
    };
    let docx = zip_archive(&[
        (b"[Content_Types].xml", b"<Types/>"),
        (b"_rels/.rels", b"<Relationships/>"),
        (b"docProps/core.xml", b"<cp:coreProperties/>"),
        (b"word/document.xml", b"<w:document/>"),
    ]);
    let xlsx = zip_archive(&[
        (b"[Content_Types].xml", b"<Types/>"),
        (b"_rels/.rels", b"<Relationships/>"),
        (b"docProps/core.xml", b"<cp:coreProperties/>"),
        (b"docProps/app.xml", b"<Properties/>"),
        (b"xl/workbook.xml", b"<workbook/>"),
    ]);
    let custom_properties = b"<property name=\"Report\">Quarterly report</property>".repeat(512);
    let xlsx_long_prefix = zip_archive(&[
        (b"[Content_Types].xml", b"<Types/>"),
        (b"_rels/.rels", b"<Relationships/>"),
        (b"docProps/custom.xml", &custom_properties),
        (b"xl/workbook.xml", b"<workbook/>"),
    ]);
    let odt = zip_archive(&[
        (b"mimetype", b"application/vnd.oasis.opendocument.text"),
        (b"content.xml", b"<office:document-content/>"),
    ]);
    let zip = zip_archive(&[
        (b"README.md", b"# Project"),
        (b"src/main.rs", b"fn main() {}"),
        (b"Cargo.toml", b"[package]"),
    ]);
    let mut tar = vec![0u8; 4096];
    tar[..9].copy_from_slice(b"README.md");
    tar[257..265].copy_from_slice(b"ustar\x0000");
    let mut mp3_sync = Vec::with_capacity(4096);
    // Two consecutive MPEG-1 Layer III 128 kbit/s 44.1 kHz frames (417 bytes each).
    for _ in 0..4 {
        let mut frame = vec![0xff, 0xfb, 0x90, 0x44];
        frame.resize(417, 0);
        mp3_sync.extend_from_slice(&frame);
    }
    let mut mpeg_ts = vec![0u8; 4096];
    for packet in 0..4 {
        mpeg_ts[packet * 188] = 0x47;
    }
    let mut pdf_offset = vec![b' '; 4096];
    pdf_offset[512..521].copy_from_slice(b"%PDF-2.0\n");
    // OggS page carrying an OpusHead packet.
    let mut opus = b"OggS\0\x02".to_vec();
    opus.extend_from_slice(&[0; 20]);
    opus.push(1);
    opus.push(19);
    opus.extend_from_slice(b"OpusHead\x01\x02\0\0\x80\xbb\0\0\0\0\0");
    let opus = padded(&opus);
    let mut eot = vec![0; 4096];
    eot[8..12].copy_from_slice(&0x0002_0001u32.to_le_bytes());
    eot[34..36].copy_from_slice(b"LP");
    let text = b"Plain text that matches no format. ".repeat(128);
    let samples = vec![
        sample(
            "png",
            padded(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"),
            Some(Format::Image(ImageFormat::Png)),
        ),
        sample(
            "jpeg",
            padded(b"\xff\xd8\xff\xe0\0\x10JFIF\0"),
            Some(Format::Image(ImageFormat::Jpeg)),
        ),
        sample(
            "webp",
            padded(b"RIFF\0\0\0\0WEBPVP8 "),
            Some(Format::Image(ImageFormat::Webp)),
        ),
        sample(
            "avif",
            padded(b"\0\0\0\x20ftypmif1\0\0\0\0mif1miafMA1Bavif"),
            Some(Format::Image(ImageFormat::Avif)),
        ),
        sample(
            "mp3",
            padded(b"ID3\x04\0\0\0\0\0\x02\0\0\xff\xfb\x90\x64"),
            Some(Format::Audio(AudioFormat::Mp3)),
        ),
        sample(
            "mp3_frame_sync",
            mp3_sync,
            Some(Format::Audio(AudioFormat::Mp3)),
        ),
        sample("opus", opus, Some(Format::Audio(AudioFormat::Opus))),
        sample(
            "wav",
            padded(b"RIFF\0\0\0\0WAVEfmt "),
            Some(Format::Audio(AudioFormat::Wav)),
        ),
        sample(
            "mp4",
            padded(b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2"),
            Some(Format::Video(VideoFormat::Mp4)),
        ),
        sample(
            "webm",
            padded(b"\x1a\x45\xdf\xa3\x9f\x42\x86\x81\x01\x42\x82\x84webm"),
            Some(Format::Video(VideoFormat::Webm)),
        ),
        sample("mpeg_ts", mpeg_ts, Some(Format::Video(VideoFormat::MpegTs))),
        sample(
            "woff2",
            padded(b"wOF2\0\x01\0\0"),
            Some(Format::Font(FontFormat::Woff2)),
        ),
        sample(
            "ttf",
            padded(b"\0\x01\0\0\0\x0f\0\x80"),
            Some(Format::Font(FontFormat::Ttf)),
        ),
        sample("eot", eot, Some(Format::Font(FontFormat::Eot))),
        sample(
            "gzip",
            padded(b"\x1f\x8b\x08\0\0\0\0\0\0\x03"),
            Some(Format::Archive(ArchiveFormat::Gzip)),
        ),
        sample("zip", zip, Some(Format::Archive(ArchiveFormat::Zip))),
        sample("tar", tar, Some(Format::Archive(ArchiveFormat::Tar))),
        sample(
            "pdf",
            padded(b"%PDF-1.7\n"),
            Some(Format::Pdf(PdfFormat::Pdf)),
        ),
        sample("pdf_offset", pdf_offset, Some(Format::Pdf(PdfFormat::Pdf))),
        sample("docx", docx, Some(Format::Office(OfficeFormat::Docx))),
        sample("xlsx", xlsx, Some(Format::Office(OfficeFormat::Xlsx))),
        sample(
            "xlsx_long_prefix",
            xlsx_long_prefix,
            Some(Format::Office(OfficeFormat::Xlsx)),
        ),
        sample("odt", odt, Some(Format::Office(OfficeFormat::Odt))),
        // Every family runs all of its checks before `detect` gives up.
        sample("unknown", text, None),
    ];
    for sample in &samples {
        assert_eq!(
            anyfiles::detect(&sample.data),
            sample.expected,
            "the {} sample",
            sample.name
        );
    }
    samples
});

fn samples() -> impl Iterator<Item = &'static Sample> {
    SAMPLES.iter()
}

fn find_samples(names: &[&str]) -> impl Iterator<Item = &'static Sample> {
    SAMPLES
        .iter()
        .filter(move |sample| names.contains(&sample.name))
}

/// Detects the format with every family.
#[divan::bench(name = "misc/detect", args = samples())]
fn detect(sample: &Sample) -> Option<Format> {
    anyfiles::detect(black_box(&sample.data))
}

/// Returns the number of leading bytes that `detect` needs.
#[divan::bench(name = "misc/detect_prefix_len", args = samples())]
fn detect_prefix_len(sample: &Sample) -> usize {
    anyfiles::detect_prefix_len(black_box(&sample.data))
}

/// Detects the format with the image family only.
#[divan::bench(name = "misc/detect_image", args = samples())]
fn detect_image(sample: &Sample) -> Option<Format> {
    Family::Image.detect(black_box(&sample.data))
}

/// Detects the format with the audio family only.
#[divan::bench(name = "misc/detect_audio", args = find_samples(&["mp3", "mp3_frame_sync", "opus", "wav", "unknown"]))]
fn detect_audio(sample: &Sample) -> Option<Format> {
    Family::Audio.detect(black_box(&sample.data))
}

/// Detects the format with the video family only.
#[divan::bench(name = "misc/detect_video", args = find_samples(&["mp4", "webm", "mpeg_ts", "unknown"]))]
fn detect_video(sample: &Sample) -> Option<Format> {
    Family::Video.detect(black_box(&sample.data))
}

/// Detects the format with the font family only.
#[divan::bench(name = "misc/detect_font", args = find_samples(&["ttf", "woff2", "eot", "unknown"]))]
fn detect_font(sample: &Sample) -> Option<Format> {
    Family::Font.detect(black_box(&sample.data))
}

/// Detects the format with the archive family only.
#[divan::bench(name = "misc/detect_archive", args = find_samples(&["gzip", "zip", "tar", "docx", "unknown"]))]
fn detect_archive(sample: &Sample) -> Option<Format> {
    Family::Archive.detect(black_box(&sample.data))
}

/// Detects the format with the office family only.
#[divan::bench(name = "misc/detect_office", args = find_samples(&["docx", "xlsx", "xlsx_long_prefix", "odt", "unknown"]))]
fn detect_office(sample: &Sample) -> Option<Format> {
    Family::Office.detect(black_box(&sample.data))
}

/// Reads the PDF version header, including offset scanning.
#[divan::bench(name = "misc/detect_pdf_version", args = find_samples(&["pdf", "pdf_offset", "unknown"]))]
fn detect_pdf_version(sample: &Sample) -> Option<anyfiles::PdfVersion> {
    anyfiles::pdf::detect_version(black_box(&sample.data))
}

/// Detects the format through the streaming `ByteSource` prefix reader.
#[divan::bench(name = "misc/detect_source", args = find_samples(&[
    "png", "mp3", "mp4", "woff2", "pdf", "zip", "docx", "xlsx_long_prefix", "unknown",
]))]
fn detect_source(bencher: divan::Bencher, sample: &Sample) {
    let data = sample.data.as_slice();
    assert_eq!(
        anyfiles::detect_source(&mut &*data).unwrap(),
        sample.expected
    );
    bencher.bench(|| anyfiles::detect_source(&mut black_box(data)).unwrap());
}
