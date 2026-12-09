//! Checks that detection does not panic on truncated or malformed input.
//!
//! The inputs are deterministic: every truncation of inputs that carry a
//! signature, and pseudo-random buffers that start with known magic numbers.
//! The tests only check that detection returns.

use anyfiles::source::MAX_PREFIX_LEN;
use anyfiles::{Family, pdf};

/// The number of pseudo-random buffers.
const RANDOM_CASES: usize = 20_000;

/// The largest length of a pseudo-random buffer.
const MAX_RANDOM_LEN: usize = 600;

/// A xorshift64 generator with a fixed seed, so that every run sees the same
/// inputs.
struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Returns a value in `0..bound`.
    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn byte(&mut self) -> u8 {
        self.next() as u8
    }
}

/// Runs every detection entry point on `data`.
fn check(data: &[u8]) {
    let _ = anyfiles::detect(data);
    let len = anyfiles::detect_prefix_len(data);
    assert!(
        len <= MAX_PREFIX_LEN,
        "detect_prefix_len {len} for {data:02x?}"
    );
    for &family in Family::ALL {
        let _ = family.detect(data);
        let len = family.detect_prefix_len(data);
        assert!(
            len <= MAX_PREFIX_LEN,
            "{} detect_prefix_len {len} for {data:02x?}",
            family.as_str()
        );
    }
    let _ = pdf::detect_version(data);
    let _ = anyfiles::detect_source(&mut &data[..]).unwrap();
}

/// Returns the local file header and the stored data of one ZIP entry.
fn zip_entry(name: &[u8], content: &[u8], flags: u16, size: u32) -> Vec<u8> {
    let mut out = b"PK\x03\x04".to_vec();
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&[0; 10]);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(name);
    out.extend_from_slice(content);
    out
}

/// Returns an `ftyp` box with a declared `size` and the given brands.
fn ftyp(size: u32, major: &[u8; 4], compatible: &[&[u8; 4]]) -> Vec<u8> {
    let mut out = size.to_be_bytes().to_vec();
    out.extend_from_slice(b"ftyp");
    out.extend_from_slice(major);
    out.extend_from_slice(&[0; 4]);
    for brand in compatible {
        out.extend_from_slice(*brand);
    }
    out
}

/// Returns inputs that start with the signature of a format, or that look
/// like one.
fn seeds() -> Vec<Vec<u8>> {
    let mut seeds: Vec<Vec<u8>> = [
        // Image.
        &b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..],
        b"\xff\xd8\xff\xe0\0\x10JFIF\0",
        b"GIF87a\x01\0\x01\0",
        b"GIF89a\x01\0\x01\0",
        b"RIFF\x1a\0\0\0WEBPVP8L",
        b"RIFF\xff\xff\xff\xffWEBPVP8X",
        b"\xff\x0a\xfa\x7f",
        b"\x00\x00\x00\x0cJXL \x0d\x0a\x87\x0a",
        b"II*\0\x08\0\0\0",
        b"MM\0*\0\0\0\x08",
        b"II+\0\x08\0\0\0",
        b"MM\0+\0\x08\0\0",
        b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0",
        b"\0\0\x01\0\x01\0\x10\x10",
        b"qoif\0\0\0\x01\0\0\0\x01\x04\0",
        // Video.
        b"\x1a\x45\xdf\xa3\x9f\x42\x86\x81\x01\x42\xf7\x81\x01\x42\x82\x84webm",
        b"\x1a\x45\xdf\xa3\xa3\x42\x86\x81\x01\x42\x82\x88matroska",
        b"\x1a\x45\xdf\xa3\x42\x82\xff",
        b"\x1a\x45\xdf\xa3\x42\x82\x01\xff\xff\xff\xff\xff\xff\xff",
        b"\x1a\x45\xdf\xa3\x42\x82\x00",
        b"RIFF\0\0\0\0AVI LIST",
        b"FLV\x01\x05\0\0\0\x09",
        b"\0\0\x01\xba\x44\0\x04",
        // Audio.
        b"ID3\x04\0\0\0\0\0\x02\0\0\xff\xfb\x90\x64",
        b"ID3\x04\0\x10\0\0\0\x02\0\0\xff\xfb\x90\x64",
        b"ID3\x04\0\xff\x7f\x7f\x7f\x7f",
        b"ID3\x04\0\0\x80\0\0\0",
        b"ID3\x04\0\0\0\0\0\x00fLaC\0\0\0\x22",
        b"\xff\xfb\x90\x64",
        b"\xff\xf1\x50\x80",
        b"fLaC\0\0\0\x22",
        b"RIFF\x24\0\0\0WAVEfmt ",
        b"FORM\0\0\0\x2eAIFFCOMM",
        b"FORM\0\0\0\x2eAIFCCOMM",
        b"OggS\0\x02\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\x1e\x01vorbis",
        b"OggS\0\x02\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\x13OpusHead",
        b"OggS\0\x02\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\xff\xff",
        b"MThd\0\0\0\x06",
        b"#!AMR\n",
        // Font.
        b"\0\x01\0\0\0\x0f\0\x80",
        b"true\0\x0f\0\x80",
        b"OTTO\0\x0b\0\x80",
        b"ttcf\0\x01\0\0",
        b"wOFF\0\x01\0\0",
        b"wOF2OTTO",
        // Archive.
        b"PK\x05\x06\0\0\0\0\0\0\0\0",
        b"\x1f\x8b\x08\0\0\0\0\0\0\x03",
        b"BZh91AY&SY",
        b"BZh9\x17\x72\x45\x38\x50\x90",
        b"\xfd7zXZ\0\0\x04",
        b"\x28\xb5\x2f\xfd\x24\x05",
        b"\x04\x22\x4d\x18\x64\x40",
        b"7z\xbc\xaf\x27\x1c\0\x04",
        b"Rar!\x1a\x07\0\xcf",
        b"Rar!\x1a\x07\x01\0\x33",
        // PDF.
        b"%PDF-1.7\n",
        b"%PDF-2.0\n",
        b"%PDF-",
        b"%%%%%%%%%%%%%%%%%PDF-1.4",
        // Office.
        b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1",
        b"{\\rtf1\\ansi",
    ]
    .iter()
    .map(|seed| seed.to_vec())
    .collect();

    // ISO BMFF `ftyp` boxes with small, large, and exact sizes.
    for size in [0, 1, 8, 15, 16, 0x14, 0x18, 0x1c, 0x60, 0xffff, u32::MAX] {
        seeds.push(ftyp(size, b"avif", &[b"avif", b"mif1", b"miaf"]));
        seeds.push(ftyp(size, b"mif1", &[b"mif1", b"heic"]));
        seeds.push(ftyp(size, b"isom", &[b"isom", b"iso2"]));
        seeds.push(ftyp(size, b"qt  ", &[b"qt  "]));
        seeds.push(ftyp(size, b"3gp5", &[]));
        seeds.push(ftyp(size, b"M4A ", &[b"M4A ", b"mp42"]));
    }

    // ZIP local file headers, with the mimetype entry of OpenDocument files,
    // the identifying entries of OOXML files, and data descriptors.
    for (name, content) in [
        (
            &b"mimetype"[..],
            &b"application/vnd.oasis.opendocument.text"[..],
        ),
        (
            b"mimetype",
            b"application/vnd.oasis.opendocument.spreadsheet",
        ),
        (
            b"mimetype",
            b"application/vnd.oasis.opendocument.presentation",
        ),
        (b"mimetype", b"application/epub+zip"),
        (b"[Content_Types].xml", b"<Types/>"),
        (b"word/document.xml", b"<w:document/>"),
        (b"xl/workbook.xml", b""),
        (b"ppt/presentation.xml", b""),
        (b"readme.txt", b"hello"),
    ] {
        let size = content.len() as u32;
        let mut archive = zip_entry(name, content, 0, size);
        archive.extend(zip_entry(b"word/document.xml", b"", 0, 0));
        seeds.push(archive);
        seeds.push(zip_entry(name, content, 0x08, 0));
        seeds.push(zip_entry(name, content, 0, u32::MAX));
        seeds.push(zip_entry(name, content, 0, size + 1));
    }

    // A tar header with `ustar` at offset 257.
    for magic in [&b"ustar\x0000"[..], b"ustar  \0"] {
        let mut tar = vec![0u8; 512];
        tar[..9].copy_from_slice(b"hello.txt");
        tar[257..257 + magic.len()].copy_from_slice(magic);
        seeds.push(tar);
    }

    // A PDF header near the end of the search window.
    let mut late_pdf = vec![b' '; pdf::HEADER_PREFIX_LEN - 8];
    late_pdf.extend_from_slice(b"%PDF-1.4");
    seeds.push(late_pdf);

    seeds
}

#[test]
fn every_truncation_of_signatures() {
    for seed in seeds() {
        for len in 0..=seed.len() {
            check(&seed[..len]);
        }
    }
}

#[test]
fn random_buffers_with_magic_numbers() {
    let seeds = seeds();
    let mut rng = XorShift(0x9e37_79b9_7f4a_7c15);
    let mut data = Vec::with_capacity(MAX_RANDOM_LEN);
    for _ in 0..RANDOM_CASES {
        let len = rng.below(MAX_RANDOM_LEN + 1);
        data.clear();
        data.extend((0..len).map(|_| rng.byte()));

        // Start most buffers with a signature, and leave the others random.
        if rng.below(8) != 0 {
            let seed = &seeds[rng.below(seeds.len())];
            let n = seed.len().min(len);
            data[..n].copy_from_slice(&seed[..n]);
            // Change a few bytes of some buffers, so that the size and flag
            // fields after a signature also get unusual values.
            if n > 0 && rng.below(2) == 0 {
                for _ in 0..=rng.below(4) {
                    let at = rng.below(n);
                    data[at] = rng.byte();
                }
            }
        }
        check(&data);
    }
}
