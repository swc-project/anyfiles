//! The VVC parser: the VvcDecoderConfigurationRecord and the SPS.
//!
//! The rules follow FFmpeg 7.0.2: `libavcodec/cbs_h266_syntax_template.c`
//! for the syntax and `libavcodec/vvc_parser.c` for the exported values.
//! FFmpeg 7.0.2 reads no SEI messages of VVC streams.

use super::nal;
use super::vui::{self, Vui};
use crate::codec::{CodecConfig, CodecState, Framing, ParsedPacket};
use crate::info::{ChromaSubsampling, Rational, Stream, Tier};
use crate::input::{BitReader, Reader};

/// The most packets that the first-packet step reads after the first SPS
/// when no picture comes.
const MAX_PACKETS: u32 = 64;

/// The NAL unit type of an SPS.
const SPS: u8 = 15;
/// The NAL unit type of a PPS.
const PPS: u8 = 16;

/// The general profile, tier, and level.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ptl {
    profile_idc: u8,
    high_tier: bool,
    level_idc: u8,
    /// The bytes from `ptl_frame_only_constraint_flag` to the end of
    /// `general_constraints_info()`.
    constraints: Vec<u8>,
    sub_profiles: Vec<u32>,
}

/// A sequence parameter set: the fields that the parser uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sps {
    id: u8,
    ptl: Option<Ptl>,
    chroma_format_idc: u8,
    /// `sps_pic_width_max_in_luma_samples` and
    /// `sps_pic_height_max_in_luma_samples`.
    max_size: (u64, u64),
    /// The conformance window in luma samples: left, right, top, bottom.
    window: [u64; 4],
    bit_depth: u8,
    max_sublayers_minus1: u8,
    /// `num_units_in_tick` and `time_scale`.
    timing: Option<(u32, u32)>,
    field_seq: bool,
    vui: Vui,
    /// `vui_progressive_source_flag` and `vui_interlaced_source_flag`.
    source: Option<(bool, bool)>,
}

/// The values of the applied SPS that the size of a PPS needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Applied {
    sps_id: u8,
    /// The maximum picture size.
    max_size: (u64, u64),
    /// The conformance window of the SPS in luma samples.
    window: [u64; 4],
    chroma_format_idc: u8,
}

/// The start of a PPS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PpsHead {
    sps_id: u8,
    /// The picture size in luma samples.
    size: (u64, u64),
    /// The conformance window in chroma units, when the PPS has one.
    window: Option<[u64; 4]>,
}

/// The state of the VVC parser of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct Context {
    /// The profile, tier, and level of the configuration record, or of the
    /// first SPS.
    ptl: Option<Ptl>,
    /// The SPS that has been applied.
    applied: Option<Applied>,
    /// The size of a PPS of the applied SPS has been applied.
    pps_applied: bool,
    /// The number of packets of the first-packet step.
    packets: u32,
}

/// `Ceil(Log2(value))`.
fn ceil_log2(value: u64) -> usize {
    if value <= 1 {
        0
    } else {
        (64 - (value - 1).leading_zeros()) as usize
    }
}

/// Reads `profile_tier_level(1, max_sublayers_minus1)`. The reader must
/// be at a byte boundary.
fn parse_ptl(r: &mut BitReader<'_>, max_sublayers_minus1: u8) -> Option<Ptl> {
    let profile_idc = r.u32(7)? as u8;
    let high_tier = r.flag()?;
    let level_idc = r.u32(8)? as u8;
    let start = r.position() / 8;
    let rest = r.rest_bytes();
    r.skip(2)?; // ptl_frame_only_constraint_flag, ptl_multilayer_enabled_flag
    if r.flag()? {
        r.skip(71)?;
        let additional = r.u32(8)?;
        r.skip(additional as usize)?;
    }
    r.byte_align();
    let constraints = rest.get(..r.position() / 8 - start)?.to_vec();
    let mut present = Vec::new();
    for _ in 0..max_sublayers_minus1 {
        present.push(r.flag()?);
    }
    r.byte_align();
    for &level in &present {
        if level {
            r.skip(8)?;
        }
    }
    let count = r.u32(8)?;
    let mut sub_profiles = Vec::new();
    for _ in 0..count {
        sub_profiles.push(r.u32(32)?);
    }
    Some(Ptl {
        profile_idc,
        high_tier,
        level_idc,
        constraints,
        sub_profiles,
    })
}

/// The SPS flags that `ref_pic_list_struct` needs.
#[derive(Clone, Copy, Debug)]
struct RplFlags {
    long_term: bool,
    inter_layer: bool,
    weighted: bool,
    poc_lsb_bits: usize,
}

/// Skips a `ref_pic_list_struct` of an SPS.
fn skip_ref_pic_list(r: &mut BitReader<'_>, flags: RplFlags) -> Option<()> {
    let entries = r.ue()?;
    if entries > 29 {
        return None;
    }
    let ltrp_in_header = flags.long_term && entries > 0 && r.flag()?;
    for i in 0..entries {
        let inter_layer = flags.inter_layer && r.flag()?;
        if inter_layer {
            r.ue()?; // ilrp_idx
            continue;
        }
        let short_term = !flags.long_term || r.flag()?;
        if short_term {
            let abs = r.ue()?;
            let value = if flags.weighted && i != 0 {
                abs
            } else {
                abs + 1
            };
            if value > 0 {
                r.skip(1)?; // strp_entry_sign_flag
            }
        } else if !ltrp_in_header {
            r.skip(flags.poc_lsb_bits)?;
        }
    }
    Some(())
}

/// Parses the RBSP of an SPS, after the NAL unit header.
pub(crate) fn parse_sps(rbsp: &[u8]) -> Option<Sps> {
    let mut r = BitReader::new(rbsp);
    let id = r.u32(4)? as u8;
    let vps_id = r.u32(4)?;
    let max_sublayers_minus1 = r.u32(3)? as u8;
    let chroma_format_idc = r.u32(2)? as u8;
    let ctb_log2 = r.u32(2)? + 5;
    if max_sublayers_minus1 > 6 {
        return None;
    }
    let ctb_size = 1u64 << ctb_log2;
    let ptl_dpb_hrd = r.flag()?;
    let ptl = if ptl_dpb_hrd {
        Some(parse_ptl(&mut r, max_sublayers_minus1)?)
    } else {
        None
    };
    r.skip(1)?; // sps_gdr_enabled_flag
    if r.flag()? {
        r.skip(1)?; // sps_res_change_in_clvs_allowed_flag
    }
    let width = r.ue()?;
    let height = r.ue()?;
    if width == 0 || height == 0 || width > 16888 || height > 16888 {
        return None;
    }
    let mut window = [0u64; 4];
    if r.flag()? {
        let (horizontal, vertical) = window_units(chroma_format_idc);
        for (i, value) in window.iter_mut().enumerate() {
            *value = r
                .ue()?
                .checked_mul(if i < 2 { horizontal } else { vertical })?;
        }
    }
    let width_ctbs = width.div_ceil(ctb_size);
    let height_ctbs = height.div_ceil(ctb_size);
    if r.flag()? {
        skip_subpic_info(&mut r, width, height, ctb_size, width_ctbs, height_ctbs)?;
    }
    let bit_depth = r.ue()?;
    if bit_depth > 8 {
        return None;
    }
    let qp_bd_offset = 6 * bit_depth as i64;
    r.skip(2)?; // entropy_coding_sync, entry_point_offsets_present
    let poc_lsb_bits = r.u32(4)? as usize + 4;
    if r.flag()? {
        r.ue()?; // sps_poc_msb_cycle_len_minus1
    }
    let extra_ph = r.u32(2)? as usize;
    r.skip(extra_ph * 8)?;
    let extra_sh = r.u32(2)? as usize;
    r.skip(extra_sh * 8)?;
    if ptl_dpb_hrd {
        let sublayer_info = max_sublayers_minus1 > 0 && r.flag()?;
        let start = if sublayer_info {
            0
        } else {
            max_sublayers_minus1
        };
        for _ in start..=max_sublayers_minus1 {
            r.ue()?;
            r.ue()?;
            r.ue()?;
        }
    }
    r.ue()?; // sps_log2_min_luma_coding_block_size_minus2
    r.skip(1)?; // sps_partition_constraints_override_enabled_flag
    r.ue()?; // sps_log2_diff_min_qt_min_cb_intra_slice_luma
    if r.ue()? != 0 {
        r.ue()?;
        r.ue()?;
    }
    let dual_tree = chroma_format_idc != 0 && r.flag()?;
    if dual_tree {
        r.ue()?;
        if r.ue()? != 0 {
            r.ue()?;
            r.ue()?;
        }
    }
    r.ue()?; // sps_log2_diff_min_qt_min_cb_inter_slice
    if r.ue()? != 0 {
        r.ue()?;
        r.ue()?;
    }
    let transform_64 = ctb_size > 32 && r.flag()?;
    let transform_skip = r.flag()?;
    if transform_skip {
        r.ue()?;
        r.skip(1)?; // sps_bdpcm_enabled_flag
    }
    if r.flag()? {
        r.skip(2)?; // explicit MTS flags
    }
    let lfnst = r.flag()?;
    if chroma_format_idc != 0 {
        let joint_cbcr = r.flag()?;
        let same_table = r.flag()?;
        let tables = if same_table {
            1
        } else if joint_cbcr {
            3
        } else {
            2
        };
        for _ in 0..tables {
            let start = r.se()?;
            let points = r.ue()?;
            if !(-26 - qp_bd_offset..=36).contains(&start) || points as i64 > 36 - start {
                return None;
            }
            for _ in 0..=points {
                r.ue()?;
                r.ue()?;
            }
        }
    }
    r.skip(1)?; // sps_sao_enabled_flag
    let alf = r.flag()?;
    if alf && chroma_format_idc != 0 {
        r.skip(1)?; // sps_ccalf_enabled_flag
    }
    r.skip(1)?; // sps_lmcs_enabled_flag
    let weighted_pred = r.flag()?;
    let weighted_bipred = r.flag()?;
    let long_term = r.flag()?;
    let inter_layer = vps_id > 0 && r.flag()?;
    r.skip(1)?; // sps_idr_rpl_present_flag
    let rpl1_same = r.flag()?;
    let flags = RplFlags {
        long_term,
        inter_layer,
        weighted: weighted_pred || weighted_bipred,
        poc_lsb_bits,
    };
    for _ in 0..if rpl1_same { 1 } else { 2 } {
        let lists = r.ue()?;
        if lists > 64 {
            return None;
        }
        for _ in 0..lists {
            skip_ref_pic_list(&mut r, flags)?;
        }
    }
    r.skip(1)?; // sps_ref_wraparound_enabled_flag
    if r.flag()? {
        r.skip(1)?; // sps_sbtmvp_enabled_flag
    }
    let amvr = r.flag()?;
    if r.flag()? {
        r.skip(1)?; // sps_bdof_control_present_in_ph_flag
    }
    r.skip(1)?; // sps_smvd_enabled_flag
    if r.flag()? {
        r.skip(1)?; // sps_dmvr_control_present_in_ph_flag
    }
    if r.flag()? {
        r.skip(1)?; // sps_mmvd_fullpel_only_enabled_flag
    }
    let six_minus_merge = r.ue()?;
    if six_minus_merge > 5 {
        return None;
    }
    let max_merge = 6 - six_minus_merge;
    r.skip(1)?; // sps_sbt_enabled_flag
    if r.flag()? {
        r.ue()?; // sps_five_minus_max_num_subblock_merge_cand
        r.skip(1)?; // sps_6param_affine_enabled_flag
        if amvr {
            r.skip(1)?; // sps_affine_amvr_enabled_flag
        }
        if r.flag()? {
            r.skip(1)?; // sps_prof_control_present_in_ph_flag
        }
    }
    r.skip(2)?; // sps_bcw_enabled_flag, sps_ciip_enabled_flag
    if max_merge >= 2 && r.flag()? && max_merge >= 3 {
        r.ue()?;
    }
    r.ue()?; // sps_log2_parallel_merge_level_minus2
    r.skip(3)?; // isp, mrl, mip
    if chroma_format_idc != 0 {
        r.skip(1)?; // sps_cclm_enabled_flag
    }
    if chroma_format_idc == 1 {
        r.skip(2)?; // chroma collocated flags
    }
    let palette = r.flag()?;
    let act = chroma_format_idc == 3 && !transform_64 && r.flag()?;
    if transform_skip || palette {
        r.ue()?; // sps_min_qp_prime_ts
    }
    if r.flag()? {
        r.ue()?; // sps_six_minus_max_num_ibc_merge_cand
    }
    if r.flag()? {
        let intervals = r.u32(2)? + 1;
        r.se()?;
        for _ in 0..intervals {
            r.se()?;
            r.ue()?;
        }
    }
    let explicit_scaling = r.flag()?;
    if lfnst && explicit_scaling {
        r.skip(1)?;
    }
    if act && explicit_scaling && r.flag()? {
        r.skip(1)?;
    }
    r.skip(2)?; // dep_quant, sign_data_hiding
    if r.flag()? && r.flag()? {
        for _ in 0..2 {
            let count = r.ue()?;
            if count > 3 {
                return None;
            }
            for _ in 0..count {
                r.ue()?;
            }
        }
    }
    let mut timing = None;
    if ptl_dpb_hrd && r.flag()? {
        timing = Some(skip_timing_hrd(&mut r, max_sublayers_minus1)?);
    }
    let field_seq = r.flag()?;
    let mut sps = Sps {
        id,
        ptl,
        chroma_format_idc,
        max_size: (width, height),
        window,
        bit_depth: bit_depth as u8 + 8,
        max_sublayers_minus1,
        timing,
        field_seq,
        ..Sps::default()
    };
    if r.flag()? {
        r.ue()?; // sps_vui_payload_size_minus1
        r.byte_align();
        parse_vui(&mut r, &mut sps)?;
    }
    Some(sps)
}

/// The size of a picture after the conformance window, or the whole
/// picture when the window is invalid.
fn cropped((width, height): (u64, u64), [left, right, top, bottom]: [u64; 4]) -> (u32, u32) {
    let (w, h) = if left.saturating_add(right) < width && top.saturating_add(bottom) < height {
        (width - left - right, height - top - bottom)
    } else {
        (width, height)
    };
    (u32::try_from(w).unwrap_or(0), u32::try_from(h).unwrap_or(0))
}

/// The conformance window units of `chroma_format_idc`: `SubWidthC` and
/// `SubHeightC`.
fn window_units(chroma_format_idc: u8) -> (u64, u64) {
    (
        if matches!(chroma_format_idc, 1 | 2) {
            2
        } else {
            1
        },
        if chroma_format_idc == 1 { 2 } else { 1 },
    )
}

/// Parses the start of the RBSP of a PPS: the SPS ID, the picture size,
/// and the conformance window in chroma units.
fn parse_pps(rbsp: &[u8]) -> Option<PpsHead> {
    let mut r = BitReader::new(rbsp);
    r.skip(6)?; // pps_pic_parameter_set_id
    let sps_id = r.u32(4)? as u8;
    r.skip(1)?; // pps_mixed_nalu_types_in_pic_flag
    let size = (r.ue()?, r.ue()?);
    let window = if r.flag()? {
        Some([r.ue()?, r.ue()?, r.ue()?, r.ue()?])
    } else {
        None
    };
    Some(PpsHead {
        sps_id,
        size,
        window,
    })
}

/// Skips the subpicture information of an SPS.
fn skip_subpic_info(
    r: &mut BitReader<'_>,
    width: u64,
    height: u64,
    ctb_size: u64,
    width_ctbs: u64,
    height_ctbs: u64,
) -> Option<()> {
    let count = r.ue()?;
    if count > 599 {
        return None;
    }
    let (independent, same_size) = if count > 0 {
        (r.flag()?, r.flag()?)
    } else {
        (true, false)
    };
    if count > 0 {
        let wlen = ceil_log2(width_ctbs);
        let hlen = ceil_log2(height_ctbs);
        let wide = width > ctb_size;
        let tall = height > ctb_size;
        if wide {
            r.skip(wlen)?;
        }
        if tall {
            r.skip(hlen)?;
        }
        if !independent {
            r.skip(2)?;
        }
        for i in 1..=count {
            if !same_size {
                if wide {
                    r.skip(wlen)?;
                }
                if tall {
                    r.skip(hlen)?;
                }
                if i < count && wide {
                    r.skip(wlen)?;
                }
                if i < count && tall {
                    r.skip(hlen)?;
                }
            }
            if !independent {
                r.skip(2)?;
            }
        }
    }
    let id_len = r.ue()?;
    if id_len > 15 {
        return None;
    }
    if r.flag()? && r.flag()? {
        for _ in 0..=count {
            r.skip(id_len as usize + 1)?;
        }
    }
    Some(())
}

/// Reads `general_timing_hrd_parameters` and skips
/// `ols_timing_hrd_parameters`. Returns `num_units_in_tick` and
/// `time_scale`.
fn skip_timing_hrd(r: &mut BitReader<'_>, max_sublayers_minus1: u8) -> Option<(u32, u32)> {
    let num_units_in_tick = r.u32(32)?;
    let time_scale = r.u32(32)?;
    let nal = r.flag()?;
    let vcl = r.flag()?;
    let mut du = false;
    let mut cpb_count = 0;
    if nal || vcl {
        r.skip(1)?; // general_same_pic_timing_in_all_ols_flag
        du = r.flag()?;
        if du {
            r.skip(8)?;
        }
        r.skip(8)?;
        if du {
            r.skip(4)?;
        }
        cpb_count = r.ue()?;
        if cpb_count > 31 {
            return None;
        }
    }
    let sublayer_cpb = max_sublayers_minus1 > 0 && r.flag()?;
    let first = if sublayer_cpb {
        0
    } else {
        max_sublayers_minus1
    };
    for _ in first..=max_sublayers_minus1 {
        let fixed_general = r.flag()?;
        let fixed_within = fixed_general || r.flag()?;
        if fixed_within {
            r.ue()?; // elemental_duration_in_tc_minus1
        } else if (nal || vcl) && cpb_count == 0 {
            r.skip(1)?; // low_delay_hrd_flag
        }
        for present in [nal, vcl] {
            if present {
                for _ in 0..=cpb_count {
                    r.ue()?;
                    r.ue()?;
                    if du {
                        r.ue()?;
                        r.ue()?;
                    }
                    r.skip(1)?;
                }
            }
        }
    }
    Some((num_units_in_tick, time_scale))
}

/// Reads `vui_parameters`, up to the color description.
fn parse_vui(r: &mut BitReader<'_>, sps: &mut Sps) -> Option<()> {
    let progressive = r.flag()?;
    let interlaced = r.flag()?;
    sps.source = Some((progressive, interlaced));
    r.skip(2)?; // non_packed, non_projected
    if r.flag()? {
        r.skip(1)?; // vui_aspect_ratio_constant_flag
        let idc = r.u32(8)? as u8;
        let (width, height) = if idc == 255 {
            (r.u32(16)?, r.u32(16)?)
        } else {
            (0, 0)
        };
        sps.vui.sar = vui::sar(idc, width, height);
    }
    if r.flag()? {
        r.skip(1)?; // vui_overscan_appropriate_flag
    }
    if r.flag()? {
        let colour = [r.u32(8)? as u8, r.u32(8)? as u8, r.u32(8)? as u8];
        sps.vui.colour = Some(colour);
        sps.vui.full_range = Some(r.flag()?);
    }
    Some(())
}

/// The FFmpeg profile name.
fn profile_name(profile_idc: u8) -> Option<&'static str> {
    Some(match profile_idc {
        1 => "Main 10",
        33 => "Main 10 4:4:4",
        _ => return None,
    })
}

/// The level as text: `general_level_idc` = major × 16 + minor × 3, for
/// example `"5.1"` for 83 and `"4"` for 64.
fn level_name(level_idc: u8) -> String {
    match (level_idc % 16) / 3 {
        0 => format!("{}", level_idc / 16),
        minor => format!("{}.{minor}", level_idc / 16),
    }
}

/// Writes the profile, tier, and level.
fn apply_ptl(stream: &mut Stream, ptl: &Ptl) {
    // ffprobe prints the number of a profile without a name.
    stream.profile = Some(
        profile_name(ptl.profile_idc).map_or_else(|| ptl.profile_idc.to_string(), str::to_owned),
    );
    stream.level = Some(level_name(ptl.level_idc));
    stream.level_idc = Some(i32::from(ptl.level_idc));
    if let Some(video) = stream.video_mut() {
        video.tier = Some(if ptl.high_tier {
            Tier::High
        } else {
            Tier::Main
        });
    }
}

/// The chroma subsampling of `chroma_format_idc`.
fn chroma(chroma_format_idc: u8) -> ChromaSubsampling {
    match chroma_format_idc {
        0 => ChromaSubsampling::Yuv400,
        2 => ChromaSubsampling::Yuv422,
        3 => ChromaSubsampling::Yuv444,
        _ => ChromaSubsampling::Yuv420,
    }
}

/// Writes the values of an SPS to the stream and the codec state
/// (`set_parser_ctx` of the FFmpeg VVC parser).
fn apply_sps(stream: &mut Stream, state: &mut CodecState, sps: &Sps) {
    if let Some(ptl) = &sps.ptl {
        apply_ptl(stream, ptl);
    }
    if let Some((num_units_in_tick, time_scale)) = sps.timing
        && num_units_in_tick != 0
        && time_scale != 0
    {
        state.frame_rate = Rational::new(i64::from(time_scale), i64::from(num_units_in_tick));
    }
    let Some(video) = stream.video_mut() else {
        return;
    };
    let (width, height) = cropped(sps.max_size, sps.window);
    video.width = Some(width);
    video.height = Some(height);
    video.bit_depth = Some(sps.bit_depth);
    video.chroma_subsampling = Some(chroma(sps.chroma_format_idc));
    sps.vui.apply(video);
    video.has_b_frames = Some(sps.max_sublayers_minus1 > 0);
    video.interlaced = match sps.source {
        _ if sps.field_seq => Some(true),
        Some((progressive, interlaced)) if progressive != interlaced => Some(interlaced),
        _ => video.interlaced,
    };
}

/// Parses an SPS NAL unit, keeps its profile, and applies it when no SPS
/// has been applied.
fn sps_unit(stream: &mut Stream, state: &mut CodecState, unit: &[u8]) {
    let rbsp = nal::unescape(unit, nal::MAX_UNIT);
    let Some(sps) = rbsp.get(2..).and_then(parse_sps) else {
        return;
    };
    let ctx = state.video.vvc.get_or_insert_default();
    if ctx.ptl.is_none() {
        ctx.ptl = sps.ptl.clone();
    }
    if ctx.applied.is_some() {
        return;
    }
    ctx.applied = Some(Applied {
        sps_id: sps.id,
        max_size: sps.max_size,
        window: sps.window,
        chroma_format_idc: sps.chroma_format_idc,
    });
    apply_sps(stream, state, &sps);
}

/// Parses a PPS NAL unit. The first PPS of the applied SPS gives the size
/// of the pictures, as the FFmpeg VVC parser takes it from the PPS.
fn pps_unit(stream: &mut Stream, state: &mut CodecState, unit: &[u8]) {
    let Some(ctx) = state.video.vvc.as_mut() else {
        return;
    };
    let Some(Applied {
        sps_id,
        max_size,
        window: sps_window,
        chroma_format_idc,
    }) = ctx.applied
    else {
        return;
    };
    if ctx.pps_applied {
        return;
    }
    let rbsp = nal::unescape(unit, nal::MAX_SLICE_HEADER);
    let Some(PpsHead {
        sps_id: id,
        size,
        window,
    }) = rbsp.get(2..).and_then(parse_pps)
    else {
        return;
    };
    if id != sps_id || size.0 == 0 || size.1 == 0 || size.0 > max_size.0 || size.1 > max_size.1 {
        return;
    }
    ctx.pps_applied = true;
    let window = match window {
        Some(offsets) => {
            let (horizontal, vertical) = window_units(chroma_format_idc);
            let units = [horizontal, horizontal, vertical, vertical];
            let mut out = [0u64; 4];
            for ((out, offset), unit) in out.iter_mut().zip(offsets).zip(units) {
                *out = offset.saturating_mul(unit);
            }
            out
        }
        // The PPS window is inferred from the SPS for the maximum size.
        None if size == max_size => sps_window,
        None => [0; 4],
    };
    let (width, height) = cropped(size, window);
    if let Some(video) = stream.video_mut()
        && width > 0
        && height > 0
    {
        video.width = Some(width);
        video.height = Some(height);
    }
}

/// The NAL unit type of a VVC NAL unit.
fn nal_type(unit: &[u8]) -> Option<u8> {
    unit.get(1).map(|b| b >> 3)
}

/// Applies the codec configuration of a VVC stream: the VvcDecoder
/// ConfigurationRecord, after the version and flags.
pub(crate) fn apply_config(stream: &mut Stream, state: &mut CodecState) {
    let CodecConfig::Vvc(record) = &state.config else {
        return;
    };
    let record = record.clone();
    let mut units = Vec::new();
    let header = parse_record(&record, &mut units);
    if let Some((ptl, chroma_format_idc, bit_depth, width, height)) = header {
        apply_ptl(stream, &ptl);
        state.video.vvc.get_or_insert_default().ptl = Some(ptl);
        if let Some(video) = stream.video_mut() {
            video.chroma_subsampling = Some(chroma(chroma_format_idc));
            video.bit_depth = Some(bit_depth);
            if width > 0 && height > 0 {
                video.width = Some(width);
                video.height = Some(height);
            }
        }
    }
    for unit in units {
        match nal_type(unit) {
            Some(SPS) => sps_unit(stream, state, unit),
            Some(PPS) => pps_unit(stream, state, unit),
            _ => {}
        }
    }
}

/// The values of the header of a VvcDecoderConfigurationRecord: the PTL,
/// `chroma_format_idc`, the bit depth, and the maximum picture size.
type RecordHeader = (Ptl, u8, u8, u32, u32);

/// Parses a VvcDecoderConfigurationRecord. Adds its NAL units to `units`.
/// Returns the header values when the record has a PTL.
fn parse_record<'a>(record: &'a [u8], units: &mut Vec<&'a [u8]>) -> Option<RecordHeader> {
    if nal::starts_with_start_code(record) {
        units.extend(nal::units(record, Framing::AnnexB));
        return None;
    }
    let mut r = Reader::new(record);
    let ptl_present = r.u8()? & 1 != 0;
    let mut header = None;
    if ptl_present {
        let bits = r.u16_be()?;
        let num_sublayers = ((bits >> 4) & 7) as u8;
        let chroma_format_idc = (bits & 3) as u8;
        let bit_depth = (r.u8()? >> 5) + 8;
        let constraint_bytes = usize::from(r.u8()? & 0x3F);
        let byte = r.u8()?;
        let level_idc = r.u8()?;
        let constraints = r.bytes(constraint_bytes)?.to_vec();
        if num_sublayers > 1 {
            let flags = r.u8()?;
            let present = (0..num_sublayers - 1)
                .filter(|i| flags & (0x80 >> i) != 0)
                .count();
            r.skip(present)?;
        }
        let count = r.u8()?;
        let mut sub_profiles = Vec::new();
        for _ in 0..count {
            sub_profiles.push(r.u32_be()?);
        }
        let width = u32::from(r.u16_be()?);
        let height = u32::from(r.u16_be()?);
        r.skip(2)?; // avg_frame_rate
        let ptl = Ptl {
            profile_idc: byte >> 1,
            high_tier: byte & 1 != 0,
            level_idc,
            constraints,
            sub_profiles,
        };
        header = Some((ptl, chroma_format_idc, bit_depth, width, height));
    }
    // A record that ends early still gives its header.
    let _ = (|| -> Option<()> {
        let arrays = r.u8()?;
        for _ in 0..arrays {
            let kind = r.u8()? & 0x1F;
            // DCI (13) and OPI (12) arrays have one NAL unit and no count.
            let count = if matches!(kind, 12 | 13) {
                1
            } else {
                r.u16_be()?
            };
            for _ in 0..count {
                let len = usize::from(r.u16_be()?);
                units.push(r.bytes(len)?);
            }
        }
        Some(())
    })();
    header
}

/// Parses one packet of the first-packet step. Returns `true` when the
/// stream needs no more packets.
pub(crate) fn inspect_packet(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> bool {
    let framing = state.framing;
    if let Some(video) = stream.video_mut() {
        // FFmpeg 7.0.2 reads no captions of VVC streams.
        video.closed_captions.get_or_insert(false);
    }
    let mut vcl = false;
    for unit in nal::units(data, framing) {
        match nal_type(unit) {
            Some(SPS) => sps_unit(stream, state, unit),
            Some(PPS) => pps_unit(stream, state, unit),
            Some(0..=11) => vcl = true,
            _ => {}
        }
    }
    let ctx = state.video.vvc.get_or_insert_default();
    ctx.packets += 1;
    if ctx.applied.is_none() {
        ctx.packets = 0;
        return false;
    }
    vcl || ctx.packets >= MAX_PACKETS
}

/// Returns what the FFmpeg VVC parser reports for a packet. It sets no
/// `repeat_pict`.
pub(crate) fn parse_packet(
    _stream: &Stream,
    _state: &mut CodecState,
    _data: &[u8],
) -> Option<ParsedPacket> {
    Some(ParsedPacket { repeat_pict: 0 })
}

/// Fills the codec string of ISO/IEC 14496-15 Annex E:
/// `vvc1.<profile>.<tier><level>`, then `.C<constraints>` in base32 when
/// a constraint bit is set, then `.S<sub-profiles>`.
pub(crate) fn finish(stream: &mut Stream, state: &CodecState) {
    let Some(ptl) = state.video.vvc.as_ref().and_then(|c| c.ptl.as_ref()) else {
        return;
    };
    let prefix = match state.sample_entry.as_ref() {
        Some(b"vvi1") => "vvi1",
        _ => "vvc1",
    };
    stream.codec_string = Some(codec_string(prefix, ptl));
}

/// Makes the codec string of `ptl`.
fn codec_string(prefix: &str, ptl: &Ptl) -> String {
    let tier = if ptl.high_tier { 'H' } else { 'L' };
    let mut out = format!("{prefix}.{}.{tier}{}", ptl.profile_idc, ptl.level_idc);
    let len = ptl
        .constraints
        .iter()
        .rposition(|&b| b != 0)
        .map_or(0, |i| i + 1);
    if len > 0 {
        out.push_str(".C");
        out.push_str(&base32(&ptl.constraints[..len]));
    }
    if !ptl.sub_profiles.is_empty() {
        let list: Vec<String> = ptl.sub_profiles.iter().map(|p| format!("{p:X}")).collect();
        out.push_str(".S");
        out.push_str(&list.join("+"));
    }
    out
}

/// Encodes bytes in base32 (RFC 4648) without padding.
fn base32(data: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let mut buffer = 0u32;
    let mut bits = 0;
    for &byte in data {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHABET[((buffer >> bits) & 31) as usize]));
        }
    }
    if bits > 0 {
        out.push(char::from(ALPHABET[((buffer << (5 - bits)) & 31) as usize]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::video::testing::{self, Probe, probe};
    use crate::info::{ColorRange, VideoDetails};

    // The first SPS and PPS of VVC conformance bitstreams (JVET, from the
    // FFmpeg FATE suite `vvc-conformance`), in Annex B form.
    const HRD_A_3: &[u8] = &[
        0x00, 0x00, 0x00, 0x01, 0x00, 0x79, 0x00, 0x8d, 0x02, 0x23, 0x80, 0x00, 0x00, 0xc0, 0x1a,
        0x10, 0x1e, 0x23, 0x50, 0x03, 0x17, 0xa2, 0x37, 0x44, 0x23, 0x44, 0x29, 0x32, 0x37, 0x09,
        0xb2, 0xb1, 0x82, 0x04, 0x13, 0xc0, 0x15, 0x20, 0x42, 0x10, 0x88, 0x31, 0x11, 0x16, 0x48,
        0x8b, 0x51, 0x17, 0xa3, 0xd5, 0xa9, 0x2f, 0x24, 0x9a, 0x92, 0xc9, 0x11, 0x6a, 0x22, 0xf1,
        0x12, 0x6a, 0x22, 0x45, 0x24, 0x44, 0x99, 0x22, 0x25, 0xd4, 0x91, 0x14, 0x10, 0xb1, 0x10,
        0x81, 0x92, 0x20, 0xd4, 0x80, 0xab, 0x08, 0x42, 0x16, 0x20, 0x10, 0xb2, 0x04, 0x08, 0x84,
        0x08, 0x16, 0x42, 0x04, 0x09, 0x10, 0x20, 0xd0, 0x40, 0x92, 0x08, 0x38, 0x41, 0x90, 0x22,
        0xd0, 0x82, 0x48, 0x43, 0x88, 0x68, 0x4b, 0x91, 0xca, 0x82, 0x16, 0x20, 0x10, 0xb2, 0x04,
        0x08, 0x84, 0x08, 0x3f, 0xff, 0xfe, 0xbf, 0x18, 0x90, 0x00, 0x83, 0xd6, 0x00, 0x19, 0xbf,
        0xcc, 0x0e, 0x13, 0xf0, 0x01, 0x86, 0xa0, 0x03, 0x0d, 0x40, 0x03, 0x0d, 0x40, 0x06, 0x1a,
        0xb0, 0x01, 0x86, 0xa0, 0x03, 0x0d, 0x40, 0x03, 0x0d, 0x40, 0x06, 0x1a, 0xb0, 0x01, 0x86,
        0xa0, 0x03, 0x0d, 0x40, 0x03, 0x0d, 0x40, 0x06, 0x1a, 0xb0, 0x01, 0x86, 0xa0, 0x03, 0x0d,
        0x40, 0x03, 0x0d, 0x40, 0x06, 0x1a, 0xb0, 0x01, 0x86, 0xa0, 0x03, 0x0d, 0x40, 0x03, 0x0d,
        0x40, 0x06, 0x1a, 0x98, 0x00, 0x40, 0x00, 0x00, 0x00, 0x01, 0x00, 0x81, 0x00, 0x00, 0x1a,
        0x10, 0x1e, 0x22, 0xa4, 0x01, 0x0f, 0xb0, 0x20,
    ];
    const FIELD_A_4: &[u8] = &[
        0x00, 0x00, 0x00, 0x01, 0x00, 0x79, 0x00, 0x8d, 0x02, 0x33, 0x00, 0x00, 0x03, 0x00, 0xc0,
        0x0b, 0x44, 0x07, 0x88, 0xd4, 0x00, 0x60, 0x9e, 0x88, 0xdd, 0x10, 0x8d, 0x10, 0xa4, 0xc8,
        0xdc, 0x26, 0xca, 0xc6, 0x08, 0x10, 0x4f, 0x00, 0x2a, 0x28, 0x20, 0xe3, 0xf9, 0x83, 0xfc,
        0x7f, 0x06, 0x22, 0x8f, 0xe3, 0xf9, 0xb1, 0xfc, 0x7f, 0x29, 0xf8, 0xfe, 0x6c, 0xfc, 0x7f,
        0x2b, 0xe3, 0xf9, 0xb7, 0xc7, 0xf2, 0xf9, 0x11, 0xbf, 0x22, 0x2f, 0xbe, 0x6f, 0xdf, 0x2b,
        0xe7, 0xe6, 0xdf, 0x3f, 0x2f, 0x9f, 0x9b, 0xf3, 0xf3, 0xfb, 0xe7, 0xe2, 0x3f, 0x7c, 0xfc,
        0xa7, 0xe3, 0xf9, 0xb3, 0xf1, 0xfc, 0xaf, 0x8f, 0xe6, 0xdf, 0x1f, 0xcb, 0xe3, 0xf9, 0xbf,
        0x1f, 0xcf, 0xef, 0x8f, 0xe2, 0x3f, 0x7c, 0x7f, 0x3b, 0xe7, 0xe3, 0xf8, 0x8d, 0xf3, 0xf1,
        0xfc, 0xfe, 0x7e, 0x3f, 0x88, 0xfc, 0xfc, 0x7f, 0x13, 0xef, 0x9f, 0x8f, 0xe2, 0xbf, 0x7c,
        0xfc, 0x7f, 0x60, 0x83, 0x90, 0x3f, 0xc1, 0x08, 0xa3, 0xf8, 0x20, 0x45, 0xc7, 0xf0, 0x40,
        0x29, 0xf8, 0x45, 0x97, 0x3f, 0x08, 0x8a, 0xf8, 0x96, 0x5d, 0xf1, 0x25, 0x82, 0xa2, 0x82,
        0x0e, 0x3f, 0x9a, 0x04, 0x1c, 0x7f, 0x28, 0x41, 0x02, 0x0e, 0x51, 0xe8, 0x10, 0x72, 0x88,
        0x43, 0xd1, 0x4e, 0x87, 0xa3, 0x91, 0x1d, 0x0f, 0x47, 0x68, 0xe8, 0x7a, 0x12, 0x93, 0x47,
        0x43, 0xd0, 0x9a, 0x68, 0xe8, 0x7a, 0x3a, 0x47, 0x43, 0xd1, 0xe8, 0xe8, 0x7a, 0x29, 0x10,
        0xf4, 0x56, 0x87, 0xa3, 0xa4, 0xd0, 0xf4, 0x7a, 0x68, 0x7a, 0x2a, 0x43, 0xd1, 0x68, 0x7a,
        0x28, 0x84, 0x10, 0xe5, 0x3a, 0x08, 0x72, 0x91, 0x1d, 0x15, 0xa3, 0xa3, 0xa4, 0xd1, 0xd1,
        0xe9, 0xa3, 0xa2, 0xa4, 0x74, 0x5a, 0x3a, 0x29, 0x10, 0x8e, 0x56, 0x84, 0x72, 0xa4, 0xd1,
        0x69, 0xa2, 0xa4, 0x4e, 0x5a, 0x27, 0x60, 0x83, 0x92, 0x04, 0x1c, 0xa1, 0x04, 0x08, 0x39,
        0x87, 0xa0, 0x8c, 0x7f, 0x28, 0x84, 0x3d, 0x18, 0xe8, 0x7a, 0x0c, 0xce, 0x44, 0x74, 0x3d,
        0x08, 0x68, 0xe8, 0x7a, 0x0e, 0xd6, 0xff, 0xff, 0xfa, 0xfc, 0x62, 0x33, 0x80, 0x4c, 0x06,
        0x80, 0x80, 0x80, 0xac, 0xb0, 0x40, 0x00, 0x00, 0x00, 0x01, 0x00, 0x81, 0x00, 0x00, 0x0b,
        0x44, 0x07, 0x88, 0xa4, 0x20, 0x05, 0x9e, 0xc0, 0x80,
    ];
    const CROP_B_4: &[u8] = &[
        0x00, 0x00, 0x00, 0x01, 0x00, 0x79, 0x00, 0x9d, 0x42, 0x43, 0x80, 0x00, 0x00, 0xc0, 0x07,
        0x81, 0x00, 0x21, 0xcc, 0x02, 0x7c, 0x01, 0x44, 0x01, 0x64, 0x02, 0xe0, 0xd4, 0x04, 0x99,
        0x14, 0xae, 0x62, 0x4c, 0x5e, 0x88, 0xde, 0x42, 0x91, 0x10, 0xa4, 0xc9, 0xdf, 0xaf, 0x00,
        0x54, 0x81, 0x08, 0x42, 0x20, 0xc4, 0x44, 0x59, 0x22, 0x2d, 0x44, 0x5e, 0x8f, 0x56, 0xa4,
        0xbc, 0x92, 0x6a, 0x4b, 0x24, 0x45, 0xa8, 0x8b, 0xc4, 0x49, 0xa8, 0x89, 0x14, 0x91, 0x12,
        0x64, 0x88, 0x97, 0x52, 0x44, 0x50, 0x42, 0xc4, 0x42, 0x06, 0x48, 0x83, 0x52, 0x02, 0xac,
        0x21, 0x08, 0x58, 0x80, 0x42, 0xc8, 0x10, 0x22, 0x10, 0x20, 0x59, 0x08, 0x10, 0x24, 0x40,
        0x83, 0x41, 0x02, 0x48, 0x20, 0xe1, 0x06, 0x40, 0x8b, 0x42, 0x09, 0x21, 0x0e, 0x21, 0xa1,
        0x2e, 0x47, 0x2a, 0x08, 0x58, 0x80, 0x42, 0xc8, 0x10, 0x22, 0x10, 0x20, 0xff, 0xff, 0xfa,
        0xfa, 0x20, 0x40, 0x00, 0x00, 0x00, 0x01, 0x00, 0x81, 0x00, 0x00, 0x07, 0x81, 0x00, 0x21,
        0xc8, 0xa9, 0x01, 0x9e, 0xc0, 0x80,
    ];
    const RPR_A_4: &[u8] = &[
        0x00, 0x00, 0x00, 0x01, 0x00, 0x79, 0x00, 0x0d, 0x02, 0x40, 0x80, 0x00, 0xe0, 0x06, 0x81,
        0x00, 0x78, 0x23, 0x50, 0x05, 0xf4, 0x46, 0xe8, 0x84, 0x68, 0x85, 0x26, 0x46, 0x61, 0x36,
        0x56, 0x30, 0x40, 0x82, 0x78, 0x43, 0x45, 0xc4, 0x44, 0x44, 0x4b, 0xe2, 0x22, 0x25, 0xd4,
        0x44, 0x44, 0xbb, 0x88, 0x88, 0x97, 0x24, 0x44, 0x44, 0xb9, 0x62, 0x22, 0x25, 0xcd, 0x11,
        0x11, 0x2e, 0x78, 0x88, 0x8a, 0xdf, 0x93, 0xf2, 0xff, 0x97, 0xf5, 0x2f, 0xee, 0x5f, 0xc9,
        0x2f, 0xe5, 0x97, 0xf3, 0x4b, 0xf9, 0xe5, 0xfc, 0x44, 0xbe, 0xa2, 0x25, 0xf7, 0x11, 0x2f,
        0x92, 0x22, 0x5f, 0x2c, 0x44, 0xbe, 0x68, 0x89, 0x7c, 0xf1, 0x17, 0x1f, 0xdf, 0x5d, 0x8c,
        0x40, 0x80, 0x00, 0x00, 0x00, 0x01, 0x00, 0x81, 0x00, 0x00, 0x0d, 0x04, 0x03, 0xc2, 0x29,
        0x08, 0x01, 0x67, 0xb0, 0x20,
    ];

    fn annex_b(data: &[u8]) -> Probe {
        probe("vvc", CodecConfig::None, Framing::AnnexB, None, &[data])
    }

    fn video(probe: &Probe) -> &VideoDetails {
        probe.stream.video().unwrap()
    }

    // ffprobe -strict -2: Main 10, level 35, 416x240, yuv420p10le,
    // has_b_frames 2, r_frame_rate 50/1.
    #[test]
    fn reads_timing() {
        let probe = annex_b(HRD_A_3);
        assert_eq!(probe.stream.profile.as_deref(), Some("Main 10"));
        assert_eq!(probe.stream.level.as_deref(), Some("2.1"));
        assert_eq!(probe.stream.level_idc, Some(35));
        assert_eq!(probe.stream.codec_string.as_deref(), Some("vvc1.1.L35.CQA"));
        let video = video(&probe);
        assert_eq!(video.tier, Some(Tier::Main));
        assert_eq!((video.width, video.height), (Some(416), Some(240)));
        assert_eq!(video.pixel_format.as_deref(), Some("yuv420p10le"));
        assert_eq!(video.has_b_frames, Some(true));
        assert_eq!(probe.state.frame_rate, Rational::new(50, 1));
        // No picture yet.
        assert!(!probe.done);
        assert_eq!(probe.parsed, [Some(ParsedPacket { repeat_pict: 0 })]);
    }

    // ffprobe -strict -2: 720x240, tv, bt709, bt709, bt709.
    #[test]
    fn reads_vui() {
        let probe = annex_b(FIELD_A_4);
        assert_eq!(probe.stream.codec_string.as_deref(), Some("vvc1.1.L51"));
        let video = video(&probe);
        assert_eq!((video.width, video.height), (Some(720), Some(240)));
        assert_eq!(video.color_range, Some(ColorRange::Tv));
        assert_eq!(video.color_primaries, Some("bt709"));
        assert_eq!(video.color_transfer, Some("bt709"));
        assert_eq!(video.color_space, Some("bt709"));
        assert_eq!(video.interlaced, Some(true));
    }

    // ffprobe -strict -2: Main 10 4:4:4, level 67, 1280x720, yuv444p10le.
    #[test]
    fn reads_conformance_window() {
        let probe = annex_b(CROP_B_4);
        assert_eq!(probe.stream.profile.as_deref(), Some("Main 10 4:4:4"));
        assert_eq!(probe.stream.level.as_deref(), Some("4.1"));
        let video = video(&probe);
        assert_eq!((video.width, video.height), (Some(1280), Some(720)));
        assert_eq!(video.pixel_format.as_deref(), Some("yuv444p10le"));
    }

    // ffprobe -strict -2: 832x480, the size of the PPS (the SPS allows
    // 1664x960).
    #[test]
    fn reads_pps_size() {
        let video = annex_b(RPR_A_4).stream.video().cloned().unwrap();
        assert_eq!((video.width, video.height), (Some(832), Some(480)));
    }

    /// A VvcDecoderConfigurationRecord (after the version and flags) with
    /// the SPS and PPS of `HRD_A_3`.
    fn record() -> Vec<u8> {
        let mut record = vec![
            0xFF, // reserved, LengthSizeMinusOne 3, ptl_present_flag 1
            0x00, 0x11, // ols_idx 0, num_sublayers 1, constant_frame_rate 0, chroma 1
            0x5F, // bit_depth_minus8 2
            0x01, 0x02, 0x33, 0x80, // PTL: 1 constraint byte, profile 1, level 51
            0x00, // ptl_num_sub_profiles
            0x01, 0xA0, 0x00, 0xF0, 0x00, 0x00, // 416x240, avg_frame_rate
            0x02, // num_of_arrays
        ];
        for unit in nal::units(HRD_A_3, Framing::AnnexB) {
            record.extend_from_slice(&[0x80 | (unit[1] >> 3), 0x00, 0x01]);
            record.extend_from_slice(&(unit.len() as u16).to_be_bytes());
            record.extend_from_slice(unit);
        }
        record
    }

    #[test]
    fn reads_records() {
        let record = record();
        let probe = probe(
            "vvc",
            CodecConfig::Vvc(record.clone()),
            Framing::LengthPrefixed(4),
            Some(b"vvi1"),
            &[],
        );
        // The PTL of the record gives the codec string; the SPS gives the
        // other values.
        assert_eq!(probe.stream.codec_string.as_deref(), Some("vvi1.1.L51.CQA"));
        assert_eq!(probe.stream.level_idc, Some(35));
        assert_eq!(probe.state.frame_rate, Rational::new(50, 1));
        // The header alone.
        let header = &record[..16];
        let probe = testing::probe(
            "vvc",
            CodecConfig::Vvc(header.to_vec()),
            Framing::LengthPrefixed(4),
            None,
            &[],
        );
        assert_eq!(probe.stream.level.as_deref(), Some("3.1"));
        let video = video(&probe);
        assert_eq!((video.width, video.height), (Some(416), Some(240)));
        assert_eq!(video.bit_depth, Some(10));
    }

    #[test]
    fn encodes_base32() {
        assert_eq!(base32(&[0x80]), "QA");
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32(&[]), "");
        assert_eq!(level_name(255), "15.5");
        assert_eq!(level_name(64), "4");
        assert_eq!(ceil_log2(1), 0);
        assert_eq!(ceil_log2(5), 3);
    }

    #[test]
    fn survives_malformed_input() {
        testing::mangle("vvc", CodecConfig::Vvc, &record(), FIELD_A_4);
        testing::mangle("vvc", |_| CodecConfig::None, &[], CROP_B_4);
    }
}
