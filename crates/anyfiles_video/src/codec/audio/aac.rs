//! The AAC parser: the AudioSpecificConfig (`libavcodec/mpeg4audio.c`), the
//! ADTS header (`adts_header.c`), and the first raw data block, which the
//! FFmpeg decoder (`aacdec_template.c`) reads to find implicit SBR and PS.
//!
//! FFmpeg decodes the first packet of an AAC stream while it probes the
//! streams. The decoder sets the profile, the output sample rate, and the
//! channel layout. This module emulates that: it walks the syntax elements
//! of the first raw data block, skipping the spectral data with the Huffman
//! codebooks, until it finds an SBR extension payload in a fill element.

use std::sync::OnceLock;

use super::aac_tables::{
    NUM_SWB_128, NUM_SWB_1024, PRED_SFB_MAX, SCALEFACTOR_BITS, SCALEFACTOR_CODES, SPECTRAL_BITS,
    SPECTRAL_CODES, SWB_OFFSET_128, SWB_OFFSET_1024,
};
use super::layout::{self, Layout};
use crate::input::BitReader;

/// The sample rates of the sampling frequency index.
pub(super) const SAMPLE_RATES: [u32; 16] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350, 0, 0,
    0,
];

/// The number of channels of each channel configuration
/// (`ff_mpeg4audio_channels`).
const CONFIG_CHANNELS: [u32; 15] = [0, 1, 2, 3, 4, 5, 6, 8, 0, 0, 0, 7, 8, 24, 8];

/// The number of elements of each channel configuration
/// (`ff_tags_per_config`).
const TAGS_PER_CONFIG: [usize; 16] = [0, 1, 1, 2, 3, 3, 4, 5, 0, 0, 0, 5, 5, 16, 5, 0];

/// Audio object types.
const AOT_AAC_MAIN: u32 = 1;
const AOT_AAC_LC: u32 = 2;
const AOT_AAC_SSR: u32 = 3;
const AOT_AAC_LTP: u32 = 4;
const AOT_SBR: u32 = 5;
const AOT_AAC_SCALABLE: u32 = 6;
const AOT_ER_AAC_LC: u32 = 17;
const AOT_ER_AAC_LTP: u32 = 19;
const AOT_ER_AAC_SCALABLE: u32 = 20;
const AOT_ER_BSAC: u32 = 22;
const AOT_ER_AAC_LD: u32 = 23;
const AOT_PS: u32 = 29;
const AOT_ESCAPE: u32 = 31;
const AOT_ER_AAC_ELD: u32 = 39;

/// Syntax element types (`enum RawDataBlockType`).
const TYPE_SCE: u8 = 0;
const TYPE_CPE: u8 = 1;
const TYPE_CCE: u8 = 2;
const TYPE_LFE: u8 = 3;
const TYPE_DSE: u8 = 4;
const TYPE_PCE: u8 = 5;
const TYPE_FIL: u8 = 6;
const TYPE_END: u8 = 7;

/// Channel positions (`enum ChannelPosition`).
const CHANNEL_OFF: u8 = 0;
const CHANNEL_FRONT: u8 = 1;
const CHANNEL_SIDE: u8 = 2;
const CHANNEL_BACK: u8 = 3;
const CHANNEL_LFE: u8 = 4;
const CHANNEL_CC: u8 = 5;

/// Extension payload types.
const EXT_SBR_DATA: u32 = 13;
const EXT_SBR_DATA_CRC: u32 = 14;
const EXT_DYNAMIC_RANGE: u32 = 11;

/// Window sequences.
const EIGHT_SHORT_SEQUENCE: u32 = 2;

/// Band types.
const ZERO_BT: u8 = 0;
const NOISE_BT: u8 = 13;
const INTENSITY_BT2: u8 = 14;
const INTENSITY_BT: u8 = 15;

/// One element of a layout map: the element type, the element ID, and the
/// channel position.
type LayoutEntry = (u8, u8, u8);

/// The status of the output configuration (`enum OCStatus`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Status {
    #[default]
    None,
    TrialPce,
    TrialFrame,
    GlobalHdr,
}

/// The decoder configuration (`MPEG4AudioConfig` and the output
/// configuration of the decoder).
#[derive(Clone, Debug, Default)]
struct Config {
    object_type: u32,
    sampling_index: u32,
    sample_rate: u32,
    chan_config: u32,
    /// 1: SBR, 0: no SBR, -1: unknown (implicit signalling possible).
    sbr: i8,
    /// 1: PS, 0: no PS, -1: unknown.
    ps: i8,
    ext_sample_rate: u32,
    frame_length_short: bool,
    /// The element map of the output configuration.
    layout_map: Vec<LayoutEntry>,
    /// The output layout.
    layout: Option<Layout>,
    status: Status,
}

/// The state of the AAC parser of a stream.
#[derive(Clone, Debug, Default)]
pub(super) struct AacState {
    /// The audio object type of the AudioSpecificConfig or of the first
    /// ADTS header, for the codec string.
    pub(super) codec_aot: Option<u32>,
    /// The decoder configuration after the AudioSpecificConfig.
    config: Option<Config>,
    /// The AudioSpecificConfig is not valid or not supported: FFmpeg cannot
    /// open the decoder.
    failed: bool,
    /// The first raw data block has been read.
    done: bool,
}

/// What the decoder reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AacInfo {
    /// The profile name.
    pub(super) profile: Option<&'static str>,
    /// The sample rate.
    pub(super) sample_rate: Option<u32>,
    /// The channel layout.
    pub(super) layout: Option<Layout>,
}

/// The FFmpeg name of the profile `object_type - 1`.
fn profile_name(profile: i64) -> Option<&'static str> {
    Some(match profile {
        0 => "Main",
        1 => "LC",
        2 => "SSR",
        3 => "LTP",
        4 => "HE-AAC",
        28 => "HE-AACv2",
        22 => "LD",
        38 => "ELD",
        _ => return None,
    })
}

fn object_type(gb: &mut BitReader) -> Option<u32> {
    let object_type = gb.u32(5)?;
    if object_type == AOT_ESCAPE {
        return Some(32 + gb.u32(6)?);
    }
    Some(object_type)
}

fn sample_rate(gb: &mut BitReader) -> Option<(u32, u32)> {
    let index = gb.u32(4)?;
    if index == 15 {
        return Some((index, gb.u32(24)?));
    }
    Some((index, SAMPLE_RATES[index as usize]))
}

/// Returns the audio object type of an AudioSpecificConfig.
pub(super) fn config_object_type(config: &[u8]) -> Option<u32> {
    object_type(&mut BitReader::new(config))
}

/// The object type of an AudioSpecificConfig as
/// `avpriv_mpeg4audio_get_config2` gives it: for explicit SBR or PS
/// signalling (AOT 5, or AOT 29 that is not the old MP3onMP4 draft), the
/// type of the underlying codec.
pub(super) fn underlying_object_type(config: &[u8]) -> Option<u32> {
    let mut c = Config::default();
    read_mpeg4audio_config(&mut BitReader::new(config), &mut c)?;
    Some(c.object_type)
}

/// `ff_mpeg4audio_get_config_gb` with `sync_extension` = 1.
fn read_mpeg4audio_config(gb: &mut BitReader, config: &mut Config) -> Option<()> {
    config.object_type = object_type(gb)?;
    (config.sampling_index, config.sample_rate) = sample_rate(gb)?;
    config.chan_config = gb.u32(4)?;
    let channels = *CONFIG_CHANNELS.get(config.chan_config as usize)?;
    config.sbr = -1;
    config.ps = -1;
    let mut ext_object_type = 0;
    config.ext_sample_rate = 0;
    let peek = |gb: &BitReader, n: u32| gb.clone().u32(n);
    let mp3on4 = || -> Option<bool> { Some(peek(gb, 3)? & 0x03 != 0 && peek(gb, 9)? & 0x3f == 0) };
    if config.object_type == AOT_SBR || (config.object_type == AOT_PS && !mp3on4()?) {
        if config.object_type == AOT_PS {
            config.ps = 1;
        }
        ext_object_type = AOT_SBR;
        config.sbr = 1;
        config.ext_sample_rate = sample_rate(gb)?.1;
        config.object_type = object_type(gb)?;
        if config.object_type == AOT_ER_BSAC {
            gb.skip(4)?;
        }
    }
    let specific = gb.clone();
    if ext_object_type != AOT_SBR {
        while gb.bits_left() > 15 {
            if peek(gb, 11)? == 0x2b7 {
                gb.skip(11)?;
                ext_object_type = object_type(gb)?;
                if ext_object_type == AOT_SBR {
                    config.sbr = i8::from(gb.flag()?);
                    if config.sbr == 1 {
                        config.ext_sample_rate = sample_rate(gb)?.1;
                        if config.ext_sample_rate == config.sample_rate {
                            config.sbr = -1;
                        }
                    }
                }
                if gb.bits_left() > 11 && gb.u32(11)? == 0x548 {
                    config.ps = i8::from(gb.flag()?);
                }
                break;
            }
            gb.skip(1)?;
        }
    }
    *gb = specific;
    if config.sbr == 0 {
        config.ps = 0;
    }
    if (config.ps == -1 && config.object_type != AOT_AAC_LC) || channels & !1 != 0 {
        config.ps = 0;
    }
    Some(())
}

/// `decode_channel_map`.
fn read_channel_map(
    gb: &mut BitReader,
    map: &mut Vec<LayoutEntry>,
    position: u8,
    count: u32,
) -> Option<()> {
    for _ in 0..count {
        let element = match position {
            CHANNEL_FRONT | CHANNEL_BACK | CHANNEL_SIDE => u8::from(gb.flag()?),
            CHANNEL_CC => {
                gb.skip(1)?;
                TYPE_CCE
            }
            _ => TYPE_LFE,
        };
        map.push((element, gb.u32(4)? as u8, position));
    }
    Some(())
}

/// `decode_pce`: returns the layout map of a program config element.
/// `align_reference` is the bit position that the byte alignment of the
/// comment field is relative to.
fn read_pce(gb: &mut BitReader, align_reference: usize) -> Option<Vec<LayoutEntry>> {
    gb.skip(2)?; // object_type
    gb.skip(4)?; // sampling_index
    let front = gb.u32(4)?;
    let side = gb.u32(4)?;
    let back = gb.u32(4)?;
    let lfe = gb.u32(2)?;
    let assoc_data = gb.u32(3)?;
    let cc = gb.u32(4)?;
    if gb.flag()? {
        gb.skip(4)?;
    }
    if gb.flag()? {
        gb.skip(4)?;
    }
    if gb.flag()? {
        gb.skip(3)?;
    }
    let mut map = Vec::new();
    read_channel_map(gb, &mut map, CHANNEL_FRONT, front)?;
    read_channel_map(gb, &mut map, CHANNEL_SIDE, side)?;
    read_channel_map(gb, &mut map, CHANNEL_BACK, back)?;
    read_channel_map(gb, &mut map, CHANNEL_LFE, lfe)?;
    gb.skip(4 * assoc_data as usize)?;
    read_channel_map(gb, &mut map, CHANNEL_CC, cc)?;
    let misalign = align_reference.wrapping_sub(gb.position()) & 7;
    gb.skip(misalign)?;
    let comment = gb.u32(8)? as usize * 8;
    gb.skip(comment)?;
    Some(map)
}

/// The elements of a default channel configuration
/// (`ff_aac_channel_layout_map`), with the 7.1 fix of FFmpeg for
/// configuration 7.
fn default_layout_map(chan_config: u32) -> Option<Vec<LayoutEntry>> {
    use {
        CHANNEL_BACK as B, CHANNEL_FRONT as F, CHANNEL_LFE as L, CHANNEL_SIDE as S, TYPE_CPE as C,
        TYPE_LFE as E, TYPE_SCE as M,
    };
    let map: &[LayoutEntry] = match chan_config {
        1 => &[(M, 0, F)],
        2 => &[(C, 0, F)],
        3 => &[(M, 0, F), (C, 0, F)],
        4 => &[(M, 0, F), (C, 0, F), (M, 1, B)],
        5 => &[(M, 0, F), (C, 0, F), (C, 1, B)],
        6 => &[(M, 0, F), (C, 0, F), (C, 1, B), (E, 0, L)],
        // FFmpeg maps the second front pair to the back (7.1, not
        // 7.1(wide)) unless the compliance is strict.
        7 => &[(M, 0, F), (C, 0, F), (C, 1, B), (C, 2, B), (E, 0, L)],
        11 => &[(M, 0, F), (C, 0, F), (C, 1, B), (M, 1, B), (E, 0, L)],
        12 => &[(M, 0, F), (C, 0, F), (C, 1, B), (C, 2, B), (E, 0, L)],
        13 => &[
            (M, 0, F),
            (C, 0, F),
            (C, 1, F),
            (C, 2, B),
            (C, 3, B),
            (M, 1, B),
            (E, 0, L),
            (E, 1, L),
            (M, 2, F),
            (C, 4, F),
            (C, 5, S),
            (M, 3, S),
            (C, 6, B),
            (M, 4, B),
            (M, 5, F),
            (C, 7, F),
        ],
        14 => &[(M, 0, F), (C, 0, F), (C, 1, B), (E, 0, L), (C, 2, F)],
        _ => return None,
    };
    debug_assert_eq!(map.len(), TAGS_PER_CONFIG[chan_config as usize]);
    Some(map.to_vec())
}

/// The channel of `ff_aac_channel_map[layer][position - 1][index]`: a mask
/// bit, `None` for `AV_CHAN_NONE`, or `Some(0)` for `AV_CHAN_UNUSED`.
fn channel_map(layer: usize, position: u8, index: usize) -> Option<u64> {
    use layout::*;
    const NONE: u64 = u64::MAX;
    const UNUSED: u64 = 0;
    const MAP: [[[u64; 6]; 4]; 3] = [
        [
            [FC, FLC, FRC, FL, FR, NONE],
            [UNUSED, NONE, NONE, NONE, NONE, NONE],
            [UNUSED, SL, SR, BL, BR, BC],
            [LFE, LFE2, NONE, NONE, NONE, NONE],
        ],
        [
            [TFC, NONE, NONE, TFL, TFR, NONE],
            [UNUSED, TSL, TSR, NONE, NONE, TC],
            [UNUSED, NONE, NONE, TBL, TBR, TBC],
            [NONE, NONE, NONE, NONE, NONE, NONE],
        ],
        [
            [BFC, NONE, NONE, BFL, BFR, NONE],
            [NONE; 6],
            [NONE; 6],
            [NONE; 6],
        ],
    ];
    let value = *MAP
        .get(layer)?
        .get(usize::from(position).checked_sub(1)?)?
        .get(index)?;
    (value != NONE).then_some(value)
}

/// `count_paired_channels`.
fn count_paired_channels(map: &[LayoutEntry], position: u8, current: usize) -> i32 {
    let mut channels = 0;
    let mut first_cpe = false;
    let mut sce_parity = false;
    for &(element, _, pos) in map.iter().skip(current) {
        if pos != position {
            break;
        }
        if element == TYPE_CPE {
            if sce_parity {
                if position == CHANNEL_FRONT && !first_cpe {
                    sce_parity = false;
                } else {
                    return -1;
                }
            }
            channels += 2;
            first_cpe = true;
        } else {
            channels += 1;
            sce_parity ^= position != CHANNEL_LFE;
        }
    }
    if sce_parity && position == CHANNEL_FRONT && first_cpe {
        return -1;
    }
    channels
}

/// `assign_channels`: adds the channels of the elements at `position` to
/// `mask`. Returns `None` for the error case of FFmpeg.
fn assign_channels(
    map: &[LayoutEntry],
    mask: &mut u64,
    layer: usize,
    position: u8,
    current: &mut usize,
) -> Option<()> {
    let mut i = *current;
    let mut channels = count_paired_channels(map, position, i);
    if !(0..=5).contains(&channels) {
        return Some(());
    }
    if position == CHANNEL_LFE {
        let mut j = 0;
        while channels > 0 {
            *mask |= channel_map(layer, position, j)?;
            i += 1;
            j += 1;
            channels -= 1;
        }
        *current = i;
        return Some(());
    }
    while channels & 1 == 1 {
        let channel = channel_map(layer, position, 0)?;
        if channel == 0 {
            break;
        }
        *mask |= channel;
        i += 1;
        channels -= 1;
    }
    let mut j = if position != CHANNEL_SIDE && channels <= 3 {
        3
    } else {
        1
    };
    while channels >= 2 {
        let left = channel_map(layer, position, j)?;
        let right = channel_map(layer, position, j + 1)?;
        *mask |= left | right;
        i += if map.get(i)?.0 == TYPE_CPE { 1 } else { 2 };
        j += 2;
        channels -= 2;
    }
    while channels & 1 == 1 {
        *mask |= channel_map(layer, position, 5)?;
        i += 1;
        channels -= 1;
    }
    if channels != 0 {
        return None;
    }
    *current = i;
    Some(())
}

/// `sniff_channel_order`: the channel mask of a layout map, or 0.
fn sniff_channel_order(map: &[LayoutEntry]) -> u64 {
    if map.len() > 64 {
        return 0;
    }
    let mut mask = 0;
    let mut i = 0;
    let mut layer = 0;
    while layer < 3 && i < map.len() {
        for position in [CHANNEL_FRONT, CHANNEL_SIDE, CHANNEL_BACK, CHANNEL_LFE] {
            if assign_channels(map, &mut mask, layer, position, &mut i).is_none() {
                return 0;
            }
        }
        layer += 1;
    }
    mask
}

/// `output_configure`: sets the output layout of `config` from `map`.
fn output_configure(config: &mut Config, map: Vec<LayoutEntry>, status: Status) -> Option<()> {
    let mut mask = sniff_channel_order(&map);
    let mut channels: u32 = 0;
    for &(element, _, position) in &map {
        if position == CHANNEL_OFF || element == TYPE_CCE {
            continue;
        }
        let pair = element == TYPE_CPE || (element == TYPE_SCE && config.ps == 1);
        // `che_configure` rejects more than 64 channels.
        if channels >= 64 - u32::from(pair) {
            return None;
        }
        channels += 1 + u32::from(pair);
    }
    if config.ps == 1 && channels == 2 {
        mask = if mask == layout::FC {
            layout::STEREO
        } else {
            0
        };
    }
    config.layout = Some(if mask != 0 {
        Layout::Mask(mask)
    } else {
        Layout::Unspecified(channels)
    });
    config.layout_map = map;
    config.status = status;
    Some(())
}

/// `decode_ga_specific_config`.
fn read_ga_specific_config(
    gb: &mut BitReader,
    config: &mut Config,
    align_reference: usize,
) -> Option<()> {
    config.frame_length_short = gb.flag()?;
    if config.frame_length_short && config.sbr == 1 {
        config.sbr = 0;
        config.ps = 0;
    }
    if gb.flag()? {
        gb.skip(14)?;
    }
    let extension_flag = gb.flag()?;
    if config.object_type == AOT_AAC_SCALABLE || config.object_type == AOT_ER_AAC_SCALABLE {
        gb.skip(3)?;
    }
    let map = if config.chan_config == 0 {
        gb.skip(4)?;
        read_pce(gb, align_reference)?
    } else {
        default_layout_map(config.chan_config)?
    };
    let channels: usize = map
        .iter()
        .filter(|(_, _, position)| *position != CHANNEL_OFF && *position != CHANNEL_CC)
        .map(|(element, _, _)| 1 + usize::from(*element == TYPE_CPE))
        .sum();
    if channels > 1 {
        config.ps = 0;
    } else if config.sbr == 1 && config.ps == -1 {
        config.ps = 1;
    }
    output_configure(config, map, Status::GlobalHdr)?;
    if extension_flag {
        match config.object_type {
            AOT_ER_BSAC => gb.skip(16)?,
            AOT_ER_AAC_LC | AOT_ER_AAC_LTP | AOT_ER_AAC_SCALABLE | AOT_ER_AAC_LD => {
                if gb.u32(3)? != 0 {
                    return None;
                }
            }
            _ => {}
        }
        gb.skip(1)?;
    }
    if matches!(
        config.object_type,
        AOT_ER_AAC_LC | AOT_ER_AAC_LTP | AOT_ER_AAC_SCALABLE | AOT_ER_AAC_LD
    ) && gb.u32(2)? != 0
    {
        return None;
    }
    Some(())
}

/// `decode_eld_specific_config`.
fn read_eld_specific_config(gb: &mut BitReader, config: &mut Config) -> Option<()> {
    config.ps = 0;
    config.sbr = 0;
    config.frame_length_short = gb.flag()?;
    if gb.u32(3)? != 0 || gb.flag()? {
        // Resilience flags and low-delay SBR are not supported.
        return None;
    }
    loop {
        if gb.u32(4)? == 0 {
            break;
        }
        let mut len = gb.u32(4)? as usize;
        if len == 15 {
            len += gb.u32(8)? as usize;
        }
        if len == 15 + 255 {
            len += gb.u32(16)? as usize;
        }
        gb.skip(len * 8)?;
    }
    output_configure(
        config,
        default_layout_map(config.chan_config)?,
        Status::GlobalHdr,
    )?;
    (gb.u32(2)? == 0).then_some(())
}

/// `decode_audio_specific_config`: the configuration of the decoder after
/// its initialization, or `None` when FFmpeg fails to open the decoder.
fn read_audio_specific_config(data: &[u8]) -> Option<Config> {
    let mut gb = BitReader::new(data);
    let mut config = Config::default();
    read_mpeg4audio_config(&mut gb, &mut config)?;
    if config.sampling_index > 12 {
        return None;
    }
    if config.object_type == AOT_ER_AAC_LD && !(3..=7).contains(&config.sampling_index) {
        return None;
    }
    match config.object_type {
        AOT_AAC_MAIN | AOT_AAC_LC | AOT_AAC_SSR | AOT_AAC_LTP | AOT_ER_AAC_LC | AOT_ER_AAC_LD => {
            read_ga_specific_config(&mut gb, &mut config, 0)?;
        }
        AOT_ER_AAC_ELD => read_eld_specific_config(&mut gb, &mut config)?,
        _ => return None,
    }
    Some(config)
}

/// What the demuxers of FFmpeg read from an AudioSpecificConfig when the
/// decoder cannot be opened: the channel count of the channel
/// configuration and the sample rate.
fn demuxer_values(data: &[u8]) -> Option<(u32, u32)> {
    let mut gb = BitReader::new(data);
    let mut config = Config::default();
    read_mpeg4audio_config(&mut gb, &mut config)?;
    let channels = *CONFIG_CHANNELS.get(config.chan_config as usize)?;
    let rate = if config.ext_sample_rate != 0 {
        config.ext_sample_rate
    } else {
        config.sample_rate
    };
    Some((channels, rate))
}

impl Config {
    /// The values that FFmpeg reports after a frame. `decoded` tells
    /// whether a frame with audio was decoded.
    fn info(&self, profile: i64, decoded: bool) -> AacInfo {
        let multiplier = u32::from(self.sbr == 1 && self.ext_sample_rate > self.sample_rate);
        let sample_rate = (self.status != Status::None && decoded)
            .then(|| self.sample_rate.checked_shl(multiplier))
            .flatten()
            .filter(|rate| *rate > 0);
        AacInfo {
            profile: profile_name(profile),
            sample_rate,
            layout: self.layout,
        }
    }
}

impl AacState {
    /// Reads the AudioSpecificConfig. Returns what FFmpeg reports when it
    /// decodes a frame that has the SBR data that the configuration
    /// signals, or the demuxer values when the decoder cannot be opened.
    pub(super) fn apply_config(&mut self, data: &[u8]) -> Option<AacInfo> {
        self.codec_aot = config_object_type(data);
        match read_audio_specific_config(data) {
            Some(config) => {
                let profile = if config.sbr == 1 {
                    4
                } else {
                    i64::from(config.object_type) - 1
                };
                let info = config.info(profile, true);
                self.config = Some(config);
                Some(info)
            }
            None => {
                self.failed = true;
                let (channels, rate) = demuxer_values(data)?;
                Some(AacInfo {
                    profile: None,
                    sample_rate: (rate > 0).then_some(rate),
                    layout: (channels > 0).then_some(Layout::Unspecified(channels)),
                })
            }
        }
    }

    /// Returns `true` while the parser needs a packet: the decoder has
    /// not read its first frame.
    pub(super) fn needs_packets(&self) -> bool {
        !self.done && !self.failed
    }

    /// Reads the first packet as the decoder does. Returns `None` while the
    /// packet gives nothing, or what FFmpeg reports after the frame.
    pub(super) fn inspect_packet(&mut self, data: &[u8]) -> Option<AacInfo> {
        if self.done || self.failed {
            return None;
        }
        let (mut config, payload) = match find_adts(data) {
            // The decoder reads an ADTS header at the start of any packet.
            Some(offset) if offset == 0 || self.config.is_none() => {
                let frame = data.get(offset..)?;
                let header = AdtsHeader::parse(frame)?;
                self.codec_aot.get_or_insert(header.object_type);
                let mut config = self.config.clone().unwrap_or_default();
                if header.chan_config != 0 {
                    config.chan_config = header.chan_config;
                    let status = config.status.max(Status::TrialFrame);
                    output_configure(&mut config, default_layout_map(header.chan_config)?, status)?;
                } else {
                    config.chan_config = 0;
                }
                config.sample_rate = header.sample_rate;
                config.sampling_index = header.sampling_index;
                config.object_type = header.object_type;
                config.frame_length_short = false;
                config.sbr = -1;
                config.ps = -1;
                let start = if header.crc_absent { 7 } else { 9 };
                let end = usize::from(header.frame_length).min(frame.len());
                (config, frame.get(start..end)?)
            }
            _ => (self.config.clone()?, data),
        };
        self.done = true;
        let mut profile = i64::from(config.object_type) - 1;
        let decoded = match config.object_type {
            AOT_AAC_MAIN | AOT_AAC_LC | AOT_AAC_SSR | AOT_AAC_LTP => {
                let mut walker = Walker {
                    config: &mut config,
                    profile: &mut profile,
                    audio_found: false,
                    end: None,
                };
                walker.raw_data_block(payload).is_some() && walker.audio_found
            }
            // The ER decoder has no SBR.
            _ => true,
        };
        Some(config.info(profile, decoded))
    }
}

/// An ADTS header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AdtsHeader {
    /// The audio object type: the profile plus 1.
    pub(super) object_type: u32,
    /// The sampling frequency index.
    pub(super) sampling_index: u32,
    /// The sample rate.
    pub(super) sample_rate: u32,
    /// The channel configuration.
    pub(super) chan_config: u32,
    /// The frame has no CRC.
    pub(super) crc_absent: bool,
    /// The length of the frame with the header.
    pub(super) frame_length: u16,
}

impl AdtsHeader {
    /// `ff_adts_header_parse`.
    pub(super) fn parse(data: &[u8]) -> Option<Self> {
        let mut gb = BitReader::new(data);
        if gb.u32(12)? != 0xfff {
            return None;
        }
        gb.skip(3)?;
        let crc_absent = gb.flag()?;
        let object_type = gb.u32(2)? + 1;
        let sampling_index = gb.u32(4)?;
        let sample_rate = SAMPLE_RATES[sampling_index as usize];
        if sample_rate == 0 {
            return None;
        }
        gb.skip(1)?;
        let chan_config = gb.u32(3)?;
        gb.skip(4)?;
        let frame_length = gb.u32(13)? as u16;
        if frame_length < 7 {
            return None;
        }
        Some(Self {
            object_type,
            sampling_index,
            sample_rate,
            chan_config,
            crc_absent,
            frame_length,
        })
    }
}

/// The offset of the first valid ADTS header in `data`.
fn find_adts(data: &[u8]) -> Option<usize> {
    (0..data.len().saturating_sub(6))
        .find(|&offset| data.get(offset..).and_then(AdtsHeader::parse).is_some())
}

/// A Huffman codebook, sorted by length and code for the search.
struct Codebook {
    /// `(length << 32 | code, symbol)`, sorted.
    entries: Vec<(u64, u16)>,
    max_length: u32,
}

impl Codebook {
    fn new(codes: impl Iterator<Item = (u32, u8)>) -> Self {
        let mut entries: Vec<(u64, u16)> = codes
            .enumerate()
            .map(|(symbol, (code, length))| {
                ((u64::from(length) << 32) | u64::from(code), symbol as u16)
            })
            .collect();
        entries.sort_unstable();
        let max_length = entries.last().map_or(0, |(key, _)| (key >> 32) as u32);
        Self {
            entries,
            max_length,
        }
    }

    /// Reads one codeword and returns its symbol.
    fn read(&self, gb: &mut BitReader) -> Option<u16> {
        let mut code = 0u64;
        for length in 1..=self.max_length {
            code = (code << 1) | u64::from(gb.bit()?);
            let key = (u64::from(length) << 32) | code;
            if let Ok(index) = self.entries.binary_search_by_key(&key, |(key, _)| *key) {
                return Some(self.entries[index].1);
            }
        }
        None
    }
}

/// The scalefactor codebook and the 11 spectral codebooks.
fn codebooks() -> &'static [Codebook; 12] {
    static CODEBOOKS: OnceLock<[Codebook; 12]> = OnceLock::new();
    CODEBOOKS.get_or_init(|| {
        std::array::from_fn(|index| match index {
            0 => Codebook::new(
                SCALEFACTOR_CODES
                    .iter()
                    .copied()
                    .zip(SCALEFACTOR_BITS.iter().copied()),
            ),
            n => Codebook::new(
                SPECTRAL_CODES[n - 1]
                    .iter()
                    .map(|code| u32::from(*code))
                    .zip(SPECTRAL_BITS[n - 1].iter().copied()),
            ),
        })
    })
}

/// The individual channel stream info of a channel.
#[derive(Clone, Debug, Default)]
struct Ics {
    window_sequence: u32,
    max_sfb: usize,
    num_window_groups: usize,
    group_len: [usize; 8],
    num_windows: usize,
    swb_offset: &'static [u16],
    num_swb: usize,
    predictor_present: bool,
}

/// The walker of the syntax elements of a raw data block.
struct Walker<'a> {
    config: &'a mut Config,
    profile: &'a mut i64,
    audio_found: bool,
    /// The bit position of the end element.
    end: Option<usize>,
}

impl Walker<'_> {
    /// Walks the elements of a raw data block until the end element or an
    /// SBR extension. Returns `None` when the decoder would fail.
    fn raw_data_block(&mut self, data: &[u8]) -> Option<()> {
        let mut gb = BitReader::new(data);
        let payload_alignment = gb.position();
        let mut previous_channel_element = false;
        let mut presence = [[0u8; 16]; 4];
        let mut tags_mapped = 0usize;
        let mut pce_found = false;
        loop {
            let element = gb.u32(3)? as u8;
            if element == TYPE_END {
                self.end = Some(gb.position() - 3);
                return Some(());
            }
            let id = gb.u32(4)? as usize;
            let channels = self.config.layout.map_or(0, Layout::channels);
            if channels == 0 && element != TYPE_PCE {
                return None;
            }
            if element < TYPE_DSE {
                let count = presence.get_mut(usize::from(element))?.get_mut(id)?;
                if *count > 1 {
                    return None;
                }
                *count += 1;
                self.get_che(element, tags_mapped)?;
                tags_mapped += 1;
            }
            match element {
                TYPE_SCE | TYPE_LFE => {
                    self.ics(&mut gb, None)?;
                    self.audio_found = true;
                }
                TYPE_CPE => {
                    self.cpe(&mut gb)?;
                    self.audio_found = true;
                }
                TYPE_CCE => self.cce(&mut gb)?,
                TYPE_DSE => {
                    let byte_align = gb.flag()?;
                    let mut count = gb.u32(8)? as usize;
                    if count == 255 {
                        count += gb.u32(8)? as usize;
                    }
                    if byte_align {
                        gb.byte_align();
                    }
                    gb.skip(8 * count)?;
                }
                TYPE_PCE => {
                    if pce_found {
                        // FFmpeg fails unless the configuration was locked,
                        // which it never is in the first frame.
                        return None;
                    }
                    let map = read_pce(&mut gb, payload_alignment)?;
                    let mut config = self.config.clone();
                    if output_configure(&mut config, map, Status::TrialPce).is_some() {
                        config.chan_config = 0;
                        *self.config = config;
                    }
                    pce_found = true;
                }
                TYPE_FIL => {
                    let mut count = id;
                    if count == 15 {
                        // `elem_id += get_bits(gb, 8) - 1`.
                        count = 14 + gb.u32(8)? as usize;
                    }
                    if gb.bits_left() < 8 * count {
                        return None;
                    }
                    while count > 0 {
                        let consumed =
                            self.extension_payload(&mut gb, count, previous_channel_element)?;
                        if consumed == usize::MAX {
                            // An SBR extension: the decoder has what it
                            // reports.
                            return Some(());
                        }
                        // A dynamic range payload can report more bytes than
                        // are left; the loop of FFmpeg then ends.
                        count = count.saturating_sub(consumed);
                    }
                }
                _ => return None,
            }
            if element < TYPE_DSE {
                previous_channel_element = true;
            }
            if gb.bits_left() < 3 {
                return None;
            }
        }
    }

    /// The reconfigurations of `get_che` for a mono configuration with a
    /// CPE and a stereo configuration with an SCE.
    fn get_che(&mut self, element: u8, tags_mapped: usize) -> Option<()> {
        if tags_mapped != 0 {
            return Some(());
        }
        if element == TYPE_CPE && self.config.chan_config == 1 {
            let mut config = self.config.clone();
            output_configure(&mut config, default_layout_map(2)?, Status::TrialFrame)?;
            config.chan_config = 2;
            config.ps = 0;
            *self.config = config;
        } else if element == TYPE_SCE && self.config.chan_config == 2 {
            let map = vec![(TYPE_SCE, 0, CHANNEL_FRONT), (TYPE_SCE, 1, CHANNEL_FRONT)];
            let mut config = self.config.clone();
            output_configure(&mut config, map, Status::TrialFrame)?;
            if config.sbr != 0 {
                config.ps = -1;
            }
            *self.config = config;
        }
        Some(())
    }

    /// `decode_extension_payload`. Returns the number of bytes consumed, or
    /// `usize::MAX` when the payload is SBR data that the decoder accepts.
    fn extension_payload(
        &mut self,
        gb: &mut BitReader,
        count: usize,
        channel_element: bool,
    ) -> Option<usize> {
        let kind = gb.u32(4)?;
        match kind {
            EXT_SBR_DATA | EXT_SBR_DATA_CRC => {
                let accepted =
                    channel_element && !self.config.frame_length_short && self.config.sbr != 0;
                if !accepted {
                    gb.skip((8 * count).checked_sub(4)?)?;
                    return Some(count);
                }
                let channels = self.config.layout.map_or(0, Layout::channels);
                // The configuration is never locked in the first frame, so
                // implicit SBR is accepted, and implicit PS is assumed for
                // a mono stream.
                if self.config.ps == -1 && channels == 1 {
                    self.config.sbr = 1;
                    self.config.ps = 1;
                    *self.profile = 28;
                    let map = std::mem::take(&mut self.config.layout_map);
                    let status = self.config.status;
                    output_configure(self.config, map, status)?;
                } else {
                    self.config.sbr = 1;
                    *self.profile = 4;
                }
                if self.config.ext_sample_rate == 0 {
                    self.config.ext_sample_rate = self.config.sample_rate.saturating_mul(2);
                }
                gb.skip((8 * count).checked_sub(4)?)?;
                Some(usize::MAX)
            }
            EXT_DYNAMIC_RANGE => dynamic_range(gb),
            _ => {
                gb.skip((8 * count).checked_sub(4)?)?;
                Some(count)
            }
        }
    }

    /// `decode_cpe`.
    fn cpe(&mut self, gb: &mut BitReader) -> Option<()> {
        let common_window = gb.flag()?;
        if common_window {
            let ics = self.ics_info(gb)?;
            if ics.predictor_present && self.config.object_type != AOT_AAC_MAIN && gb.flag()? {
                read_ltp(gb, ics.max_sfb)?;
            }
            let ms_present = gb.u32(2)?;
            if ms_present == 3 {
                return None;
            }
            if ms_present == 1 {
                gb.skip(ics.num_window_groups * ics.max_sfb)?;
            }
            self.ics(gb, Some(&ics))?;
            self.ics(gb, Some(&ics))?;
        } else {
            self.ics(gb, None)?;
            self.ics(gb, None)?;
        }
        Some(())
    }

    /// `decode_cce`.
    fn cce(&mut self, gb: &mut BitReader) -> Option<()> {
        let mut coupling_point = 2 * u32::from(gb.flag()?);
        let num_coupled = gb.u32(3)?;
        let mut num_gain = 0;
        for _ in 0..=num_coupled {
            num_gain += 1;
            let cpe = gb.flag()?;
            gb.skip(4)?;
            if cpe && gb.u32(2)? == 3 {
                num_gain += 1;
            }
        }
        coupling_point += u32::from(gb.flag()? || (coupling_point >> 1) != 0);
        gb.skip(3)?; // sign and scale
        let (ics, band_types) = self.ics(gb, None)?;
        let scalefactors = &codebooks()[0];
        for c in 0..num_gain {
            let mut cge = true;
            if c != 0 {
                cge = coupling_point == 3 || gb.flag()?;
                if cge {
                    scalefactors.read(gb)?;
                }
            }
            if coupling_point != 3 {
                for band_type in band_types.iter().take(ics.num_window_groups * ics.max_sfb) {
                    if *band_type != ZERO_BT && !cge {
                        scalefactors.read(gb)?;
                    }
                }
            }
        }
        Some(())
    }

    /// `decode_ics_info`.
    fn ics_info(&self, gb: &mut BitReader) -> Option<Ics> {
        let index = self.config.sampling_index as usize;
        gb.skip(1)?; // reserved bit
        let mut ics = Ics {
            window_sequence: gb.u32(2)?,
            num_window_groups: 1,
            group_len: [1, 0, 0, 0, 0, 0, 0, 0],
            ..Ics::default()
        };
        gb.skip(1)?; // use_kb_window
        if ics.window_sequence == EIGHT_SHORT_SEQUENCE {
            ics.max_sfb = gb.u32(4)? as usize;
            for _ in 0..7 {
                if gb.flag()? {
                    ics.group_len[ics.num_window_groups - 1] += 1;
                } else {
                    ics.num_window_groups += 1;
                    ics.group_len[ics.num_window_groups - 1] = 1;
                }
            }
            ics.num_windows = 8;
            ics.swb_offset = SWB_OFFSET_128.get(index)?;
            ics.num_swb = usize::from(*NUM_SWB_128.get(index)?);
        } else {
            ics.max_sfb = gb.u32(6)? as usize;
            ics.num_windows = 1;
            ics.swb_offset = SWB_OFFSET_1024.get(index)?;
            ics.num_swb = usize::from(*NUM_SWB_1024.get(index)?);
            ics.predictor_present = gb.flag()?;
            if ics.predictor_present {
                match self.config.object_type {
                    AOT_AAC_MAIN => {
                        if gb.flag()? {
                            let group = gb.u32(5)?;
                            if group == 0 || group > 30 {
                                return None;
                            }
                        }
                        let max = usize::from(*PRED_SFB_MAX.get(index)?);
                        gb.skip(ics.max_sfb.min(max))?;
                    }
                    AOT_AAC_LC => return None,
                    _ => {
                        if gb.flag()? {
                            read_ltp(gb, ics.max_sfb)?;
                        }
                    }
                }
            }
        }
        if ics.max_sfb > ics.num_swb {
            return None;
        }
        Some(ics)
    }

    /// `decode_ics`. `common` is the shared info of a CPE with a common
    /// window. Returns the info and the band types.
    fn ics(&mut self, gb: &mut BitReader, common: Option<&Ics>) -> Option<(Ics, Vec<u8>)> {
        let global_gain = gb.u32(8)?;
        let ics = match common {
            Some(ics) => ics.clone(),
            None => self.ics_info(gb)?,
        };
        let band_types = band_types(gb, &ics)?;
        scalefactors(gb, &band_types, global_gain)?;
        if gb.flag()? {
            // Pulse data.
            if ics.window_sequence == EIGHT_SHORT_SEQUENCE {
                return None;
            }
            let num_pulse = gb.u32(2)? + 1;
            let pulse_swb = gb.u32(6)? as usize;
            if pulse_swb >= ics.num_swb {
                return None;
            }
            let end = u32::from(*ics.swb_offset.get(ics.num_swb)?);
            let mut position = u32::from(*ics.swb_offset.get(pulse_swb)?) + gb.u32(5)?;
            if position >= end {
                return None;
            }
            gb.skip(4)?;
            for _ in 1..num_pulse {
                position += gb.u32(5)?;
                if position >= end {
                    return None;
                }
                gb.skip(4)?;
            }
        }
        if gb.flag()? {
            self.tns(gb, &ics)?;
        }
        if gb.flag()? {
            gain_control(gb, ics.window_sequence)?;
        }
        spectral_data(gb, &ics, &band_types)?;
        Some((ics, band_types))
    }

    /// `decode_tns`.
    fn tns(&self, gb: &mut BitReader, ics: &Ics) -> Option<()> {
        let is8 = u32::from(ics.window_sequence == EIGHT_SHORT_SEQUENCE);
        let max_order = if is8 == 1 {
            7
        } else if self.config.object_type == AOT_AAC_MAIN {
            20
        } else {
            12
        };
        for _ in 0..ics.num_windows {
            let filters = gb.u32(2 - is8)?;
            if filters == 0 {
                continue;
            }
            let coef_res = gb.u32(1)?;
            for _ in 0..filters {
                gb.skip(6 - 2 * is8 as usize)?;
                let order = gb.u32(5 - 2 * is8)?;
                if order > max_order {
                    return None;
                }
                if order > 0 {
                    gb.skip(1)?;
                    let coef_compress = gb.u32(1)?;
                    let coef_len = coef_res + 3 - coef_compress;
                    gb.skip((order * coef_len) as usize)?;
                }
            }
        }
        Some(())
    }
}

/// `decode_ltp`.
fn read_ltp(gb: &mut BitReader, max_sfb: usize) -> Option<()> {
    gb.skip(11 + 3)?;
    gb.skip(max_sfb.min(40))
}

/// `decode_band_types`.
fn band_types(gb: &mut BitReader, ics: &Ics) -> Option<Vec<u8>> {
    let bits = if ics.window_sequence == EIGHT_SHORT_SEQUENCE {
        3
    } else {
        5
    };
    let escape = (1 << bits) - 1;
    let mut types = Vec::with_capacity(ics.num_window_groups * ics.max_sfb);
    for _ in 0..ics.num_window_groups {
        let mut k = 0;
        while k < ics.max_sfb {
            let band_type = gb.u32(4)? as u8;
            if band_type == 12 {
                return None;
            }
            let mut end = k;
            loop {
                let increment = gb.u32(bits)? as usize;
                end += increment;
                if end > ics.max_sfb {
                    return None;
                }
                if increment != escape {
                    break;
                }
            }
            while k < end {
                types.push(band_type);
                k += 1;
            }
        }
    }
    Some(types)
}

/// `decode_scalefactors`.
fn scalefactors(gb: &mut BitReader, band_types: &[u8], global_gain: u32) -> Option<()> {
    let codebook = &codebooks()[0];
    let mut offset = i64::from(global_gain);
    let mut noise_flag = true;
    for band_type in band_types {
        match *band_type {
            ZERO_BT => {}
            INTENSITY_BT | INTENSITY_BT2 => {
                codebook.read(gb)?;
            }
            NOISE_BT => {
                if noise_flag {
                    noise_flag = false;
                    gb.skip(9)?;
                } else {
                    codebook.read(gb)?;
                }
            }
            _ => {
                offset += i64::from(codebook.read(gb)?) - 60;
                if !(0..=255).contains(&offset) {
                    return None;
                }
            }
        }
    }
    Some(())
}

/// `decode_gain_control`.
fn gain_control(gb: &mut BitReader, window_sequence: u32) -> Option<()> {
    const MODES: [[u32; 3]; 4] = [[1, 0, 5], [2, 1, 2], [8, 0, 2], [2, 1, 5]];
    let mode = MODES.get(window_sequence as usize)?;
    let max_band = gb.u32(2)?;
    for _ in 0..max_band {
        for wd in 0..mode[0] {
            let adjust = gb.u32(3)?;
            for _ in 0..adjust {
                let bits = if wd == 0 && mode[1] != 0 { 4 } else { mode[2] };
                gb.skip(4 + bits as usize)?;
            }
        }
    }
    Some(())
}

/// Skips the spectral data of a channel (`decode_spectrum_and_dequant`).
fn spectral_data(gb: &mut BitReader, ics: &Ics, band_types: &[u8]) -> Option<()> {
    let books = codebooks();
    let mut index = 0;
    for group in 0..ics.num_window_groups {
        let group_len = ics.group_len[group];
        for sfb in 0..ics.max_sfb {
            let band_type = *band_types.get(index)?;
            index += 1;
            if band_type == ZERO_BT || band_type >= NOISE_BT {
                continue;
            }
            let width = usize::from(*ics.swb_offset.get(sfb + 1)?)
                .checked_sub(usize::from(*ics.swb_offset.get(sfb)?))?;
            let book = books.get(usize::from(band_type))?;
            let dimension = if band_type <= 4 { 4 } else { 2 };
            for _ in 0..group_len {
                for _ in 0..width / dimension {
                    let symbol = u32::from(book.read(gb)?);
                    skip_signs_and_escapes(gb, band_type, symbol)?;
                }
            }
        }
    }
    Some(())
}

/// Skips the sign bits and the escape sequences after a codeword.
fn skip_signs_and_escapes(gb: &mut BitReader, band_type: u8, symbol: u32) -> Option<()> {
    let values: ([u32; 4], usize) = match band_type {
        // Signed codebooks have no sign bits.
        1 | 2 | 5 | 6 => return Some(()),
        3 | 4 => ([symbol / 27, symbol / 9 % 3, symbol / 3 % 3, symbol % 3], 4),
        7 | 8 => ([symbol / 8, symbol % 8, 0, 0], 2),
        9 | 10 => ([symbol / 13, symbol % 13, 0, 0], 2),
        _ => ([symbol / 17, symbol % 17, 0, 0], 2),
    };
    let values = &values.0[..values.1];
    let nonzero = values.iter().filter(|value| **value != 0).count();
    gb.skip(nonzero)?;
    if band_type == 11 {
        for value in values {
            if *value == 16 {
                let mut ones = 0;
                while gb.bit()? {
                    ones += 1;
                    if ones > 8 {
                        return None;
                    }
                }
                gb.skip(ones + 4)?;
            }
        }
    }
    Some(())
}

/// `decode_dynamic_range`: returns the number of bytes consumed.
fn dynamic_range(gb: &mut BitReader) -> Option<usize> {
    let mut n = 1;
    let mut bands = 1;
    if gb.flag()? {
        gb.skip(8)?;
        n += 1;
    }
    if gb.flag()? {
        let mut excluded = 0;
        loop {
            gb.skip(7)?;
            excluded += 7;
            if !(excluded < 64 - 7 && gb.flag()?) {
                break;
            }
        }
        n += excluded / 7;
    }
    if gb.flag()? {
        let increment = gb.u32(4)? as usize;
        gb.skip(4)?;
        n += 1;
        bands += increment;
        gb.skip(8 * bands)?;
        n += bands;
    }
    if gb.flag()? {
        gb.skip(8)?;
        n += 1;
    }
    gb.skip(8 * bands)?;
    n += bands;
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::super::{pack, unhex};
    use super::*;

    /// The first packet of `ffmpeg -f lavfi -i sine=r=48000 -c:a aac -ac 1`
    /// in MP4: a DSE with the encoder name, an SCE, and the end element.
    const LC_MONO_FRAME: &str = concat!(
        "dc004c61766336312e332e313030000268aa59ea104d130b56eb75fb7dfadf4f37adf157224a4876c8d4890209ba61f4",
        "ef89dc5d93d957481d5dc12c93337080e7af1aa5c870d719ef45ebdc4eb5da7a3703b779ef62f49e5571b35667b8cebd",
        "9ce8565b94ed6b1b8ab8d9b41b3636c561ad626e565b94ed6ab33d4b3d4b25598e8da69da69da69dad46c752c93eb67d",
        "54a5f9ac354d74d9d367456a2b53674d8d363331999d367456a2b51674d8ccc6663331a2b515a8ad452aa9a49a4a24a2",
        "4a249aa9aa9aa9aa9a4a24a1e8928aa6a9b8",
    );

    /// The first frame of `ffmpeg -f lavfi -i anoisesrc=r=24000 -ac 1
    /// -c:a aac -f adts`, with a fill element with an SBR extension
    /// payload inserted before the end element (implicit SBR). ffprobe
    /// prints profile HE-AACv2, 48000 Hz, stereo for it in ADTS, MPEG-TS,
    /// and MP4.
    const HE_MONO_ADTS: &str = concat!(
        "fff158403dbffcdc004c61766336312e332e313030000290af586be5d0c074341d0d07476177e7291ebf7f7d4d56f55e",
        "7c6b2d4359654d6402b2eb4bafff11e1f223812db9fed06520a3109272716861aa916e5b329a28708344beafc3e61d03",
        "1151b9d7141cf0b6c659b66caa99d9599c950cf460280b95c025960b9604b960a07d36d9b1cf65066cf0d39182cbae58",
        "141009e71b192ed668180a4939f7f785913daf3829c50628dfa31dd9db3e499731649a632dcd961d7ec63e2efb9fa66b",
        "4f888c50e941b60d2c8d2c8b007b2afeacf8dd851ddb836debf8f787987309ecf2c1a0ac0153ab562ce68189ed7a49c6",
        "8a1ee1de2c061a100c99aca2738e689fda1fc029d933ce3efdb466be66c363558894bd6795e2b5c3dd9a7c98f926ce3c",
        "e56444bbb7065b533615bb7abc7c1b4a37f81100edb38bb542bf9860b0f30709363c0374108f0f37764b06efa16913d4",
        "bfe3e87b5d7bf31797f4f059aeb5d33fff87ec69b8b92ccfd75a63ec790e778acc71dc0fc590f15fc1d23e72a84b7d6c",
        "9f2bf6593f666a48f4ce1c4fce5cdc8780ba713e99d588764f4e90f1f72623b9984fbcf4021e39f8aa43e1478189ecba",
        "e93eedd50959df11c2e6091b644e1f6725d52b11c0f9209fc38f7792c8f9c487a4fc10439976821dde313f1779c4970f",
        "f0611f0bf0327e71ee18b40038",
    );

    /// The first ADTS frame of `ffmpeg -f lavfi -i sine=r=48000 -c:a aac
    /// -ac 2 -f mpegts`.
    const LC_STEREO_ADTS: &str = concat!(
        "fff14c8024bffcdc004c61766336312e332e3130300042551ffffffff00262d74c8410b52f6ef3e7db8e38719d65a48a",
        "b24548e4e748104dd30ff0acd06e2ec9d8df4998bfe12c93337f86d6ffd7069743d35c9398bf3be1de9bd65c4ef59ce5",
        "5f53f95eb3e0b79ceb5dc5719d7b39d0b23a16271d8dc55c6cda0d9b1b62b0d6b1372b2dca76b5599ea59ea5927d6cd5",
        "f9abf48d3358e7d6cfad9f5b3eaa52fcd61aa6ba6ce9b3a2b515a9b3a6c69b1998ccce9b3a2b515a8b3a6c6663331998",
        "d15a8ad456a2944944be494494494f14f144944944be4be494494f14f144944be4be4be494f14f14f14f144be4be17c9",
        "7de29e14514514514514514514514514c0fc3e1d4bdbbcf9f6e38e1c67596922ac91523939d204000000000000000000",
        "000000001c",
    );

    fn name(info: &AacInfo) -> Option<String> {
        info.layout.and_then(Layout::name)
    }

    #[test]
    fn reads_audio_specific_configs() {
        // (ASC, profile, sample rate, layout, codec AOT), as ffprobe
        // prints them for files that ffmpeg made, some with the ASC
        // replaced: LC with the "no SBR" sync extension that ffmpeg writes,
        // explicit SBR (AOT 5), explicit PS (AOT 29), and backward
        // compatible SBR and PS signalling.
        let cases = [
            ("118856e500", "LC", 48000, "mono", 2),
            ("119056e500", "LC", 48000, "stereo", 2),
            ("11b056e500", "LC", 48000, "5.1", 2),
            ("11b856e500", "LC", 48000, "7.1", 2),
            ("099056e500", "Main", 48000, "stereo", 1),
            ("219056e500", "LTP", 48000, "stereo", 4),
            ("1310", "LC", 24000, "stereo", 2),
            ("2b118800", "HE-AAC", 48000, "stereo", 5),
            ("2b098800", "HE-AAC", 48000, "stereo", 5),
            ("eb098800", "HE-AAC", 48000, "stereo", 29),
            ("131056e598", "HE-AAC", 48000, "stereo", 2),
            ("130856e59d4880", "HE-AAC", 48000, "stereo", 2),
        ];
        for (asc, profile, rate, layout, aot) in cases {
            let mut state = AacState::default();
            let info = state.apply_config(&unhex(asc)).unwrap();
            assert_eq!(info.profile, Some(profile), "{asc}");
            assert_eq!(info.sample_rate, Some(rate), "{asc}");
            assert_eq!(name(&info).as_deref(), Some(layout), "{asc}");
            assert_eq!(state.codec_aot, Some(aot), "{asc}");
        }
    }

    #[test]
    fn reads_program_config_elements() {
        // LC, 48 kHz, channel configuration 0, and a PCE with a front SCE
        // and CPE, a back CPE, and an LFE.
        let asc = pack(&[
            (2, 5),
            (3, 4),
            (0, 4),
            (0, 3),
            (0, 4),
            (1, 2),
            (3, 4),
            (2, 4),
            (0, 4),
            (1, 4),
            (1, 2),
            (0, 3),
            (0, 4),
            (0, 3),
            (0, 5),
            (0x10, 5),
            (0x11, 5),
            (0, 4),
            (0, 8),
        ]);
        let info = AacState::default().apply_config(&asc).unwrap();
        assert_eq!(name(&info).as_deref(), Some("5.1"));
        assert_eq!(info.profile, Some("LC"));
    }

    #[test]
    fn rejects_unsupported_configs() {
        // USAC (AOT 42): FFmpeg 7.0 cannot open the decoder and keeps the
        // demuxer values.
        let asc = pack(&[(31, 5), (10, 6), (3, 4), (2, 4)]);
        let mut state = AacState::default();
        let info = state.apply_config(&asc).unwrap();
        assert_eq!(info.profile, None);
        assert_eq!(info.layout, Some(Layout::Unspecified(2)));
        assert!(!state.needs_packets());
        assert_eq!(state.codec_aot, Some(42));
        assert_eq!(AacState::default().apply_config(&[]), None);
        assert_eq!(AacState::default().apply_config(&[0x12]), None);
    }

    #[test]
    fn reads_first_raw_data_blocks() {
        let mut state = AacState::default();
        state.apply_config(&unhex("118856e500"));
        let info = state.inspect_packet(&unhex(LC_MONO_FRAME)).unwrap();
        assert_eq!(info.profile, Some("LC"));
        assert_eq!(info.sample_rate, Some(48000));
        assert_eq!(name(&info).as_deref(), Some("mono"));
        assert!(!state.needs_packets());

        // Implicit SBR in MP4: the raw data block of the ADTS frame.
        let frame = unhex(HE_MONO_ADTS);
        let mut state = AacState::default();
        let config = state.apply_config(&unhex("1308")).unwrap();
        assert_eq!(
            (config.profile, config.sample_rate),
            (Some("LC"), Some(24000))
        );
        let info = state.inspect_packet(&frame[7..]).unwrap();
        assert_eq!(info.profile, Some("HE-AACv2"));
        assert_eq!(info.sample_rate, Some(48000));
        assert_eq!(name(&info).as_deref(), Some("stereo"));
        assert_eq!(state.codec_aot, Some(2));
    }

    #[test]
    fn reads_adts_frames() {
        let mut state = AacState::default();
        let info = state.inspect_packet(&unhex(HE_MONO_ADTS)).unwrap();
        assert_eq!(info.profile, Some("HE-AACv2"));
        assert_eq!(info.sample_rate, Some(48000));
        assert_eq!(name(&info).as_deref(), Some("stereo"));
        assert_eq!(state.codec_aot, Some(2));

        let mut state = AacState::default();
        // A few bytes before the frame, as in a PES payload that does not
        // start with the frame.
        let mut data = vec![0, 0];
        data.extend(unhex(LC_STEREO_ADTS));
        let info = state.inspect_packet(&data).unwrap();
        assert_eq!(info.profile, Some("LC"));
        assert_eq!(info.sample_rate, Some(48000));
        assert_eq!(name(&info).as_deref(), Some("stereo"));
        assert_eq!(state.inspect_packet(&data), None);

        let header = AdtsHeader::parse(&unhex(LC_STEREO_ADTS)).unwrap();
        assert_eq!(header.object_type, 2);
        assert_eq!(header.chan_config, 2);
        assert_eq!(
            AdtsHeader::parse(&[0xff, 0xf1, 0x7c, 0x80, 0, 0x1f, 0xfc]),
            None
        );
    }

    #[test]
    fn survives_truncated_and_random_data() {
        let frame = unhex(HE_MONO_ADTS);
        for len in 0..frame.len() {
            let mut state = AacState::default();
            let _ = state.inspect_packet(&frame[..len]);
            let mut state = AacState::default();
            state.apply_config(&unhex("1308"));
            let _ = state.inspect_packet(&frame[7..len.max(7)]);
        }
        let mut seed = 0x1234_5678u32;
        for _ in 0..200 {
            let data: Vec<u8> = (0..256)
                .map(|_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (seed >> 16) as u8
                })
                .collect();
            let mut state = AacState::default();
            let _ = state.apply_config(&data);
            let _ = state.inspect_packet(&data);
        }
    }
}
