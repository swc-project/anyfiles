//! The TrueHD and MLP parser: the major sync of an access unit
//! (`libavcodec/mlp_parse.c`, `mlp_parser.c`, and `mlpdec.c`).

use super::Values;
use super::layout::{self, Layout};
use crate::input::BitReader;

/// The FFmpeg profile name of TrueHD with Dolby Atmos.
pub(super) const ATMOS: &str = "Dolby TrueHD + Dolby Atmos";

/// The bits per sample of the MLP quantization codes.
const MLP_QUANTS: [u32; 16] = [16, 20, 24, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// The channel layouts of the MLP channel arrangements.
const MLP_LAYOUTS: [u64; 21] = [
    layout::MONO,
    layout::STEREO,
    layout::L2_1,
    layout::QUAD,
    layout::STEREO | layout::LFE,
    layout::L2_1 | layout::LFE,
    layout::QUAD | layout::LFE,
    layout::SURROUND,
    layout::L4POINT0,
    layout::L5POINT0_BACK,
    layout::SURROUND | layout::LFE,
    layout::L4POINT0 | layout::LFE,
    layout::L5POINT1_BACK,
    layout::L4POINT0,
    layout::L5POINT0_BACK,
    layout::SURROUND | layout::LFE,
    layout::L4POINT0 | layout::LFE,
    layout::L5POINT1_BACK,
    layout::QUAD | layout::LFE,
    layout::L5POINT0_BACK,
    layout::L5POINT1_BACK,
];

/// The channels of each bit of a TrueHD channel map (`thd_layout`).
const THD_LAYOUT: [u64; 13] = [
    layout::FL | layout::FR,
    layout::FC,
    layout::LFE,
    layout::SL | layout::SR,
    layout::TFL | layout::TFR,
    layout::FLC | layout::FRC,
    layout::BL | layout::BR,
    layout::BC,
    layout::TC,
    layout::SDL | layout::SDR,
    layout::WL | layout::WR,
    layout::TFC,
    layout::LFE2,
];

/// `truehd_layout`.
fn truehd_layout(map: u32) -> u64 {
    THD_LAYOUT
        .iter()
        .enumerate()
        .filter(|(bit, _)| map & (1 << bit) != 0)
        .fold(0, |mask, (_, channels)| mask | channels)
}

/// `mlp_samplerate`.
fn sample_rate(code: u32) -> u32 {
    if code == 0xf {
        return 0;
    }
    (if code & 8 != 0 { 44100 } else { 48000 }) << (code & 7)
}

/// Reads the major sync of the first access unit of a packet that has one.
pub(super) fn inspect_packet(data: &[u8]) -> Option<Values> {
    // An access unit starts with 4 bytes: the check nibble and length, and
    // the input timing. The major sync follows.
    let offset = (0..data.len().saturating_sub(8)).find(|&offset| {
        data.get(offset + 4..offset + 7) == Some(&[0xf8, 0x72, 0x6f])
            && matches!(data.get(offset + 7), Some(0xba | 0xbb))
    })?;
    let mut gb = BitReader::new(data.get(offset + 4..)?);
    gb.skip(24)?;
    let stream_type = gb.u32(8)?;
    let (bits, rate, mask) = if stream_type == 0xbb {
        let bits = MLP_QUANTS[gb.u32(4)? as usize];
        gb.skip(4)?;
        let rate = sample_rate(gb.u32(4)?);
        gb.skip(4 + 11)?;
        let arrangement = gb.u32(5)? as usize;
        (
            bits,
            rate,
            MLP_LAYOUTS.get(arrangement).copied().unwrap_or(0),
        )
    } else {
        let rate = sample_rate(gb.u32(4)?);
        gb.skip(4 + 2 + 2)?;
        let stream1 = truehd_layout(gb.u32(5)?);
        gb.skip(2)?;
        let stream2 = truehd_layout(gb.u32(13)?);
        // The parser of FFmpeg, which sets the layout of every major sync,
        // takes the second presentation when it has channels.
        (24, rate, if stream2 != 0 { stream2 } else { stream1 })
    };
    gb.skip(48)?;
    let vbr = gb.flag()?;
    let peak_bitrate = (u64::from(gb.u32(15)?) * u64::from(rate) + 8) >> 4;
    let substreams = gb.u32(4)?;
    gb.skip(2 + 2)?;
    let substream_info = gb.u32(8)?;
    if rate == 0 || substreams == 0 {
        return None;
    }
    let atmos = stream_type == 0xba && substreams == 4 && substream_info >> 7 == 1;
    Some(Values {
        sample_rate: Some(rate),
        layout: (mask != 0).then_some(Layout::Mask(mask)),
        bits_per_sample: Some(bits),
        profile: Some(atmos.then_some(ATMOS)),
        bitrate: (!vbr).then_some(peak_bitrate),
    })
}

#[cfg(test)]
mod tests {
    use super::super::unhex;
    use super::*;

    /// The start of the first access unit of `ffmpeg -c:a truehd -ac 6`
    /// in Matroska: ffprobe prints 48000 Hz, 5.1(side), and 24 bits per
    /// raw sample.
    const TRUEHD_5_1: &str = "f05fffd8f8726fba0007800fb752000000008c7f203c00000000000000";

    #[test]
    fn reads_major_syncs() {
        let values = inspect_packet(&unhex(TRUEHD_5_1)).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::L5POINT1)));
        assert_eq!(values.bits_per_sample, Some(24));
        assert_eq!(values.profile, Some(None));
        assert_eq!(values.bitrate, None);
        // The same stream with four substreams and the 16-channel
        // presentation flag of Atmos.
        let mut atmos = unhex(TRUEHD_5_1);
        atmos[20] = 0x40;
        atmos[21] = 0x80;
        let values = inspect_packet(&atmos).unwrap();
        assert_eq!(values.profile, Some(Some(ATMOS)));
        // `ffmpeg -c:a truehd -ac 2` in MP4.
        let stereo = unhex("a03affd8f8726fba0050a001b752000000008c7f101400000000000000");
        let values = inspect_packet(&stereo).unwrap();
        assert_eq!(values.layout, Some(Layout::Mask(layout::STEREO)));
        assert_eq!(inspect_packet(&[0; 32]), None);
        let full = unhex(TRUEHD_5_1);
        for len in 0..full.len() {
            let _ = inspect_packet(&full[..len]);
        }
    }

    #[test]
    fn maps_truehd_layouts() {
        assert_eq!(truehd_layout(0b1111), layout::L5POINT1);
        assert_eq!(sample_rate(0), 48000);
        assert_eq!(sample_rate(8), 44100);
        assert_eq!(sample_rate(1), 96000);
        assert_eq!(sample_rate(15), 0);
    }
}
