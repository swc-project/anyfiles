//! AIFF and AIFF-C files: the `COMM` and `SSND` chunks, the text chunks, and
//! the `ID3 ` chunk.

use crate::info::{Codec, Context, Stream, bitrate};
use crate::input::{Reader, Result};
use crate::tags::{ParsedBlock, TagBlockKind, TagKey, push};
use crate::text::utf8_or_latin1;

/// The fields of a `COMM` chunk.
#[derive(Debug)]
struct Common {
    channels: u16,
    sample_frames: u32,
    bits_per_sample: u16,
    sample_rate: Option<u32>,
    compression: Option<[u8; 4]>,
}

fn parse_common(data: &[u8], aifc: bool) -> Option<Common> {
    let mut reader = Reader::new(data);
    let channels = reader.u16_be()?;
    let sample_frames = reader.u32_be()?;
    let bits_per_sample = reader.u16_be()?;
    let rate = reader.array::<10>()?;
    // The compression type is required in AIFF-C.
    let compression = if aifc { Some(reader.array()?) } else { None };
    Some(Common {
        channels,
        sample_frames,
        bits_per_sample,
        sample_rate: extended_to_u32(rate),
        compression,
    })
}

/// Converts an 80-bit IEEE 754 extended-precision number to an integer.
fn extended_to_u32(bytes: [u8; 10]) -> Option<u32> {
    let exponent = i32::from(u16::from_be_bytes([bytes[0], bytes[1]]) & 0x7fff);
    let mantissa = u64::from_be_bytes(bytes[2..].try_into().ok()?);
    if bytes[0] & 0x80 != 0 || mantissa == 0 {
        return None;
    }
    let value = mantissa as f64 * 2f64.powi(exponent - 16383 - 63);
    (value.is_finite() && value >= 1.0 && value < f64::from(u32::MAX)).then(|| value.round() as u32)
}

/// Reads the FORM file at `start`, after an ID3v2 tag when there is one.
pub(crate) fn read(cx: &mut Context<'_, '_>, start: u64) -> Result<Stream> {
    let len = cx.input.len();
    let aifc = cx.input.peek(start + 8, 4)? == b"AIFC";
    let mut pos = start + 12;
    let mut common = None;
    let mut sound_len = None;
    let mut text = ParsedBlock::new(TagBlockKind::AiffText, None);
    // The index of the text block in the blocks of the file: the place of
    // the first text chunk.
    let mut text_index = None;
    // The size of the text chunks. They make one tag block, so the limit
    // applies to their sum.
    let mut text_len = 0u64;
    while let Some(&[a, b, c, d, s0, s1, s2, s3]) = cx.input.peek(pos, 8)?.get(..8) {
        let id = [a, b, c, d];
        let size = u64::from(u32::from_be_bytes([s0, s1, s2, s3]));
        let body = pos + 8;
        match &id {
            b"COMM" => common = parse_common(&cx.input.read(body, size.min(64))?, aifc),
            b"SSND" => {
                let available = size.min(len - body.min(len));
                let offset = match cx.input.peek(body, available.min(8) as usize)? {
                    &[a, b, c, d, ..] => u64::from(u32::from_be_bytes([a, b, c, d])),
                    _ => 0,
                };
                sound_len = Some(available.saturating_sub(8 + offset));
            }
            b"NAME" | b"AUTH" | b"(c) " | b"ANNO" if cx.tags() => {
                let key = String::from_utf8_lossy(&id).into_owned();
                text_len = text_len.saturating_add(size);
                cx.check_limit(text_len)?;
                let value = utf8_or_latin1(&cx.input.read(body, size)?);
                let tag_key = match &id {
                    b"NAME" => TagKey::Title,
                    b"AUTH" => TagKey::Artist,
                    b"(c) " => TagKey::Copyright,
                    _ => TagKey::Comment,
                };
                text_index.get_or_insert(cx.blocks.len());
                push(&mut text.tags, tag_key, &value);
                text.push_entry(&key, [value]);
            }
            b"ID3 " | b"id3 " => cx.read_id3v2(body, size)?,
            _ => {}
        }
        pos = body + size + (size & 1);
    }
    if let Some(index) = text_index {
        cx.blocks.insert(index, text);
    }
    let Some(common) = common else {
        return cx.invalid("the file has no COMM chunk");
    };
    let Some(sample_rate) = common.sample_rate else {
        return cx.invalid("the sample rate is not valid");
    };
    if common.channels == 0 {
        return cx.invalid("the number of channels is 0");
    }
    let codec = match common.compression.as_ref() {
        None | Some(b"NONE" | b"twos" | b"sowt" | b"raw ") => Some(Codec::Pcm),
        Some(b"fl32" | b"FL32" | b"fl64" | b"FL64") => Some(Codec::PcmFloat),
        Some(b"alaw" | b"ALAW") => Some(Codec::Alaw),
        Some(b"ulaw" | b"ULAW") => Some(Codec::Ulaw),
        _ => None,
    };
    let is_pcm = codec.is_some();
    let mut stream = Stream {
        codec,
        sample_rate: Some(sample_rate),
        channels: Some(common.channels),
        bits_per_sample: (codec == Some(Codec::Pcm) || codec == Some(Codec::PcmFloat))
            .then_some(common.bits_per_sample),
        ..Stream::default()
    };
    // The COMM chunk of IMA 4:1 has the number of packets. Each packet has
    // 64 samples of each channel.
    let frames_per_count = if common.compression == Some(*b"ima4") {
        64
    } else {
        1
    };
    stream.set_sample_frames(u64::from(common.sample_frames) * frames_per_count);
    if is_pcm {
        // Each sample point takes whole bytes, for example 3 bytes for 20
        // bits. Round in u32: a sample size near u16::MAX rounds to 65536.
        let bits = match codec {
            Some(Codec::Alaw | Codec::Ulaw) => 8,
            _ => u32::from(common.bits_per_sample).div_ceil(8) * 8,
        };
        stream.bitrate =
            bitrate(f64::from(sample_rate) * f64::from(common.channels) * f64::from(bits));
    } else if let Some(sound_len) = sound_len {
        stream.set_bitrate_from_size(sound_len);
    }
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioFormat, ReadInfoOptions, read_info};

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    /// 44100 as an 80-bit extended number.
    const RATE_44100: [u8; 10] = [0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0];

    fn file(form: &[u8; 4], comm: &[u8], extra: &[Vec<u8>]) -> Vec<u8> {
        let mut body = form.to_vec();
        body.extend(chunk(b"COMM", comm));
        body.extend(extra.concat());
        let mut out = b"FORM".to_vec();
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn converts_extended_numbers() {
        assert_eq!(extended_to_u32(RATE_44100), Some(44100));
        assert_eq!(
            extended_to_u32([0x40, 0x0e, 0xbb, 0x80, 0, 0, 0, 0, 0, 0]),
            Some(48000)
        );
        assert_eq!(extended_to_u32([0; 10]), None);
        assert_eq!(
            extended_to_u32([0x7f, 0xff, 0x80, 0, 0, 0, 0, 0, 0, 0]),
            None
        );
    }

    #[test]
    fn reads_aiff() {
        let mut comm = 2u16.to_be_bytes().to_vec();
        comm.extend(88_200u32.to_be_bytes());
        comm.extend(16u16.to_be_bytes());
        comm.extend(RATE_44100);
        let data = file(
            b"AIFF",
            &comm,
            &[
                chunk(b"NAME", b"Aiff song"),
                chunk(b"ANNO", b"note"),
                chunk(b"SSND", &[0; 100]),
            ],
        );
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::Aiff);
        assert_eq!(info.codec, Some(Codec::Pcm));
        assert_eq!(info.duration, Some(2.0));
        assert_eq!(info.bits_per_sample, Some(16));
        assert_eq!(info.bitrate, Some(1_411_200));
        assert_eq!(info.tags[&TagKey::Title], ["Aiff song"]);
        assert_eq!(info.tags[&TagKey::Comment], ["note"]);
        assert_eq!(info.tag_blocks[0].kind, TagBlockKind::AiffText);

        // The blocks are in the order of the file.
        let id3 =
            crate::id3v2::tests::tag(4, &[crate::id3v2::tests::text_frame(4, "TIT2", "Id3")], 0);
        let data = file(
            b"AIFF",
            &comm,
            &[
                chunk(b"NAME", b"Aiff song"),
                chunk(b"ID3 ", &id3),
                chunk(b"ANNO", b"note"),
            ],
        );
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        let kinds: Vec<_> = info.tag_blocks.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [TagBlockKind::AiffText, TagBlockKind::Id3v2]);
        assert_eq!(info.tag_blocks[0].entries.len(), 2);
    }

    #[test]
    fn counts_whole_bytes_for_the_bitrate() {
        // 20 bits in each sample, stored in 3 bytes.
        let mut comm = 1u16.to_be_bytes().to_vec();
        comm.extend(44_100u32.to_be_bytes());
        comm.extend(20u16.to_be_bytes());
        comm.extend(RATE_44100);
        let info = read_info(&file(b"AIFF", &comm, &[]), &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.bits_per_sample, Some(20));
        assert_eq!(info.bitrate, Some(44_100 * 24));

        // A sample size that rounds up past u16::MAX does not overflow.
        comm[6..8].copy_from_slice(&65_535u16.to_be_bytes());
        let info = read_info(&file(b"AIFF", &comm, &[]), &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.bits_per_sample, Some(65_535));
        assert_eq!(info.bitrate, Some(44_100 * 65_536));
    }

    #[test]
    fn rejects_aifc_without_a_compression_type() {
        let mut comm = 1u16.to_be_bytes().to_vec();
        comm.extend(700u32.to_be_bytes());
        comm.extend(16u16.to_be_bytes());
        comm.extend(RATE_44100);
        let error = read_info(&file(b"AIFC", &comm, &[]), &ReadInfoOptions::default()).unwrap_err();
        assert_eq!(error.code(), "ERR_AUDIO_DECODE");
    }

    #[test]
    fn limits_the_size_of_the_text_block() {
        let mut comm = 2u16.to_be_bytes().to_vec();
        comm.extend(88_200u32.to_be_bytes());
        comm.extend(16u16.to_be_bytes());
        comm.extend(RATE_44100);
        // Two text chunks of 12 bytes.
        let data = file(
            b"AIFF",
            &comm,
            &[
                chunk(b"NAME", b"Twelve bytes"),
                chunk(b"AUTH", b"Twelve bytes"),
            ],
        );
        for (max_tag_bytes, ok) in [(16, false), (24, true)] {
            let options = ReadInfoOptions {
                max_tag_bytes,
                ..ReadInfoOptions::default()
            };
            let result = read_info(&data, &options);
            assert_eq!(result.is_ok(), ok, "{max_tag_bytes}");
        }
    }

    #[test]
    fn excludes_sound_alignment_from_aifc_bitrate() {
        let mut comm = 1u16.to_be_bytes().to_vec();
        comm.extend(1u32.to_be_bytes());
        comm.extend(16u16.to_be_bytes());
        comm.extend(RATE_44100);
        comm.extend(b"ima4\x0cIMA ADPCM 4:1\0");
        for offset in [0u32, 128] {
            let mut ssnd = offset.to_be_bytes().to_vec();
            ssnd.extend(0u32.to_be_bytes());
            ssnd.resize(8 + offset as usize + 34, 0);
            let data = file(
                b"AIFC",
                &comm,
                &[
                    chunk(b"FVER", &0xa280_5140u32.to_be_bytes()),
                    chunk(b"SSND", &ssnd),
                ],
            );
            let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
            assert_eq!(info.sample_frames, Some(64));
            assert_eq!(info.duration, Some(64.0 / 44_100.0));
            assert_eq!(info.bitrate, Some(187_425));
        }
    }

    #[test]
    fn reads_aifc() {
        // 700 packets of IMA 4:1: 44,800 samples.
        let mut comm = 1u16.to_be_bytes().to_vec();
        comm.extend(700u32.to_be_bytes());
        comm.extend(16u16.to_be_bytes());
        comm.extend(RATE_44100);
        comm.extend(b"ima4\x0cIMA ADPCM 4:1\0");
        let mut ssnd = vec![0; 8];
        ssnd.extend([0; 1000]);
        let data = file(b"AIFC", &comm, &[chunk(b"SSND", &ssnd)]);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.codec, None);
        assert_eq!(info.bits_per_sample, None);
        assert_eq!(info.sample_frames, Some(44_800));
        // 1000 bytes in 44,800 / 44,100 seconds.
        assert_eq!(info.bitrate, Some(7875));
        for len in 0..data.len() {
            let _ = read_info(&data[..len], &ReadInfoOptions::default());
        }

        // The same file after an ID3v2 tag.
        let mut tagged = crate::id3v2::tests::tag(
            4,
            &[crate::id3v2::tests::text_frame(4, "TIT2", "Leading")],
            0,
        );
        tagged.extend(&data);
        let info = read_info(&tagged, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::Aiff);
        assert_eq!(info.bitrate, Some(7875));
        assert_eq!(info.tags[&TagKey::Title], ["Leading"]);
    }
}
