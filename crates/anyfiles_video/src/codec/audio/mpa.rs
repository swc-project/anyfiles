//! The MPEG audio parser: the frame header of MPEG-1 and MPEG-2 audio
//! layers I, II, and III (`libavcodec/mpegaudiodecheader.c`).

use super::Values;
use super::layout::{self, Layout};

/// The bit rates in kbit/s by `lsf`, layer, and bit rate index.
const BITRATES: [[[u16; 15]; 3]; 2] = [
    [
        [
            0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
        ],
        [
            0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
        ],
        [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ],
    ],
    [
        [
            0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
        ],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ],
];

/// The sample rates of MPEG-1.
const SAMPLE_RATES: [u32; 3] = [44100, 48000, 32000];

/// A decoded frame header (`MPADecodeHeader`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Header {
    layer: u8,
    sample_rate: u32,
    channels: u32,
    /// The bit rate, or 0 for the free format.
    bit_rate: u64,
    /// The frame size in bytes, or 0 for the free format.
    frame_size: usize,
}

/// `ff_mpa_check_header` and `avpriv_mpegaudio_decode_header`.
fn decode_header(header: u32) -> Option<Header> {
    if header & 0xffe0_0000 != 0xffe0_0000
        || header & (3 << 19) == 1 << 19
        || header & (3 << 17) == 0
        || header & (0xf << 12) == 0xf << 12
        || header & (3 << 10) == 3 << 10
    {
        return None;
    }
    let (lsf, mpeg25) = if header & (1 << 20) != 0 {
        (u32::from(header & (1 << 19) == 0), 0)
    } else {
        (1, 1)
    };
    let layer = 4 - ((header >> 17) & 3) as u8;
    let sample_rate = SAMPLE_RATES[((header >> 10) & 3) as usize] >> (lsf + mpeg25);
    let bitrate_index = ((header >> 12) & 0xf) as usize;
    let padding = ((header >> 9) & 1) as usize;
    let channels = if (header >> 6) & 3 == 3 { 1 } else { 2 };
    let kbps = usize::from(BITRATES[lsf as usize][usize::from(layer) - 1][bitrate_index]);
    let frame_size = if bitrate_index == 0 {
        0
    } else {
        match layer {
            1 => (kbps * 12000 / sample_rate as usize + padding) * 4,
            2 => kbps * 144000 / sample_rate as usize + padding,
            _ => kbps * 144000 / ((sample_rate as usize) << lsf) + padding,
        }
    };
    Some(Header {
        layer,
        sample_rate,
        channels,
        bit_rate: kbps as u64 * 1000,
        frame_size,
    })
}

/// The first frame header in `data` and its offset.
fn find_header(data: &[u8]) -> Option<(usize, Header)> {
    (0..data.len().saturating_sub(3)).find_map(|offset| {
        let bytes = data.get(offset..offset + 4)?;
        let header = decode_header(u32::from_be_bytes(bytes.try_into().ok()?))?;
        Some((offset, header))
    })
}

/// The layer (1, 2, or 3) of the first MPEG audio frame header in `data`.
#[cfg(test)]
fn layer(data: &[u8]) -> Option<u8> {
    find_header(data).map(|(_, header)| header.layer)
}

/// The FFmpeg codec name of a layer.
pub(super) fn codec_name(layer: u8) -> &'static str {
    match layer {
        1 => "mp1",
        2 => "mp2",
        _ => "mp3",
    }
}

/// Reads the first frame header of a packet. Returns the layer and the
/// values.
pub(super) fn inspect_packet(data: &[u8]) -> Option<(u8, Values)> {
    let (_, header) = find_header(data)?;
    Some((
        header.layer,
        Values {
            sample_rate: Some(header.sample_rate),
            layout: Some(Layout::Mask(if header.channels == 1 {
                layout::MONO
            } else {
                layout::STEREO
            })),
            bitrate: Some(header.bit_rate),
            ..Values::default()
        },
    ))
}

/// The bit rates of the frame headers of a packet.
pub(super) fn frame_bitrates(data: &[u8]) -> Vec<u64> {
    let mut rates = Vec::new();
    let mut offset = 0;
    while let Some((start, header)) = data.get(offset..).and_then(find_header) {
        rates.push(header.bit_rate);
        offset += start + header.frame_size.max(4);
    }
    rates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_headers() {
        // The first header of `ffmpeg -c:a libmp3lame -ac 2 -ar 48000`:
        // MPEG-1 layer III, 128 kbit/s, 48 kHz, joint stereo.
        let header = decode_header(0xfffb_9464).unwrap();
        assert_eq!(header.layer, 3);
        assert_eq!(header.sample_rate, 48000);
        assert_eq!(header.channels, 2);
        assert_eq!(header.bit_rate, 128_000);
        assert_eq!(header.frame_size, 384);
        // `-c:a libmp3lame -ac 1 -ar 22050`: MPEG-2 layer III, 32 kbit/s.
        let header = decode_header(0xfff3_40c4).unwrap();
        assert_eq!(header.layer, 3);
        assert_eq!(header.sample_rate, 22050);
        assert_eq!(header.channels, 1);
        assert_eq!(header.bit_rate, 32000);
        // `-c:a mp2 -ac 1`: MPEG-1 layer II, 384 kbit/s, 48 kHz.
        let header = decode_header(0xfffd_e4c4).unwrap();
        assert_eq!(header.layer, 2);
        assert_eq!(header.bit_rate, 384_000);
        assert_eq!(header.frame_size, 1152);
        assert_eq!(decode_header(0xffff_ffff), None);
        assert_eq!(decode_header(0x0000_0000), None);
    }

    #[test]
    fn reads_packets() {
        let mut data = vec![0, 0];
        data.extend(0xfffd_e4c4u32.to_be_bytes());
        assert_eq!(layer(&data), Some(2));
        assert_eq!(codec_name(2), "mp2");
        let (layer, values) = inspect_packet(&data).unwrap();
        assert_eq!(layer, 2);
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::MONO)));
        assert_eq!(values.bitrate, Some(384_000));
        let mut frames = 0xfffb_9464u32.to_be_bytes().to_vec();
        frames.resize(384, 0);
        frames.extend(0xfffb_8464u32.to_be_bytes());
        assert_eq!(frame_bitrates(&frames), [128_000, 112_000]);
        assert_eq!(inspect_packet(&[0xff, 0xfb]), None);
    }
}
