//! The DTS parser: the MP4 `ddts` box, and the first frame as the FFmpeg
//! decoder reads it (`libavcodec/dcadec.c`): the core substream
//! (`dca_core.c`) with its XCH, XXCH, and X96 extensions, the extension
//! substream (`dca_exss.c`), and the XLL (`dca_xll.c`) and LBR
//! (`dca_lbr.c`) components. The decoder sets the profile: 'DTS',
//! 'DTS-ES', 'DTS 96/24', 'DTS-HD HRA', 'DTS-HD MA', 'DTS-HD MA + DTS:X',
//! 'DTS-HD MA + DTS:X IMAX', or 'DTS Express'.

use super::Values;
use super::layout::{self, Layout};
use crate::input::BitReader;

const SYNC_CORE_BE: u32 = 0x7ffe_8001;
const SYNC_CORE_LE: u32 = 0xfe7f_0180;
const SYNC_SUBSTREAM: u32 = 0x6458_2025;
const SYNC_XCH: u32 = 0x5a5a_5a5a;
const SYNC_XXCH: u32 = 0x4700_4a03;
const SYNC_X96: u32 = 0x1d95_f262;
const SYNC_XBR: u32 = 0x655e_315e;
const SYNC_LBR: u32 = 0x0a80_1921;
const SYNC_XLL: u32 = 0x41a2_9547;
const SYNC_XLL_X: u32 = 0x0200_0850;
const SYNC_XLL_X_IMAX: u32 = 0xf140_00d0;

/// Extension masks (`enum DCAExtensionMask`).
const CSS_XXCH: u32 = 0x002;
const CSS_X96: u32 = 0x004;
const CSS_XCH: u32 = 0x008;
const EXSS_CORE: u32 = 0x010;
const EXSS_XBR: u32 = 0x020;
const EXSS_XXCH: u32 = 0x040;
const EXSS_X96: u32 = 0x080;
const EXSS_LBR: u32 = 0x100;
const EXSS_XLL: u32 = 0x200;
const EXSS_RSV1: u32 = 0x400;
const EXSS_RSV2: u32 = 0x800;
const EXSS_MASK: u32 = 0xff0;

/// DTS speaker masks.
const SPEAKER_C: u32 = 0x1;
const SPEAKER_L: u32 = 0x2;
const SPEAKER_R: u32 = 0x4;
const SPEAKER_LS: u32 = 0x8;
const SPEAKER_RS: u32 = 0x10;
const SPEAKER_LFE1: u32 = 0x20;
const SPEAKER_CS: u32 = 0x40;
const SPEAKER_LSS: u32 = 0x200;
const SPEAKER_RSS: u32 = 0x400;
const SPEAKER_LW: u32 = 0x20000;
const SPEAKER_RW: u32 = 0x40000;
const LAYOUT_STEREO: u32 = SPEAKER_L | SPEAKER_R;
const LAYOUT_5POINT0: u32 = SPEAKER_C | LAYOUT_STEREO | SPEAKER_LS | SPEAKER_RS;

/// The speaker masks of the core audio modes (`audio_mode_ch_mask`).
const AUDIO_MODE_MASKS: [u32; 10] = [
    SPEAKER_C,
    LAYOUT_STEREO,
    LAYOUT_STEREO,
    LAYOUT_STEREO,
    LAYOUT_STEREO,
    LAYOUT_STEREO | SPEAKER_C,
    LAYOUT_STEREO | SPEAKER_CS,
    LAYOUT_STEREO | SPEAKER_C | SPEAKER_CS,
    LAYOUT_STEREO | SPEAKER_LS | SPEAKER_RS,
    LAYOUT_5POINT0,
];

/// The channel counts of the core audio modes (`ff_dca_channels`).
const AUDIO_MODE_CHANNELS: [u32; 10] = [1, 2, 2, 2, 2, 3, 3, 4, 4, 5];

/// The core sample rates (`ff_dca_sample_rates`).
const CORE_SAMPLE_RATES: [u32; 16] = [
    0, 8000, 16000, 32000, 0, 0, 11025, 22050, 44100, 0, 0, 12000, 24000, 48000, 96000, 192000,
];

/// The core bit rates (`ff_dca_bit_rates`): 1, 2, and 3 mean open,
/// variable, and lossless.
const CORE_BIT_RATES: [u32; 32] = [
    32000, 56000, 64000, 96000, 112000, 128000, 192000, 224000, 256000, 320000, 384000, 448000,
    512000, 576000, 640000, 768000, 896000, 1024000, 1152000, 1280000, 1344000, 1408000, 1411200,
    1472000, 1536000, 1920000, 2048000, 3072000, 3840000, 1, 2, 3,
];

/// The sample rates of the extension substream (`ff_dca_sampling_freqs`).
const SAMPLING_FREQS: [u32; 16] = [
    8000, 16000, 32000, 64000, 128000, 22050, 44100, 88200, 176400, 352800, 12000, 24000, 48000,
    96000, 192000, 384000,
];

/// The source PCM resolutions of the core (`ff_dca_bits_per_sample`).
const CORE_BITS_PER_SAMPLE: [u32; 8] = [16, 16, 20, 20, 0, 24, 24, 0];

/// The channel counts of the primary downmix types
/// (`ff_dca_dmix_primary_nch`).
const DMIX_PRIMARY_CHANNELS: [usize; 8] = [1, 2, 2, 3, 3, 4, 4, 0];

/// `FF_DCA_DMIXTABLE_SIZE`, `FF_DCA_INV_DMIXTABLE_SIZE`, and
/// `FF_DCA_DMIXTABLE_OFFSET`.
const DMIX_TABLE_SIZE: u32 = 242;
const INV_DMIX_TABLE_SIZE: u32 = 201;
const DMIX_TABLE_OFFSET: u32 = DMIX_TABLE_SIZE - INV_DMIX_TABLE_SIZE;

/// The profile names of FFmpeg.
const PROFILE_DTS: &str = "DTS";
const PROFILE_ES: &str = "DTS-ES";
const PROFILE_96_24: &str = "DTS 96/24";
const PROFILE_HRA: &str = "DTS-HD HRA";
const PROFILE_MA: &str = "DTS-HD MA";
const PROFILE_MA_X: &str = "DTS-HD MA + DTS:X";
const PROFILE_MA_X_IMAX: &str = "DTS-HD MA + DTS:X IMAX";
const PROFILE_EXPRESS: &str = "DTS Express";

/// The channel layout that `ff_dca_set_channel_layout` makes of a DTS
/// speaker mask.
fn wav_layout(dca_mask: u32) -> Option<Layout> {
    const NORMAL: [u8; 28] = [
        2, 0, 1, 9, 10, 3, 8, 4, 5, 9, 10, 6, 7, 12, 13, 14, 3, 6, 7, 11, 12, 14, 16, 15, 17, 8, 4,
        5,
    ];
    const WIDE: [u8; 28] = [
        2, 0, 1, 4, 5, 3, 8, 4, 5, 9, 10, 6, 7, 12, 13, 14, 3, 9, 10, 11, 12, 14, 16, 15, 17, 8, 4,
        5,
    ];
    let table = if dca_mask == LAYOUT_5POINT0 | SPEAKER_LW | SPEAKER_RW
        || dca_mask == LAYOUT_5POINT0 | SPEAKER_LW | SPEAKER_RW | SPEAKER_LFE1
    {
        &WIDE
    } else {
        &NORMAL
    };
    let mask = table
        .iter()
        .enumerate()
        .filter(|(bit, _)| dca_mask & (1 << bit) != 0)
        .fold(0u64, |mask, (_, wav)| mask | 1 << wav);
    (mask != 0).then_some(Layout::Mask(mask))
}

/// Reads a 32-bit big-endian word.
fn word(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// Skips forward to bit `position`, as `ff_dca_seek_bits`. Fails when the
/// reader is already past it.
fn seek(gb: &mut BitReader, position: usize) -> Option<()> {
    gb.skip(position.checked_sub(gb.position())?)
}

/// The core frame header and the extensions found in the core substream.
#[derive(Clone, Debug, Default)]
struct Core {
    frame_size: usize,
    audio_mode: usize,
    sample_rate: u32,
    bit_rate: u32,
    lfe_present: bool,
    ch_mask: u32,
    /// The bit positions of the XCH, XXCH, and X96 frames in the core
    /// substream.
    xch_pos: Option<usize>,
    xxch_pos: Option<usize>,
    x96_pos: Option<usize>,
    /// The extensions that were parsed.
    ext_audio_mask: u32,
}

/// Parses the core frame header (`ff_dca_parse_core_frame_header`), the
/// channel count of the coding header, and finds the extension frames
/// (`parse_optional_info`).
fn parse_core(data: &[u8]) -> Option<Core> {
    let mut gb = BitReader::new(data);
    if gb.u32(32)? != SYNC_CORE_BE {
        return None;
    }
    gb.skip(1)?;
    if gb.u32(5)? + 1 != 32 {
        return None;
    }
    let crc_present = gb.flag()?;
    let npcmblocks = gb.u32(7)? + 1;
    if npcmblocks & 7 != 0 {
        return None;
    }
    let frame_size = gb.u32(14)? as usize + 1;
    if frame_size < 96 {
        return None;
    }
    let audio_mode = gb.u32(6)? as usize;
    if audio_mode >= AUDIO_MODE_MASKS.len() {
        return None;
    }
    let sample_rate = CORE_SAMPLE_RATES[gb.u32(4)? as usize];
    if sample_rate == 0 {
        return None;
    }
    let bit_rate = CORE_BIT_RATES[gb.u32(5)? as usize];
    if gb.flag()? {
        return None;
    }
    gb.skip(4)?; // drc, time stamp, auxiliary data, and HDCD flags
    let ext_audio_type = gb.u32(3)?;
    let ext_audio_present = gb.flag()?;
    gb.skip(1)?; // sync_ssf
    let lfe = gb.u32(2)?;
    if lfe == 3 {
        return None;
    }
    gb.skip(1)?; // predictor history
    if crc_present {
        gb.skip(16)?;
    }
    gb.skip(1 + 4 + 2)?;
    if CORE_BITS_PER_SAMPLE[gb.u32(3)? as usize] == 0 {
        return None;
    }
    gb.skip(1 + 1 + 4)?;
    // The coding header: the number of subframes and of channels.
    gb.skip(4)?;
    if gb.u32(3)? + 1 != AUDIO_MODE_CHANNELS[audio_mode] {
        return None;
    }
    let mut core = Core {
        frame_size: frame_size.min(data.len()),
        audio_mode,
        sample_rate,
        bit_rate,
        lfe_present: lfe != 0,
        ch_mask: AUDIO_MODE_MASKS[audio_mode] | if lfe != 0 { SPEAKER_LFE1 } else { 0 },
        ..Core::default()
    };
    if ext_audio_present {
        core.find_extensions(data, frame_size, ext_audio_type, gb.position() / 32);
    }
    Some(core)
}

impl Core {
    /// Searches backwards from the end of the core frame for the sync
    /// word of the extension that the header signals. FFmpeg starts the
    /// search after the audio data; this search starts after the headers.
    fn find_extensions(&mut self, data: &[u8], frame_size: usize, kind: u32, last_pos: usize) {
        let words = (frame_size / 4).min(data.len() / 4);
        let mut w2 = 0u32;
        for sync_pos in (last_pos..words).rev() {
            let Some(w1) = word(data, sync_pos * 4) else {
                break;
            };
            match (kind, w1) {
                (0, SYNC_XCH) => {
                    let size = (w2 >> 22) as usize + 1;
                    let dist = frame_size.saturating_sub(sync_pos * 4);
                    if size >= 96 && (size == dist || size - 1 == dist) && (w2 >> 15 & 0x7f) == 8 {
                        self.xch_pos = Some(sync_pos * 32 + 49);
                        return;
                    }
                }
                (2, SYNC_X96) => {
                    let size = (w2 >> 20) as usize + 1;
                    let dist = frame_size.saturating_sub(sync_pos * 4);
                    if size >= 96 && size == dist {
                        self.x96_pos = Some(sync_pos * 32 + 44);
                        return;
                    }
                }
                (6, SYNC_XXCH) => {
                    let size = (w2 >> 26) as usize + 1;
                    let dist = data.len().saturating_sub(sync_pos * 4);
                    if size >= 11 && size <= dist {
                        self.xxch_pos = Some(sync_pos * 32);
                        return;
                    }
                }
                _ => {}
            }
            w2 = w1;
        }
    }

    /// `parse_xxch_frame`: the speaker mask with the XXCH channels.
    fn parse_xxch(&self, gb: &mut BitReader) -> Option<u32> {
        let header_pos = gb.position();
        if gb.u32(32)? != SYNC_XXCH {
            return None;
        }
        let header_size = gb.u32(6)? as usize + 1;
        gb.skip(1)?; // CRC presence of the channel set header
        let mask_bits = gb.u32(5)? + 1;
        if mask_bits <= 6 || gb.u32(2)? != 0 {
            return None;
        }
        gb.skip(14)?;
        let core_mask = gb.u32(mask_bits)?;
        let mut mask = self.ch_mask;
        if mask & SPEAKER_LS != 0 && core_mask & SPEAKER_LSS != 0 {
            mask = (mask & !SPEAKER_LS) | SPEAKER_LSS;
        }
        if mask & SPEAKER_RS != 0 && core_mask & SPEAKER_RSS != 0 {
            mask = (mask & !SPEAKER_RS) | SPEAKER_RSS;
        }
        if mask != core_mask {
            return None;
        }
        seek(gb, header_pos + header_size * 8)?;
        // The coding header of the XXCH channel set.
        gb.skip(7)?;
        let channels = gb.u32(3)? + 1;
        if channels > 2 {
            return None;
        }
        let spkr_mask = gb.u32(mask_bits - 6)? << 6;
        if spkr_mask.count_ones() != channels || core_mask & spkr_mask != 0 {
            return None;
        }
        Some(core_mask | spkr_mask)
    }

    /// `ff_dca_core_parse_exss`: parses the extensions of the core.
    fn parse_extensions(
        &mut self,
        core_data: &[u8],
        exss: Option<(&[u8], &Asset)>,
        xll_decoded: bool,
    ) {
        let exss_mask = exss.map_or(0, |(_, asset)| asset.extension_mask);
        let component = |offset: usize, size: usize| {
            exss.and_then(|(data, _)| data.get(offset..offset.checked_add(size)?))
        };
        let asset = exss.map(|(_, asset)| asset);
        let mut ext = 0;
        let mask = if exss_mask & EXSS_XXCH != 0 {
            ext = EXSS_XXCH;
            asset
                .and_then(|a| component(a.xxch_offset, a.xxch_size))
                .and_then(|data| self.parse_xxch(&mut BitReader::new(data)))
        } else if let Some(position) = self.xxch_pos {
            ext = CSS_XXCH;
            let mut gb = BitReader::new(core_data);
            gb.skip(position).and_then(|()| self.parse_xxch(&mut gb))
        } else if self.xch_pos.is_some() {
            ext = CSS_XCH;
            (self.ch_mask & SPEAKER_CS == 0).then_some(self.ch_mask | SPEAKER_CS)
        } else {
            None
        };
        match mask {
            Some(mask) => {
                self.ch_mask = mask;
                self.ext_audio_mask |= ext;
            }
            None => {
                self.ch_mask = AUDIO_MODE_MASKS[self.audio_mode]
                    | if self.lfe_present { SPEAKER_LFE1 } else { 0 };
            }
        }
        let has_sync = |offset: usize, size: usize, sync: u32| {
            component(offset, size).and_then(|data| word(data, 0)) == Some(sync)
        };
        if let Some(a) = asset
            && exss_mask & EXSS_XBR != 0
            && has_sync(a.xbr_offset, a.xbr_size, SYNC_XBR)
        {
            self.ext_audio_mask |= EXSS_XBR;
        }
        if !xll_decoded {
            if exss_mask & EXSS_X96 != 0 {
                if let Some(a) = asset
                    && has_sync(a.x96_offset, a.x96_size, SYNC_X96)
                {
                    self.ext_audio_mask |= EXSS_X96;
                }
            } else if self.x96_pos.is_some() {
                self.ext_audio_mask |= CSS_X96;
            }
        }
    }

    /// The values of `ff_dca_core_filter_frame`.
    fn values(&self) -> Values {
        let profile = if self.ext_audio_mask & EXSS_MASK != 0 {
            PROFILE_HRA
        } else if self.ext_audio_mask & (CSS_XXCH | CSS_XCH) != 0 {
            PROFILE_ES
        } else if self.ext_audio_mask & CSS_X96 != 0 {
            PROFILE_96_24
        } else {
            PROFILE_DTS
        };
        let x96 = self.ext_audio_mask & (CSS_X96 | EXSS_X96) != 0;
        let bitrate = (self.bit_rate > 3 && self.ext_audio_mask & EXSS_MASK == 0)
            .then_some(u64::from(self.bit_rate));
        Values {
            sample_rate: Some(self.sample_rate << u32::from(x96)),
            layout: wav_layout(self.ch_mask),
            profile: Some(Some(profile)),
            bitrate,
            ..Values::default()
        }
    }
}

/// The first audio asset of an extension substream.
#[derive(Clone, Debug, Default)]
struct Asset {
    extension_mask: u32,
    core_size: usize,
    one_to_one: bool,
    xbr_offset: usize,
    xbr_size: usize,
    xxch_offset: usize,
    xxch_size: usize,
    x96_offset: usize,
    x96_size: usize,
    lbr_offset: usize,
    lbr_size: usize,
    xll_offset: usize,
    xll_size: usize,
    xll_sync_present: bool,
    xll_delay_frames: u32,
    xll_sync_offset: usize,
}

/// `ff_dca_exss_parse`: the first asset of an extension substream.
fn parse_exss(data: &[u8]) -> Option<Asset> {
    let mut gb = BitReader::new(data);
    if gb.u32(32)? != SYNC_SUBSTREAM {
        return None;
    }
    gb.skip(8)?;
    let exss_index = gb.u32(2)?;
    let wide = gb.flag()?;
    let header_size = gb.u32(8 + 4 * u32::from(wide))? as usize + 1;
    let size_bits = 16 + 4 * u32::from(wide);
    let exss_size = gb.u32(size_bits)? as usize + 1;
    if exss_size > data.len() {
        return None;
    }
    let static_fields = gb.flag()?;
    let mut mix_metadata = false;
    let mut mix_out_channels = Vec::new();
    if static_fields {
        gb.skip(2 + 3)?;
        if gb.flag()? {
            gb.skip(36)?;
        }
        if gb.u32(3)? != 0 || gb.u32(3)? != 0 {
            // More than one presentation or asset.
            return None;
        }
        let active = gb.u32(exss_index + 1)?;
        gb.skip(active.count_ones() as usize * 8)?;
        mix_metadata = gb.flag()?;
        if mix_metadata {
            gb.skip(2)?;
            let mask_bits = (gb.u32(2)? + 1) << 2;
            let configs = gb.u32(2)? + 1;
            for _ in 0..configs {
                mix_out_channels.push(count_channels(gb.u32(mask_bits)?));
            }
        }
    }
    let asset_size = gb.u32(size_bits)? as usize + 1;
    if header_size + asset_size > exss_size {
        return None;
    }
    let mut asset = parse_descriptor(
        &mut gb,
        size_bits,
        static_fields,
        mix_metadata,
        &mix_out_channels,
    )?;
    // `set_exss_offsets`.
    let mut offset = header_size;
    let mut left = asset_size;
    let mut place = |size: usize| -> Option<usize> {
        if size > left {
            return None;
        }
        let at = offset;
        offset += size;
        left -= size;
        Some(at)
    };
    let mask = asset.extension_mask;
    if mask & EXSS_CORE != 0 {
        place(asset.core_size)?;
    }
    if mask & EXSS_XBR != 0 {
        asset.xbr_offset = place(asset.xbr_size)?;
    }
    if mask & EXSS_XXCH != 0 {
        asset.xxch_offset = place(asset.xxch_size)?;
    }
    if mask & EXSS_X96 != 0 {
        asset.x96_offset = place(asset.x96_size)?;
    }
    if mask & EXSS_LBR != 0 {
        asset.lbr_offset = place(asset.lbr_size)?;
    }
    if mask & EXSS_XLL != 0 {
        asset.xll_offset = place(asset.xll_size)?;
    }
    seek(&mut gb, header_size * 8)?;
    Some(asset)
}

/// `ff_dca_count_chs_for_mask`: a speaker pair mask counts 2 for each
/// pair.
fn count_channels(mask: u32) -> u32 {
    (mask & 0xffff).count_ones() + (mask & 0xae66).count_ones()
}

/// `parse_descriptor`: the audio asset descriptor.
fn parse_descriptor(
    gb: &mut BitReader,
    size_bits: u32,
    static_fields: bool,
    mix_metadata: bool,
    mix_out_channels: &[u32],
) -> Option<Asset> {
    let start = gb.position();
    let size = gb.u32(9)? as usize + 1;
    gb.skip(3)?;
    let mut asset = Asset::default();
    let mut embedded_stereo = false;
    let mut embedded_6ch = false;
    let mut channels_total = 0;
    if static_fields {
        if gb.flag()? {
            gb.skip(4)?;
        }
        if gb.flag()? {
            gb.skip(24)?;
        }
        if gb.flag()? {
            let text = gb.u32(10)? as usize + 1;
            gb.skip(text * 8)?;
        }
        gb.skip(5 + 4)?;
        channels_total = gb.u32(8)? + 1;
        asset.one_to_one = gb.flag()?;
        if asset.one_to_one {
            embedded_stereo = channels_total > 2 && gb.flag()?;
            embedded_6ch = channels_total > 6 && gb.flag()?;
            let mut mask_bits = 0;
            if gb.flag()? {
                mask_bits = (gb.u32(2)? + 1) << 2;
                gb.skip(mask_bits as usize)?;
            }
            let remap_sets = gb.u32(3)?;
            if remap_sets != 0 && mask_bits == 0 {
                return None;
            }
            let mut speakers = Vec::new();
            for _ in 0..remap_sets {
                speakers.push(count_channels(gb.u32(mask_bits)?));
            }
            for count in speakers {
                let remap_channels = gb.u32(5)? + 1;
                for _ in 0..count {
                    let remap_mask = gb.u32(remap_channels)?;
                    gb.skip(remap_mask.count_ones() as usize * 5)?;
                }
            }
        } else {
            gb.skip(3)?;
        }
    }
    let drc = gb.flag()?;
    if drc {
        gb.skip(8)?;
    }
    if gb.flag()? {
        gb.skip(5)?;
    }
    if drc && embedded_stereo {
        gb.skip(8)?;
    }
    if mix_metadata && gb.flag()? {
        gb.skip(1 + 6)?;
        if gb.u32(2)? == 3 {
            gb.skip(8)?;
        } else {
            gb.skip(3)?;
        }
        if gb.flag()? {
            for channels in mix_out_channels {
                gb.skip(6 * *channels as usize)?;
            }
        } else {
            gb.skip(6 * mix_out_channels.len())?;
        }
        let mut dmix_channels = channels_total;
        if embedded_6ch {
            dmix_channels += 6;
        }
        if embedded_stereo {
            dmix_channels += 2;
        }
        for channels in mix_out_channels {
            if *channels == 0 {
                return None;
            }
            for _ in 0..dmix_channels {
                let map = gb.u32(*channels)?;
                gb.skip(map.count_ones() as usize * 6)?;
            }
        }
    }
    match gb.u32(2)? {
        0 => {
            asset.extension_mask = gb.u32(12)?;
            if asset.extension_mask & EXSS_CORE != 0 {
                asset.core_size = gb.u32(14)? as usize + 1;
                if gb.flag()? {
                    gb.skip(2)?;
                }
            }
            if asset.extension_mask & EXSS_XBR != 0 {
                asset.xbr_size = gb.u32(14)? as usize + 1;
            }
            if asset.extension_mask & EXSS_XXCH != 0 {
                asset.xxch_size = gb.u32(14)? as usize + 1;
            }
            if asset.extension_mask & EXSS_X96 != 0 {
                asset.x96_size = gb.u32(12)? as usize + 1;
            }
            if asset.extension_mask & EXSS_LBR != 0 {
                read_lbr_parameters(gb, &mut asset)?;
            }
            if asset.extension_mask & EXSS_XLL != 0 {
                read_xll_parameters(gb, &mut asset, size_bits)?;
            }
            if asset.extension_mask & EXSS_RSV1 != 0 {
                gb.skip(16)?;
            }
            if asset.extension_mask & EXSS_RSV2 != 0 {
                gb.skip(16)?;
            }
        }
        1 => {
            asset.extension_mask = EXSS_XLL;
            read_xll_parameters(gb, &mut asset, size_bits)?;
        }
        2 => {
            asset.extension_mask = EXSS_LBR;
            read_lbr_parameters(gb, &mut asset)?;
        }
        _ => {
            gb.skip(14 + 8)?;
            if gb.flag()? {
                gb.skip(3)?;
            }
        }
    }
    seek(gb, start + size * 8)?;
    Some(asset)
}

fn read_lbr_parameters(gb: &mut BitReader, asset: &mut Asset) -> Option<()> {
    asset.lbr_size = gb.u32(14)? as usize + 1;
    if gb.flag()? {
        gb.skip(2)?;
    }
    Some(())
}

fn read_xll_parameters(gb: &mut BitReader, asset: &mut Asset, size_bits: u32) -> Option<()> {
    asset.xll_size = gb.u32(size_bits)? as usize + 1;
    asset.xll_sync_present = gb.flag()?;
    if asset.xll_sync_present {
        gb.skip(4)?;
        let delay_bits = gb.u32(5)? + 1;
        asset.xll_delay_frames = gb.u32(delay_bits)?;
        asset.xll_sync_offset = gb.u32(size_bits)? as usize;
    }
    Some(())
}

/// A channel set of an XLL frame.
#[derive(Clone, Copy, Debug, Default)]
struct ChannelSet {
    channels: u32,
    pcm_bits: u32,
    storage_bits: u32,
    freq: u32,
    freq_bands: u32,
    ch_mask: u32,
    hierarchical: bool,
}

/// What an XLL frame gives.
#[derive(Clone, Debug)]
struct Xll {
    sets: Vec<ChannelSet>,
    freq_bands: u32,
    profile: &'static str,
}

/// `parse_frame` of `dca_xll.c` without the band data: the common header,
/// the channel set headers, the NAVI table, and the DTS:X sync word after
/// the band data.
fn parse_xll(data: &[u8], one_to_one: bool) -> Option<Xll> {
    let mut gb = BitReader::new(data);
    if gb.u32(32)? != SYNC_XLL || gb.u32(4)? != 0 {
        return None;
    }
    let header_size = gb.u32(8)? as usize + 1;
    let frame_size_bits = gb.u32(5)? + 1;
    let frame_size = gb.u32(frame_size_bits)? as usize;
    if frame_size >= 240 << 10 {
        return None;
    }
    let frame_size = frame_size + 1;
    let set_count = gb.u32(4)? as usize + 1;
    if set_count > 3 {
        return None;
    }
    let segments_log2 = gb.u32(4)?;
    let segments = 1usize << segments_log2;
    let seg_samples_log2 = gb.u32(4)?;
    if segments > 1024 || seg_samples_log2 == 0 || seg_samples_log2 > 9 {
        return None;
    }
    if seg_samples_log2 + segments_log2 > 16 {
        return None;
    }
    let seg_size_bits = gb.u32(5)? + 1;
    gb.skip(2)?;
    let scalable_lsbs = gb.flag()?;
    let mask_bits = gb.u32(5)? + 1;
    if scalable_lsbs {
        gb.skip(4)?;
    }
    seek(&mut gb, header_size * 8)?;
    let mut sets: Vec<ChannelSet> = Vec::new();
    let mut hier_channels = 0usize;
    for index in 0..set_count {
        let set = parse_channel_set(
            &mut gb,
            index,
            set_count,
            hier_channels,
            mask_bits,
            one_to_one,
            sets.first(),
        )?;
        if set.hierarchical {
            hier_channels += set.channels as usize;
        }
        sets.push(set);
    }
    let freq_bands = sets.iter().map(|set| set.freq_bands).max()?;
    // The NAVI table: the size of each segment of each band.
    if freq_bands as usize * segments * set_count > 1024 {
        return None;
    }
    let mut total = 0usize;
    for band in 0..freq_bands {
        for _ in 0..segments {
            for set in &sets {
                if set.freq_bands > band {
                    let size = gb.u32(seg_size_bits)? as usize;
                    if size >= frame_size {
                        return None;
                    }
                    total += size + 1;
                }
            }
        }
    }
    gb.byte_align();
    gb.skip(16)?;
    let end = gb.position().checked_add(total * 8)?;
    if end > data.len() * 8 {
        return None;
    }
    let aligned = end.next_multiple_of(32);
    let mut profile = PROFILE_MA;
    if frame_size * 8 > aligned
        && let Some(sync) = word(data, aligned / 8)
    {
        if sync == SYNC_XLL_X {
            profile = PROFILE_MA_X;
        } else if sync >> 1 == SYNC_XLL_X_IMAX >> 1 {
            profile = PROFILE_MA_X_IMAX;
        }
    }
    if frame_size > data.len() {
        return None;
    }
    Some(Xll {
        sets,
        freq_bands,
        profile,
    })
}

/// `chs_parse_header` up to the channel mask and the frequency bands.
fn parse_channel_set(
    gb: &mut BitReader,
    index: usize,
    set_count: usize,
    hier_offset: usize,
    mask_bits: u32,
    one_to_one: bool,
    first: Option<&ChannelSet>,
) -> Option<ChannelSet> {
    let start = gb.position();
    let header_size = gb.u32(10)? as usize + 1;
    let channels = gb.u32(4)? + 1;
    gb.skip(channels as usize)?;
    let pcm_bits = gb.u32(5)? + 1;
    let storage_bits = gb.u32(5)? + 1;
    if !matches!(storage_bits, 16 | 20 | 24) || pcm_bits > storage_bits {
        return None;
    }
    let mut freq = SAMPLING_FREQS[gb.u32(4)? as usize];
    if freq > 192000 || gb.u32(2)? != 0 || gb.u32(2)? != 0 {
        return None;
    }
    let mut set = ChannelSet {
        channels,
        pcm_bits,
        storage_bits,
        ..ChannelSet::default()
    };
    if one_to_one {
        let primary = gb.flag()?;
        if primary != (index == 0) {
            return None;
        }
        let dmix_present = gb.flag()?;
        if dmix_present {
            gb.skip(1)?;
        }
        let mut dmix_type = 0;
        if dmix_present && primary {
            dmix_type = gb.u32(3)? as usize;
            if dmix_type >= 7 {
                return None;
            }
        }
        set.hierarchical = gb.flag()?;
        if !set.hierarchical && set_count != 1 {
            return None;
        }
        if dmix_present {
            let rows = if primary {
                DMIX_PRIMARY_CHANNELS[dmix_type]
            } else {
                hier_offset
            };
            for _ in 0..rows {
                if !primary {
                    let code = gb.u32(9)?;
                    if (code & 0xff).wrapping_sub(DMIX_TABLE_OFFSET) >= INV_DMIX_TABLE_SIZE {
                        return None;
                    }
                }
                for _ in 0..channels {
                    if gb.u32(9)? & 0xff >= DMIX_TABLE_SIZE {
                        return None;
                    }
                }
            }
        }
        if !gb.flag()? {
            return None;
        }
        set.ch_mask = gb.u32(mask_bits)?;
        if set.ch_mask.count_ones() != channels {
            return None;
        }
    } else {
        if channels != 2 || set_count != 1 || gb.flag()? {
            return None;
        }
        set.ch_mask = LAYOUT_STEREO;
    }
    if freq > 96000 {
        if gb.flag()? {
            return None;
        }
        set.freq_bands = 2;
    } else {
        set.freq_bands = 1;
    }
    freq >>= set.freq_bands - 1;
    set.freq = freq;
    if let Some(first) = first
        && (set.freq_bands != first.freq_bands
            || set.freq != first.freq
            || set.pcm_bits != first.pcm_bits
            || set.storage_bits != first.storage_bits)
    {
        return None;
    }
    seek(gb, start + header_size * 8)?;
    Some(set)
}

/// `ff_dca_xll_parse` without a PBR buffer: when the XLL data does not
/// start with a sync word, FFmpeg looks at the sync offset of the asset.
fn parse_xll_asset(exss: &[u8], asset: &Asset) -> Option<Xll> {
    let data = exss.get(asset.xll_offset..asset.xll_offset.checked_add(asset.xll_size)?)?;
    if word(data, 0) == Some(SYNC_XLL) {
        return parse_xll(data, asset.one_to_one);
    }
    if asset.xll_sync_present && asset.xll_sync_offset < data.len() && asset.xll_delay_frames == 0 {
        return parse_xll(data.get(asset.xll_sync_offset..)?, asset.one_to_one);
    }
    None
}

/// `parse_decoder_init` of the LBR component: the values of
/// `ff_dca_lbr_filter_frame`.
fn parse_lbr(exss: &[u8], asset: &Asset) -> Option<Values> {
    const LAYOUTS: [u64; 7] = [
        layout::MONO,
        layout::STEREO,
        layout::SURROUND,
        layout::SL | layout::SR,
        layout::FC | layout::SL | layout::SR,
        layout::L2_2,
        layout::L5POINT0,
    ];
    let data = exss.get(asset.lbr_offset..asset.lbr_offset.checked_add(asset.lbr_size)?)?;
    if word(data, 0)? != SYNC_LBR || *data.get(4)? != 2 {
        // Only a decoder-init header gives the parameters in the first
        // packet.
        return None;
    }
    let sample_rate = *SAMPLING_FREQS.get(usize::from(*data.get(5)?))?;
    if sample_rate > 48000 {
        return None;
    }
    let ch_mask = u16::from_le_bytes([*data.get(6)?, *data.get(7)?]);
    let version = u16::from_le_bytes([*data.get(8)?, *data.get(9)?]);
    let mut flags = *data.get(10)?;
    if ch_mask & 7 == 0 || version & 0xff00 != 0x0800 || flags & 0x40 != 0 {
        return None;
    }
    if flags & 0x02 != 0 && sample_rate != 48000 {
        flags &= !0x02;
    }
    if !matches!(flags & 0x1c, 0x14 | 0x08 | 0x10) {
        return None;
    }
    let bit_rate_hi = *data.get(11)?;
    let scaled = u32::from(u16::from_le_bytes([*data.get(14)?, *data.get(15)?]))
        | (u32::from(bit_rate_hi & 0xf0) << 12);
    let mut mask = LAYOUTS[usize::from(ch_mask & 7) - 1];
    if flags & 0x02 != 0 {
        mask |= layout::LFE;
    }
    Some(Values {
        sample_rate: Some(sample_rate),
        layout: Some(Layout::Mask(mask)),
        profile: Some(Some(PROFILE_EXPRESS)),
        bitrate: Some(u64::from(scaled)),
        ..Values::default()
    })
}

/// Swaps the bytes of each 16-bit word: little-endian DTS to big-endian.
fn swap_words(data: &[u8]) -> Vec<u8> {
    data.chunks(2)
        .flat_map(|pair| match pair {
            [a, b] => [*b, *a].to_vec(),
            other => other.to_vec(),
        })
        .collect()
}

/// Reads the first frame of a packet as the FFmpeg decoder does. Returns
/// `None` when the packet has no frame that the decoder can decode.
pub(super) fn inspect_packet(data: &[u8]) -> Option<Values> {
    if data.len() < 16 {
        return None;
    }
    let start = (0..=data.len() - 16).find(|&offset| {
        matches!(
            word(data, offset),
            Some(SYNC_CORE_BE | SYNC_CORE_LE | SYNC_SUBSTREAM)
        )
    })?;
    let swapped;
    let input = if word(data, start) == Some(SYNC_CORE_LE) {
        swapped = swap_words(data.get(start..)?);
        &swapped[..]
    } else {
        data.get(start..)?
    };
    let mut core = None;
    let mut exss_data = input;
    if word(input, 0) == Some(SYNC_CORE_BE) {
        let parsed = parse_core(input)?;
        let frame_size = parsed.frame_size.next_multiple_of(4);
        if input.len() > frame_size + 4 {
            exss_data = input.get(frame_size..)?;
        }
        core = Some(parsed);
    }
    let asset = (word(exss_data, 0) == Some(SYNC_SUBSTREAM))
        .then(|| parse_exss(exss_data))
        .flatten();
    let xll = asset
        .as_ref()
        .filter(|asset| asset.extension_mask & EXSS_XLL != 0)
        .and_then(|asset| parse_xll_asset(exss_data, asset));
    let lbr = asset
        .as_ref()
        .filter(|asset| asset.extension_mask & EXSS_LBR != 0)
        .and_then(|asset| parse_lbr(exss_data, asset));
    if let Some(core) = &mut core {
        let core_data = input.get(..core.frame_size)?;
        core.parse_extensions(
            core_data,
            asset.as_ref().map(|asset| (exss_data, asset)),
            xll.is_some(),
        );
    }
    if lbr.is_some() {
        return lbr;
    }
    if let Some(xll) = xll {
        let first = xll.sets.first()?;
        let mask = xll.sets.iter().fold(0, |mask, set| mask | set.ch_mask);
        return Some(Values {
            sample_rate: Some(first.freq << (xll.freq_bands - 1)),
            layout: wav_layout(mask),
            bits_per_sample: Some(first.storage_bits),
            profile: Some(Some(xll.profile)),
            bitrate: None,
        });
    }
    core.map(|core| core.values())
}

/// Reads an MP4 `ddts` box as `mov_read_ddts`: the sample rate and the
/// channel layout of the core. The average bit rate of the box is not
/// used: the decoder replaces it with the rate of the core header.
pub(super) fn read_ddts(data: &[u8]) -> Option<Values> {
    let mut gb = BitReader::new(data.get(..20)?);
    let sample_rate = gb.u32(32)?;
    gb.skip(32)?;
    gb.skip(32)?; // average bit rate
    gb.skip(8 + 2 + 30)?;
    let code = gb.u32(16)?;
    let mut mask = 0;
    if code & 1 != 0 {
        mask |= layout::FC;
    }
    if code & 2 != 0 {
        mask |= layout::STEREO;
    }
    if code & 4 != 0 {
        mask |= layout::SL | layout::SR;
    }
    if code & 8 != 0 {
        mask |= layout::LFE;
    }
    Some(Values {
        sample_rate: (sample_rate > 0).then_some(sample_rate),
        layout: (mask != 0).then_some(Layout::Mask(mask)),
        ..Values::default()
    })
}

#[cfg(test)]
mod tests {
    use super::super::{pack, unhex};
    use super::*;

    #[test]
    fn maps_speakers() {
        assert_eq!(
            wav_layout(LAYOUT_5POINT0 | SPEAKER_LFE1),
            Some(Layout::Mask(layout::L5POINT1))
        );
        assert_eq!(
            wav_layout(LAYOUT_STEREO),
            Some(Layout::Mask(layout::STEREO))
        );
        assert_eq!(
            wav_layout(LAYOUT_5POINT0 | SPEAKER_LFE1 | SPEAKER_CS),
            Some(Layout::Mask(layout::L6POINT1))
        );
        assert_eq!(wav_layout(0), None);
    }

    #[test]
    fn reads_core_frames() {
        // The start of the first frame of `ffmpeg -c:a dca -ac 6`: ffprobe
        // prints DTS, 48000 Hz, 5.1(side), 1411200 bit/s.
        let frame = unhex("7ffe8001fc3c75b276c005380009ef7bdeffffff80000036db64920601ffe000");
        let values = inspect_packet(&frame).unwrap();
        assert_eq!(values.profile, Some(Some(PROFILE_DTS)));
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::L5POINT1)));
        assert_eq!(values.bitrate, Some(1_411_200));
        assert_eq!(values.bits_per_sample, None);
        // The same frame of `ffmpeg -c:a dca -ac 2`, little-endian.
        let frame = unhex("7ffe8001fc3c75b0b6c001380003ef7fe006db1e1fffff27e000002000000000");
        let values = inspect_packet(&swap_words(&frame)).unwrap();
        assert_eq!(values.layout, Some(Layout::Mask(layout::STEREO)));
        assert_eq!(inspect_packet(&[0; 64]), None);
    }

    /// A core frame of 200 bytes, 48 kHz, 5.0 with LFE, and an XCH frame
    /// at its end.
    fn core_with_xch() -> Vec<u8> {
        let mut frame = pack(&[
            (u64::from(SYNC_CORE_BE), 32),
            (1, 1),
            (31, 5),
            (0, 1),
            (15, 7),
            (199, 14),
            (9, 6),
            (13, 4),
            (22, 5),
            (0, 5),
            (0, 3),
            (1, 1),
            (0, 1),
            (1, 2),
            (0, 1),
            (0, 7),
            (0, 3),
            (0, 6),
            (0, 4),
            (4, 3),
        ]);
        frame.resize(100, 0);
        frame.extend(SYNC_XCH.to_be_bytes());
        frame.extend(((99u32 << 22) | (8 << 15)).to_be_bytes());
        frame.resize(200, 0);
        frame
    }

    #[test]
    fn finds_core_extensions() {
        let values = inspect_packet(&core_with_xch()).unwrap();
        assert_eq!(values.profile, Some(Some(PROFILE_ES)));
        assert_eq!(values.layout, Some(Layout::Mask(layout::L6POINT1)));
        assert_eq!(values.bitrate, Some(1_411_200));
    }

    /// An extension substream with one asset: static fields with
    /// `nchannels_total` channels and a one-to-one speaker map, and one
    /// component of `coding_mode` with `component` as its data.
    fn exss(channels: u64, coding_mode: u64, component: &[u8]) -> Vec<u8> {
        let size = component.len() as u64;
        let mut descriptor = vec![
            (0, 9),
            (0, 3),
            (0, 1),
            (0, 1),
            (0, 1),
            (23, 5),
            (12, 4),
            (channels - 1, 8),
            (1, 1),
        ];
        if channels > 2 {
            descriptor.push((0, 1));
        }
        if channels > 6 {
            descriptor.push((0, 1));
        }
        descriptor.extend([(0, 1), (0, 3), (0, 1), (0, 1), (coding_mode, 2)]);
        if coding_mode == 1 {
            descriptor.extend([(size - 1, 16), (0, 1), (0, 3)]);
        } else {
            descriptor.extend([(size - 1, 14), (0, 1)]);
        }
        let descriptor_size = pack(&descriptor).len() as u64;
        descriptor[0] = (descriptor_size - 1, 9);
        let header = |header_size: u64| {
            let mut fields = vec![
                (u64::from(SYNC_SUBSTREAM), 32),
                (0, 8),
                (0, 2),
                (0, 1),
                (header_size - 1, 8),
                (header_size + size - 1, 16),
                (1, 1),
                (0, 2),
                (0, 3),
                (0, 1),
                (0, 3),
                (0, 3),
                (1, 1),
                (1, 8),
                (0, 1),
                (size - 1, 16),
            ];
            fields.extend(descriptor.iter().copied());
            pack(&fields)
        };
        let header_size = header(1).len() as u64 + 2;
        let mut data = header(header_size);
        data.resize(header_size as usize, 0);
        data.extend_from_slice(component);
        data
    }

    /// An XLL frame with one channel set of 24-bit audio at 48 kHz with
    /// the DTS speaker mask `mask`, and the DTS:X sync word after the band
    /// data when `x` is set.
    fn xll(mask: u64, x: bool) -> Vec<u8> {
        let channels = u64::from(mask.count_ones());
        let common = |frame_size: u64| {
            let mut common = pack(&[
                (u64::from(SYNC_XLL), 32),
                (0, 4),
                (11, 8),
                (15, 5),
                (frame_size - 1, 16),
                (0, 4),
                (0, 4),
                (9, 4),
                (15, 5),
                (0, 2),
                (0, 1),
                (27, 5),
            ]);
            common.resize(12, 0);
            common
        };
        let mut set = pack(&[
            (11, 10),
            (channels - 1, 4),
            ((1 << channels) - 1, channels as u32),
            (23, 5),
            (23, 5),
            (12, 4),
            (0, 2),
            (0, 2),
            (1, 1),
            (0, 1),
            (1, 1),
            (1, 1),
            (mask, 28),
        ]);
        set.resize(12, 0);
        let mut navi = pack(&[(15, 16)]);
        navi.extend([0, 0]);
        let mut frame = common(1);
        frame.extend(set);
        frame.extend(navi);
        frame.extend([0; 16]);
        if x {
            frame.extend(SYNC_XLL_X.to_be_bytes());
            frame.extend([0; 4]);
        }
        let size = frame.len() as u64;
        frame.splice(..12, common(size));
        frame
    }

    #[test]
    fn reads_lossless_assets() {
        let mask_7_1 = u64::from(LAYOUT_5POINT0 | SPEAKER_LFE1 | 0x180);
        let data = exss(8, 1, &xll(mask_7_1, true));
        let values = inspect_packet(&data).unwrap();
        assert_eq!(values.profile, Some(Some(PROFILE_MA_X)));
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::L7POINT1)));
        assert_eq!(values.bits_per_sample, Some(24));
        assert_eq!(values.bitrate, None);
        let data = exss(8, 1, &xll(mask_7_1, false));
        assert_eq!(
            inspect_packet(&data).unwrap().profile,
            Some(Some(PROFILE_MA))
        );
        // A core frame before the substream keeps the XLL profile.
        let mut data = core_with_xch();
        data.extend(exss(8, 1, &xll(mask_7_1, false)));
        let values = inspect_packet(&data).unwrap();
        assert_eq!(values.profile, Some(Some(PROFILE_MA)));
        for len in 0..data.len() {
            let _ = inspect_packet(&data[..len]);
        }
    }

    #[test]
    fn reads_low_bit_rate_assets() {
        let mut lbr = SYNC_LBR.to_be_bytes().to_vec();
        lbr.extend([
            2, 12, 0x02, 0x00, 0x00, 0x08, 0x14, 0x00, 0x00, 0x7d, 0x00, 0x7d,
        ]);
        lbr.resize(32, 0);
        let data = exss(2, 2, &lbr);
        let values = inspect_packet(&data).unwrap();
        assert_eq!(values.profile, Some(Some(PROFILE_EXPRESS)));
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::STEREO)));
        assert_eq!(values.bitrate, Some(32000));
        for len in 0..data.len() {
            let _ = inspect_packet(&data[..len]);
        }
    }

    #[test]
    fn reads_ddts() {
        // The `ddts` box of a 5.1 stream: 48 kHz, channel layout C, L/R,
        // Ls/Rs, LFE.
        let mut ddts = pack(&[
            (48000, 32),
            (0, 32),
            (0, 32),
            (24, 8),
            (1, 2),
            (0, 30),
            (0xf, 16),
        ]);
        ddts.push(0);
        let values = read_ddts(&ddts).unwrap();
        assert_eq!(values.sample_rate, Some(48000));
        assert_eq!(values.layout, Some(Layout::Mask(layout::L5POINT1)));
        assert_eq!(read_ddts(&ddts[..10]), None);
    }
}
