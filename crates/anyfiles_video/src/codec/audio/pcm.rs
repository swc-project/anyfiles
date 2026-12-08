//! PCM: the bits per sample of each PCM codec (`av_get_bits_per_sample`),
//! and the packet headers of Blu-ray and DVD LPCM (`pcm-bluray.c` and
//! `pcm-dvd.c`).

use super::Values;
use super::layout::{self, Layout};

/// The bits per sample of a PCM codec that stores a fixed number of bits,
/// or `None` for other codecs.
pub(super) fn bits_per_sample(codec: &str) -> Option<u32> {
    Some(match codec {
        "pcm_alaw" | "pcm_mulaw" | "pcm_vidc" | "pcm_s8" | "pcm_s8_planar" | "pcm_sga"
        | "pcm_u8" => 8,
        "pcm_s16be" | "pcm_s16be_planar" | "pcm_s16le" | "pcm_s16le_planar" | "pcm_u16be"
        | "pcm_u16le" => 16,
        "pcm_s24daud" | "pcm_s24be" | "pcm_s24le" | "pcm_s24le_planar" | "pcm_u24be"
        | "pcm_u24le" => 24,
        "pcm_s32be" | "pcm_s32le" | "pcm_s32le_planar" | "pcm_u32be" | "pcm_u32le"
        | "pcm_f32be" | "pcm_f32le" | "pcm_f24le" | "pcm_f16le" => 32,
        "pcm_f64be" | "pcm_f64le" | "pcm_s64be" | "pcm_s64le" => 64,
        _ => return None,
    })
}

/// Reads the 4-byte header of a Blu-ray LPCM packet.
pub(super) fn read_bluray_header(data: &[u8]) -> Option<Values> {
    const LAYOUTS: [u64; 16] = [
        0,
        layout::MONO,
        0,
        layout::STEREO,
        layout::SURROUND,
        layout::L2_1,
        layout::L4POINT0,
        layout::L2_2,
        layout::L5POINT0,
        layout::L5POINT1,
        layout::L7POINT0,
        layout::L7POINT1,
        0,
        0,
        0,
        0,
    ];
    let header = data.get(..4)?;
    let bits = [0, 16, 20, 24][usize::from(header[3] >> 6)];
    let sample_rate = match header[2] & 0x0f {
        1 => 48000,
        4 => 96000,
        5 => 192000,
        _ => return None,
    };
    let mask = LAYOUTS[usize::from(header[2] >> 4)];
    if mask == 0 || (bits != 16 && bits != 24) {
        return None;
    }
    let channels = u64::from(mask.count_ones());
    Some(Values {
        sample_rate: Some(sample_rate),
        layout: Some(Layout::Mask(mask)),
        bits_per_sample: Some(bits),
        bitrate: Some(channels.next_multiple_of(2) * u64::from(sample_rate) * u64::from(bits)),
        ..Values::default()
    })
}

/// Reads the 3-byte header of a DVD LPCM packet.
pub(super) fn read_dvd_header(data: &[u8]) -> Option<Values> {
    const SAMPLE_RATES: [u32; 4] = [48000, 96000, 44100, 32000];
    let header = data.get(..3)?;
    let bits = 16 + u32::from(header[1] >> 6 & 3) * 4;
    if bits == 28 {
        return None;
    }
    let sample_rate = SAMPLE_RATES[usize::from(header[1] >> 4 & 3)];
    let channels = 1 + u32::from(header[1] & 7);
    Some(Values {
        sample_rate: Some(sample_rate),
        layout: Some(layout::default_layout(channels)),
        bits_per_sample: Some(bits),
        bitrate: Some(u64::from(channels) * u64::from(sample_rate) * u64::from(bits)),
        ..Values::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lpcm_headers() {
        // ffmpeg -c:a pcm_bluray -ac 2: 48 kHz, stereo, 16 bits.
        let values = read_bluray_header(&[0x03, 0xc0, 0x31, 0x40]).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::STEREO)));
        assert_eq!(values.bits_per_sample, Some(16));
        assert_eq!(values.bitrate, Some(1_536_000));
        let values = read_dvd_header(&[0x00, 0x81, 0x80]).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.bits_per_sample, Some(24));
        assert_eq!(values.layout, Some(Layout::Mask(layout::STEREO)));
    }
}
