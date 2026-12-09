//! The HEVC parser: the HEVCDecoderConfigurationRecord, the VPS and SPS,
//! and the SEI messages of the first access unit.
//!
//! The rules follow FFmpeg 7.0.2: `libavcodec/hevc_ps.c`, `hevc_sei.c`,
//! `hevcdec.c` (`export_stream_params`), `hevc_parser.c`, and
//! `h2645_vui.c`.

use super::vui::{self, Vui};
use super::{dovi, nal, sei};
use crate::codec::{CodecConfig, CodecState, Framing, ParsedPacket};
use crate::info::{ChromaSubsampling, FieldOrder, Rational, Stream, Tier};
use crate::input::{BitReader, Reader};

/// The most packets that the first-packet step reads after the first SPS
/// when the first access unit does not complete.
const MAX_PACKETS: u32 = 64;

/// The NAL unit type of a VPS.
const VPS: u8 = 32;
/// The NAL unit type of an SPS.
const SPS: u8 = 33;
/// The NAL unit type of a PPS.
const PPS: u8 = 34;
/// The NAL unit type of a prefix SEI.
const PREFIX_SEI: u8 = 39;
/// The NAL unit type that Dolby Vision RPUs use.
const UNSPEC62: u8 = 62;

/// The general profile, tier, and level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ptl {
    profile_space: u8,
    high_tier: bool,
    /// `general_profile_idc` as coded.
    profile_idc: u8,
    /// `general_profile_compatibility_flag[0..32]`, flag 0 in the most
    /// significant bit.
    compatibility: u32,
    /// The 48 bits from `general_progressive_source_flag` to
    /// `general_inbld_flag`.
    constraints: [u8; 6],
    level_idc: u8,
}

impl Ptl {
    /// The profile of FFmpeg: `profile_idc`, or the first compatible
    /// profile when it is 0.
    fn profile(&self) -> u8 {
        if self.profile_idc == 0 {
            (1..32u8)
                .find(|&i| self.compatibility & (1 << (31 - i)) != 0)
                .unwrap_or(0)
        } else {
            self.profile_idc
        }
    }

    fn progressive_source(&self) -> bool {
        self.constraints[0] & 0x80 != 0
    }

    fn interlaced_source(&self) -> bool {
        self.constraints[0] & 0x40 != 0
    }
}

/// A video parameter set: the timing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Vps {
    id: u8,
    /// `vps_num_units_in_tick` and `vps_time_scale`.
    timing: Option<(u32, u32)>,
}

/// A sequence parameter set: the fields that the parser uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sps {
    id: u32,
    vps_id: u8,
    ptl: Ptl,
    chroma_format_idc: u8,
    /// The size after the conformance window.
    width: u32,
    height: u32,
    bit_depth: u8,
    /// `sps_max_num_reorder_pics` of the highest sublayer.
    num_reorder_pics: u32,
    vui: Vui,
    vui_present: bool,
    field_seq: bool,
    frame_field_info_present: bool,
    /// `vui_num_units_in_tick` and `vui_time_scale`.
    timing: Option<(u32, u32)>,
}

/// A picture parameter set: the fields that the slice type needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pps {
    id: u32,
    /// `num_extra_slice_header_bits`.
    extra_bits: u32,
}

/// The state of the HEVC parser of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct Context {
    vps: Vec<Vps>,
    sps: Vec<Sps>,
    pps: Vec<Pps>,
    /// The profile, tier, and level of the configuration record, or of the
    /// first SPS.
    ptl: Option<Ptl>,
    /// The SPS whose values are in the stream.
    applied: Option<u32>,
    /// The SPS of `active_parameter_sets`.
    active: Option<u32>,
    /// The number of packets of the first-packet step.
    packets: u32,
    /// The first access unit has been read.
    first_done: bool,
}

impl Context {
    fn sps(&self, id: u32) -> Option<&Sps> {
        self.sps.iter().find(|s| s.id == id)
    }

    /// Parses a VPS, an SPS, or a PPS NAL unit and keeps it. Returns the ID of a
    /// new SPS.
    fn parameter_set(&mut self, unit: &[u8]) -> Option<u32> {
        let rbsp = nal::unescape(unit, nal::MAX_UNIT);
        let payload = rbsp.get(2..)?;
        match (unit.first()? >> 1) & 0x3F {
            VPS => {
                let vps = parse_vps(payload)?;
                self.vps.retain(|v| v.id != vps.id);
                self.vps.push(vps);
                None
            }
            SPS => {
                let sps = parse_sps(payload)?;
                let id = sps.id;
                self.ptl.get_or_insert(sps.ptl);
                self.sps.retain(|s| s.id != id);
                self.sps.push(sps);
                Some(id)
            }
            PPS => {
                let pps = parse_pps(payload)?;
                self.pps.retain(|p| p.id != pps.id);
                self.pps.push(pps);
                None
            }
            _ => None,
        }
    }

    /// The frame rate F: the VPS timing, else the VUI timing.
    fn frame_rate(&self, sps: &Sps) -> Option<Rational> {
        let vps_timing = self
            .vps
            .iter()
            .find(|v| v.id == sps.vps_id)
            .and_then(|v| v.timing);
        let (num_units_in_tick, time_scale) = vps_timing.or(sps.timing)?;
        if num_units_in_tick == 0 || time_scale == 0 {
            return None;
        }
        Rational::new(i64::from(time_scale), i64::from(num_units_in_tick))
    }
}

/// Parses the start of the RBSP of a PPS, after the NAL unit header.
fn parse_pps(rbsp: &[u8]) -> Option<Pps> {
    let mut r = BitReader::new(rbsp);
    let id = u32::try_from(r.ue()?).ok().filter(|&id| id < 64)?;
    r.ue()?; // pps_seq_parameter_set_id
    r.skip(2)?; // dependent_slice_segments_enabled_flag, output_flag_present_flag
    Some(Pps {
        id,
        extra_bits: r.u32(3)?,
    })
}

/// Returns `true` when a VCL NAL unit is the first slice segment of a B
/// picture (`slice_type` 0), as the FFmpeg parser takes `pict_type`.
fn is_b_picture(ctx: &Context, unit: &[u8]) -> Option<bool> {
    let nal_type = (unit.first()? >> 1) & 0x3F;
    let rbsp = nal::unescape(unit, nal::MAX_SLICE_HEADER);
    let mut r = BitReader::new(rbsp.get(2..)?);
    if !r.flag()? {
        return None; // not the first slice segment
    }
    if (16..=23).contains(&nal_type) {
        r.skip(1)?; // no_output_of_prior_pics_flag
    }
    let pps_id = u32::try_from(r.ue()?).ok()?;
    let pps = ctx.pps.iter().find(|p| p.id == pps_id)?;
    r.skip(pps.extra_bits as usize)?;
    Some(r.ue()? == 0)
}

/// Reads `profile_tier_level(1, max_sub_layers_minus1)`.
fn parse_ptl(r: &mut BitReader<'_>, max_sub_layers: u32) -> Option<Ptl> {
    let profile_space = r.u32(2)? as u8;
    let high_tier = r.flag()?;
    let profile_idc = r.u32(5)? as u8;
    let compatibility = r.u32(32)?;
    let mut constraints = [0u8; 6];
    for byte in &mut constraints {
        *byte = r.u32(8)? as u8;
    }
    let level_idc = r.u32(8)? as u8;
    let sub_layers = max_sub_layers.saturating_sub(1);
    let mut present = [(false, false); 8];
    for flags in present.iter_mut().take(sub_layers as usize) {
        *flags = (r.flag()?, r.flag()?);
    }
    if sub_layers > 0 {
        r.skip(2 * (8 - sub_layers as usize))?;
    }
    for &(profile, level) in present.iter().take(sub_layers as usize) {
        if profile {
            r.skip(88)?;
        }
        if level {
            r.skip(8)?;
        }
    }
    Some(Ptl {
        profile_space,
        high_tier,
        profile_idc,
        compatibility,
        constraints,
        level_idc,
    })
}

/// Parses the RBSP of a VPS, after the NAL unit header
/// (`ff_hevc_decode_nal_vps`), up to the timing.
fn parse_vps(rbsp: &[u8]) -> Option<Vps> {
    let mut r = BitReader::new(rbsp);
    let id = r.u32(4)? as u8;
    if r.u32(2)? != 3 {
        return None;
    }
    r.skip(6)?; // vps_max_layers_minus1
    let max_sub_layers = r.u32(3)? + 1;
    r.skip(1)?; // vps_temporal_id_nesting_flag
    if r.u32(16)? != 0xFFFF || max_sub_layers > 7 {
        return None;
    }
    parse_ptl(&mut r, max_sub_layers)?;
    let ordering_info = r.flag()?;
    let start = if ordering_info { 0 } else { max_sub_layers - 1 };
    for _ in start..max_sub_layers {
        let max_dec = r.ue()?.checked_add(1)?;
        if max_dec > 16 {
            return None;
        }
        r.ue()?;
        r.ue()?;
    }
    let max_layer_id = r.u32(6)?;
    let layer_sets = r.ue()?.checked_add(1)?;
    if layer_sets > 1024 {
        return None;
    }
    let flags = (layer_sets - 1).checked_mul(u64::from(max_layer_id) + 1)?;
    if flags > r.bits_left() as u64 {
        return None;
    }
    r.skip(flags as usize)?;
    let timing = if r.flag()? {
        Some((r.u32(32)?, r.u32(32)?))
    } else {
        None
    };
    Some(Vps { id, timing })
}

/// Parses the RBSP of an SPS, after the NAL unit header
/// (`ff_hevc_parse_sps`), up to the VUI. Returns `None` for an SPS that
/// FFmpeg rejects.
pub(crate) fn parse_sps(rbsp: &[u8]) -> Option<Sps> {
    let mut r = BitReader::new(rbsp);
    let vps_id = r.u32(4)? as u8;
    let max_sub_layers = r.u32(3)? + 1;
    if max_sub_layers > 7 {
        return None;
    }
    r.skip(1)?; // sps_temporal_id_nesting_flag
    let ptl = parse_ptl(&mut r, max_sub_layers)?;
    let id = u32::try_from(r.ue()?).ok().filter(|&id| id < 16)?;
    let mut chroma_format_idc = u8::try_from(r.ue()?).ok().filter(|&c| c <= 3)?;
    if chroma_format_idc == 3 && r.flag()? {
        // separate_colour_plane_flag: FFmpeg decodes the planes as gray.
        chroma_format_idc = 0;
    }
    let coded_width = u32::try_from(r.ue()?).ok()?;
    let coded_height = u32::try_from(r.ue()?).ok()?;
    // `av_image_check_size2`. Each side is at most `INT32_MAX`, so the
    // padded area fits in 64 bits.
    let side = 1..=i32::MAX as u32;
    if !side.contains(&coded_width) || !side.contains(&coded_height) {
        return None;
    }
    let area = (u64::from(coded_width) + 128) * (u64::from(coded_height) + 128);
    if area >= (i32::MAX / 8) as u64 {
        return None;
    }
    let mut window = [0u64; 4];
    if r.flag()? {
        let horizontal = u64::from(if matches!(chroma_format_idc, 1 | 2) {
            2u8
        } else {
            1
        });
        let vertical = u64::from(if chroma_format_idc == 1 { 2u8 } else { 1 });
        for (i, value) in window.iter_mut().enumerate() {
            *value = r.ue()? * if i < 2 { horizontal } else { vertical };
        }
    }
    let bit_depth = r.ue()?.checked_add(8)?;
    let bit_depth_chroma = r.ue()?.checked_add(8)?;
    if bit_depth > 16
        || bit_depth_chroma > 16
        || (chroma_format_idc != 0 && bit_depth != bit_depth_chroma)
        || !matches!(bit_depth, 8 | 9 | 10 | 12)
    {
        return None;
    }
    let log2_max_poc_lsb = r.ue()?.checked_add(4)?;
    if log2_max_poc_lsb > 16 {
        return None;
    }
    let ordering_info = r.flag()?;
    let start = if ordering_info { 0 } else { max_sub_layers - 1 };
    let mut num_reorder_pics = 0;
    for _ in start..max_sub_layers {
        let max_dec = r.ue()?.checked_add(1)?;
        let reorder = r.ue()?;
        r.ue()?; // sps_max_latency_increase_plus1
        if max_dec > 16 || reorder > 15 {
            return None;
        }
        num_reorder_pics = reorder as u32;
    }
    let log2_min_cb = r.ue()?.checked_add(3)?;
    let log2_diff_cb = r.ue()?;
    let log2_min_tb = r.ue()?.checked_add(2)?;
    let log2_diff_tb = r.ue()?;
    if !(3..=30).contains(&log2_min_cb)
        || log2_diff_cb > 30
        || log2_min_tb >= log2_min_cb
        || log2_diff_tb > 30
    {
        return None;
    }
    r.ue()?; // max_transform_hierarchy_depth_inter
    r.ue()?; // max_transform_hierarchy_depth_intra
    if r.flag()? && r.flag()? {
        skip_scaling_list_data(&mut r)?;
    }
    r.skip(2)?; // amp_enabled_flag, sample_adaptive_offset_enabled_flag
    if r.flag()? {
        r.skip(8)?; // pcm_sample_bit_depth_luma_minus1, _chroma_minus1
        r.ue()?;
        r.ue()?;
        r.skip(1)?; // pcm_loop_filter_disabled_flag
    }
    skip_short_term_rps(&mut r)?;
    if r.flag()? {
        let count = r.ue()?;
        if count > 32 {
            return None;
        }
        for _ in 0..count {
            r.skip(log2_max_poc_lsb as usize + 1)?;
        }
    }
    r.skip(2)?; // sps_temporal_mvp_enabled_flag, strong_intra_smoothing
    let mut sps = Sps {
        id,
        vps_id,
        ptl,
        chroma_format_idc,
        bit_depth: bit_depth as u8,
        num_reorder_pics,
        ..Sps::default()
    };
    sps.vui_present = r.flag()?;
    if sps.vui_present {
        parse_vui(&mut r, &mut sps)?;
    }
    // FFmpeg shows the whole picture when the window is invalid.
    let [left, right, top, bottom] = window;
    let (width, height) = (u64::from(coded_width), u64::from(coded_height));
    if left + right < width && top + bottom < height {
        sps.width = (width - left - right) as u32;
        sps.height = (height - top - bottom) as u32;
    } else {
        sps.width = coded_width;
        sps.height = coded_height;
    }
    Some(sps)
}

/// Skips `scaling_list_data`.
fn skip_scaling_list_data(r: &mut BitReader<'_>) -> Option<()> {
    for size_id in 0..4u32 {
        let step = if size_id == 3 { 3 } else { 1 };
        for _ in (0..6).step_by(step) {
            if r.flag()? {
                let coefficients = 64.min(1 << (4 + (size_id << 1)));
                if size_id > 1 {
                    r.se()?;
                }
                for _ in 0..coefficients {
                    r.se()?;
                }
            } else {
                r.ue()?;
            }
        }
    }
    Some(())
}

/// Skips the short-term reference picture sets of an SPS.
fn skip_short_term_rps(r: &mut BitReader<'_>) -> Option<()> {
    let count = r.ue()?;
    if count > 64 {
        return None;
    }
    // The number of delta POCs of each set, for the prediction.
    let mut num_delta_pocs = Vec::with_capacity(count as usize);
    for i in 0..count as usize {
        let predicted = i != 0 && r.flag()?;
        let pocs = if predicted {
            let reference = *num_delta_pocs.get(i - 1)?;
            r.skip(1)?; // delta_rps_sign
            if r.ue()? >= 32768 {
                return None;
            }
            let mut k = 0u32;
            for _ in 0..=reference {
                let used = r.flag()?;
                if used || r.flag()? {
                    k += 1;
                }
            }
            if k >= 32 {
                return None;
            }
            k
        } else {
            let negative = r.ue()?;
            let positive = r.ue()?;
            if negative >= 16 || positive >= 16 {
                return None;
            }
            for _ in 0..negative + positive {
                if r.ue()? >= 32768 {
                    return None;
                }
                r.skip(1)?;
            }
            (negative + positive) as u32
        };
        num_delta_pocs.push(pocs);
    }
    Some(())
}

/// Reads the VUI (`decode_vui`), up to the timing.
fn parse_vui(r: &mut BitReader<'_>, sps: &mut Sps) -> Option<()> {
    sps.vui = vui::parse_h2645(r)?;
    r.skip(1)?; // neutral_chroma_indication_flag
    sps.field_seq = r.flag()?;
    sps.frame_field_info_present = r.flag()?;
    let backup = r.clone();
    let mut peek = r.clone();
    let invalid_window = r.bits_left() >= 68 && peek.u32(21) == Some(0x10_0000);
    if !invalid_window && r.flag()? {
        // The default display window: the decoder does not apply it.
        for _ in 0..4 {
            r.ue()?;
        }
    }
    if r.flag()? {
        if r.bits_left() < 66 {
            // The alternative syntax of FFmpeg: the timing comes where the
            // default display window would be.
            *r = backup;
            if !r.flag()? {
                return Some(());
            }
        }
        sps.timing = Some((r.u32(32)?, r.u32(32)?));
    }
    Some(())
}

/// The FFmpeg profile name.
fn profile_name(profile: u8) -> Option<&'static str> {
    Some(match profile {
        1 => "Main",
        2 => "Main 10",
        3 => "Main Still Picture",
        4 => "Rext",
        9 => "Scc",
        _ => return None,
    })
}

/// The level as text: `general_level_idc` / 30, for example `"5.1"` for
/// 153 and `"4"` for 120.
fn level_name(level_idc: u8) -> String {
    match (level_idc % 30) / 3 {
        0 => format!("{}", level_idc / 30),
        minor => format!("{}.{minor}", level_idc / 30),
    }
}

/// Writes the values of an SPS to the stream and the codec state
/// (`export_stream_params`).
fn apply_sps(stream: &mut Stream, state: &mut CodecState, sps: &Sps, frame_rate: Option<Rational>) {
    // ffprobe prints the number of a profile without a name.
    let profile = sps.ptl.profile();
    stream.profile = Some(profile_name(profile).map_or_else(|| profile.to_string(), str::to_owned));
    stream.level = Some(level_name(sps.ptl.level_idc));
    stream.level_idc = Some(i32::from(sps.ptl.level_idc));
    if frame_rate.is_some() {
        state.frame_rate = frame_rate;
    }
    let Some(video) = stream.video_mut() else {
        return;
    };
    video.tier = Some(if sps.ptl.high_tier {
        Tier::High
    } else {
        Tier::Main
    });
    video.width = Some(sps.width);
    video.height = Some(sps.height);
    video.bit_depth = Some(sps.bit_depth);
    video.chroma_subsampling = Some(match sps.chroma_format_idc {
        0 => ChromaSubsampling::Yuv400,
        2 => ChromaSubsampling::Yuv422,
        3 => ChromaSubsampling::Yuv444,
        _ => ChromaSubsampling::Yuv420,
    });
    sps.vui.apply(video);
    video.has_b_frames = Some(sps.num_reorder_pics > 0);
    let (progressive, interlaced) = (sps.ptl.progressive_source(), sps.ptl.interlaced_source());
    video.interlaced = if sps.field_seq {
        Some(true)
    } else if progressive != interlaced {
        Some(interlaced)
    } else {
        video.interlaced
    };
}

/// Applies the SPS with the ID `id`.
fn apply_id(stream: &mut Stream, state: &mut CodecState, id: u32) {
    let Some(ctx) = state.video.hevc.as_mut() else {
        return;
    };
    let Some(sps) = ctx.sps(id).cloned() else {
        return;
    };
    ctx.applied = Some(id);
    let frame_rate = ctx.frame_rate(&sps);
    apply_sps(stream, state, &sps, frame_rate);
}

/// Applies the codec configuration of a HEVC stream: the parameter sets of
/// the HEVCDecoderConfigurationRecord, and its SEI messages (the HDR static
/// metadata), as the FFmpeg decoder reads them from the extradata.
pub(crate) fn apply_config(stream: &mut Stream, state: &mut CodecState) {
    let CodecConfig::Hevc(record) = &state.config else {
        return;
    };
    let record = record.clone();
    let ctx = state.video.hevc.get_or_insert_default();
    let mut units = Vec::new();
    if nal::starts_with_start_code(&record) {
        units.extend(nal::units(&record, Framing::AnnexB));
    } else if let Some((ptl, list)) = parse_record(&record) {
        ctx.ptl = Some(ptl);
        units = list;
    }
    let mut first = None;
    for &unit in &units {
        if layer_id(unit) == Some(0)
            && let Some(id) = ctx.parameter_set(unit)
        {
            first.get_or_insert(id);
        }
    }
    if let Some(id) = first {
        apply_id(stream, state, id);
    }
    for unit in units {
        let prefix_sei = unit.first().is_some_and(|h| (h >> 1) & 0x3F == PREFIX_SEI);
        if prefix_sei && layer_id(unit) == Some(0) {
            sei_unit(stream, state, unit, &mut None);
        }
    }
}

/// Parses an HEVCDecoderConfigurationRecord. Returns its profile, tier,
/// and level, and its NAL units.
fn parse_record(record: &[u8]) -> Option<(Ptl, Vec<&[u8]>)> {
    let mut r = Reader::new(record);
    r.skip(1)?; // configurationVersion
    let byte = r.u8()?;
    let compatibility = r.u32_be()?;
    let constraints = r.array::<6>()?;
    let level_idc = r.u8()?;
    let ptl = Ptl {
        profile_space: byte >> 6,
        high_tier: byte & 0x20 != 0,
        profile_idc: byte & 0x1F,
        compatibility,
        constraints,
        level_idc,
    };
    let mut units = Vec::new();
    // A record that ends early still gives its profile.
    let _ = (|| -> Option<()> {
        r.skip(9)?;
        let arrays = r.u8()?;
        for _ in 0..arrays {
            r.skip(1)?; // array_completeness, NAL_unit_type
            let count = r.u16_be()?;
            for _ in 0..count {
                let len = usize::from(r.u16_be()?);
                units.push(r.bytes(len)?);
            }
        }
        Some(())
    })();
    Some((ptl, units))
}

/// The `nuh_layer_id` of a NAL unit.
fn layer_id(unit: &[u8]) -> Option<u8> {
    match unit {
        [a, b, ..] => Some(((a & 1) << 5) | (b >> 3)),
        _ => None,
    }
}

/// Parses one packet of the first-packet step. Returns `true` when the
/// stream needs no more packets.
pub(crate) fn inspect_packet(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> bool {
    let framing = state.framing;
    let ctx = state.video.hevc.get_or_insert_default();
    ctx.packets += 1;
    if let Some(video) = stream.video_mut() {
        video.closed_captions.get_or_insert(false);
    }
    let mut vcl = false;
    let mut pic_struct = None;
    for unit in nal::units(data, framing) {
        let Some(&header) = unit.first() else {
            continue;
        };
        let nal_type = (header >> 1) & 0x3F;
        if nal_type == UNSPEC62 && dovi::is_hevc_rpu(unit) {
            state.video.dolby_vision_rpu = true;
            continue;
        }
        if layer_id(unit) != Some(0) {
            continue;
        }
        let ctx = state.video.hevc.get_or_insert_default();
        match nal_type {
            VPS | SPS => {
                if let Some(id) = ctx.parameter_set(unit)
                    && ctx.applied.is_none()
                {
                    apply_id(stream, state, id);
                }
            }
            // A prefix SEI after a picture belongs to the next access unit.
            PREFIX_SEI if !ctx.first_done && !vcl => {
                sei_unit(stream, state, unit, &mut pic_struct);
            }
            0..=31 => vcl = true,
            _ => {}
        }
    }
    // The SPS can come after the SEI in the packet: read `pic_struct` at
    // the end.
    if let (Some(pic_struct), Some(ctx)) = (pic_struct, state.video.hevc.as_ref()) {
        let id = ctx.active.or(ctx.applied).unwrap_or(0);
        let frame_field_info = ctx.sps(id).is_some_and(|s| s.frame_field_info_present);
        if frame_field_info && let Some(video) = stream.video_mut() {
            apply_pic_struct(video, pic_struct);
        }
    }
    let ctx = state.video.hevc.get_or_insert_default();
    if ctx.applied.is_none() {
        // No SPS yet: keep reading, up to the probe size of the demuxer.
        ctx.packets = 0;
        return false;
    }
    if vcl {
        ctx.first_done = true;
    }
    ctx.first_done || ctx.packets >= MAX_PACKETS
}

/// Handles the messages of a prefix SEI NAL unit of the first access
/// unit. Keeps the first byte of a `pic_timing` payload in `pic_timing`.
/// FFmpeg handles only the picture hash in suffix SEI.
fn sei_unit(stream: &mut Stream, state: &mut CodecState, unit: &[u8], pic_timing: &mut Option<u8>) {
    let rbsp = nal::unescape(unit, nal::MAX_UNIT);
    let Some(video) = stream.video_mut() else {
        return;
    };
    for (kind, payload) in sei::messages(rbsp.get(2..).unwrap_or(&[])) {
        match kind {
            sei::PIC_TIMING => {
                if let Some(&byte) = payload.first() {
                    pic_timing.get_or_insert(byte >> 4);
                }
            }
            sei::ACTIVE_PARAMETER_SETS => {
                if let (Some(id), Some(ctx)) = (active_sps(payload), state.video.hevc.as_mut()) {
                    ctx.active = Some(id);
                }
            }
            sei::TIME_CODE => {
                if state.video.timecode.is_none() {
                    state.video.timecode = parse_time_code(payload);
                }
            }
            _ => sei::common(kind, payload, video, &mut state.video),
        }
    }
}

/// Writes the field order and `interlaced` of a `pic_struct`. The field
/// order is written only when the container has none.
fn apply_pic_struct(video: &mut crate::info::VideoDetails, pic_struct: u8) {
    let order = match pic_struct {
        0 | 7 | 8 => FieldOrder::Progressive,
        1 | 3 | 5 | 9 | 11 => FieldOrder::Tt,
        2 | 4 | 6 | 10 | 12 => FieldOrder::Bb,
        _ => return,
    };
    video.interlaced = Some(order != FieldOrder::Progressive);
    video.field_order.get_or_insert(order);
}

/// Reads the SPS ID of an `active_parameter_sets` payload.
fn active_sps(payload: &[u8]) -> Option<u32> {
    let mut r = BitReader::new(payload);
    // active_video_parameter_set_id (4 bits), self_contained_cvs_flag,
    // no_parameter_set_update_flag.
    r.skip(6)?;
    if r.ue()? > 15 {
        return None;
    }
    u32::try_from(r.ue()?).ok().filter(|&id| id < 16)
}

/// Reads the first clock timestamp of a `time_code` payload
/// (`decode_nal_sei_timecode`).
fn parse_time_code(payload: &[u8]) -> Option<String> {
    let mut r = BitReader::new(payload);
    let count = r.u32(2)?;
    for _ in 0..count {
        if !r.flag()? {
            continue;
        }
        r.skip(1)?; // units_field_based_flag
        r.skip(5)?; // counting_type
        let full = r.flag()?;
        r.skip(1)?; // discontinuity_flag
        let dropped = r.flag()?;
        let frames = r.u32(9)?;
        let (mut hours, mut minutes, mut seconds) = (0, 0, 0);
        if full {
            seconds = r.u32(6)?.min(59);
            minutes = r.u32(6)?.min(59);
            hours = r.u32(5)?.min(23);
        } else if r.flag()? {
            seconds = r.u32(6)?.min(59);
            if r.flag()? {
                minutes = r.u32(6)?.min(59);
                if r.flag()? {
                    hours = r.u32(5)?.min(23);
                }
            }
        }
        return Some(sei::format_timecode(
            hours, minutes, seconds, frames, dropped,
        ));
    }
    None
}

/// Returns what the FFmpeg HEVC parser reports for a packet. It sets no
/// `repeat_pict`. Records a B picture in `state.video.b_pictures`.
pub(crate) fn parse_packet(
    _stream: &Stream,
    state: &mut CodecState,
    data: &[u8],
) -> Option<ParsedPacket> {
    let framing = state.framing;
    let ctx = state.video.hevc.get_or_insert_default();
    let mut b_picture = false;
    for unit in nal::units(data, framing) {
        let (Some(0), Some(&header)) = (layer_id(unit), unit.first()) else {
            continue;
        };
        match (header >> 1) & 0x3F {
            VPS | SPS | PPS => {
                ctx.parameter_set(unit);
            }
            0..=31 => {
                b_picture = is_b_picture(ctx, unit).unwrap_or(false);
                break;
            }
            _ => {}
        }
    }
    state.video.b_pictures |= b_picture;
    Some(ParsedPacket { repeat_pict: 0 })
}

/// Fills the codec string of ISO/IEC 14496-15 Annex E:
/// `hvc1.<space><profile>.<compatibility>.<tier><level>.<constraints>`,
/// with the sample-entry type `hev1` as the prefix when the stream has it.
pub(crate) fn finish(stream: &mut Stream, state: &CodecState) {
    let Some(ptl) = state.video.hevc.as_ref().and_then(|c| c.ptl) else {
        return;
    };
    let prefix = match state.sample_entry.as_ref() {
        Some(b"hev1") => "hev1",
        _ => "hvc1",
    };
    stream.codec_string = Some(codec_string(prefix, &ptl));
}

/// Makes the codec string of `ptl`.
fn codec_string(prefix: &str, ptl: &Ptl) -> String {
    let space = ["", "A", "B", "C"][usize::from(ptl.profile_space & 3)];
    let tier = if ptl.high_tier { 'H' } else { 'L' };
    let mut out = format!(
        "{prefix}.{space}{}.{:X}.{tier}{}",
        ptl.profile_idc,
        ptl.compatibility.reverse_bits(),
        ptl.level_idc
    );
    let len = ptl
        .constraints
        .iter()
        .rposition(|&b| b != 0)
        .map_or(0, |i| i + 1);
    for byte in &ptl.constraints[..len] {
        out.push_str(&format!(".{byte:X}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::video::testing::{self, Probe, pack, probe};
    use crate::info::{ColorRange, HdrFormat, VideoDetails};

    // Made with the static FFmpeg 7.0.2 and libx265 from
    // `-f lavfi -i testsrc2=size=320x240:rate=25 -t 0.4` and the options in
    // the comment, muxed to MP4 (`hev1`): the hvcC box and the first sample
    // with the slice cut to 40 bytes, without the x265 options SEI.
    // HEVC_MAIN: -c:v libx265
    const HEVC_MAIN_CONFIG: &[u8] = &[
        0x01, 0x01, 0x60, 0x00, 0x00, 0x00, 0x90, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3c, 0xf0, 0x00,
        0xfc, 0xfd, 0xf8, 0xf8, 0x00, 0x00, 0x0f, 0x03, 0x20, 0x00, 0x01, 0x00, 0x18, 0x40, 0x01,
        0x0c, 0x01, 0xff, 0xff, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00,
        0x00, 0x03, 0x00, 0x3c, 0x95, 0x98, 0x09, 0x21, 0x00, 0x01, 0x00, 0x2a, 0x42, 0x01, 0x01,
        0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x3c,
        0xa0, 0x0a, 0x08, 0x0f, 0x16, 0x59, 0x59, 0xa4, 0x93, 0x2b, 0xc0, 0x5a, 0x02, 0x00, 0x00,
        0x03, 0x00, 0x02, 0x00, 0x00, 0x03, 0x00, 0x32, 0x10, 0x22, 0x00, 0x01, 0x00, 0x07, 0x44,
        0x01, 0xc1, 0x72, 0xb4, 0x62, 0x40,
    ];
    const HEVC_MAIN_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x28, 0x28, 0x01, 0xaf, 0x1d, 0x20, 0xbd, 0x18, 0xbd, 0xe0, 0x8c, 0x62,
        0x7b, 0x5f, 0x80, 0x81, 0x66, 0xbd, 0x83, 0x47, 0x9d, 0xb7, 0xeb, 0x3c, 0x31, 0x6d, 0x78,
        0xf6, 0x7c, 0x0a, 0xb6, 0xc7, 0x17, 0xbd, 0x59, 0xde, 0x0c, 0x03, 0x45, 0xed, 0xc8,
    ];
    // HEVC_HDR10: -pix_fmt yuv420p10le -c:v libx265 -x265-params hdr10=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:master-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):max-cll=1000,400
    const HEVC_HDR10_CONFIG: &[u8] = &[
        0x01, 0x02, 0x20, 0x00, 0x00, 0x00, 0x90, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3c, 0xf0, 0x00,
        0xfc, 0xfd, 0xfa, 0xfa, 0x00, 0x00, 0x0f, 0x04, 0x20, 0x00, 0x01, 0x00, 0x18, 0x40, 0x01,
        0x0c, 0x01, 0xff, 0xff, 0x02, 0x20, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00,
        0x00, 0x03, 0x00, 0x3c, 0x95, 0x98, 0x09, 0x21, 0x00, 0x01, 0x00, 0x2d, 0x42, 0x01, 0x01,
        0x02, 0x20, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x3c,
        0xa0, 0x0a, 0x08, 0x0f, 0x13, 0x65, 0x95, 0x9a, 0x49, 0x32, 0xbc, 0x05, 0xa8, 0x48, 0x80,
        0x48, 0x20, 0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x03, 0x03, 0x21, 0x22, 0x00, 0x01,
        0x00, 0x07, 0x44, 0x01, 0xc1, 0x72, 0xb4, 0x62, 0x40, 0x27, 0x00, 0x02, 0x00, 0x09, 0x4e,
        0x01, 0x90, 0x04, 0x03, 0xe8, 0x01, 0x90, 0x80, 0x00, 0x1e, 0x4e, 0x01, 0x89, 0x18, 0x33,
        0xc2, 0x86, 0xc4, 0x1d, 0x4c, 0x0b, 0xb8, 0x84, 0xd0, 0x3e, 0x80, 0x3d, 0x13, 0x40, 0x42,
        0x00, 0x98, 0x96, 0x80, 0x00, 0x00, 0x03, 0x00, 0x01, 0x80,
    ];
    const HEVC_HDR10_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x18, 0x40, 0x01, 0x0c, 0x01, 0xff, 0xff, 0x02, 0x20, 0x00, 0x00, 0x03,
        0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x3c, 0x95, 0x98, 0x09, 0x00, 0x00,
        0x00, 0x2d, 0x42, 0x01, 0x01, 0x02, 0x20, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03,
        0x00, 0x00, 0x03, 0x00, 0x3c, 0xa0, 0x0a, 0x08, 0x0f, 0x13, 0x65, 0x95, 0x9a, 0x49, 0x32,
        0xbc, 0x05, 0xa8, 0x48, 0x80, 0x48, 0x20, 0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x03,
        0x03, 0x21, 0x00, 0x00, 0x00, 0x07, 0x44, 0x01, 0xc1, 0x72, 0xb4, 0x62, 0x40, 0x00, 0x00,
        0x00, 0x09, 0x4e, 0x01, 0x90, 0x04, 0x03, 0xe8, 0x01, 0x90, 0x80, 0x00, 0x00, 0x00, 0x1e,
        0x4e, 0x01, 0x89, 0x18, 0x33, 0xc2, 0x86, 0xc4, 0x1d, 0x4c, 0x0b, 0xb8, 0x84, 0xd0, 0x3e,
        0x80, 0x3d, 0x13, 0x40, 0x42, 0x00, 0x98, 0x96, 0x80, 0x00, 0x00, 0x03, 0x00, 0x01, 0x80,
        0x00, 0x00, 0x00, 0x28, 0x28, 0x01, 0xaf, 0x1d, 0x20, 0xbd, 0x52, 0xb7, 0xe0, 0x1c, 0x62,
        0x7f, 0xff, 0xff, 0xff, 0xff, 0xed, 0x87, 0xa6, 0xec, 0xfe, 0x9d, 0x4c, 0xb4, 0x8c, 0x02,
        0x33, 0xfb, 0x3e, 0x94, 0x2e, 0xd2, 0xa3, 0xe0, 0x98, 0x8d, 0x29, 0x65, 0xaa, 0xa9,
    ];
    // HEVC_TFF: -s 720x576 -r 50 -c:v libx265 -x265-params interlace=tff
    const HEVC_TFF_CONFIG: &[u8] = &[
        0x01, 0x01, 0x60, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x5d, 0xf0, 0x00,
        0xfc, 0xfd, 0xf8, 0xf8, 0x00, 0x00, 0x0f, 0x04, 0x20, 0x00, 0x01, 0x00, 0x18, 0x40, 0x01,
        0x0c, 0x01, 0xff, 0xff, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x40, 0x00, 0x00, 0x03, 0x00,
        0x00, 0x03, 0x00, 0x5d, 0x95, 0x98, 0x09, 0x21, 0x00, 0x01, 0x00, 0x2b, 0x42, 0x01, 0x01,
        0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x40, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x5d,
        0xa0, 0x05, 0xa2, 0x00, 0x90, 0x59, 0x65, 0x66, 0x92, 0x4c, 0xaf, 0x01, 0x68, 0x68, 0x00,
        0x00, 0x03, 0x00, 0x08, 0x00, 0x00, 0x03, 0x01, 0x90, 0x40, 0x22, 0x00, 0x01, 0x00, 0x07,
        0x44, 0x01, 0xc1, 0x72, 0xb4, 0x62, 0x40, 0x27, 0x00, 0x01, 0x00, 0x06, 0x4e, 0x01, 0x81,
        0x01, 0x0f, 0x80,
    ];
    const HEVC_TFF_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x06, 0x4e, 0x01, 0x01, 0x01, 0x11, 0x80, 0x00, 0x00, 0x00, 0x28, 0x28,
        0x01, 0xaf, 0x0a, 0x44, 0x8c, 0x5c, 0x13, 0x02, 0x33, 0x01, 0xfc, 0x23, 0x34, 0x0c, 0x99,
        0x98, 0x8f, 0x80, 0x33, 0x56, 0x94, 0x0d, 0xb7, 0xd3, 0x32, 0x54, 0x4b, 0xdd, 0xfa, 0x64,
        0xb5, 0x75, 0x6f, 0x37, 0x2b, 0x54, 0x19, 0x10, 0x91,
    ];
    // HEVC_HDR10PLUS: -pix_fmt yuv420p10le -c:v libx265 -x265-params hdr10=1:dhdr10-info=<one scene>:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc
    const HEVC_HDR10PLUS_CONFIG: &[u8] = &[
        0x01, 0x02, 0x20, 0x00, 0x00, 0x00, 0x90, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3c, 0xf0, 0x00,
        0xfc, 0xfd, 0xfa, 0xfa, 0x00, 0x00, 0x0f, 0x04, 0x20, 0x00, 0x01, 0x00, 0x18, 0x40, 0x01,
        0x0c, 0x01, 0xff, 0xff, 0x02, 0x20, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00,
        0x00, 0x03, 0x00, 0x3c, 0x95, 0x98, 0x09, 0x21, 0x00, 0x01, 0x00, 0x2d, 0x42, 0x01, 0x01,
        0x02, 0x20, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x3c,
        0xa0, 0x0a, 0x08, 0x0f, 0x13, 0x65, 0x95, 0x9a, 0x49, 0x32, 0xbc, 0x05, 0xa8, 0x48, 0x80,
        0x48, 0x20, 0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x03, 0x03, 0x21, 0x22, 0x00, 0x01,
        0x00, 0x07, 0x44, 0x01, 0xc1, 0x72, 0xb4, 0x62, 0x40, 0x27, 0x00, 0x01, 0x00, 0x0a, 0x4e,
        0x01, 0x90, 0x04, 0x00, 0x00, 0x03, 0x00, 0x00, 0x80,
    ];
    const HEVC_HDR10PLUS_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x18, 0x40, 0x01, 0x0c, 0x01, 0xff, 0xff, 0x02, 0x20, 0x00, 0x00, 0x03,
        0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x3c, 0x95, 0x98, 0x09, 0x00, 0x00,
        0x00, 0x2d, 0x42, 0x01, 0x01, 0x02, 0x20, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03,
        0x00, 0x00, 0x03, 0x00, 0x3c, 0xa0, 0x0a, 0x08, 0x0f, 0x13, 0x65, 0x95, 0x9a, 0x49, 0x32,
        0xbc, 0x05, 0xa8, 0x48, 0x80, 0x48, 0x20, 0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x03,
        0x03, 0x21, 0x00, 0x00, 0x00, 0x07, 0x44, 0x01, 0xc1, 0x72, 0xb4, 0x62, 0x40, 0x00, 0x00,
        0x00, 0x0a, 0x4e, 0x01, 0x90, 0x04, 0x00, 0x00, 0x03, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00,
        0x40, 0x4e, 0x01, 0x04, 0x37, 0xb5, 0x00, 0x3c, 0x00, 0x01, 0x04, 0x01, 0x40, 0x00, 0x0c,
        0x80, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x00, 0x24, 0x08, 0x00,
        0x00, 0x28, 0x00, 0x00, 0x50, 0x00, 0x00, 0xc8, 0x00, 0x01, 0x90, 0x00, 0x02, 0x58, 0x00,
        0x02, 0xd0, 0x00, 0x02, 0xf8, 0x00, 0x03, 0x18, 0x00, 0x00, 0x03, 0x00, 0x40, 0x00, 0x00,
        0x09, 0x00, 0x80, 0x00, 0x80, 0x00, 0x00, 0x00, 0x28, 0x28, 0x01, 0xaf, 0x1d, 0x20, 0xbd,
        0x52, 0xb7, 0xe0, 0x1c, 0x62, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xed, 0x87, 0xa6, 0xec, 0xfe,
        0x9d, 0x4c, 0xb4, 0x8c, 0x02, 0x33, 0xfb, 0x3e, 0x94, 0x2e, 0xd2, 0xa3, 0xe0, 0x98, 0x8d,
        0x29, 0x65, 0xaa, 0xa9,
    ];
    // HEVC_ATC: -pix_fmt yuv420p10le -c:v libx265 -x265-params colorprim=bt2020:transfer=bt2020-10:colormatrix=bt2020nc:atc-sei=18
    const HEVC_ATC_CONFIG: &[u8] = &[
        0x01, 0x02, 0x20, 0x00, 0x00, 0x00, 0x90, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3c, 0xf0, 0x00,
        0xfc, 0xfd, 0xfa, 0xfa, 0x00, 0x00, 0x0f, 0x03, 0x20, 0x00, 0x01, 0x00, 0x18, 0x40, 0x01,
        0x0c, 0x01, 0xff, 0xff, 0x02, 0x20, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00,
        0x00, 0x03, 0x00, 0x3c, 0x95, 0x98, 0x09, 0x21, 0x00, 0x01, 0x00, 0x2d, 0x42, 0x01, 0x01,
        0x02, 0x20, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x3c,
        0xa0, 0x0a, 0x08, 0x0f, 0x13, 0x65, 0x95, 0x9a, 0x49, 0x32, 0xbc, 0x05, 0xa8, 0x48, 0x70,
        0x48, 0x20, 0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x03, 0x03, 0x21, 0x22, 0x00, 0x01,
        0x00, 0x07, 0x44, 0x01, 0xc1, 0x72, 0xb4, 0x62, 0x40,
    ];
    const HEVC_ATC_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x06, 0x4e, 0x01, 0x93, 0x01, 0x12, 0x80, 0x00, 0x00, 0x00, 0x28, 0x28,
        0x01, 0xaf, 0x1d, 0x20, 0xbd, 0x52, 0xb7, 0xe0, 0x1c, 0x62, 0x7f, 0xff, 0xff, 0xff, 0xff,
        0xed, 0x87, 0xa6, 0xec, 0xfe, 0x9d, 0x4c, 0xb4, 0x8c, 0x02, 0x33, 0xfb, 0x3e, 0x94, 0x2e,
        0xd2, 0xa3, 0xe0, 0x98, 0x8d, 0x29, 0x65, 0xaa, 0xa9,
    ];
    // HEVC_MAIN422_10: -pix_fmt yuv422p10le -c:v libx265
    const HEVC_MAIN422_10_CONFIG: &[u8] = &[
        0x01, 0x04, 0x08, 0x00, 0x00, 0x00, 0x9d, 0x08, 0x00, 0x00, 0x00, 0x00, 0x3c, 0xf0, 0x00,
        0xfc, 0xfe, 0xfa, 0xfa, 0x00, 0x00, 0x0f, 0x03, 0x20, 0x00, 0x01, 0x00, 0x17, 0x40, 0x01,
        0x0c, 0x01, 0xff, 0xff, 0x04, 0x08, 0x00, 0x00, 0x03, 0x00, 0x9d, 0x08, 0x00, 0x00, 0x03,
        0x00, 0x00, 0x3c, 0x95, 0x98, 0x09, 0x21, 0x00, 0x01, 0x00, 0x29, 0x42, 0x01, 0x01, 0x04,
        0x08, 0x00, 0x00, 0x03, 0x00, 0x9d, 0x08, 0x00, 0x00, 0x03, 0x00, 0x00, 0x3c, 0xb0, 0x0a,
        0x08, 0x0f, 0x13, 0x65, 0x95, 0x9a, 0x49, 0x32, 0xbc, 0x05, 0xa0, 0x20, 0x00, 0x00, 0x03,
        0x00, 0x20, 0x00, 0x00, 0x03, 0x03, 0x21, 0x22, 0x00, 0x01, 0x00, 0x07, 0x44, 0x01, 0xc1,
        0x72, 0xb4, 0x62, 0x40,
    ];
    const HEVC_MAIN422_10_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x28, 0x28, 0x01, 0xaf, 0x1d, 0x20, 0xbe, 0x7c, 0xd9, 0xa2, 0xcc, 0xc4,
        0xde, 0x23, 0x65, 0x49, 0xdb, 0x22, 0x57, 0x3b, 0x8d, 0x1d, 0xec, 0x8c, 0xc5, 0xb9, 0x53,
        0x32, 0x5b, 0x1f, 0x8e, 0x38, 0xbd, 0xea, 0xce, 0xf0, 0x60, 0x1a, 0x2f, 0x6e, 0x43,
    ];
    // HEVC_CROP: -s 1920x1080 -r 30000/1001 -c:v libx265 -preset ultrafast
    const HEVC_CROP_CONFIG: &[u8] = &[
        0x01, 0x01, 0x60, 0x00, 0x00, 0x00, 0x90, 0x00, 0x00, 0x00, 0x00, 0x00, 0x78, 0xf0, 0x00,
        0xfc, 0xfd, 0xf8, 0xf8, 0x00, 0x00, 0x0f, 0x03, 0x20, 0x00, 0x01, 0x00, 0x18, 0x40, 0x01,
        0x0c, 0x01, 0xff, 0xff, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00,
        0x00, 0x03, 0x00, 0x78, 0x95, 0x94, 0x09, 0x21, 0x00, 0x01, 0x00, 0x2a, 0x42, 0x01, 0x01,
        0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x78,
        0xa0, 0x03, 0xc0, 0x80, 0x11, 0x07, 0xcb, 0x96, 0x56, 0x54, 0xa4, 0xc2, 0xf0, 0x16, 0x80,
        0x80, 0x00, 0x01, 0xf4, 0x80, 0x00, 0x3a, 0x98, 0x04, 0x22, 0x00, 0x01, 0x00, 0x06, 0x44,
        0x01, 0xc0, 0x73, 0xc1, 0x89,
    ];
    const HEVC_CROP_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x28, 0x28, 0x01, 0xac, 0x21, 0x04, 0x43, 0x13, 0x6c, 0xc2, 0x11, 0x94,
        0xdc, 0x47, 0xa8, 0x73, 0xcb, 0xfc, 0xcd, 0x0c, 0x60, 0xbc, 0xc5, 0x44, 0x53, 0x46, 0x64,
        0x23, 0x46, 0x9c, 0x86, 0x08, 0xa4, 0x2e, 0x80, 0x34, 0x03, 0x80, 0x33, 0x14, 0x75,
    ];

    fn hevc(config: &[u8], packet: &[u8], entry: Option<&[u8; 4]>) -> Probe {
        probe(
            "hevc",
            CodecConfig::Hevc(config.to_vec()),
            Framing::LengthPrefixed(4),
            entry,
            &[packet],
        )
    }

    fn video(probe: &Probe) -> &VideoDetails {
        probe.stream.video().unwrap()
    }

    // ffprobe: Main, level 60, 320x240, yuv420p, tv, has_b_frames 2,
    // SAR 1:1, closed_captions 0.
    #[test]
    fn reads_main_profile() {
        let probe = hevc(HEVC_MAIN_CONFIG, HEVC_MAIN_PACKET, Some(b"hev1"));
        let stream = &probe.stream;
        assert_eq!(stream.profile.as_deref(), Some("Main"));
        assert_eq!(stream.level.as_deref(), Some("2"));
        assert_eq!(stream.level_idc, Some(60));
        assert_eq!(stream.codec_string.as_deref(), Some("hev1.1.6.L60.90"));
        let video = video(&probe);
        assert_eq!(video.tier, Some(Tier::Main));
        assert_eq!((video.width, video.height), (Some(320), Some(240)));
        assert_eq!(video.pixel_format.as_deref(), Some("yuv420p"));
        assert_eq!(video.color_range, Some(ColorRange::Tv));
        assert_eq!(video.color_primaries, None);
        assert_eq!(video.sample_aspect_ratio, Rational::new(1, 1));
        assert_eq!(video.has_b_frames, Some(true));
        assert_eq!(video.interlaced, Some(false));
        // No pic_timing SEI: ffprobe prints no field order either.
        assert_eq!(video.field_order, None);
        assert_eq!(video.closed_captions, Some(false));
        assert_eq!(probe.state.frame_rate, Rational::new(25, 1));
        assert_eq!(probe.state.fixed_frame_rate, None);
        assert!(probe.done);
        assert_eq!(probe.parsed, [Some(ParsedPacket { repeat_pict: 0 })]);
        // Without the sample entry, the prefix is hvc1.
        let probe = hevc(HEVC_MAIN_CONFIG, HEVC_MAIN_PACKET, None);
        assert_eq!(
            probe.stream.codec_string.as_deref(),
            Some("hvc1.1.6.L60.90")
        );
    }

    // ffprobe: Main 10, yuv420p10le, bt2020nc, smpte2084, bt2020, and the
    // HDR side data.
    #[test]
    fn reads_hdr10() {
        let probe = hevc(HEVC_HDR10_CONFIG, HEVC_HDR10_PACKET, Some(b"hev1"));
        assert_eq!(probe.stream.profile.as_deref(), Some("Main 10"));
        assert_eq!(
            probe.stream.codec_string.as_deref(),
            Some("hev1.2.4.L60.90")
        );
        let video = video(&probe);
        assert_eq!(video.pixel_format.as_deref(), Some("yuv420p10le"));
        assert_eq!(video.color_transfer, Some("smpte2084"));
        let md = video.mastering_display.unwrap();
        assert_eq!(md.green, (0.265, 0.69));
        assert_eq!(md.max_luminance, 1000.0);
        let cll = video.content_light_level.unwrap();
        assert_eq!((cll.max_cll, cll.max_fall), (1000, 400));
        assert_eq!(video.hdr_formats, [HdrFormat::Hdr10]);
        // The HDR SEI of the hvcC box is read without packets.
        let config_only = testing::probe(
            "hevc",
            CodecConfig::Hevc(HEVC_HDR10_CONFIG.to_vec()),
            Framing::LengthPrefixed(4),
            None,
            &[],
        );
        assert!(
            config_only
                .stream
                .video()
                .unwrap()
                .mastering_display
                .is_some()
        );
    }

    // ffprobe: Main, level 93, 720x576, field_order tt.
    #[test]
    fn reads_field_order() {
        let probe = hevc(HEVC_TFF_CONFIG, HEVC_TFF_PACKET, None);
        assert_eq!(probe.stream.level.as_deref(), Some("3.1"));
        assert_eq!(
            probe.stream.codec_string.as_deref(),
            Some("hvc1.1.6.L93.40")
        );
        let video = video(&probe);
        assert_eq!(video.interlaced, Some(true));
        assert_eq!(video.field_order, Some(FieldOrder::Tt));
        assert_eq!(probe.state.frame_rate, Rational::new(50, 1));
    }

    #[test]
    fn finds_hdr10_plus() {
        let probe = hevc(HEVC_HDR10PLUS_CONFIG, HEVC_HDR10PLUS_PACKET, None);
        assert!(probe.state.video.hdr10_plus);
        assert_eq!(video(&probe).hdr_formats, [HdrFormat::Hdr10Plus]);
    }

    // ffprobe: color_transfer arib-std-b67 (from the SEI, not bt2020-10
    // from the VUI).
    #[test]
    fn applies_alternative_transfer() {
        let probe = hevc(HEVC_ATC_CONFIG, HEVC_ATC_PACKET, None);
        let video = video(&probe);
        assert_eq!(video.color_transfer, Some("arib-std-b67"));
        assert_eq!(video.hdr_formats, [HdrFormat::Hlg]);
    }

    // ffprobe: Rext, yuv422p10le.
    #[test]
    fn reads_range_extensions() {
        let probe = hevc(HEVC_MAIN422_10_CONFIG, HEVC_MAIN422_10_PACKET, None);
        assert_eq!(probe.stream.profile.as_deref(), Some("Rext"));
        assert_eq!(
            probe.stream.codec_string.as_deref(),
            Some("hvc1.4.10.L60.9D.8")
        );
        assert_eq!(video(&probe).pixel_format.as_deref(), Some("yuv422p10le"));
    }

    // ffprobe: level 120, 1920x1080 (cropped from 1088 lines).
    #[test]
    fn reads_conformance_window() {
        let probe = hevc(HEVC_CROP_CONFIG, HEVC_CROP_PACKET, None);
        assert_eq!(probe.stream.level.as_deref(), Some("4"));
        let video = video(&probe);
        assert_eq!((video.width, video.height), (Some(1920), Some(1080)));
        assert_eq!(probe.state.frame_rate, Rational::new(30000, 1001));
        // Annex B without a configuration gives the same values. The
        // packet of the HDR10+ stream has the parameter sets in band.
        let data = testing::to_annex_b(HEVC_HDR10PLUS_PACKET);
        let annex_b = testing::probe("hevc", CodecConfig::None, Framing::AnnexB, None, &[&data]);
        assert_eq!(annex_b.stream.video().unwrap().height, Some(240));
        assert!(annex_b.state.video.hdr10_plus);
    }

    #[test]
    fn rejects_huge_pictures() {
        // The SPS RBSP of HEVC_MAIN_CONFIG, without the NAL unit header and
        // the emulation prevention bytes. The coded size starts at bit 108:
        // ue(320) has 17 bits, and ue(240) has 15 bits.
        const SPS: &[u8] = &[
            0x01, 0x60, 0x00, 0x00, 0x00, 0x90, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3c, 0xa0,
            0x0a, 0x08, 0x0f, 0x16, 0x59, 0x59, 0xa4, 0x93, 0x2b, 0xc0, 0x5a, 0x02, 0x00, 0x00,
            0x00, 0x02, 0x00, 0x00, 0x00, 0x32, 0x10,
        ];
        /// The bits of `data`, as `pack` takes them.
        fn bits(data: &[u8]) -> String {
            data.iter().map(|byte| format!("{byte:08b}")).collect()
        }
        /// The bits of an Exp-Golomb code (`ue(v)`).
        fn ue(value: u64) -> String {
            let code = value + 1;
            let len = (u64::BITS - code.leading_zeros()) as usize;
            format!("{}{code:b}", "0".repeat(len - 1))
        }
        /// The SPS with the coded size `width`x`height`.
        fn sps(width: u64, height: u64) -> Vec<u8> {
            let template = bits(SPS);
            pack(&format!(
                "{}{}{}{}",
                &template[..108],
                ue(width),
                ue(height),
                &template[140..]
            ))
        }
        let sps_320 = parse_sps(&sps(320, 240)).unwrap();
        assert_eq!((sps_320.width, sps_320.height), (320, 240));
        assert_eq!(parse_sps(&sps(320, 240)), parse_sps(SPS));
        // The padded area of these sizes does not fit in 64 bits. FFmpeg
        // rejects a side above `INT32_MAX` (`av_image_check_size2`).
        let huge = u64::from(u32::MAX) - 127;
        assert_eq!(parse_sps(&sps(huge, huge)), None);
        assert_eq!(parse_sps(&sps(huge + 126, huge + 126)), None);
        assert_eq!(parse_sps(&sps(1 << 31, 1)), None);
    }

    #[test]
    fn reads_time_code_and_dolby_vision() {
        // num_clock_ts 1, clock_timestamp_flag 1, units_field_based 0,
        // counting_type 4, full 1, discontinuity 0, cnt_dropped 1,
        // n_frames 12, seconds 34, minutes 56, hours 1, time_offset_length 0.
        let payload = pack("01 1 0 00100 1 0 1 000001100 100010 111000 00001 00000");
        assert_eq!(parse_time_code(&payload).as_deref(), Some("01:56:34;12"));
        let mut sei = vec![0x4E, 0x01, 136, payload.len() as u8];
        sei.extend_from_slice(&payload);
        sei.push(0x80);
        let rpu = [0x7C, 0x01, 0x19, 0x08, 0x09];
        let mut packet = HEVC_MAIN_PACKET.to_vec();
        packet.extend_from_slice(&testing::length_prefixed(&[&rpu]));
        let mut with_sei = testing::length_prefixed(&[&sei]);
        with_sei.extend_from_slice(&packet);
        let probe = hevc(HEVC_MAIN_CONFIG, &with_sei, None);
        assert_eq!(probe.state.video.timecode.as_deref(), Some("01:56:34;12"));
        assert!(probe.state.video.dolby_vision_rpu);
        assert_eq!(video(&probe).hdr_formats, [HdrFormat::DolbyVision]);
    }

    #[test]
    fn reads_active_parameter_sets() {
        // active_video_parameter_set_id 0, self_contained_cvs_flag 0,
        // no_parameter_set_update_flag 0, num_sps_ids_minus1 0,
        // active_seq_parameter_set_id 1, and the stop bit: 0x02 0xA0.
        assert_eq!(active_sps(&pack("0000 0 0 1 010 10000")), Some(1));
        // num_sps_ids_minus1 16.
        assert_eq!(active_sps(&pack("0000 0 0 000010001 1")), None);
    }

    #[test]
    fn makes_codec_strings() {
        let ptl = Ptl {
            profile_space: 1,
            high_tier: true,
            profile_idc: 4,
            compatibility: 0x0800_0000,
            constraints: [0xB0, 0x00, 0x00, 0x23, 0x00, 0x00],
            level_idc: 153,
        };
        assert_eq!(codec_string("hvc1", &ptl), "hvc1.A4.10.H153.B0.0.0.23");
        assert_eq!(level_name(153), "5.1");
        assert_eq!(level_name(186), "6.2");
        assert_eq!(profile_name(9), Some("Scc"));
        assert_eq!(profile_name(5), None);
    }

    #[test]
    fn survives_malformed_input() {
        testing::mangle("hevc", CodecConfig::Hevc, HEVC_MAIN_CONFIG, HEVC_TFF_PACKET);
    }
}
