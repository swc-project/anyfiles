//! The Opus and Vorbis parsers: the Opus identification header
//! (`libavcodec/opus_parse.c`) and the Vorbis identification header
//! (`vorbisdec.c`).

use super::Values;
use super::layout::{self, Layout};

/// The Vorbis channel layouts by channel count (`ff_vorbis_ch_layouts`),
/// which Opus channel mapping family 1 also uses.
const VORBIS_LAYOUTS: [u64; 8] = [
    layout::MONO,
    layout::STEREO,
    layout::SURROUND,
    layout::QUAD,
    layout::L5POINT0_BACK,
    layout::L5POINT1_BACK,
    layout::L5POINT1 | layout::BC,
    layout::L7POINT1,
];

/// The fields of an Opus identification header.
struct OpusHead<'a> {
    channels: u8,
    family: u8,
    /// The stream count, the coupled count, and the channel mapping.
    mapping: Option<(u8, u8, &'a [u8])>,
}

/// Reads an `OpusHead` packet or an MP4 `dOps` body.
fn read_opus_head(data: &[u8]) -> Option<OpusHead<'_>> {
    let (channels, family, rest) = match data.strip_prefix(b"OpusHead") {
        Some(head) => {
            if data.len() < 19 || *head.first()? > 15 {
                return None;
            }
            (*head.get(1)?, *head.get(10)?, head.get(11..)?)
        }
        // dOps: Version, OutputChannelCount, PreSkip, InputSampleRate,
        // OutputGain, ChannelMappingFamily, then the mapping table.
        None => (*data.get(1)?, *data.get(10)?, data.get(11..)?),
    };
    let mapping = if family == 0 {
        None
    } else {
        let streams = *rest.first()?;
        let coupled = *rest.get(1)?;
        Some((streams, coupled, rest.get(2..2 + usize::from(channels))?))
    };
    Some(OpusHead {
        channels,
        family,
        mapping,
    })
}

/// Reads an Opus configuration as the FFmpeg decoder does: the channel
/// layout, and the output sample rate, which is always 48 kHz.
pub(super) fn read_opus_config(data: &[u8]) -> Option<Values> {
    let head = read_opus_head(data)?;
    let channels = u32::from(head.channels);
    if channels == 0 {
        return None;
    }
    let layout = match head.family {
        0 => match channels {
            1 => Layout::Mask(layout::MONO),
            2 => Layout::Mask(layout::STEREO),
            _ => return None,
        },
        1 | 2 | 255 => {
            let (streams, coupled, map) = head.mapping?;
            if streams == 0 || coupled > streams || u32::from(streams) + u32::from(coupled) > 255 {
                return None;
            }
            let total = streams + coupled;
            if map.iter().any(|index| *index != 255 && *index >= total) {
                return None;
            }
            match head.family {
                1 => Layout::Mask(*VORBIS_LAYOUTS.get((channels as usize).checked_sub(1)?)?),
                2 => {
                    let order = (f64::from(channels).sqrt() as u32).checked_sub(1)?;
                    let full = (order + 1) * (order + 1);
                    if (channels != full && channels != full + 2) || channels > 227 {
                        return None;
                    }
                    Layout::Ambisonic(channels, if channels == full { 0 } else { layout::STEREO })
                }
                _ => Layout::Unspecified(channels),
            }
        }
        _ => return None,
    };
    Some(Values {
        sample_rate: Some(48000),
        layout: Some(layout),
        ..Values::default()
    })
}

/// Splits the Vorbis headers of a configuration, as
/// `avpriv_split_xiph_headers`, and returns the identification header.
fn vorbis_id_header(data: &[u8]) -> Option<&[u8]> {
    if data.len() >= 6 && u16::from_be_bytes([data[0], data[1]]) == 30 {
        // Three headers, each after a 16-bit size.
        return data.get(2..32);
    }
    if data.first() == Some(&2) {
        // Xiph lacing: the sizes of the first two headers.
        let mut at = 1;
        let mut size = 0usize;
        loop {
            let byte = *data.get(at)?;
            at += 1;
            size += usize::from(byte);
            if byte != 255 {
                break;
            }
        }
        loop {
            let byte = *data.get(at)?;
            at += 1;
            if byte != 255 {
                break;
            }
        }
        return data.get(at..at.checked_add(size)?);
    }
    Some(data)
}

/// Reads a Vorbis configuration: the identification header.
pub(super) fn read_vorbis_config(data: &[u8]) -> Option<Values> {
    let header = vorbis_id_header(data)?;
    let header = header.strip_prefix(b"\x01vorbis")?;
    let version = u32::from_le_bytes(header.get(0..4)?.try_into().ok()?);
    let channels = u32::from(*header.get(4)?);
    let sample_rate = u32::from_le_bytes(header.get(5..9)?.try_into().ok()?);
    if version != 0 || channels == 0 || sample_rate == 0 {
        return None;
    }
    let layout = match VORBIS_LAYOUTS.get(channels as usize - 1) {
        Some(mask) => Layout::Mask(*mask),
        None => Layout::Unspecified(channels),
    };
    Some(Values {
        sample_rate: Some(sample_rate),
        layout: Some(layout),
        ..Values::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_opus_headers() {
        let mut head = b"OpusHead\x01\x02\x38\x01\x80\xbb\x00\x00\x00\x00\x00".to_vec();
        let values = read_opus_config(&head).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::STEREO)));
        // Family 0 with 3 channels is not valid.
        head[9] = 3;
        assert_eq!(read_opus_config(&head), None);
        // dOps of a mono stream.
        let dops = [0, 1, 0x01, 0x38, 0, 0, 0xbb, 0x80, 0, 0, 0];
        assert_eq!(
            read_opus_config(&dops).unwrap().layout,
            Some(Layout::Mask(layout::MONO))
        );
        // Ambisonics, first order, with a stereo pair.
        let mut ambisonic = b"OpusHead\x01\x06\x38\x01\x80\xbb\x00\x00\x00\x00\x02".to_vec();
        ambisonic.extend_from_slice(&[4, 2, 0, 1, 2, 3, 4, 5]);
        assert_eq!(
            read_opus_config(&ambisonic).unwrap().layout,
            Some(Layout::Ambisonic(6, layout::STEREO))
        );
        // The `CodecPrivate` of `ffmpeg -c:a libopus -ac 6` in Matroska:
        // ffprobe prints 5.1.
        let head =
            b"OpusHead\x01\x06\x38\x01\x80\xbb\x00\x00\x00\x00\x01\x04\x02\x00\x04\x01\x02\x03\x05";
        assert_eq!(
            read_opus_config(head).unwrap().layout,
            Some(Layout::Mask(layout::L5POINT1_BACK))
        );
        assert_eq!(read_opus_config(&head[..20]), None);
    }

    #[test]
    fn reads_vorbis_headers() {
        // The start of the `CodecPrivate` of `ffmpeg -c:a libvorbis -ac 2`
        // in WebM: Xiph lacing and the identification header.
        let private = [
            0x02, 0x1e, 0x5c, 0x01, b'v', b'o', b'r', b'b', b'i', b's', 0, 0, 0, 0, 0x02, 0x80,
            0xbb, 0, 0, 0, 0, 0, 0, 0x80, 0xb5, 0x01, 0, 0, 0, 0, 0, 0xb8, 0x01,
        ];
        let values = read_vorbis_config(&private).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::STEREO)));
        // The identification header alone.
        assert_eq!(read_vorbis_config(&private[3..]), Some(values));
        assert_eq!(read_vorbis_config(&private[..10]), None);
    }
}
