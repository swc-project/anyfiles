//! The AC-3 and E-AC-3 parser: the MP4 `dac3` and `dec3` boxes, and the
//! sync frames (`libavcodec/ac3_parser.c`, the bit stream information of
//! `ac3dec.c` and `eac3dec.c`).

use super::Values;
use super::layout::{self, Layout};
use crate::input::BitReader;

/// The sample rates of `fscod`.
const SAMPLE_RATES: [u32; 3] = [48000, 44100, 32000];

/// The bit rates of `frmsizecod / 2` in kbit/s.
const BITRATES: [u32; 19] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
];

/// The frame sizes in 16-bit words, by `frmsizecod` and `fscod`.
const FRAME_SIZES: [[u16; 3]; 38] = [
    [64, 69, 96],
    [64, 70, 96],
    [80, 87, 120],
    [80, 88, 120],
    [96, 104, 144],
    [96, 105, 144],
    [112, 121, 168],
    [112, 122, 168],
    [128, 139, 192],
    [128, 140, 192],
    [160, 174, 240],
    [160, 175, 240],
    [192, 208, 288],
    [192, 209, 288],
    [224, 243, 336],
    [224, 244, 336],
    [256, 278, 384],
    [256, 279, 384],
    [320, 348, 480],
    [320, 349, 480],
    [384, 417, 576],
    [384, 418, 576],
    [448, 487, 672],
    [448, 488, 672],
    [512, 557, 768],
    [512, 558, 768],
    [640, 696, 960],
    [640, 697, 960],
    [768, 835, 1152],
    [768, 836, 1152],
    [896, 975, 1344],
    [896, 976, 1344],
    [1024, 1114, 1536],
    [1024, 1115, 1536],
    [1152, 1253, 1728],
    [1152, 1254, 1728],
    [1280, 1393, 1920],
    [1280, 1394, 1920],
];

/// The channel layouts of `acmod` (`ff_ac3_channel_layout_tab`).
const ACMOD_LAYOUTS: [u64; 8] = [
    layout::STEREO,
    layout::MONO,
    layout::STEREO,
    layout::SURROUND,
    layout::L2_1,
    layout::L4POINT0,
    layout::L2_2,
    layout::L5POINT0,
];

/// The channels of each bit of the E-AC-3 custom channel map, from the
/// most significant bit (`ff_eac3_custom_channel_map_locations`).
const CHANNEL_MAP_LOCATIONS: [u64; 16] = [
    layout::FL,
    layout::FC,
    layout::FR,
    layout::SL,
    layout::SR,
    layout::FLC | layout::FRC,
    layout::BL | layout::BR,
    layout::BC,
    layout::TC,
    layout::SDL | layout::SDR,
    layout::WL | layout::WR,
    layout::TFL | layout::TFR,
    layout::TFC,
    layout::TBL | layout::TBR,
    layout::LFE2,
    layout::LFE,
];

/// The FFmpeg profile name of E-AC-3 with Dolby Atmos (joint object
/// coding).
pub(super) const ATMOS: &str = "Dolby Digital Plus + Dolby Atmos";

/// E-AC-3 frame types.
const FRAME_TYPE_INDEPENDENT: u32 = 0;
const FRAME_TYPE_DEPENDENT: u32 = 1;
const FRAME_TYPE_AC3_CONVERT: u32 = 2;

/// The state of the AC-3 parser of a stream.
#[derive(Clone, Debug, Default)]
pub(super) struct Ac3State {
    /// A frame had `flag_ec3_extension_type_a`: the flag stays set, as in
    /// the FFmpeg decoder.
    extension_type_a: bool,
}

/// The fields of a sync frame header (`AC3HeaderInfo`) and of its bit
/// stream information.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Header {
    bitstream_id: u32,
    frame_type: u32,
    substream_id: u32,
    frame_size: usize,
    sample_rate: u32,
    num_blocks: u32,
    channel_mode: u32,
    lfe_on: bool,
    bit_rate: u64,
    /// The custom channel map of a dependent frame.
    channel_map: Option<u32>,
    /// `flag_ec3_extension_type_a` of the additional bit stream info.
    extension_type_a: bool,
    /// The E-AC-3 frame uses a reduced sample rate (`fscod` 3).
    reduced_rate: bool,
}

impl Header {
    /// The channel mask of the frame.
    fn mask(&self) -> u64 {
        let mut mask = ACMOD_LAYOUTS[self.channel_mode as usize];
        if self.lfe_on {
            mask |= layout::LFE;
        }
        mask
    }
}

/// `ff_ac3_parse_header`: parses the sync info and the start of the bit
/// stream information. With `bsi`, also reads the E-AC-3 bit stream
/// information up to the additional bit stream info.
fn parse_header(data: &[u8], bsi: bool) -> Option<Header> {
    let mut gb = BitReader::new(data);
    if gb.u32(16)? != 0x0b77 {
        return None;
    }
    let bitstream_id = gb.clone().bits(29)? as u32 & 0x1f;
    if bitstream_id > 16 {
        return None;
    }
    let mut header = Header {
        bitstream_id,
        num_blocks: 6,
        ..Header::default()
    };
    if bitstream_id <= 10 {
        gb.skip(16)?;
        let sr_code = gb.u32(2)?;
        let frame_size_code = gb.u32(6)?;
        if sr_code == 3 || frame_size_code > 37 {
            return None;
        }
        gb.skip(5)?;
        gb.skip(3)?; // bsmod
        header.channel_mode = gb.u32(3)?;
        if header.channel_mode == 2 {
            gb.skip(2)?;
        } else {
            if header.channel_mode & 1 == 1 && header.channel_mode != 1 {
                gb.skip(2)?;
            }
            if header.channel_mode & 4 != 0 {
                gb.skip(2)?;
            }
        }
        header.lfe_on = gb.flag()?;
        let shift = bitstream_id.max(8) - 8;
        header.sample_rate = SAMPLE_RATES[sr_code as usize] >> shift;
        header.bit_rate = (u64::from(BITRATES[(frame_size_code >> 1) as usize]) * 1000) >> shift;
        header.frame_size =
            usize::from(FRAME_SIZES[frame_size_code as usize][sr_code as usize]) * 2;
        header.frame_type = FRAME_TYPE_AC3_CONVERT;
    } else {
        header.frame_type = gb.u32(2)?;
        if header.frame_type == 3 {
            return None;
        }
        header.substream_id = gb.u32(3)?;
        header.frame_size = (gb.u32(11)? as usize + 1) << 1;
        if header.frame_size < 7 {
            return None;
        }
        let sr_code = gb.u32(2)?;
        if sr_code == 3 {
            let sr_code2 = gb.u32(2)?;
            if sr_code2 == 3 {
                return None;
            }
            header.sample_rate = SAMPLE_RATES[sr_code2 as usize] / 2;
            header.reduced_rate = true;
        } else {
            header.num_blocks = [1, 2, 3, 6][gb.u32(2)? as usize];
            header.sample_rate = SAMPLE_RATES[sr_code as usize];
        }
        header.channel_mode = gb.u32(3)?;
        header.lfe_on = gb.flag()?;
        header.bit_rate = 8 * header.frame_size as u64 * u64::from(header.sample_rate)
            / (u64::from(header.num_blocks) * 256);
        if bsi {
            read_eac3_bsi(&mut gb, &mut header);
        }
    }
    Some(header)
}

/// Reads the E-AC-3 bit stream information after the channel mode
/// (`ff_eac3_parse_header`) up to the additional bit stream info. Stops
/// without error at the end of the data.
fn read_eac3_bsi(gb: &mut BitReader, header: &mut Header) -> Option<()> {
    let mode = header.channel_mode;
    let dual = usize::from(mode == 0) + 1;
    gb.skip(5)?; // bsid
    for _ in 0..dual {
        gb.skip(5)?;
        if gb.flag()? {
            gb.skip(8)?;
        }
    }
    if header.frame_type == FRAME_TYPE_DEPENDENT && gb.flag()? {
        header.channel_map = Some(gb.u32(16)?);
    }
    if gb.flag()? {
        // Mixing metadata.
        if mode > 2 {
            gb.skip(2)?;
            if mode & 1 == 1 {
                gb.skip(6)?;
            }
            if mode & 4 != 0 {
                gb.skip(6)?;
            }
        }
        if header.lfe_on && gb.flag()? {
            gb.skip(5)?;
        }
        if header.frame_type == FRAME_TYPE_INDEPENDENT {
            for _ in 0..dual {
                if gb.flag()? {
                    gb.skip(6)?;
                }
            }
            if gb.flag()? {
                gb.skip(6)?;
            }
            match gb.u32(2)? {
                1 => gb.skip(5)?,
                2 => gb.skip(12)?,
                3 => {
                    let size = (gb.u32(5)? as usize + 2) << 3;
                    gb.skip(size)?;
                }
                _ => {}
            }
            if mode < 2 {
                for _ in 0..dual {
                    if gb.flag()? {
                        gb.skip(14)?;
                    }
                }
            }
            if gb.flag()? {
                for _ in 0..header.num_blocks {
                    if header.num_blocks == 1 || gb.flag()? {
                        gb.skip(5)?;
                    }
                }
            }
        }
    }
    if gb.flag()? {
        // Informational metadata.
        gb.skip(5)?;
        if mode == 2 {
            gb.skip(4)?;
        }
        if mode >= 6 {
            gb.skip(2)?;
        }
        for _ in 0..dual {
            if gb.flag()? {
                gb.skip(8)?;
            }
        }
        if !header.reduced_rate {
            gb.skip(1)?;
        }
    }
    if header.frame_type == FRAME_TYPE_INDEPENDENT && header.num_blocks != 6 {
        gb.skip(1)?;
    }
    if header.frame_type == FRAME_TYPE_AC3_CONVERT && (header.num_blocks == 6 || gb.flag()?) {
        gb.skip(6)?;
    }
    if gb.flag()? {
        // Additional bit stream info: the lowest bit of the first byte is
        // `flag_ec3_extension_type_a`.
        gb.skip(6)?;
        gb.skip(7)?;
        header.extension_type_a = gb.flag()?;
    }
    Some(())
}

/// The offset of the first sync word that starts a valid header.
fn find_sync(data: &[u8]) -> Option<usize> {
    (0..data.len().saturating_sub(1)).find(|&offset| {
        data.get(offset..offset + 2) == Some(&[0x0b, 0x77])
            && data
                .get(offset..)
                .and_then(|frame| parse_header(frame, false))
                .is_some()
    })
}

impl Ac3State {
    /// Reads the first frame of a packet as the FFmpeg decoder does: an
    /// AC-3 frame, or an independent E-AC-3 frame and the dependent frame
    /// that follows it. Returns whether the stream is E-AC-3, and the
    /// values.
    pub(super) fn inspect_packet(&mut self, data: &[u8]) -> Option<(bool, Values)> {
        let offset = find_sync(data)?;
        let frame = data.get(offset..)?;
        let header = parse_header(frame, true)?;
        if header.bitstream_id <= 10 {
            return Some((
                false,
                Values {
                    sample_rate: Some(header.sample_rate),
                    layout: Some(Layout::Mask(header.mask())),
                    bitrate: Some(header.bit_rate),
                    ..Values::default()
                },
            ));
        }
        // The decoder skips additional independent substreams and does not
        // support the reduced sample rates.
        if header.substream_id != 0
            || header.frame_type == FRAME_TYPE_DEPENDENT
            || header.reduced_rate
        {
            return None;
        }
        self.extension_type_a |= header.extension_type_a;
        let mut mask = header.mask();
        let mut bit_rate = header.bit_rate;
        if frame.len() > header.frame_size + 16
            && let Some(dependent) = frame
                .get(header.frame_size..)
                .and_then(|rest| parse_header(rest, true))
            && dependent.frame_type == FRAME_TYPE_DEPENDENT
            && dependent.num_blocks == header.num_blocks
            && dependent.sample_rate == header.sample_rate
        {
            self.extension_type_a |= dependent.extension_type_a;
            bit_rate += dependent.bit_rate;
            if let Some(map) = dependent.channel_map {
                for (bit, channels) in CHANNEL_MAP_LOCATIONS.iter().enumerate() {
                    if map & (1 << (15 - bit)) != 0 {
                        mask |= channels;
                    }
                }
            }
        }
        Some((
            true,
            Values {
                sample_rate: Some(header.sample_rate),
                layout: Some(Layout::Mask(mask)),
                profile: Some(self.extension_type_a.then_some(ATMOS)),
                bitrate: Some(bit_rate),
                ..Values::default()
            },
        ))
    }
}

/// The bit rates of the AC-3 frames of a packet, as the FFmpeg parser
/// reads them. E-AC-3 frames give none: the parser leaves the bit rate to
/// the decoder.
pub(super) fn frame_bitrates(data: &[u8]) -> Vec<u64> {
    let mut rates = Vec::new();
    let mut offset = 0;
    while let Some(start) = data.get(offset..).and_then(find_sync) {
        let Some(header) = data
            .get(offset + start..)
            .and_then(|f| parse_header(f, false))
        else {
            break;
        };
        if header.bitstream_id <= 10 {
            rates.push(header.bit_rate);
        }
        offset += start + header.frame_size.max(2);
    }
    rates
}

/// Reads an MP4 `dac3` box: the layout, the sample rate, and the bit rate.
pub(super) fn read_dac3(data: &[u8]) -> Option<Values> {
    let mut gb = BitReader::new(data);
    let fscod = gb.u32(2)?;
    gb.skip(5 + 3)?; // bsid, bsmod
    let acmod = gb.u32(3)?;
    let lfeon = gb.flag()?;
    let bit_rate_code = gb.u32(5)?;
    let mut mask = ACMOD_LAYOUTS[acmod as usize];
    if lfeon {
        mask |= layout::LFE;
    }
    Some(Values {
        sample_rate: SAMPLE_RATES.get(fscod as usize).copied(),
        layout: Some(Layout::Mask(mask)),
        bitrate: BITRATES
            .get(bit_rate_code as usize)
            .map(|rate| u64::from(*rate) * 1000),
        ..Values::default()
    })
}

/// Reads an MP4 `dec3` box: the layout of the first independent substream
/// and its dependent substreams as the decoder outputs them, the sample
/// rate, and the Atmos flag (`flag_ec3_extension_type_a`).
pub(super) fn read_dec3(data: &[u8]) -> Option<Values> {
    let mut gb = BitReader::new(data);
    gb.skip(13)?; // data_rate
    let num_ind_sub = gb.u32(3)? + 1;
    let mut first = None;
    for _ in 0..num_ind_sub {
        let fscod = gb.u32(2)?;
        gb.skip(5 + 1 + 1 + 3)?; // bsid, reserved, asvc, bsmod
        let acmod = gb.u32(3)?;
        let lfeon = gb.flag()?;
        gb.skip(3)?;
        let num_dep_sub = gb.u32(4)?;
        let chan_loc = if num_dep_sub > 0 {
            gb.u32(9)?
        } else {
            gb.skip(1)?;
            0
        };
        first.get_or_insert((fscod, acmod, lfeon, chan_loc));
    }
    let (fscod, acmod, lfeon, chan_loc) = first?;
    let mut mask = ACMOD_LAYOUTS[acmod as usize];
    if lfeon {
        mask |= layout::LFE;
    }
    // The bits of `chan_loc` are the bits 5 to 12 and 14 of the custom
    // channel map of the dependent substream.
    for (bit, location) in [5, 6, 7, 8, 9, 10, 11, 12, 14].into_iter().enumerate() {
        if chan_loc & (1 << (8 - bit)) != 0 {
            mask |= CHANNEL_MAP_LOCATIONS[location];
        }
    }
    // The optional extension: 7 reserved bits and
    // `flag_ec3_extension_type_a`.
    let atmos = gb.skip(7).and_then(|()| gb.flag()).unwrap_or(false);
    Some(Values {
        sample_rate: SAMPLE_RATES.get(fscod as usize).copied(),
        layout: Some(Layout::Mask(mask)),
        profile: Some(atmos.then_some(ATMOS)),
        ..Values::default()
    })
}

#[cfg(test)]
mod tests {
    use super::super::{pack, unhex};
    use super::*;

    #[test]
    fn reads_mp4_boxes() {
        // The `dac3` box of `ffmpeg -c:a ac3 -ac 6`: 48 kHz, acmod 7, LFE,
        // 448 kbit/s.
        let values = read_dac3(&unhex("103de0")).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::L5POINT1)));
        assert_eq!(values.bitrate, Some(448000));
        // The `dec3` box of `ffmpeg -c:a eac3 -ac 6`.
        let values = read_dec3(&unhex("0e00200f0000")).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::L5POINT1)));
        assert_eq!(values.profile, Some(None));
        // A 7.1 stream with Atmos: a dependent substream with the Lrs/Rrs
        // pair, and `flag_ec3_extension_type_a`.
        let dec3 = pack(&[
            (448, 13),
            (0, 3),
            (0, 2),
            (16, 5),
            (0, 5),
            (7, 3),
            (1, 1),
            (0, 3),
            (1, 4),
            (0b0_1000_0000, 9),
            (1, 8),
            (16, 8),
        ]);
        let values = read_dec3(&dec3).unwrap();
        assert_eq!(values.layout, Some(Layout::Mask(layout::L7POINT1)));
        assert_eq!(values.profile, Some(Some(ATMOS)));
        assert_eq!(read_dac3(&[0x10]), None);
        assert_eq!(read_dec3(&[0x0e]), None);
    }

    #[test]
    fn reads_ac3_frames() {
        // The start of the first frame of `ffmpeg -c:a ac3 -ac 6`.
        let frame = unhex("0b77b50b1e40ebf8403eff99ff0841fc3f87f0dd5c3e86fb");
        let (eac3, values) = Ac3State::default().inspect_packet(&frame).unwrap();
        assert!(!eac3);
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::L5POINT1)));
        assert_eq!(values.bitrate, Some(448000));
        assert_eq!(values.profile, None);
        assert_eq!(frame_bitrates(&frame), [448000]);
        // The start of the first frame of `ffmpeg -c:a eac3 -ac 6`.
        let frame = unhex("0b77037f3f87c00020f820000200400004001fcc7e0107e1");
        let (eac3, values) = Ac3State::default().inspect_packet(&frame).unwrap();
        assert!(eac3);
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::L5POINT1)));
        assert_eq!(values.bitrate, Some(448000));
        assert_eq!(values.profile, Some(None));
        assert!(frame_bitrates(&frame).is_empty());
        assert_eq!(Ac3State::default().inspect_packet(&[0; 32]), None);
    }

    /// An E-AC-3 frame of 64 bytes with 6 blocks at 48 kHz.
    fn eac3_frame(
        frame_type: u64,
        acmod: u64,
        lfe: u64,
        chanmap: Option<u64>,
        addbsi: Option<u64>,
    ) -> Vec<u8> {
        let mut fields = vec![
            (0x0b77, 16),
            (frame_type, 2),
            (0, 3),
            (31, 11),
            (0, 2),
            (3, 2),
            (acmod, 3),
            (lfe, 1),
            (16, 5),
            (0, 5),
            (0, 1),
        ];
        if let Some(map) = chanmap {
            fields.extend([(1, 1), (map, 16)]);
        } else if frame_type == 1 {
            fields.push((0, 1));
        }
        fields.extend([(0, 1), (0, 1)]);
        match addbsi {
            Some(byte) => fields.extend([(1, 1), (0, 6), (byte, 8)]),
            None => fields.push((0, 1)),
        }
        let mut frame = pack(&fields);
        frame.resize(64, 0);
        frame
    }

    #[test]
    fn reads_dependent_frames_and_atmos() {
        let mut data = eac3_frame(0, 7, 1, None, Some(1));
        data.extend(eac3_frame(1, 2, 0, Some(1 << 9), None));
        let (eac3, values) = Ac3State::default().inspect_packet(&data).unwrap();
        assert!(eac3);
        assert_eq!(values.layout, Some(Layout::Mask(layout::L7POINT1)));
        assert_eq!(values.profile, Some(Some(ATMOS)));
        assert_eq!(values.bitrate, Some(32000));
        // Without the flag, and without the dependent frame.
        let data = eac3_frame(0, 7, 1, None, Some(0));
        let (_, values) = Ac3State::default().inspect_packet(&data).unwrap();
        assert_eq!(values.layout, Some(Layout::Mask(layout::L5POINT1)));
        assert_eq!(values.profile, Some(None));
        // The decoder skips a stream that starts with a dependent frame.
        let data = eac3_frame(1, 2, 0, Some(1 << 9), None);
        assert_eq!(Ac3State::default().inspect_packet(&data), None);
        for len in 0..128 {
            let mut data = eac3_frame(0, 7, 1, None, Some(1));
            data.extend(eac3_frame(1, 2, 0, Some(1 << 9), None));
            let _ = Ac3State::default().inspect_packet(&data[..len]);
            let _ = frame_bitrates(&data[..len]);
        }
    }
}
