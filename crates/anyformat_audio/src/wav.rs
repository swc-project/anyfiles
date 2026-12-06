//! WAV files: the `fmt `, `fact`, and `data` chunks, the `LIST` `INFO`
//! chunk, and the `id3 ` chunk.

use crate::info::{Codec, Context, Stream, bitrate};
use crate::input::{Reader, Result};
use crate::tags::{ParsedBlock, TagBlockKind, TagKey, push, push_pair};
use crate::text::utf8_or_latin1;

/// The fields of a `fmt ` chunk.
#[derive(Debug)]
struct Format {
    tag: u16,
    channels: u16,
    sample_rate: u32,
    byte_rate: u32,
    block_align: u16,
    bits_per_sample: u16,
}

fn parse_format(data: &[u8]) -> Option<Format> {
    let mut reader = Reader::new(data);
    let mut format = Format {
        tag: reader.u16_le()?,
        channels: reader.u16_le()?,
        sample_rate: reader.u32_le()?,
        byte_rate: reader.u32_le()?,
        block_align: reader.u16_le()?,
        bits_per_sample: reader.u16_le().unwrap_or(0),
    };
    // WAVE_FORMAT_EXTENSIBLE: the valid bits, the channel mask, and a
    // subformat GUID that starts with the format tag.
    if format.tag == 0xfffe
        && let Some((valid_bits, tag)) = (|| {
            reader.skip(2)?;
            let valid_bits = reader.u16_le()?;
            reader.skip(4)?;
            Some((valid_bits, reader.u16_le()?))
        })()
    {
        format.tag = tag;
        if valid_bits > 0 {
            format.bits_per_sample = valid_bits;
        }
    }
    Some(format)
}

fn codec(tag: u16) -> Option<Codec> {
    match tag {
        0x0001 => Some(Codec::Pcm),
        0x0003 => Some(Codec::PcmFloat),
        0x0006 => Some(Codec::Alaw),
        0x0007 => Some(Codec::Ulaw),
        0x0050 => Some(Codec::Mp2),
        0x0055 => Some(Codec::Mp3),
        _ => None,
    }
}

/// Reads the RIFF file at `start`, after an ID3v2 tag when there is one.
pub(crate) fn read(cx: &mut Context<'_, '_>, start: u64) -> Result<Stream> {
    let len = cx.input.len();
    // A writer that streams can leave the sizes of the RIFF chunk and of
    // the data chunk at 0 or at the maximum value.
    let riff_size = cx
        .input
        .peek(start + 4, 4)?
        .try_into()
        .ok()
        .map(u32::from_le_bytes);
    let streamed = matches!(riff_size, Some(0 | u32::MAX));
    let mut pos = start + 12;
    let mut format = None;
    let mut data_len = None;
    let mut fact = None;
    let mut data_to_end = false;
    while let Some(&[a, b, c, d, s0, s1, s2, s3]) = cx.input.peek(pos, 8)?.get(..8) {
        let id = [a, b, c, d];
        let size = u64::from(u32::from_le_bytes([s0, s1, s2, s3]));
        let body = pos + 8;
        match &id {
            b"fmt " => format = parse_format(&cx.input.read(body, size.min(64))?),
            b"data" => {
                let rest = len - body.min(len);
                data_to_end = (size == 0 && streamed) || size > rest;
                data_len = Some(if data_to_end { rest } else { size });
            }
            b"fact" => {
                fact = cx
                    .input
                    .peek(body, 4)?
                    .try_into()
                    .ok()
                    .map(u32::from_le_bytes)
            }
            b"LIST" if cx.tags() => {
                if cx.input.peek(body, 4)? == b"INFO" {
                    let data = cx.read_tag(body + 4, size.saturating_sub(4))?;
                    cx.blocks.push(parse_info(&data));
                }
            }
            b"id3 " | b"ID3 " => cx.read_id3v2(body, size)?,
            _ => {}
        }
        // The data of a streamed file goes to the end of the file.
        if &id == b"data" && data_to_end {
            break;
        }
        pos = body + size + (size & 1);
    }
    let Some(format) = format else {
        return cx.invalid("the file has no fmt chunk");
    };
    if format.sample_rate == 0 {
        return cx.invalid("the sample rate is 0");
    }
    if format.channels == 0 {
        return cx.invalid("the number of channels is 0");
    }
    let codec = codec(format.tag);
    let is_pcm = matches!(
        codec,
        Some(Codec::Pcm | Codec::PcmFloat | Codec::Alaw | Codec::Ulaw)
    );
    let mut stream = Stream {
        codec,
        sample_rate: Some(format.sample_rate),
        channels: Some(format.channels),
        // A-law and μ-law are lossy, so they have no bit depth.
        bits_per_sample: (matches!(codec, Some(Codec::Pcm | Codec::PcmFloat))
            && format.bits_per_sample > 0)
            .then_some(format.bits_per_sample),
        bitrate: bitrate(f64::from(format.byte_rate) * 8.0),
        ..Stream::default()
    };
    if let Some(data_len) = data_len {
        if is_pcm && format.block_align > 0 {
            stream.set_sample_frames(data_len / u64::from(format.block_align));
        } else if let Some(frames) = fact {
            stream.set_sample_frames(u64::from(frames));
        } else if format.byte_rate > 0 {
            stream.set_estimated_duration(data_len as f64 / f64::from(format.byte_rate));
        }
    }
    Ok(stream)
}

/// Parses the subchunks of a `LIST` `INFO` chunk after its list type.
fn parse_info(data: &[u8]) -> ParsedBlock {
    let mut parsed = ParsedBlock::new(TagBlockKind::RiffInfo, None);
    let mut reader = Reader::new(data);
    while let (Some(id), Some(size)) = (reader.array::<4>(), reader.u32_le()) {
        let Some(value) = reader.bytes(size as usize) else {
            break;
        };
        if size & 1 == 1 {
            reader.skip(1);
        }
        let Ok(key) = std::str::from_utf8(&id) else {
            break;
        };
        let value = utf8_or_latin1(value);
        let tags = &mut parsed.tags;
        match key {
            "INAM" => push(tags, TagKey::Title, &value),
            "IART" => push(tags, TagKey::Artist, &value),
            "IPRD" => push(tags, TagKey::Album, &value),
            "ICMT" => push(tags, TagKey::Comment, &value),
            "ICRD" => push(tags, TagKey::Date, &value),
            "IGNR" => push(tags, TagKey::Genre, &value),
            "ITRK" | "IPRT" => push_pair(tags, TagKey::TrackNumber, TagKey::TrackTotal, &value),
            "ICOP" => push(tags, TagKey::Copyright, &value),
            "ISFT" => push(tags, TagKey::Encoder, &value),
            "IMUS" => push(tags, TagKey::Composer, &value),
            _ => {}
        }
        parsed.push_entry(key, [value]);
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id3v2::tests as id3;
    use crate::{AudioFormat, ReadInfoOptions, read_info};

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    fn fmt(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
        let align = channels * bits / 8;
        let mut body = tag.to_le_bytes().to_vec();
        body.extend(channels.to_le_bytes());
        body.extend(rate.to_le_bytes());
        body.extend((rate * u32::from(align)).to_le_bytes());
        body.extend(align.to_le_bytes());
        body.extend(bits.to_le_bytes());
        chunk(b"fmt ", &body)
    }

    fn file(chunks: &[Vec<u8>]) -> Vec<u8> {
        let body = chunks.concat();
        let mut out = b"RIFF".to_vec();
        out.extend((body.len() as u32 + 4).to_le_bytes());
        out.extend(b"WAVE");
        out.extend(body);
        out
    }

    #[test]
    fn reads_pcm() {
        let mut info_list = b"INFO".to_vec();
        info_list.extend(chunk(b"INAM", b"Wave title\0"));
        info_list.extend(chunk(b"IART", b"caf\xe9"));
        info_list.extend(chunk(b"ITRK", b"2"));
        let data = file(&[
            fmt(1, 2, 8000, 16),
            chunk(b"data", &[0; 32_000]),
            chunk(b"LIST", &info_list),
            chunk(
                b"id3 ",
                &id3::tag(3, &[id3::text_frame(3, "TIT2", "ID3 title")], 0),
            ),
        ]);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::Wav);
        assert_eq!(info.codec, Some(Codec::Pcm));
        assert_eq!(info.sample_frames, Some(8000));
        assert_eq!(info.duration, Some(1.0));
        assert_eq!(info.bits_per_sample, Some(16));
        assert_eq!(info.bitrate, Some(256_000));
        // ID3v2 has a higher priority than RIFF INFO.
        assert_eq!(info.tags[&TagKey::Title], ["ID3 title"]);
        assert_eq!(info.tags[&TagKey::Artist], ["café"]);
        assert_eq!(info.tags[&TagKey::TrackNumber], ["2"]);
        assert_eq!(info.tag_blocks[0].kind, TagBlockKind::RiffInfo);
        assert_eq!(info.tag_blocks[0].entries[0].values, ["Wave title"]);
    }

    #[test]
    fn reads_extensible_and_streamed_files() {
        let mut body = 0xfffeu16.to_le_bytes().to_vec();
        body.extend(1u16.to_le_bytes());
        body.extend(48_000u32.to_le_bytes());
        body.extend((48_000u32 * 3).to_le_bytes());
        body.extend(3u16.to_le_bytes());
        body.extend(24u16.to_le_bytes());
        body.extend(22u16.to_le_bytes());
        body.extend(20u16.to_le_bytes());
        body.extend(4u32.to_le_bytes());
        body.extend(3u16.to_le_bytes());
        body.extend([0; 14]);
        let mut data = file(&[chunk(b"fmt ", &body)]);
        // A data chunk with an unknown size.
        data.extend(b"data\xff\xff\xff\xff");
        data.extend([0; 48_000 * 3 / 2]);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.codec, Some(Codec::PcmFloat));
        assert_eq!(info.bits_per_sample, Some(20));
        assert_eq!(info.duration, Some(0.5));
    }

    #[test]
    fn reads_empty_data_chunks() {
        let mut info_list = b"INFO".to_vec();
        info_list.extend(chunk(b"INAM", b"Title"));
        let mut data = file(&[
            fmt(1, 1, 8000, 16),
            chunk(b"data", &[]),
            chunk(b"LIST", &info_list),
        ]);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.sample_frames, Some(0));
        assert_eq!(info.tags[&TagKey::Title], ["Title"]);

        // A streamed file: the sizes are 0, and the samples follow.
        data.truncate(data.len() - 8 - info_list.len());
        data[4..8].fill(0);
        data.extend([0; 16]);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.sample_frames, Some(8));

        // The reader does not look for chunks in the samples of a streamed
        // file.
        data.resize(data.len() + 1_000_000, 0);
        let mut source = anyformat::source::CountingSource::new(data.as_slice());
        let info = crate::read_info_source(&mut source, &ReadInfoOptions::default())
            .unwrap()
            .unwrap();
        assert_eq!(info.sample_frames, Some(500_008));
        assert!(source.bytes_read() < 10_000);
    }

    #[test]
    fn reads_files_after_an_id3v2_tag() {
        let mut data = id3::tag(4, &[id3::text_frame(4, "TIT2", "Leading")], 0);
        data.extend(file(&[fmt(1, 1, 8000, 16), chunk(b"data", &[0; 16_000])]));
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::Wav);
        assert_eq!(info.duration, Some(1.0));
        assert_eq!(info.tags[&TagKey::Title], ["Leading"]);
    }

    #[test]
    fn reads_g711() {
        let data = file(&[fmt(6, 1, 8000, 8), chunk(b"data", &[0; 8000])]);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.codec, Some(Codec::Alaw));
        assert_eq!(info.bits_per_sample, None);
        assert_eq!(info.duration, Some(1.0));
    }

    #[test]
    fn survives_truncation() {
        let data = file(&[fmt(1, 1, 8000, 8), chunk(b"data", &[0; 100])]);
        for len in 0..data.len() {
            let _ = read_info(&data[..len], &ReadInfoOptions::default());
        }
        let error = read_info(&data[..20], &ReadInfoOptions::default()).unwrap_err();
        assert_eq!(error.code(), "ERR_AUDIO_DECODE");

        // A fmt chunk with no channels.
        let data = file(&[fmt(1, 0, 8000, 8), chunk(b"data", &[0; 100])]);
        let error = read_info(&data, &ReadInfoOptions::default()).unwrap_err();
        assert_eq!(error.code(), "ERR_AUDIO_DECODE");
    }
}
