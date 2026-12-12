//! Native FLAC files: the `STREAMINFO`, `VORBIS_COMMENT`, and `PICTURE`
//! metadata blocks.

use crate::PictureMode;
use crate::info::{Codec, Context, FlacDetails, FormatDetails, Stream};
use crate::input::Result;
use crate::tags::{ParsedBlock, Picture, TagBlockKind};
use crate::vorbis;

/// The fields of a `STREAMINFO` block.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct StreamInfo {
    pub(crate) sample_rate: u32,
    pub(crate) channels: u16,
    pub(crate) bits_per_sample: u16,
    /// The number of samples in each channel, or 0 when it is not known.
    pub(crate) total_samples: u64,
    pub(crate) md5: [u8; 16],
}

impl StreamInfo {
    /// Parses the 34 bytes of a `STREAMINFO` block.
    pub(crate) fn parse(data: &[u8]) -> Option<Self> {
        let data = data.get(..34)?;
        let sample_rate =
            (u32::from(data[10]) << 12) | (u32::from(data[11]) << 4) | u32::from(data[12] >> 4);
        let channels = u16::from((data[12] >> 1) & 0b111) + 1;
        let bits_per_sample = ((u16::from(data[12] & 1) << 4) | u16::from(data[13] >> 4)) + 1;
        let total_samples = (u64::from(data[13] & 0x0f) << 32)
            | u64::from(u32::from_be_bytes([data[14], data[15], data[16], data[17]]));
        Some(Self {
            sample_rate,
            channels,
            bits_per_sample,
            total_samples,
            md5: data[18..34].try_into().ok()?,
        })
    }

    /// Fills the properties of `stream`.
    pub(crate) fn apply(&self, stream: &mut Stream) {
        stream.codec = Some(Codec::Flac);
        stream.sample_rate = Some(self.sample_rate);
        stream.channels = Some(self.channels);
        stream.bits_per_sample = Some(self.bits_per_sample);
        if self.total_samples > 0 {
            stream.set_sample_frames(self.total_samples);
        }
    }
}

/// Returns the MD5 hash in lowercase hexadecimal, or `None` when it is zero.
fn md5_hex(md5: &[u8; 16]) -> Option<String> {
    if md5.iter().all(|&b| b == 0) {
        return None;
    }
    Some(md5.iter().map(|b| format!("{b:02x}")).collect())
}

pub(crate) fn read(cx: &mut Context<'_, '_>, start: u64) -> Result<Stream> {
    let mut pos = start + 4;
    let mut info = None;
    let mut comment: Option<ParsedBlock> = None;
    let mut pictures = Vec::new();
    // The number of PICTURE blocks before the VORBIS_COMMENT block. The
    // pictures of the comment go after them.
    let mut pictures_before_comment = 0;
    loop {
        let header = cx.input.peek(pos, 4)?;
        let &[kind, a, b, c] = header else {
            return cx.invalid("the metadata blocks end before the audio");
        };
        let len = u64::from(u32::from_be_bytes([0, a, b, c]));
        let body = pos + 4;
        match kind & 0x7f {
            0 if info.is_none() => {
                let data = cx.input.read(body, len.min(34))?;
                info = StreamInfo::parse(&data);
                if info.is_none() {
                    return cx.invalid("the STREAMINFO block is too short");
                }
            }
            4 if cx.tags() && comment.is_none() => {
                let data = cx.read_tag(body, len)?;
                comment = Some(vorbis::parse(&data, cx.pictures()));
                pictures_before_comment = pictures.len();
            }
            6 if cx.pictures() != PictureMode::None => {
                if let Some(picture) = read_picture(cx, body, len)? {
                    pictures.push(picture);
                }
            }
            127 => return cx.invalid("a metadata block has the invalid type 127"),
            _ => {}
        }
        pos = body + len;
        if kind & 0x80 != 0 {
            break;
        }
    }
    let Some(info) = info else {
        return cx.invalid("the file has no STREAMINFO block");
    };
    if info.sample_rate == 0 {
        return cx.invalid("the sample rate is 0");
    }
    let mut stream = Stream::default();
    info.apply(&mut stream);
    stream.set_bitrate_from_size(cx.input.len().saturating_sub(pos));
    stream.details = Some(FormatDetails::Flac(FlacDetails {
        md5: md5_hex(&info.md5),
    }));

    if comment.is_some() || !pictures.is_empty() {
        let mut block =
            comment.unwrap_or_else(|| ParsedBlock::new(TagBlockKind::VorbisComment, None));
        // Keep the pictures in the order of the file.
        let after = pictures.split_off(pictures_before_comment);
        block.pictures.splice(0..0, pictures);
        block.pictures.extend(after);
        cx.blocks.push(block);
    }
    Ok(stream)
}

/// Reads a `PICTURE` block. Reads the picture data only when the options
/// ask for it.
fn read_picture(cx: &mut Context<'_, '_>, offset: u64, len: u64) -> Result<Option<Picture>> {
    if cx.pictures() == PictureMode::Data && cx.options.picture_index.is_none() {
        let data = cx.read_tag(offset, len)?;
        return Ok(vorbis::picture_block(&data, PictureMode::Data));
    }
    // The fields before the data are usually short, so a read of 64 KiB
    // has them and the start of the data. A long MIME type or description
    // needs a larger read.
    const HEAD: u64 = 64 * 1024;
    let be32 = |bytes: &[u8]| -> Option<u64> {
        Some(u64::from(u32::from_be_bytes(
            bytes.get(..4)?.try_into().ok()?,
        )))
    };
    let Some(mime_len) = be32(cx.input.peek(offset + 4, 4)?) else {
        return Ok(None);
    };
    let Some(description_len) = be32(cx.input.peek(offset + 8 + mime_len, 4)?) else {
        return Ok(None);
    };
    // The result keeps the fields, so they count for the limit. The data
    // does not.
    let fields_len = 32 + mime_len + description_len;
    // A picture whose fields do not fit in the block is invalid, and the
    // reader skips it.
    if fields_len > len {
        return Ok(None);
    }
    cx.check_limit(fields_len)?;
    let owned;
    let head = if fields_len <= HEAD {
        cx.input.peek(offset, len.min(HEAD) as usize)?
    } else {
        owned = cx.input.read(offset, len.min(fields_len + HEAD))?;
        &owned[..]
    };
    let Some(header) = vorbis::picture_header(head) else {
        return Ok(None);
    };
    if header.data_offset as u64 + u64::from(header.data_len) > len {
        return Ok(None);
    }
    // Read the first bytes of the data to detect a missing MIME type.
    let sniff = head.get(header.data_offset..).unwrap_or(&[]);
    let sniff = &sniff[..sniff.len().min(header.data_len as usize)];
    let mut picture = Picture::new(
        header.picture_type,
        header.mime_type,
        header.description,
        sniff,
        false,
    );
    picture.size = u64::from(header.data_len);
    if cx.options.picture_index.is_some() {
        picture.payload_offset = Some(offset + header.data_offset as u64);
    }
    Ok(Some(picture))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tags::TagKey;
    use crate::vorbis::tests::{comment, picture};
    use crate::{AudioFormat, ReadInfoOptions, read_info};

    /// Makes a `STREAMINFO` block body: 44.1 kHz, 2 channels, 16 bits.
    pub(crate) fn stream_info(total_samples: u64, md5: u8) -> Vec<u8> {
        let mut data = vec![0x10, 0x00, 0x10, 0x00, 0, 0, 0, 0, 0, 0];
        let rate = 44100u32;
        data.push((rate >> 12) as u8);
        data.push((rate >> 4) as u8);
        // The low 4 bits of the rate and 2 channels (stored as 1).
        // The bits-per-sample field is 5 bits with the value 15: its high bit
        // is 0 here, and its low 4 bits go to the next byte.
        data.push((((rate & 0x0f) as u8) << 4) | (1 << 1));
        data.push(0xf0 | ((total_samples >> 32) as u8 & 0x0f));
        data.extend((total_samples as u32).to_be_bytes());
        data.extend([md5; 16]);
        data
    }

    fn block(kind: u8, last: bool, body: &[u8]) -> Vec<u8> {
        let mut out = vec![kind | if last { 0x80 } else { 0 }];
        out.extend(&(body.len() as u32).to_be_bytes()[1..]);
        out.extend(body);
        out
    }

    fn file(pictures: bool) -> Vec<u8> {
        let mut data = b"fLaC".to_vec();
        data.extend(block(0, false, &stream_info(441_000, 0xab)));
        data.extend(block(1, false, &[0; 10]));
        data.extend(block(
            4,
            !pictures,
            &comment(&["TITLE=Flac song", "GENRE=Jazz"]),
        ));
        if pictures {
            data.extend(block(6, true, &picture("", b"\x89PNG\r\n\x1a\n")));
        }
        data.extend([0; 1000]);
        data
    }

    #[test]
    fn parses_stream_info() {
        let info = StreamInfo::parse(&stream_info(0x1_2345_6789, 0)).unwrap();
        assert_eq!(info.sample_rate, 44100);
        assert_eq!(info.channels, 2);
        assert_eq!(info.bits_per_sample, 16);
        assert_eq!(info.total_samples, 0x1_2345_6789);
    }

    #[test]
    fn reads_files() {
        let data = file(true);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.format, AudioFormat::Flac);
        assert_eq!(info.codec, Some(Codec::Flac));
        assert_eq!(info.duration, Some(10.0));
        assert_eq!(info.sample_frames, Some(441_000));
        assert_eq!(info.bits_per_sample, Some(16));
        assert_eq!(info.bitrate, Some(800));
        assert_eq!(info.tags[&TagKey::Title], ["Flac song"]);
        assert_eq!(info.tag_blocks[0].kind, TagBlockKind::VorbisComment);
        assert_eq!(info.pictures[0].mime_type, "image/png");
        assert_eq!(info.pictures[0].size, 8);
        assert_eq!(info.pictures[0].data, None);
        let Some(FormatDetails::Flac(details)) = &info.details else {
            panic!();
        };
        assert_eq!(details.md5.as_deref(), Some("ab".repeat(16).as_str()));

        let no_tags = ReadInfoOptions {
            tags: false,
            ..ReadInfoOptions::default()
        };
        let info = read_info(&data, &no_tags).unwrap();
        assert!(info.tags.is_empty() && info.pictures.is_empty() && info.tag_blocks.is_empty());
    }

    #[test]
    fn keeps_the_pictures_in_the_order_of_the_file() {
        // A PICTURE block, then a comment with a picture, then another
        // PICTURE block.
        let in_comment = vorbis::tests::encode_base64(&picture("image/gif", b"GIF"));
        let mut data = b"fLaC".to_vec();
        data.extend(block(0, false, &stream_info(441_000, 0)));
        data.extend(block(6, false, &picture("image/png", b"PNG")));
        data.extend(block(
            4,
            false,
            &comment(&[&format!("METADATA_BLOCK_PICTURE={in_comment}")]),
        ));
        data.extend(block(6, true, &picture("image/jpeg", b"JPEG")));
        data.extend([0; 1000]);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        let types: Vec<&str> = info.pictures.iter().map(|p| p.mime_type.as_str()).collect();
        assert_eq!(types, ["image/png", "image/gif", "image/jpeg"]);
        for selected in 0..=3 {
            let options = ReadInfoOptions {
                tags: false,
                picture_index: Some(selected),
                ..Default::default()
            };
            let info = read_info(&data, &options).unwrap();
            assert!(info.tags.is_empty() && info.tag_blocks.is_empty());
            assert_eq!(info.pictures.len(), 3);
            for (index, expected) in [b"PNG".as_slice(), b"GIF", b"JPEG"].iter().enumerate() {
                assert_eq!(
                    info.pictures[index].data.as_deref(),
                    (index == selected as usize).then_some(*expected)
                );
            }
        }
    }

    #[test]
    fn skips_oversize_unselected_artwork() {
        let mut data = b"fLaC".to_vec();
        data.extend(block(0, false, &stream_info(441_000, 0)));
        data.extend(block(6, false, &picture("image/png", &vec![0; 256 * 1024])));
        data.extend(block(6, true, &picture("image/jpeg", b"JPEG")));
        let mut options = ReadInfoOptions {
            picture_index: Some(1),
            max_tag_bytes: 100,
            ..Default::default()
        };
        let info = read_info(&data, &options).unwrap();
        assert!(info.pictures[0].data.is_none());
        assert_eq!(info.pictures[1].data.as_deref(), Some(b"JPEG".as_slice()));
        options.picture_index = Some(0);
        assert!(matches!(
            read_info(&data, &options),
            Err(crate::AudioError::Limit { .. })
        ));
    }

    #[test]
    fn reads_pictures_with_long_fields() {
        // A description of 70,000 bytes, longer than the first read.
        let mut body = 3u32.to_be_bytes().to_vec();
        body.extend(9u32.to_be_bytes());
        body.extend(b"image/png");
        body.extend(70_000u32.to_be_bytes());
        body.resize(body.len() + 70_000, b'd');
        body.extend([0; 16]);
        body.extend(8u32.to_be_bytes());
        body.extend(b"\x89PNG\r\n\x1a\n");
        let mut data = b"fLaC".to_vec();
        data.extend(block(0, false, &stream_info(441_000, 0)));
        data.extend(block(6, true, &body));
        data.extend([0; 1000]);
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.pictures.len(), 1);
        assert_eq!(info.pictures[0].description.len(), 70_000);
        assert_eq!(info.pictures[0].size, 8);
        assert_eq!(info.pictures[0].data, None);
    }

    #[test]
    fn enforces_the_limit() {
        let options = ReadInfoOptions {
            max_tag_bytes: 10,
            ..ReadInfoOptions::default()
        };
        let error = read_info(&file(false), &options).unwrap_err();
        assert_eq!(error.code(), "ERR_AUDIO_LIMIT");

        // A picture whose description is larger than the limit, without the
        // picture data.
        let mut body = 3u32.to_be_bytes().to_vec();
        body.extend(9u32.to_be_bytes());
        body.extend(b"image/png");
        body.extend(1024u32.to_be_bytes());
        body.resize(body.len() + 1024, b'd');
        body.extend([0; 16]);
        body.extend(8u32.to_be_bytes());
        body.extend(b"\x89PNG\r\n\x1a\n");
        let mut data = b"fLaC".to_vec();
        data.extend(block(0, false, &stream_info(441_000, 0)));
        data.extend(block(6, true, &body));
        for (max_tag_bytes, ok) in [(128, false), (2048, true)] {
            let options = ReadInfoOptions {
                max_tag_bytes,
                ..ReadInfoOptions::default()
            };
            let result = read_info(&data, &options);
            assert_eq!(result.is_ok(), ok, "{max_tag_bytes}");
        }

        // A description length larger than the block is not a limit error.
        let mut bad = 3u32.to_be_bytes().to_vec();
        bad.extend(0u32.to_be_bytes());
        bad.extend(u32::MAX.to_be_bytes());
        let mut data = b"fLaC".to_vec();
        data.extend(block(0, false, &stream_info(441_000, 0)));
        data.extend(block(6, false, &bad));
        data.extend(block(4, true, &comment(&["TITLE=Flac song"])));
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.tags[&TagKey::Title], ["Flac song"]);
        assert!(info.pictures.is_empty());
    }

    #[test]
    fn survives_truncation() {
        let data = file(true);
        for len in 0..data.len() {
            let _ = read_info(&data[..len], &ReadInfoOptions::default());
        }
        let error = read_info(&data[..20], &ReadInfoOptions::default()).unwrap_err();
        assert_eq!(error.code(), "ERR_AUDIO_DECODE");
    }
}
