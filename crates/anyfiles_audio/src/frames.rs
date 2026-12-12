//! ADTS and single-channel AMR storage frames (RFC 4867, section 5).
use crate::info::{Context, Stream};
use crate::input::Result;
use crate::{AudioFormat, Codec, DurationMode};

struct Frame {
    size: u64,
    rate: u32,
    channels: Option<u16>,
    samples: u64,
}

fn adts(data: &[u8]) -> Option<Frame> {
    let &[0xff, flags, config, high, mid, low, blocks, ..] = data else {
        return None;
    };
    if flags & 0xf6 != 0xf0 {
        return None;
    }
    let rate = *[
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ]
    .get(usize::from((config >> 2) & 15))?;
    let channels = match (config & 1) << 2 | high >> 6 {
        0 => None,
        7 => Some(8),
        n => Some(u16::from(n)),
    };
    let size = u64::from(high & 3) << 11 | u64::from(mid) << 3 | u64::from(low >> 5);
    let count = u64::from(blocks & 3) + 1;
    let header = if flags & 1 != 0 { 7 } else { 7 + 2 * count };
    (size > header).then_some(Frame {
        size,
        rate,
        channels,
        samples: 1024 * count,
    })
}

fn amr(header: u8, wide: bool) -> Option<Frame> {
    if header & 0x83 != 0 {
        return None;
    }
    let mode = (header >> 3) & 15;
    // The size includes the storage header. A no-data frame still represents 20 ms.
    let size = match (wide, mode) {
        (_, 15) | (true, 14) => 1,
        (true, 0..=9) => [18, 24, 33, 37, 41, 47, 51, 59, 61, 6][usize::from(mode)],
        (false, 0..=11) => [13, 14, 16, 18, 20, 21, 27, 32, 6, 7, 6, 6][usize::from(mode)],
        _ => return None,
    };
    let rate = if wide { 16000 } else { 8000 };
    Some(Frame {
        size,
        rate,
        channels: Some(1),
        samples: u64::from(rate / 50),
    })
}

pub(crate) fn read(cx: &mut Context<'_, '_>, start: u64) -> Result<Stream> {
    let (codec, offset) = if cx.format == AudioFormat::Amr {
        let magic = cx.input.peek(start, 9)?;
        if magic.starts_with(b"#!AMR\n") {
            (Codec::AmrNb, 6)
        } else if magic.starts_with(b"#!AMR-WB\n") {
            (Codec::AmrWb, 9)
        } else {
            return cx.invalid("expected single-channel AMR");
        }
    } else {
        (Codec::Aac, 0)
    };
    let start = start + offset;
    let end = cx.input.len();
    let mut pos = start;
    let mut samples = 0u64;
    let mut frames = 0;
    let mut stream = Stream {
        codec: Some(codec),
        ..Stream::default()
    };
    while pos < end {
        let data = cx.input.peek(pos, 7)?;
        let frame = if codec == Codec::Aac {
            adts(data)
        } else {
            data.first().and_then(|&h| amr(h, codec == Codec::AmrWb))
        };
        let Some(frame) = frame.filter(|f| f.size <= end - pos) else {
            return cx.invalid("invalid or truncated audio frame");
        };
        if frames != 0
            && (stream.sample_rate != Some(frame.rate) || stream.channels != frame.channels)
        {
            return cx.invalid("inconsistent frame configuration");
        }
        stream.sample_rate = Some(frame.rate);
        stream.channels = frame.channels;
        pos += frame.size;
        frames += 1;
        let Some(total) = samples.checked_add(frame.samples) else {
            return cx.invalid("too many audio samples");
        };
        samples = total;
        if frames == 64 && pos < end && cx.options.duration == DurationMode::Fast {
            stream.set_estimated_duration(
                samples as f64 / f64::from(frame.rate) * (end - start) as f64
                    / (pos - start) as f64,
            );
            break;
        }
    }
    if frames == 0 {
        return cx.invalid("missing audio frames");
    }
    if pos == end {
        stream.set_sample_frames(samples);
    }
    stream.set_bitrate_from_size(end - start);
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReadInfoOptions, read_info};
    #[test]
    fn fast_and_exact() {
        let frame = [0xff, 0xf1, 0x50, 0x80, 1, 0x1f, 0xfc, 0];
        let mut data = frame.repeat(65);
        let mut options = ReadInfoOptions::default();
        let info = read_info(&data, &options).unwrap();
        assert!(!info.duration_exact);
        assert_eq!(info.channels, Some(2));
        options.duration = DurationMode::Exact;
        let info = read_info(&data, &options).unwrap();
        assert_eq!(info.sample_frames, Some(65 * 1024));
        assert_eq!(info.sample_rate, Some(44100));
        data.pop();
        assert!(read_info(&data, &options).is_err());
    }
    #[test]
    fn storage_modes() {
        let options = ReadInfoOptions::default();
        let mut data = b"#!AMR-WB\n".to_vec();
        data.extend([0; 18]);
        data.push(0x7c);
        let info = read_info(&data, &options).unwrap();
        assert_eq!(info.sample_frames, Some(640));
        assert_eq!(info.codec, Some(Codec::AmrWb));
        data.push(0x64);
        assert!(read_info(&data, &options).is_err());
    }
}
