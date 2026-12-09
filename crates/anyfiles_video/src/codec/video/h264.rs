//! The H.264 parser: the AVCDecoderConfigurationRecord, the SPS and PPS,
//! the SEI messages of the first access unit, and the `repeat_pict` of the
//! FFmpeg parser.
//!
//! The rules follow FFmpeg 7.0.2: `libavcodec/h264_ps.c`, `h264_parser.c`,
//! `h264_sei.c`, `h264_slice.c`, and `h2645_vui.c`.

use std::cmp::Ordering;

use super::vui::{self, Vui};
use super::{dovi, nal, sei};
use crate::codec::{CodecConfig, CodecState, Framing, ParsedPacket};
use crate::info::{ChromaSubsampling, FieldOrder, Rational, Stream, VideoDetails};
use crate::input::{BitReader, Reader};

/// The most packets that the first-packet step reads after the first SPS
/// when the first access unit does not complete.
const MAX_PACKETS: u32 = 64;

/// The number of clock timestamps of each `pic_struct`.
const NUM_CLOCK_TS: [u8; 9] = [1, 1, 1, 2, 2, 3, 3, 2, 3];

/// A sequence parameter set: the fields that the parsers use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sps {
    id: u32,
    profile_idc: u8,
    /// The byte of `constraint_set0_flag` to `reserved_zero_2bits`.
    constraints: u8,
    level_idc: u8,
    chroma_format_idc: u8,
    bit_depth: u8,
    log2_max_frame_num: u32,
    poc_type: u32,
    log2_max_poc_lsb: u32,
    delta_pic_order_always_zero: bool,
    offset_for_top_to_bottom_field: i64,
    frame_mbs_only: bool,
    /// The coded width in luma samples.
    coded_width: u32,
    /// The coded height in luma samples (frame height).
    coded_height: u32,
    crop_left: u32,
    crop_right: u32,
    crop_top: u32,
    crop_bottom: u32,
    vui: Vui,
    /// `num_units_in_tick` and `time_scale`, when the timing is valid.
    timing: Option<(u32, u32)>,
    timing_info_present: bool,
    fixed_frame_rate: bool,
    hrd_present: bool,
    cpb_removal_delay_length: u32,
    dpb_output_delay_length: u32,
    time_offset_length: u32,
    pic_struct_present: bool,
    /// `num_reorder_frames`, when `bitstream_restriction_flag` is 1.
    num_reorder_frames: Option<u32>,
}

/// A picture parameter set: the fields that the slice header needs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pps {
    id: u32,
    sps_id: u32,
    bottom_field_pic_order_in_frame_present: bool,
}

/// The fields of a slice header that the parsers use.
#[derive(Clone, Copy, Debug)]
struct Slice {
    /// The slice is a B slice.
    b: bool,
    sps_id: u32,
    frame_num: u32,
    /// `None` for a frame, `Some(bottom)` for a field.
    field: Option<bool>,
    /// The order of the top and bottom field POCs of a frame.
    poc_order: Ordering,
}

/// The state of the H.264 parser of a stream.
#[derive(Clone, Debug, Default)]
pub(crate) struct Context {
    sps: Vec<Sps>,
    pps: Vec<Pps>,
    /// `AVCProfileIndication`, `profile_compatibility`, and
    /// `AVCLevelIndication` of the configuration record, or the same bytes
    /// of the first SPS.
    ptl: Option<[u8; 3]>,
    /// The SPS whose values are in the stream.
    applied: Option<u32>,
    /// The number of packets of the first-packet step.
    packets: u32,
    /// The first access unit has been read.
    first_done: bool,
    /// The structure and `frame_num` of the first field of the
    /// first-packet step.
    first_field: Option<(bool, u32)>,
    /// The last `repeat_pict`.
    repeat_pict: i32,
}

impl Context {
    fn sps(&self, id: u32) -> Option<&Sps> {
        self.sps.iter().find(|s| s.id == id)
    }

    fn pps(&self, id: u32) -> Option<&Pps> {
        self.pps.iter().find(|p| p.id == id)
    }

    fn store_sps(&mut self, sps: Sps) {
        if self.ptl.is_none() {
            self.ptl = Some([sps.profile_idc, sps.constraints, sps.level_idc]);
        }
        self.sps.retain(|s| s.id != sps.id);
        self.sps.push(sps);
    }

    fn store_pps(&mut self, pps: Pps) {
        self.pps.retain(|p| p.id != pps.id);
        self.pps.push(pps);
    }

    /// Parses an SPS or a PPS NAL unit and keeps it. Returns the ID of a
    /// new SPS.
    fn parameter_set(&mut self, unit: &[u8]) -> Option<u32> {
        let rbsp = nal::unescape(unit, nal::MAX_UNIT);
        match unit.first()? & 0x1F {
            7 => {
                let sps = parse_sps(rbsp.get(1..)?)?;
                let id = sps.id;
                self.store_sps(sps);
                Some(id)
            }
            8 => {
                let pps = parse_pps(rbsp.get(1..)?)?;
                self.store_pps(pps);
                None
            }
            _ => None,
        }
    }

    /// Parses a slice header.
    fn slice(&self, unit: &[u8]) -> Option<Slice> {
        let header = *unit.first()?;
        let rbsp = nal::unescape(unit, nal::MAX_SLICE_HEADER);
        let mut r = BitReader::new(rbsp.get(1..)?);
        let nal_type = header & 0x1F;
        r.ue()?; // first_mb_in_slice
        let slice_type = r.ue()?;
        let pps = self.pps(u32::try_from(r.ue()?).ok()?)?;
        let sps = self.sps(pps.sps_id)?;
        let frame_num = r.u32(sps.log2_max_frame_num)?;
        let field = if !sps.frame_mbs_only && r.flag()? {
            Some(r.flag()?)
        } else {
            None
        };
        if nal_type == 5 {
            r.ue()?; // idr_pic_id
        }
        let order_present = pps.bottom_field_pic_order_in_frame_present && field.is_none();
        let poc_order = match sps.poc_type {
            0 => {
                r.skip(sps.log2_max_poc_lsb as usize)?;
                let delta_bottom = if order_present { r.se()? } else { 0 };
                0.cmp(&delta_bottom)
            }
            1 if !sps.delta_pic_order_always_zero => {
                r.se()?; // delta_pic_order_cnt[0]
                let delta = if order_present { r.se()? } else { 0 };
                0.cmp(&sps.offset_for_top_to_bottom_field.saturating_add(delta))
            }
            1 => 0.cmp(&sps.offset_for_top_to_bottom_field),
            _ => Ordering::Equal,
        };
        Some(Slice {
            b: slice_type % 5 == 1,
            sps_id: sps.id,
            frame_num,
            field,
            poc_order,
        })
    }
}

/// Parses the RBSP of an SPS, after the NAL unit header
/// (`ff_h264_decode_seq_parameter_set`). Returns `None` for an SPS that
/// FFmpeg rejects.
pub(crate) fn parse_sps(rbsp: &[u8]) -> Option<Sps> {
    let (mut sps, mut r) = parse_sps_head(rbsp)?;
    if r.flag()? {
        let (step_x, step_y) = crop_units(sps.chroma_format_idc, sps.frame_mbs_only);
        let mut read =
            |step: u32| -> Option<u32> { u32::try_from(r.ue()?).ok()?.checked_mul(step) };
        let left = read(step_x)?;
        let right = read(step_x)?;
        let top = read(step_y)?;
        let bottom = read(step_y)?;
        if left.checked_add(right)? >= sps.coded_width
            || top.checked_add(bottom)? >= sps.coded_height
        {
            return None;
        }
        sps.crop_left = left;
        sps.crop_right = right;
        sps.crop_top = top;
        sps.crop_bottom = bottom;
    }
    parse_vui_tail(&mut r, &mut sps)?;
    Some(sps)
}

/// The crop units of H.264: `CropUnitX` and `CropUnitY`.
fn crop_units(chroma_format_idc: u8, frame_mbs_only: bool) -> (u32, u32) {
    let hsub = u32::from(matches!(chroma_format_idc, 1 | 2));
    let vsub = u32::from(chroma_format_idc == 1);
    (1 << hsub, (2 - u32::from(frame_mbs_only)) << vsub)
}

/// Parses an SPS up to `frame_cropping_flag`, and returns the SPS and the
/// reader at that flag.
fn parse_sps_head(rbsp: &[u8]) -> Option<(Sps, BitReader<'_>)> {
    let mut r = BitReader::new(rbsp);
    let mut sps = Sps {
        profile_idc: r.u32(8)? as u8,
        constraints: r.u32(8)? as u8,
        level_idc: r.u32(8)? as u8,
        time_offset_length: 24,
        ..Sps::default()
    };
    sps.id = u32::try_from(r.ue()?).ok().filter(|&id| id < 32)?;
    if matches!(
        sps.profile_idc,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 144
    ) {
        sps.chroma_format_idc = u8::try_from(r.ue()?).ok().filter(|&c| c <= 3)?;
        // FFmpeg does not support separate color planes.
        if sps.chroma_format_idc == 3 && r.flag()? {
            return None;
        }
        let luma = r.ue()?.checked_add(8)?;
        let chroma = r.ue()?.checked_add(8)?;
        if luma != chroma || !(8..=14).contains(&luma) {
            return None;
        }
        sps.bit_depth = luma as u8;
        r.skip(1)?; // qpprime_y_zero_transform_bypass_flag
        if r.flag()? {
            let lists = if sps.chroma_format_idc == 3 { 12 } else { 8 };
            for i in 0..lists {
                if r.flag()? {
                    skip_scaling_list(&mut r, if i < 6 { 16 } else { 64 })?;
                }
            }
        }
    } else {
        sps.chroma_format_idc = 1;
        sps.bit_depth = 8;
    }
    sps.log2_max_frame_num = u32::try_from(r.ue()?).ok().filter(|&v| v <= 12)? + 4;
    sps.poc_type = u32::try_from(r.ue()?).ok()?;
    match sps.poc_type {
        0 => sps.log2_max_poc_lsb = u32::try_from(r.ue()?).ok().filter(|&v| v <= 12)? + 4,
        1 => {
            sps.delta_pic_order_always_zero = r.flag()?;
            r.se()?; // offset_for_non_ref_pic
            sps.offset_for_top_to_bottom_field = r.se()?;
            let cycle = r.ue()?;
            if cycle >= 256 {
                return None;
            }
            for _ in 0..cycle {
                r.se()?;
            }
        }
        2 => {}
        _ => return None,
    }
    if r.ue()? > 16 {
        return None; // max_num_ref_frames
    }
    r.skip(1)?; // gaps_in_frame_num_value_allowed_flag
    let mb_width = r.ue()?.checked_add(1)?;
    let mb_height = r.ue()?.checked_add(1)?;
    sps.frame_mbs_only = r.flag()?;
    let mb_height = mb_height.checked_mul(if sps.frame_mbs_only { 1 } else { 2 })?;
    sps.coded_width = u32::try_from(mb_width.checked_mul(16)?).ok()?;
    sps.coded_height = u32::try_from(mb_height.checked_mul(16)?).ok()?;
    if sps.coded_width > 1 << 16 || sps.coded_height > 1 << 16 {
        return None;
    }
    if !sps.frame_mbs_only {
        r.skip(1)?; // mb_adaptive_frame_field_flag
    }
    r.skip(1)?; // direct_8x8_inference_flag
    Some((sps, r))
}

/// Skips a scaling list of `size` coefficients.
fn skip_scaling_list(r: &mut BitReader<'_>, size: usize) -> Option<()> {
    let mut last = 8i64;
    let mut next = 8i64;
    for i in 0..size {
        if next != 0 {
            let delta = r.se()?;
            if !(-128..=127).contains(&delta) {
                return None;
            }
            next = (last + delta).rem_euclid(256);
        }
        if i == 0 && next == 0 {
            break;
        }
        if next != 0 {
            last = next;
        }
    }
    Some(())
}

/// Parses `vui_parameters_present_flag` and the VUI.
fn parse_vui_tail(r: &mut BitReader<'_>, sps: &mut Sps) -> Option<()> {
    if !r.flag()? {
        return Some(());
    }
    sps.vui = vui::parse_h2645(r)?;
    // FFmpeg stops at a truncated VUI.
    let Some(timing_info_present) = r.flag() else {
        return Some(());
    };
    sps.timing_info_present = timing_info_present;
    if timing_info_present {
        let num_units_in_tick = r.u32(32)?;
        let time_scale = r.u32(32)?;
        if num_units_in_tick != 0 && time_scale != 0 {
            sps.timing = Some((num_units_in_tick, time_scale));
        } else {
            sps.timing_info_present = false;
        }
        sps.fixed_frame_rate = r.flag()?;
    }
    let nal_hrd = r.flag()?;
    if nal_hrd {
        parse_hrd(r, sps)?;
    }
    let vcl_hrd = r.flag()?;
    if vcl_hrd {
        parse_hrd(r, sps)?;
    }
    sps.hrd_present = nal_hrd || vcl_hrd;
    if sps.hrd_present {
        r.skip(1)?; // low_delay_hrd_flag
    }
    sps.pic_struct_present = r.flag()?;
    if r.bits_left() == 0 {
        return Some(());
    }
    if r.flag()? {
        r.skip(1)?; // motion_vectors_over_pic_boundaries_flag
        for _ in 0..4 {
            r.ue()?;
        }
        let reorder = r.ue();
        let _ = r.ue(); // max_dec_frame_buffering
        // FFmpeg resets a truncated restriction, and rejects more than 16.
        match reorder {
            Some(n) if n > 16 => return None,
            Some(n) => sps.num_reorder_frames = Some(n as u32),
            None => {}
        }
    }
    Some(())
}

/// Parses `hrd_parameters`.
fn parse_hrd(r: &mut BitReader<'_>, sps: &mut Sps) -> Option<()> {
    let cpb_count = r.ue()?.checked_add(1)?;
    if cpb_count > 32 {
        return None;
    }
    r.skip(8)?; // bit_rate_scale, cpb_size_scale
    for _ in 0..cpb_count {
        r.ue()?;
        r.ue()?;
        r.skip(1)?;
    }
    r.skip(5)?; // initial_cpb_removal_delay_length_minus1
    sps.cpb_removal_delay_length = r.u32(5)? + 1;
    sps.dpb_output_delay_length = r.u32(5)? + 1;
    sps.time_offset_length = r.u32(5)?;
    Some(())
}

/// Parses the RBSP of a PPS, after the NAL unit header.
fn parse_pps(rbsp: &[u8]) -> Option<Pps> {
    let mut r = BitReader::new(rbsp);
    let id = u32::try_from(r.ue()?).ok().filter(|&id| id < 256)?;
    let sps_id = u32::try_from(r.ue()?).ok().filter(|&id| id < 32)?;
    r.skip(1)?; // entropy_coding_mode_flag
    Some(Pps {
        id,
        sps_id,
        bottom_field_pic_order_in_frame_present: r.flag()?,
    })
}

/// The values of a `pic_timing` SEI message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PicTiming {
    pic_struct: Option<u8>,
    timecode: Option<String>,
}

/// Parses a `pic_timing` payload with the SPS of the picture
/// (`ff_h264_sei_process_picture_timing`).
fn parse_pic_timing(payload: &[u8], sps: &Sps) -> Option<PicTiming> {
    let mut r = BitReader::new(payload);
    let mut timing = PicTiming::default();
    if sps.hrd_present {
        r.skip(sps.cpb_removal_delay_length as usize)?;
        r.skip(sps.dpb_output_delay_length as usize)?;
    }
    if !sps.pic_struct_present {
        return Some(timing);
    }
    let pic_struct = r.u32(4)? as u8;
    let clocks = *NUM_CLOCK_TS.get(usize::from(pic_struct))?;
    timing.pic_struct = Some(pic_struct);
    for _ in 0..clocks {
        if !r.flag()? {
            continue;
        }
        r.skip(2)?; // ct_type
        r.skip(1)?; // nuit_field_based_flag
        let counting_type = r.u32(5)?;
        let full = r.flag()?;
        r.skip(1)?; // discontinuity_flag
        let dropped = r.flag()?;
        let frames = r.u32(8)?;
        let (mut hours, mut minutes, mut seconds) = (0, 0, 0);
        if full {
            seconds = r.u32(6)?;
            minutes = r.u32(6)?;
            hours = r.u32(5)?;
        } else if r.flag()? {
            seconds = r.u32(6)?;
            if r.flag()? {
                minutes = r.u32(6)?;
                if r.flag()? {
                    hours = r.u32(5)?;
                }
            }
        }
        if sps.time_offset_length > 0 {
            r.skip(sps.time_offset_length as usize)?;
        }
        let drop = dropped && (2..7).contains(&counting_type);
        timing
            .timecode
            .get_or_insert_with(|| sei::format_timecode(hours, minutes, seconds, frames, drop));
    }
    Some(timing)
}

/// The FFmpeg profile name of an SPS (`ff_h264_get_profile`).
fn profile_name(profile_idc: u8, constraints: u8) -> Option<&'static str> {
    let set1 = constraints & 0x40 != 0;
    let set3 = constraints & 0x10 != 0;
    Some(match (profile_idc, set1, set3) {
        (66, true, _) => "Constrained Baseline",
        (66, false, _) => "Baseline",
        (77, ..) => "Main",
        (88, ..) => "Extended",
        (100, ..) => "High",
        (110, _, true) => "High 10 Intra",
        (110, ..) => "High 10",
        (122, _, true) => "High 4:2:2 Intra",
        (122, ..) => "High 4:2:2",
        (244, _, true) => "High 4:4:4 Intra",
        (244, ..) => "High 4:4:4 Predictive",
        (144, ..) => "High 4:4:4",
        (44, ..) => "CAVLC 4:4:4",
        (118, ..) => "Multiview High",
        (128, ..) => "Stereo High",
        _ => return None,
    })
}

/// The level as text: `"4.1"`, `"4"`, or `"1b"`.
fn level_name(profile_idc: u8, constraints: u8, level_idc: u8) -> String {
    let set3 = constraints & 0x10 != 0;
    if level_idc == 9 || (level_idc == 11 && set3 && matches!(profile_idc, 66 | 77 | 88)) {
        return "1b".to_owned();
    }
    match level_idc % 10 {
        0 => format!("{}", level_idc / 10),
        minor => format!("{}.{minor}", level_idc / 10),
    }
}

/// Writes the values of an SPS to the stream and the codec state.
fn apply_sps(stream: &mut Stream, state: &mut CodecState, sps: &Sps) {
    // ffprobe prints the number of a profile without a name.
    stream.profile = Some(
        profile_name(sps.profile_idc, sps.constraints)
            .map_or_else(|| sps.profile_idc.to_string(), str::to_owned),
    );
    stream.level = Some(level_name(sps.profile_idc, sps.constraints, sps.level_idc));
    stream.level_idc = Some(i32::from(sps.level_idc));
    if let Some((num_units_in_tick, time_scale)) = sps.timing {
        state.frame_rate = Rational::new(i64::from(time_scale), i64::from(num_units_in_tick) * 2);
    }
    state.fixed_frame_rate = sps.timing_info_present.then_some(sps.fixed_frame_rate);
    let Some(video) = stream.video_mut() else {
        return;
    };
    apply_dimensions(video, sps);
    video.bit_depth = Some(sps.bit_depth);
    video.chroma_subsampling = Some(match sps.chroma_format_idc {
        0 => ChromaSubsampling::Yuv400,
        2 => ChromaSubsampling::Yuv422,
        3 => ChromaSubsampling::Yuv444,
        _ => ChromaSubsampling::Yuv420,
    });
    if sps.chroma_format_idc == 0 {
        // The H.264 decoder of FFmpeg outputs monochrome as 4:2:0.
        video.pixel_format = Some(match sps.bit_depth {
            8 => "yuv420p".to_owned(),
            depth => format!("yuv420p{depth}le"),
        });
    }
    sps.vui.apply(video);
    video.has_b_frames = match sps.num_reorder_frames {
        Some(n) => Some(n > 0),
        // Baseline and the intra profiles have no B-frames.
        None if sps.profile_idc == 66
            || sps.profile_idc == 44
            || (matches!(sps.profile_idc, 110 | 122 | 244) && sps.constraints & 0x10 != 0) =>
        {
            Some(false)
        }
        None => video.has_b_frames,
    };
    video.interlaced = Some(!sps.frame_mbs_only);
    if sps.frame_mbs_only && video.field_order.is_none() {
        video.field_order = Some(FieldOrder::Progressive);
    }
}

/// Writes the size after the cropping. A container size that only removes
/// rows or columns at the right or the bottom within the same multiple of
/// 16 wins, as `init_dimensions` of FFmpeg.
fn apply_dimensions(video: &mut VideoDetails, sps: &Sps) {
    let width = sps.coded_width - sps.crop_left - sps.crop_right;
    let height = sps.coded_height - sps.crop_top - sps.crop_bottom;
    let align = |v: u32| v.div_ceil(16);
    if let (Some(w), Some(h)) = (video.width, video.height)
        && w > 0
        && h > 0
        && sps.crop_top == 0
        && sps.crop_left == 0
        && align(w) == align(width)
        && align(h) == align(height)
        && w <= width
        && h <= height
    {
        return;
    }
    video.width = Some(width);
    video.height = Some(height);
}

/// Applies the codec configuration of a H.264 stream: the SPS and PPS of
/// the AVCDecoderConfigurationRecord.
pub(crate) fn apply_config(stream: &mut Stream, state: &mut CodecState) {
    let CodecConfig::Avc(record) = &state.config else {
        return;
    };
    let record = record.clone();
    let ctx = state.video.h264.get_or_insert_default();
    let mut first = None;
    if nal::starts_with_start_code(&record) {
        for unit in nal::units(&record, Framing::AnnexB) {
            if let Some(id) = ctx.parameter_set(unit) {
                first.get_or_insert(id);
            }
        }
    } else {
        let _ = parse_record(&record, ctx, &mut first);
    }
    if let Some(id) = first {
        apply_id(stream, state, id);
    }
}

/// Parses the parameter sets of an AVCDecoderConfigurationRecord.
fn parse_record(record: &[u8], ctx: &mut Context, first: &mut Option<u32>) -> Option<()> {
    let mut r = Reader::new(record);
    r.skip(1)?; // configurationVersion
    ctx.ptl = Some(r.array::<3>()?);
    r.skip(1)?; // lengthSizeMinusOne
    let sps_count = r.u8()? & 0x1F;
    for _ in 0..sps_count {
        let len = usize::from(r.u16_be()?);
        if let Some(id) = ctx.parameter_set(r.bytes(len)?) {
            first.get_or_insert(id);
        }
    }
    let pps_count = r.u8()?;
    for _ in 0..pps_count {
        let len = usize::from(r.u16_be()?);
        ctx.parameter_set(r.bytes(len)?);
    }
    Some(())
}

/// Applies the SPS with the ID `id`.
fn apply_id(stream: &mut Stream, state: &mut CodecState, id: u32) {
    let Some(ctx) = state.video.h264.as_mut() else {
        return;
    };
    let Some(sps) = ctx.sps(id).cloned() else {
        return;
    };
    ctx.applied = Some(id);
    apply_sps(stream, state, &sps);
}

/// Parses one packet of the first-packet step. Returns `true` when the
/// stream needs no more packets.
pub(crate) fn inspect_packet(stream: &mut Stream, state: &mut CodecState, data: &[u8]) -> bool {
    let framing = state.framing;
    let ctx = state.video.h264.get_or_insert_default();
    ctx.packets += 1;
    if let Some(video) = stream.video_mut() {
        video.closed_captions.get_or_insert(false);
    }
    let mut pic_timing: Option<Vec<u8>> = None;
    for unit in nal::units(data, framing) {
        let Some(&header) = unit.first() else {
            continue;
        };
        let ctx = state.video.h264.get_or_insert_default();
        match header & 0x1F {
            7 | 8 => {
                if let Some(id) = ctx.parameter_set(unit)
                    && ctx.applied.is_none()
                {
                    apply_id(stream, state, id);
                }
            }
            6 if !ctx.first_done => {
                let rbsp = nal::unescape(unit, nal::MAX_UNIT);
                let Some(video) = stream.video_mut() else {
                    continue;
                };
                for (kind, payload) in sei::messages(rbsp.get(1..).unwrap_or(&[])) {
                    if kind == sei::PIC_TIMING {
                        pic_timing.get_or_insert_with(|| payload.to_vec());
                    } else {
                        sei::common(kind, payload, video, &mut state.video);
                    }
                }
            }
            28 if dovi::is_avc_rpu(unit) => state.video.dolby_vision_rpu = true,
            1 | 5 if !ctx.first_done => {
                if let Some(slice) = ctx.slice(unit) {
                    first_slice(stream, state, &slice, pic_timing.as_deref());
                }
            }
            _ => {}
        }
    }
    let ctx = state.video.h264.get_or_insert_default();
    if ctx.applied.is_none() {
        // No SPS yet: keep reading, up to the probe size of the demuxer.
        ctx.packets = 0;
        return false;
    }
    ctx.first_done || ctx.packets >= MAX_PACKETS
}

/// Handles the first slice of a picture of the first-packet step: applies
/// its SPS, and takes the field order and the timecode.
fn first_slice(stream: &mut Stream, state: &mut CodecState, slice: &Slice, timing: Option<&[u8]>) {
    if state.video.h264.as_ref().and_then(|c| c.applied) != Some(slice.sps_id) {
        apply_id(stream, state, slice.sps_id);
    }
    let Some(ctx) = state.video.h264.as_mut() else {
        return;
    };
    let Some(sps) = ctx.sps(slice.sps_id).cloned() else {
        return;
    };
    let timing = timing.and_then(|payload| parse_pic_timing(payload, &sps));
    if state.video.timecode.is_none() {
        state.video.timecode = timing.as_ref().and_then(|t| t.timecode.clone());
    }
    let order = match slice.field {
        None => {
            ctx.first_done = true;
            Some(frame_field_order(slice, timing.as_ref()))
        }
        Some(bottom) => match ctx.first_field {
            // The second field of the first frame.
            Some((first_bottom, frame_num))
                if frame_num == slice.frame_num && first_bottom != bottom =>
            {
                ctx.first_done = true;
                Some(if first_bottom {
                    FieldOrder::Bb
                } else {
                    FieldOrder::Tt
                })
            }
            _ => {
                ctx.first_field = Some((bottom, slice.frame_num));
                None
            }
        },
    };
    if let (Some(order), Some(video)) = (order, stream.video_mut())
        && video.field_order.is_none()
    {
        video.field_order = Some(order);
    }
}

/// The field order of a frame picture: from `pic_struct`, else from the
/// order of the field POCs.
fn frame_field_order(slice: &Slice, timing: Option<&PicTiming>) -> FieldOrder {
    if let Some(pic_struct) = timing.and_then(|t| t.pic_struct) {
        return match pic_struct {
            3 | 5 => FieldOrder::Tt,
            4 | 6 => FieldOrder::Bb,
            _ => FieldOrder::Progressive,
        };
    }
    match slice.poc_order {
        Ordering::Less => FieldOrder::Tt,
        Ordering::Greater => FieldOrder::Bb,
        Ordering::Equal => FieldOrder::Progressive,
    }
}

/// Returns what the FFmpeg H.264 parser reports for a packet: the
/// `repeat_pict` of the first picture, from `pic_struct` when the SPS has
/// `pic_struct_present_flag`, else 1 for a frame and 0 for a field. Also
/// records a B picture in `state.video.b_pictures`.
pub(crate) fn parse_packet(
    _stream: &Stream,
    state: &mut CodecState,
    data: &[u8],
) -> Option<ParsedPacket> {
    let framing = state.framing;
    let ctx = state.video.h264.get_or_insert_default();
    let mut pic_timing: Option<Vec<u8>> = None;
    let mut b_picture = false;
    for unit in nal::units(data, framing) {
        match unit.first().map(|h| h & 0x1F) {
            Some(7 | 8) => {
                ctx.parameter_set(unit);
            }
            Some(6) => {
                let rbsp = nal::unescape(unit, nal::MAX_UNIT);
                if let Some((_, payload)) = sei::messages(rbsp.get(1..).unwrap_or(&[]))
                    .find(|(kind, _)| *kind == sei::PIC_TIMING)
                {
                    pic_timing = Some(payload.to_vec());
                }
            }
            Some(1 | 5) => {
                let Some(slice) = ctx.slice(unit) else {
                    break;
                };
                let pic_struct = ctx
                    .sps(slice.sps_id)
                    .and_then(|sps| parse_pic_timing(pic_timing.as_deref()?, sps)?.pic_struct);
                ctx.repeat_pict = match pic_struct {
                    Some(1 | 2) => 0,
                    Some(0 | 3 | 4) => 1,
                    Some(5 | 6) => 2,
                    Some(7) => 3,
                    Some(8) => 5,
                    _ => i32::from(slice.field.is_none()),
                };
                b_picture = slice.b;
                break;
            }
            _ => {}
        }
    }
    let repeat_pict = ctx.repeat_pict;
    state.video.b_pictures |= b_picture;
    Some(ParsedPacket { repeat_pict })
}

/// Fills the codec string: `avc1.PPCCLL` in lowercase hex, with the
/// sample-entry type `avc3` (or `avc2`, `avc4`) as the prefix when the
/// stream has it.
pub(crate) fn finish(stream: &mut Stream, state: &CodecState) {
    let Some([profile, constraints, level]) = state.video.h264.as_ref().and_then(|c| c.ptl) else {
        return;
    };
    let prefix = match state.sample_entry.as_ref() {
        Some(b"avc2") => "avc2",
        Some(b"avc3") => "avc3",
        Some(b"avc4") => "avc4",
        _ => "avc1",
    };
    stream.codec_string = Some(format!(
        "{prefix}.{profile:02x}{constraints:02x}{level:02x}"
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::video::testing::{self, Probe, pack, probe};
    use crate::info::{ColorRange, HdrFormat, VideoDetails};

    // Made with the static FFmpeg 7.0.2 and libx264 from
    // `-f lavfi -i testsrc2=size=320x240:rate=25 -t 0.4` and the options in
    // the comment, muxed to MP4: the avcC box, and the first sample with
    // the slice cut to 40 bytes and the x264 options SEI removed.
    // H264_HIGH: -c:v libx264 -profile:v high
    const H264_HIGH_CONFIG: &[u8] = &[
        0x01, 0x64, 0x00, 0x0d, 0xff, 0xe1, 0x00, 0x19, 0x67, 0x64, 0x00, 0x0d, 0xac, 0xd9, 0x41,
        0x41, 0xfb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10, 0x00, 0x00, 0x03, 0x03, 0x20, 0xf1,
        0x42, 0x99, 0x60, 0x01, 0x00, 0x06, 0x68, 0xeb, 0xe3, 0xcb, 0x22, 0xc0, 0xfd, 0xf8, 0xf8,
        0x00,
    ];
    const H264_HIGH_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x28, 0x65, 0x88, 0x84, 0x00, 0x47, 0xda, 0xe3, 0x98, 0x5b, 0xd7, 0x57,
        0xda, 0x42, 0x3e, 0x83, 0x89, 0x96, 0xcb, 0xc5, 0x1b, 0x42, 0x22, 0xad, 0x82, 0xba, 0x21,
        0x9b, 0x94, 0xad, 0xfa, 0x63, 0x37, 0x75, 0x85, 0xbb, 0xe5, 0x91, 0x04, 0x1b, 0x44,
    ];
    // H264_HRD_TFF: -s 720x576 -c:v libx264 -b:v 1M -maxrate 1M -bufsize 2M -flags +ildct+ilme -x264-params nal-hrd=vbr:tff=1
    const H264_HRD_TFF_CONFIG: &[u8] = &[
        0x01, 0x64, 0x00, 0x1e, 0xff, 0xe1, 0x00, 0x23, 0x67, 0x64, 0x00, 0x1e, 0xac, 0xd9, 0x40,
        0xb4, 0x24, 0xd8, 0x08, 0x80, 0x00, 0x00, 0x03, 0x00, 0x80, 0x00, 0x00, 0x19, 0x30, 0x30,
        0x00, 0x7a, 0x12, 0x00, 0x0f, 0x42, 0x53, 0x61, 0x80, 0x7c, 0x50, 0xa6, 0x58, 0x01, 0x00,
        0x05, 0x68, 0xfb, 0xac, 0xb2, 0x2c, 0xfd, 0xf8, 0xf8, 0x00,
    ];
    const H264_HRD_TFF_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x0a, 0x06, 0x00, 0x06, 0x93, 0xc6, 0x78, 0x23, 0x28, 0xc0, 0x80, 0x00,
        0x00, 0x00, 0x08, 0x06, 0x01, 0x04, 0x00, 0x00, 0x43, 0x20, 0x80, 0x00, 0x00, 0x00, 0x28,
        0x65, 0x88, 0x82, 0x0b, 0x02, 0x3f, 0x79, 0x42, 0x18, 0xb6, 0x2f, 0x6b, 0x0f, 0x23, 0x1a,
        0x74, 0x79, 0xdf, 0xb4, 0x03, 0x29, 0x2b, 0x09, 0xa8, 0x0b, 0x33, 0xba, 0xed, 0xf5, 0x02,
        0x94, 0xbc, 0x86, 0x71, 0x70, 0xc9, 0x2a, 0x60, 0x1c, 0xb5,
    ];
    // H264_LEVEL1B: -s 128x96 -r 15 -c:v libx264 -profile:v baseline -level 1b
    const H264_LEVEL1B_CONFIG: &[u8] = &[
        0x01, 0x42, 0xd0, 0x0b, 0xff, 0xe1, 0x00, 0x17, 0x67, 0x42, 0xd0, 0x0b, 0xd9, 0x02, 0x0d,
        0xb0, 0x11, 0x00, 0x00, 0x03, 0x00, 0x01, 0x00, 0x00, 0x03, 0x00, 0x1e, 0x0f, 0x12, 0x26,
        0x48, 0x01, 0x00, 0x05, 0x68, 0xcb, 0x83, 0xcb, 0x20,
    ];
    const H264_LEVEL1B_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x28, 0x65, 0x88, 0x84, 0x11, 0xf1, 0x08, 0x8a, 0xb8, 0x30, 0x21, 0x7e,
        0x02, 0x14, 0xc8, 0x80, 0x00, 0x40, 0x1e, 0xb5, 0x06, 0x18, 0x00, 0x3c, 0x5e, 0x32, 0xa3,
        0x12, 0x3e, 0x1f, 0xc8, 0xff, 0xf0, 0xbf, 0xb9, 0x32, 0x26, 0x2a, 0xfe, 0xc3, 0x7f,
    ];
    // H264_HDR: -pix_fmt yuv420p10le -c:v libx264 -x264-params colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:mastering-display=G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1):cll=1000,400
    const H264_HDR_CONFIG: &[u8] = &[
        0x01, 0x6e, 0x00, 0x0d, 0xff, 0xe1, 0x00, 0x1d, 0x67, 0x6e, 0x00, 0x0d, 0xa6, 0xcd, 0x94,
        0x14, 0x1f, 0xb0, 0x16, 0xa1, 0x22, 0x01, 0x28, 0x00, 0x00, 0x03, 0x00, 0x08, 0x00, 0x00,
        0x03, 0x01, 0x90, 0x78, 0xa1, 0x4c, 0xb0, 0x01, 0x00, 0x06, 0x68, 0xeb, 0xe3, 0xcb, 0x22,
        0xc0, 0xfd, 0xfa, 0xfa, 0x00,
    ];
    const H264_HDR_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x1d, 0x06, 0x89, 0x18, 0x33, 0xc2, 0x86, 0xc4, 0x1d, 0x4c, 0x0b, 0xb8,
        0x84, 0xd0, 0x3e, 0x80, 0x3d, 0x13, 0x40, 0x42, 0x00, 0x98, 0x96, 0x80, 0x00, 0x00, 0x03,
        0x00, 0x01, 0x80, 0x00, 0x00, 0x00, 0x08, 0x06, 0x90, 0x04, 0x03, 0xe8, 0x01, 0x90, 0x80,
        0x00, 0x00, 0x00, 0x28, 0x65, 0x88, 0x84, 0x00, 0x47, 0xda, 0xe3, 0x98, 0x5b, 0xd7, 0x57,
        0xda, 0x42, 0x3e, 0x83, 0x89, 0x96, 0xcb, 0xc5, 0x1b, 0x42, 0x22, 0xad, 0x82, 0xba, 0x21,
        0x9b, 0x94, 0xad, 0xfa, 0x63, 0x37, 0x75, 0x85, 0xbb, 0xe5, 0x91, 0x04, 0x1b, 0x44,
    ];
    // H264_CROP: -s 1920x1080 -r 30000/1001 -c:v libx264 -preset ultrafast
    const H264_CROP_CONFIG: &[u8] = &[
        0x01, 0x42, 0xc0, 0x28, 0xff, 0xe1, 0x00, 0x17, 0x67, 0x42, 0xc0, 0x28, 0xda, 0x01, 0xe0,
        0x08, 0x9f, 0x97, 0x01, 0x10, 0x00, 0x00, 0x3e, 0x90, 0x00, 0x0e, 0xa6, 0x00, 0xf1, 0x83,
        0x2a, 0x01, 0x00, 0x04, 0x68, 0xce, 0x0f, 0xc8,
    ];
    const H264_CROP_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x28, 0x65, 0x88, 0x84, 0x3a, 0x0c, 0x60, 0x01, 0xe2, 0x02, 0x21, 0x5c,
        0x21, 0x55, 0x54, 0xe8, 0x57, 0xb0, 0x0c, 0x4e, 0x00, 0x56, 0x9b, 0x06, 0x63, 0x1b, 0x6a,
        0x10, 0x10, 0x21, 0x91, 0x01, 0x02, 0x30, 0x00, 0x72, 0x32, 0xf0, 0xa6, 0xa8, 0x83,
    ];
    // H264_GRAY: -pix_fmt gray -c:v libx264
    const H264_GRAY_CONFIG: &[u8] = &[
        0x01, 0x64, 0x00, 0x0d, 0xff, 0xe1, 0x00, 0x19, 0x67, 0x64, 0x00, 0x0d, 0xf3, 0x65, 0x05,
        0x07, 0xec, 0x05, 0xb2, 0x00, 0x00, 0x03, 0x00, 0x02, 0x00, 0x00, 0x03, 0x00, 0x64, 0x1e,
        0x28, 0x53, 0x2c, 0x01, 0x00, 0x06, 0x68, 0xeb, 0xe3, 0xcb, 0x22, 0xc0, 0xfc, 0xf8, 0xf8,
        0x00,
    ];
    const H264_GRAY_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x28, 0x65, 0x88, 0x84, 0x00, 0x47, 0xda, 0xe3, 0x98, 0x5b, 0xd7, 0x57,
        0xc6, 0x76, 0xbc, 0x4a, 0xfc, 0x3c, 0xbb, 0x14, 0x6d, 0x08, 0x8a, 0x70, 0x1f, 0x4e, 0xed,
        0xcd, 0x03, 0x23, 0x77, 0x29, 0x4b, 0x09, 0xa1, 0xcf, 0x60, 0x5a, 0x83, 0x13, 0xd3,
    ];
    // H264_RGB: -c:v libx264rgb
    const H264_RGB_CONFIG: &[u8] = &[
        0x01, 0xf4, 0x00, 0x0d, 0xff, 0xe1, 0x00, 0x1d, 0x67, 0xf4, 0x00, 0x0d, 0x91, 0x9b, 0x28,
        0x28, 0x3f, 0x60, 0x2d, 0xc0, 0x80, 0x80, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10, 0x00, 0x00,
        0x03, 0x03, 0x20, 0xf1, 0x42, 0x99, 0x60, 0x01, 0x00, 0x06, 0x68, 0xeb, 0xe3, 0xcb, 0x22,
        0xc0, 0xff, 0xf8, 0xf8, 0x00,
    ];
    const H264_RGB_PACKET: &[u8] = &[
        0x00, 0x00, 0x00, 0x28, 0x65, 0x88, 0x84, 0x00, 0x77, 0xbb, 0xc8, 0x36, 0xa1, 0x62, 0xff,
        0xf0, 0xf2, 0xff, 0x5a, 0xf4, 0x7d, 0xd3, 0x3c, 0x06, 0xeb, 0xc3, 0xe5, 0x6e, 0xa2, 0x29,
        0xf4, 0xd3, 0xf6, 0x2b, 0x4e, 0x56, 0xbf, 0x2e, 0x98, 0xee, 0x96, 0xd1, 0x59, 0x3b,
    ];

    fn avc(config: &[u8], packet: &[u8]) -> Probe {
        probe(
            "h264",
            CodecConfig::Avc(config.to_vec()),
            Framing::LengthPrefixed(4),
            Some(b"avc1"),
            &[packet],
        )
    }

    fn video(probe: &Probe) -> &VideoDetails {
        probe.stream.video().unwrap()
    }

    /// The SPS and the PPS of an avcC box with one of each.
    fn parameter_sets(config: &[u8]) -> (&[u8], &[u8]) {
        let sps_len = usize::from(u16::from_be_bytes([config[6], config[7]]));
        let sps = &config[8..8 + sps_len];
        let rest = &config[8 + sps_len + 1..];
        let pps_len = usize::from(u16::from_be_bytes([rest[0], rest[1]]));
        (sps, &rest[2..2 + pps_len])
    }

    // ffprobe: High, level 13, 320x240, yuv420p, has_b_frames 2, SAR 1:1,
    // field_order progressive, closed_captions 0.
    #[test]
    fn reads_high_profile() {
        let probe = avc(H264_HIGH_CONFIG, H264_HIGH_PACKET);
        let stream = &probe.stream;
        assert_eq!(stream.profile.as_deref(), Some("High"));
        assert_eq!(stream.level.as_deref(), Some("1.3"));
        assert_eq!(stream.level_idc, Some(13));
        assert_eq!(stream.codec_string.as_deref(), Some("avc1.64000d"));
        let video = video(&probe);
        assert_eq!((video.width, video.height), (Some(320), Some(240)));
        assert_eq!(video.bit_depth, Some(8));
        assert_eq!(video.chroma_subsampling, Some(ChromaSubsampling::Yuv420));
        assert_eq!(video.pixel_format.as_deref(), Some("yuv420p"));
        assert_eq!(video.sample_aspect_ratio, Rational::new(1, 1));
        assert_eq!(video.has_b_frames, Some(true));
        assert_eq!(video.field_order, Some(FieldOrder::Progressive));
        assert_eq!(video.interlaced, Some(false));
        assert_eq!(video.closed_captions, Some(false));
        assert_eq!(video.color_primaries, None);
        assert!(video.hdr_formats.is_empty());
        assert_eq!(probe.state.frame_rate, Rational::new(25, 1));
        assert_eq!(probe.state.fixed_frame_rate, Some(false));
        assert!(probe.done);
        assert_eq!(probe.parsed, [Some(ParsedPacket { repeat_pict: 1 })]);
    }

    // ffprobe: High, level 30, 720x576, field_order tt.
    #[test]
    fn reads_interlaced_stream() {
        let probe = avc(H264_HRD_TFF_CONFIG, H264_HRD_TFF_PACKET);
        assert_eq!(probe.stream.level.as_deref(), Some("3"));
        assert_eq!(probe.stream.level_idc, Some(30));
        let video = video(&probe);
        assert_eq!((video.width, video.height), (Some(720), Some(576)));
        assert_eq!(video.interlaced, Some(true));
        // From `pic_struct` 3 (top, bottom) of the pic_timing SEI, which
        // needs the HRD delay lengths of the SPS.
        assert_eq!(video.field_order, Some(FieldOrder::Tt));
        assert_eq!(probe.parsed, [Some(ParsedPacket { repeat_pict: 1 })]);
        assert_eq!(probe.state.video.timecode, None);
    }

    // ffprobe: Constrained Baseline, level 11, 128x96, has_b_frames 0.
    #[test]
    fn reads_level_1b() {
        let probe = avc(H264_LEVEL1B_CONFIG, H264_LEVEL1B_PACKET);
        assert_eq!(
            probe.stream.profile.as_deref(),
            Some("Constrained Baseline")
        );
        assert_eq!(probe.stream.level.as_deref(), Some("1b"));
        assert_eq!(probe.stream.level_idc, Some(11));
        assert_eq!(probe.stream.codec_string.as_deref(), Some("avc1.42d00b"));
        assert_eq!(video(&probe).has_b_frames, Some(false));
        assert_eq!(probe.state.frame_rate, Rational::new(15, 1));
    }

    // ffprobe: High 10, yuv420p10le, tv, bt2020nc, smpte2084, bt2020, and
    // the mastering display and content light level side data.
    #[test]
    fn reads_hdr_metadata() {
        let probe = avc(H264_HDR_CONFIG, H264_HDR_PACKET);
        assert_eq!(probe.stream.profile.as_deref(), Some("High 10"));
        let video = video(&probe);
        assert_eq!(video.pixel_format.as_deref(), Some("yuv420p10le"));
        assert_eq!(video.color_range, Some(ColorRange::Tv));
        assert_eq!(video.color_space, Some("bt2020nc"));
        assert_eq!(video.color_transfer, Some("smpte2084"));
        assert_eq!(video.color_primaries, Some("bt2020"));
        let md = video.mastering_display.unwrap();
        assert_eq!(md.red, (0.68, 0.32));
        assert_eq!(md.white_point, (0.3127, 0.329));
        assert_eq!((md.min_luminance, md.max_luminance), (0.0001, 1000.0));
        let cll = video.content_light_level.unwrap();
        assert_eq!((cll.max_cll, cll.max_fall), (1000, 400));
        assert_eq!(video.hdr_formats, [HdrFormat::Hdr10]);
    }

    // ffprobe: Constrained Baseline, level 40, 1920x1080 (cropped from
    // 1088 lines).
    #[test]
    fn reads_annex_b_without_config() {
        let (sps, pps) = parameter_sets(H264_CROP_CONFIG);
        let mut data = testing::to_annex_b(&testing::length_prefixed(&[sps, pps]));
        data.extend_from_slice(&testing::to_annex_b(H264_CROP_PACKET));
        let probe = probe(
            "h264",
            CodecConfig::None,
            Framing::AnnexB,
            Some(b"avc3"),
            &[&data],
        );
        assert!(probe.done);
        assert_eq!(probe.stream.level.as_deref(), Some("4"));
        assert_eq!(probe.stream.codec_string.as_deref(), Some("avc3.42c028"));
        let video = video(&probe);
        assert_eq!((video.width, video.height), (Some(1920), Some(1080)));
        assert_eq!(probe.state.frame_rate, Rational::new(30000, 1001));
    }

    // ffprobe: High, yuvj420p, pc (FFmpeg decodes monochrome as 4:2:0).
    #[test]
    fn reads_monochrome() {
        let probe = avc(H264_GRAY_CONFIG, H264_GRAY_PACKET);
        let video = video(&probe);
        assert_eq!(video.chroma_subsampling, Some(ChromaSubsampling::Yuv400));
        assert_eq!(video.pixel_format.as_deref(), Some("yuv420p"));
        assert_eq!(video.color_range, Some(ColorRange::Pc));
    }

    // ffprobe: High 4:4:4 Predictive, gbrp, pc, gbr.
    #[test]
    fn reads_rgb() {
        let probe = avc(H264_RGB_CONFIG, H264_RGB_PACKET);
        assert_eq!(
            probe.stream.profile.as_deref(),
            Some("High 4:4:4 Predictive")
        );
        assert_eq!(probe.stream.codec_string.as_deref(), Some("avc1.f4000d"));
        let video = video(&probe);
        assert_eq!(video.color_space, Some("gbr"));
        assert_eq!(video.pixel_format.as_deref(), Some("gbrp"));
    }

    #[test]
    fn finds_captions_and_dolby_vision() {
        let mut sei = vec![0x06, 0x04, 17, 0xB5, 0x00, 0x31];
        sei.extend_from_slice(b"GA94");
        sei.extend_from_slice(&[
            0x03, 0xC2, 0xFF, 0xFC, 0x94, 0x2C, 0xFC, 0x80, 0x80, 0xFF, 0x80,
        ]);
        let rpu = [0x1C, 0x19, 0x08, 0x09];
        let mut packet = testing::length_prefixed(&[&sei, &rpu]);
        packet.extend_from_slice(H264_HIGH_PACKET);
        let probe = avc(H264_HIGH_CONFIG, &packet);
        let video = video(&probe);
        assert_eq!(video.closed_captions, Some(true));
        assert!(probe.state.video.dolby_vision_rpu);
        assert_eq!(video.hdr_formats, [HdrFormat::DolbyVision]);
    }

    #[test]
    fn reads_pic_timing_timecode() {
        let sps = Sps {
            pic_struct_present: true,
            time_offset_length: 0,
            ..Sps::default()
        };
        // pic_struct 0, clock_timestamp_flag 1, ct_type 0, nuit 0,
        // counting_type 4, full 1, discontinuity 0, cnt_dropped 1,
        // n_frames 12, seconds 34, minutes 56, hours 1.
        let payload = pack("0000 1 00 0 00100 1 0 1 00001100 100010 111000 00001");
        let timing = parse_pic_timing(&payload, &sps).unwrap();
        assert_eq!(timing.pic_struct, Some(0));
        assert_eq!(timing.timecode.as_deref(), Some("01:56:34;12"));
        // Not drop frame with counting_type 0.
        let payload = pack("0000 1 00 0 00000 1 0 1 00001100 100010 111000 00001");
        let timing = parse_pic_timing(&payload, &sps).unwrap();
        assert_eq!(timing.timecode.as_deref(), Some("01:56:34:12"));
        assert_eq!(parse_pic_timing(&pack("1111"), &sps), None);
    }

    /// Makes a slice NAL unit for the SPS of `H264_HRD_TFF_CONFIG`.
    fn field_slice(sps: &Sps, idr: bool, slice_type: &str, bottom: bool) -> Vec<u8> {
        let mut bits = String::from("1"); // first_mb_in_slice 0
        bits += slice_type;
        bits += "1"; // pic_parameter_set_id 0
        bits += &"0".repeat(sps.log2_max_frame_num as usize);
        bits += "1"; // field_pic_flag
        bits += if bottom { "1" } else { "0" };
        if idr {
            bits += "1"; // idr_pic_id 0
        }
        bits += &"0".repeat(sps.log2_max_poc_lsb as usize);
        bits += "1"; // stop bit
        let mut nal = vec![if idr { 0x65 } else { 0x61 }];
        nal.extend_from_slice(&pack(&bits));
        nal
    }

    #[test]
    fn reads_field_pictures() {
        let (sps_unit, _) = parameter_sets(H264_HRD_TFF_CONFIG);
        let sps = parse_sps(&sps_unit[1..]).unwrap();
        assert!(!sps.frame_mbs_only);
        let top = testing::length_prefixed(&[&field_slice(&sps, true, "0001000", false)]);
        let bottom = testing::length_prefixed(&[&field_slice(&sps, false, "0001000", true)]);
        let probe = avc(H264_HRD_TFF_CONFIG, &top);
        assert!(!probe.done);
        assert_eq!(video(&probe).field_order, None);
        assert_eq!(probe.parsed, [Some(ParsedPacket { repeat_pict: 0 })]);
        let probe = testing::probe(
            "h264",
            CodecConfig::Avc(H264_HRD_TFF_CONFIG.to_vec()),
            Framing::LengthPrefixed(4),
            None,
            &[&top, &bottom],
        );
        assert!(probe.done);
        assert_eq!(video(&probe).field_order, Some(FieldOrder::Tt));
        // A B slice (slice_type 6) sets has_b_frames.
        let b = testing::length_prefixed(&[&field_slice(&sps, false, "00111", false)]);
        let probe = avc(H264_LEVEL1B_CONFIG, H264_LEVEL1B_PACKET);
        assert_eq!(video(&probe).has_b_frames, Some(false));
        let probe = testing::probe(
            "h264",
            CodecConfig::Avc(H264_HRD_TFF_CONFIG.to_vec()),
            Framing::LengthPrefixed(4),
            None,
            &[&b],
        );
        assert!(probe.state.video.b_pictures);
    }

    #[test]
    fn keeps_container_size() {
        let sps = Sps {
            coded_width: 1920,
            coded_height: 1088,
            ..Sps::default()
        };
        let mut video = VideoDetails {
            width: Some(1920),
            height: Some(1080),
            ..VideoDetails::default()
        };
        apply_dimensions(&mut video, &sps);
        assert_eq!(video.height, Some(1080));
        video.height = Some(1000);
        apply_dimensions(&mut video, &sps);
        assert_eq!(video.height, Some(1088));
    }

    #[test]
    fn names_profiles_and_levels() {
        assert_eq!(profile_name(66, 0x00), Some("Baseline"));
        assert_eq!(profile_name(110, 0x10), Some("High 10 Intra"));
        assert_eq!(profile_name(244, 0x00), Some("High 4:4:4 Predictive"));
        assert_eq!(profile_name(83, 0x00), None);
        assert_eq!(level_name(66, 0x00, 9), "1b");
        assert_eq!(level_name(100, 0x10, 11), "1.1");
        assert_eq!(level_name(100, 0x00, 41), "4.1");
        assert_eq!(level_name(100, 0x00, 50), "5");
    }

    #[test]
    fn survives_malformed_input() {
        testing::mangle(
            "h264",
            CodecConfig::Avc,
            H264_HRD_TFF_CONFIG,
            H264_HRD_TFF_PACKET,
        );
        let (sps, pps) = parameter_sets(H264_HDR_CONFIG);
        let mut packet = testing::length_prefixed(&[sps, pps]);
        packet.extend_from_slice(H264_HDR_PACKET);
        testing::mangle("h264", |_| CodecConfig::None, &[], &packet);
    }
}
