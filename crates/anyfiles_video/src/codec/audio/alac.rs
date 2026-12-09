//! The ALAC parser: the magic cookie (`ALACSpecificConfig`), as
//! `alac_set_info` of `libavcodec/alac.c` reads it.

use super::Values;
use super::layout::{self, Layout};

/// The ALAC channel layouts by channel count (`ff_alac_ch_layouts`).
const LAYOUTS: [u64; 8] = [
    layout::MONO,
    layout::STEREO,
    layout::SURROUND,
    layout::L4POINT0,
    layout::L5POINT0_BACK,
    layout::L5POINT1_BACK,
    layout::L6POINT1_BACK,
    layout::L7POINT1_WIDE_BACK,
];

/// Reads an ALAC magic cookie: the 24-byte `ALACSpecificConfig`, alone,
/// after the version and flags of the MP4 `alac` box, or after the whole
/// box header (size, `alac`, version, and flags) as FFmpeg keeps it in the
/// extradata.
pub(super) fn read_config(data: &[u8]) -> Option<Values> {
    let cookie = match data.get(4..8) {
        Some(b"alac") => data.get(12..)?,
        // The frame length of a valid cookie is never 0.
        _ if data.len() >= 28 && data.get(..4) == Some(&[0; 4]) => data.get(4..)?,
        _ => data,
    };
    let cookie = cookie.get(..24)?;
    let max_samples = u32::from_be_bytes(cookie.get(0..4)?.try_into().ok()?);
    let sample_size = u32::from(*cookie.get(5)?);
    let channels = u32::from(*cookie.get(9)?);
    let sample_rate = u32::from_be_bytes(cookie.get(20..24)?.try_into().ok()?);
    if max_samples == 0 || max_samples > 4096 * 4096 || !matches!(sample_size, 16 | 20 | 24 | 32) {
        return None;
    }
    // FFmpeg keeps the channel count of the container for 0 channels.
    let layout = LAYOUTS
        .get((channels as usize).wrapping_sub(1))
        .map(|mask| Layout::Mask(*mask));
    if channels > 8 {
        return None;
    }
    Some(Values {
        sample_rate: Some(sample_rate),
        layout,
        bits_per_sample: Some(sample_size),
        ..Values::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cookies() {
        // The `alac` atom of `ffmpeg -c:a alac -ac 2` at 48 kHz.
        let atom = [
            0, 0, 0, 36, b'a', b'l', b'a', b'c', 0, 0, 0, 0, 0, 0, 16, 0, 0, 16, 40, 10, 14, 2, 0,
            255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 187, 128,
        ];
        let values = read_config(&atom).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.bits_per_sample, Some(16));
        assert_eq!(values.layout, Some(Layout::Mask(layout::STEREO)));
        assert_eq!(read_config(&atom[12..]), Some(values.clone()));
        assert_eq!(read_config(&atom[8..]), Some(values));
        assert_eq!(read_config(&atom[..20]), None);
    }
}
