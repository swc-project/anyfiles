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
    // subformat GUID. A GUID that starts with a format tag and ends with the
    // bytes of `KSDATAFORMAT_SUBTYPE_PCM` gives that tag. Another GUID, for
    // example an IEC 61937 subtype, keeps the tag 0xfffe, which has no codec.
    if format.tag == 0xfffe
        && let Some((valid_bits, guid)) = (|| {
            reader.skip(2)?;
            let valid_bits = reader.u16_le()?;
            reader.skip(4)?;
            Some((valid_bits, reader.array::<16>()?))
        })()
        && guid[2..] == SUBTYPE_GUID_TAIL
    {
        format.tag = u16::from_le_bytes([guid[0], guid[1]]);
        if valid_bits > 0 {
            format.bits_per_sample = valid_bits;
        }
    }
    Some(format)
}

/// The bytes of a `WAVE_FORMAT_EXTENSIBLE` subformat GUID
/// `0000xxxx-0000-0010-8000-00AA00389B71` after the format tag `xxxx`.
const SUBTYPE_GUID_TAIL: [u8; 14] = [
    0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];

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
    // The RIFF size counts the form type and the chunks after it, not the
    // `RIFF` id and the size field. Bytes after the end of the form are not
    // chunks of the file. A streamed file has no usable size.
    let end = match riff_size {
        Some(size) if !streamed => len.min(start + 8 + u64::from(size)),
        _ => len,
    };
    let mut pos = start + 12;
    let mut format = None;
    let mut data_len = None;
    let mut fact = None;
    let mut data_to_end = false;
    while pos + 8 <= end
        && let Some(&[a, b, c, d, s0, s1, s2, s3]) = cx.input.peek(pos, 8)?.get(..8)
    {
        let id = [a, b, c, d];
        let size = u64::from(u32::from_le_bytes([s0, s1, s2, s3]));
        let body = pos + 8;
        // The part of the chunk that is inside the form.
        let span = size.min(end - body.min(end));
        match &id {
            b"fmt " => format = parse_format(&cx.input.read(body, span.min(64))?),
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
                    let data = cx.read_tag(body + 4, span.saturating_sub(4))?;
                    cx.blocks.push(parse_info(&data));
                }
            }
            b"id3 " | b"ID3 " => cx.read_id3v2(body, span)?,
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

    /// A `WAVE_FORMAT_EXTENSIBLE` `fmt ` chunk with the subformat `guid`.
    fn extensible_fmt(rate: u32, align: u16, bits: u16, valid_bits: u16, guid: &[u8]) -> Vec<u8> {
        let mut body = 0xfffeu16.to_le_bytes().to_vec();
        body.extend(1u16.to_le_bytes());
        body.extend(rate.to_le_bytes());
        body.extend((rate * u32::from(align)).to_le_bytes());
        body.extend(align.to_le_bytes());
        body.extend(bits.to_le_bytes());
        body.extend(22u16.to_le_bytes());
        body.extend(valid_bits.to_le_bytes());
        body.extend(4u32.to_le_bytes());
        body.extend(guid);
        chunk(b"fmt ", &body)
    }

    /// The subformat GUID `0000xxxx-0000-0010-8000-00AA00389B71` of `tag`.
    fn subtype_guid(tag: u16) -> Vec<u8> {
        let mut guid = tag.to_le_bytes().to_vec();
        guid.extend(SUBTYPE_GUID_TAIL);
        guid
    }

    #[test]
    fn reads_extensible_and_streamed_files() {
        let mut data = file(&[extensible_fmt(48_000, 3, 24, 20, &subtype_guid(3))]);
        // A writer that streams leaves the RIFF size at the maximum value.
        data[4..8].fill(0xff);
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
        let mut source = anyfiles::source::CountingSource::new(data.as_slice());
        let info = crate::read_info_source(&mut source, &ReadInfoOptions::default())
            .unwrap()
            .unwrap();
        assert_eq!(info.sample_frames, Some(500_008));
        assert!(source.bytes_read() < 10_000);
    }

    fn info_list() -> Vec<u8> {
        let mut list = b"INFO".to_vec();
        list.extend(chunk(b"INAM", b"outside"));
        chunk(b"LIST", &list)
    }

    #[test]
    fn ignores_chunks_after_the_riff_form() {
        let pcm = [fmt(1, 1, 8000, 16), chunk(b"data", &[0; 16_000])].concat();
        let plain = file(std::slice::from_ref(&pcm));
        let options = ReadInfoOptions::default();
        let base = read_info(&plain, &options).unwrap();
        assert!(!base.tags.contains_key(&TagKey::Title));
        assert_eq!(base.duration, Some(1.0));

        // Chunks that follow the declared end of the form are not part of it.
        let mut tailed = plain.clone();
        tailed.extend(info_list());
        assert_eq!(read_info(&tailed, &options).unwrap(), base);

        // The same chunk inside the form is read.
        let inside = file(&[pcm.clone(), info_list()]);
        let info = read_info(&inside, &options).unwrap();
        assert_eq!(info.tags[&TagKey::Title], ["outside"]);
        assert_eq!(info.duration, Some(1.0));

        // A `fmt ` chunk after the form does not change the stream.
        let mut tailed = plain.clone();
        tailed.extend(fmt(1, 1, 16_000, 16));
        assert_eq!(read_info(&tailed, &options).unwrap(), base);
        assert_eq!(base.sample_rate, Some(8000));

        // The same holds for a source that reads the file in parts.
        let mut tailed = plain;
        tailed.extend(info_list());
        let mut source = tailed.as_slice();
        let info = crate::read_info_source(&mut source, &options)
            .unwrap()
            .unwrap();
        assert_eq!(info, base);
    }

    #[test]
    fn reads_streamed_files_with_a_zero_riff_size() {
        for data_size in [0, u32::MAX] {
            let mut data = file(&[fmt(1, 1, 8000, 16)]);
            data[4..8].fill(0);
            data.extend(b"data");
            data.extend(data_size.to_le_bytes());
            data.extend([0; 16_000]);
            let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
            assert_eq!(info.sample_frames, Some(8000));
            assert_eq!(info.duration, Some(1.0));
        }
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
    fn ignores_unknown_extensible_subformats() {
        // KSDATAFORMAT_SUBTYPE_IEC61937_AAC, 00000006-0CEA-0010-8000-00AA00389B71,
        // and KSDATAFORMAT_SUBTYPE_IEC61937_MPEG1, with 0x0003 as the first
        // word. They start with the tags of A-law and of float PCM.
        let iec61937 = |tag: u16| {
            let mut guid = subtype_guid(tag);
            guid[4..6].copy_from_slice(&0x0ceau16.to_le_bytes());
            guid
        };
        // A GUID that starts with a tag and has a different tail.
        let mut other = vec![0; 16];
        other[0] = 3;
        for guid in [iec61937(6), iec61937(3), other] {
            let data = file(&[
                extensible_fmt(48_000, 4, 16, 16, &guid),
                chunk(b"fact", &120u32.to_le_bytes()),
                chunk(b"data", &[0; 4096]),
            ]);
            let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
            assert_eq!(info.codec, None, "{guid:x?}");
            assert_eq!(info.bits_per_sample, None);
            // The frames come from the fact chunk, not from the block
            // alignment (4096 / 4 = 1024).
            assert_eq!(info.sample_frames, Some(120));
            assert_eq!(info.duration, Some(120.0 / 48_000.0));
        }

        // The classic tag 0x0003 is still float PCM.
        let data = file(&[fmt(3, 1, 8000, 32), chunk(b"data", &[0; 32_000])]);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.codec, Some(Codec::PcmFloat));
        assert_eq!(info.bits_per_sample, Some(32));
        assert_eq!(info.duration, Some(1.0));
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
