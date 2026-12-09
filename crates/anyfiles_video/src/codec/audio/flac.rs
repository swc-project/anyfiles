//! The FLAC parser: the STREAMINFO block, the channel mask of the
//! Matroska `CodecPrivate`, and the frame header (`libavcodec/flac.c`).

use super::Values;
use super::layout::{self, Layout};
use crate::input::BitReader;

/// The FLAC channel layouts by channel count (`flac_channel_layouts`).
const LAYOUTS: [u64; 8] = [
    layout::MONO,
    layout::STEREO,
    layout::SURROUND,
    layout::QUAD,
    layout::L5POINT0,
    layout::L5POINT1,
    layout::L6POINT1,
    layout::L7POINT1,
];

/// The layout that the FLAC decoder sets for `channels`.
fn channel_layout(channels: u32) -> Layout {
    match LAYOUTS.get((channels as usize).wrapping_sub(1)) {
        Some(mask) => Layout::Mask(*mask),
        None => Layout::Unspecified(channels),
    }
}

/// Reads the metadata blocks of a FLAC configuration: an MP4 `dfLa` body,
/// or a Matroska `CodecPrivate` that starts with `fLaC`.
///
/// For Matroska, the `WAVEFORMATEXTENSIBLE_CHANNEL_MASK` comment of a
/// VORBIS_COMMENT block sets the layout, as `matroska_parse_flac` does.
/// FFmpeg reads only the STREAMINFO block of `dfLa`.
pub(super) fn read_config(data: &[u8]) -> Option<Values> {
    let (matroska, mut rest) = match data.strip_prefix(b"fLaC") {
        Some(rest) => (true, rest),
        None => (false, data),
    };
    let mut streaminfo = None;
    let mut mask = None;
    while let [kind, a, b, c, tail @ ..] = rest {
        let size = usize::from(*a) << 16 | usize::from(*b) << 8 | usize::from(*c);
        let block = tail.get(..size)?;
        match kind & 0x7f {
            0 if streaminfo.is_none() => streaminfo = Some(block),
            4 if matroska => mask = channel_mask(block).or(mask),
            _ => {}
        }
        if !matroska || kind & 0x80 != 0 {
            break;
        }
        rest = tail.get(size..)?;
    }
    let mut gb = BitReader::new(streaminfo?);
    gb.skip(16)?;
    if gb.u32(16)? < 16 {
        return None;
    }
    gb.skip(48)?;
    let sample_rate = gb.u32(20)?;
    let channels = gb.u32(3)? + 1;
    let bits = gb.u32(5)? + 1;
    if bits < 4 {
        return None;
    }
    // The FLAC decoder keeps the layout of the container only when its
    // channel count matches STREAMINFO.
    let layout = match mask {
        Some(mask) if mask.count_ones() == channels => Layout::Mask(mask),
        _ => channel_layout(channels),
    };
    Some(Values {
        sample_rate: Some(sample_rate),
        layout: Some(layout),
        bits_per_sample: Some(bits),
        ..Values::default()
    })
}

/// The value of `WAVEFORMATEXTENSIBLE_CHANNEL_MASK` in a Vorbis comment
/// block, when it is valid.
fn channel_mask(block: &[u8]) -> Option<u64> {
    let read_len = |data: &[u8], at: usize| -> Option<usize> {
        let bytes = data.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
    };
    let vendor = read_len(block, 0)?;
    let mut at = 4usize.checked_add(vendor)?;
    let count = read_len(block, at)?;
    at += 4;
    for _ in 0..count.min(1024) {
        let len = read_len(block, at)?;
        at += 4;
        let comment = block.get(at..at.checked_add(len)?)?;
        at += len;
        let Some(eq) = comment.iter().position(|b| *b == b'=') else {
            continue;
        };
        let (key, value) = comment.split_at(eq);
        let value = value.get(1..).unwrap_or_default();
        if !key.eq_ignore_ascii_case(b"WAVEFORMATEXTENSIBLE_CHANNEL_MASK") {
            continue;
        }
        let mask = parse_c_integer(std::str::from_utf8(value).ok()?)?;
        return (mask != 0 && mask & !0x3ffff == 0).then_some(mask);
    }
    None
}

/// Parses an integer as `strtol(value, NULL, 0)`: decimal, `0x` hex, or
/// `0` octal.
fn parse_c_integer(value: &str) -> Option<u64> {
    let value = value.trim_start();
    if let Some(hex) = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        let digits: String = hex.chars().take_while(char::is_ascii_hexdigit).collect();
        return u64::from_str_radix(&digits, 16).ok();
    }
    if value.len() > 1 && value.starts_with('0') {
        let digits: String = value
            .chars()
            .take_while(|c| ('0'..='7').contains(c))
            .collect();
        return u64::from_str_radix(&digits, 8).ok();
    }
    let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The sample sizes of the frame header (`sample_size_table`).
const SAMPLE_SIZES: [u32; 8] = [0, 8, 12, 0, 16, 20, 24, 32];

/// The sample rates of the frame header (`ff_flac_sample_rate_table`).
const SAMPLE_RATES: [u32; 12] = [
    0, 88200, 176400, 192000, 8000, 16000, 22050, 24000, 32000, 44100, 48000, 96000,
];

/// Reads the first frame header of a packet when the stream has no
/// STREAMINFO (`ff_flac_decode_frame_header`).
pub(super) fn inspect_packet(data: &[u8]) -> Option<Values> {
    let mut gb = BitReader::new(data);
    if gb.u32(15)? != 0x7ffc {
        return None;
    }
    gb.skip(1)?;
    let bs_code = gb.u32(4)?;
    let sr_code = gb.u32(4)?;
    let ch_mode = gb.u32(4)?;
    let channels = match ch_mode {
        0..=7 => ch_mode + 1,
        8..=10 => 2,
        _ => return None,
    };
    let bits = SAMPLE_SIZES[gb.u32(3)? as usize];
    if bits == 0 || gb.flag()? {
        return None;
    }
    // The UTF-8 coded frame or sample number.
    let first = gb.u32(8)?;
    let extra = (first as u8).leading_ones();
    if extra == 1 || extra > 7 {
        return None;
    }
    for _ in 1..extra {
        if gb.u32(8)? & 0xc0 != 0x80 {
            return None;
        }
    }
    match bs_code {
        0 => return None,
        6 => gb.skip(8)?,
        7 => gb.skip(16)?,
        _ => {}
    }
    let sample_rate = match sr_code {
        0..=11 => SAMPLE_RATES[sr_code as usize],
        12 => gb.u32(8)? * 1000,
        13 => gb.u32(16)?,
        14 => gb.u32(16)? * 10,
        _ => return None,
    };
    Some(Values {
        sample_rate: (sample_rate > 0).then_some(sample_rate),
        layout: Some(channel_layout(channels)),
        bits_per_sample: Some(bits),
        ..Values::default()
    })
}

#[cfg(test)]
mod tests {
    use super::super::unhex;
    use super::*;

    #[test]
    fn reads_configs() {
        // The `dfLa` body of `ffmpeg -c:a flac -ac 2` in MP4.
        let dfla = unhex(concat!(
            "800000221200120000025800051b0bb802f00000bb80a316b305f13b13fe76",
            "7b3d0d068f95bc",
        ));
        let values = read_config(&dfla).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::STEREO)));
        assert_eq!(values.bits_per_sample, Some(16));
        // The `CodecPrivate` of `ffmpeg -c:a flac -ac 6` in Matroska, with
        // WAVEFORMATEXTENSIBLE_CHANNEL_MASK=0x3f: ffprobe prints 5.1.
        let private = unhex(concat!(
            "664c6143000000221200120000026400050e0bb80af00000bb807b0372524073",
            "237ed5158f50a086afc38400003e0c0000004c61766636312e312e3130300100",
            "00002600000057415645464f524d4154455854454e5349424c455f4348414e4e",
            "454c5f4d41534b3d30783366",
        ));
        let values = read_config(&private).unwrap();
        assert_eq!(values.layout, Some(Layout::Mask(layout::L5POINT1_BACK)));
        // Without the comment, the FLAC layout of 6 channels.
        let values = read_config(&private[..42]).unwrap();
        assert_eq!(values.layout, Some(Layout::Mask(layout::L5POINT1)));
        assert_eq!(read_config(&private[..20]), None);
    }

    #[test]
    fn reads_frame_headers() {
        // The first frame of `ffmpeg -c:a flac -sample_fmt s32` in
        // Matroska.
        let values = inspect_packet(&unhex("fff85a8c00634e00000000a62b014c57")).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::STEREO)));
        assert_eq!(values.bits_per_sample, Some(24));
        assert_eq!(inspect_packet(&[0xff, 0xf8]), None);
        assert_eq!(inspect_packet(&[0; 16]), None);
    }

    #[test]
    fn parses_integers() {
        assert_eq!(parse_c_integer("0x003F"), Some(0x3f));
        assert_eq!(parse_c_integer("63"), Some(63));
        assert_eq!(parse_c_integer("077"), Some(63));
        assert_eq!(parse_c_integer("x"), None);
    }
}
