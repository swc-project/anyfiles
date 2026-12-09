//! The MPEG-TS demuxer, for 188-byte packets, the 192-byte packets of
//! M2TS (BDAV), and 204-byte packets with Reed-Solomon bytes, as
//! libavformat/mpegts.c of FFmpeg 7.0.2.
//!
//! The demuxer reads the PAT and the PMT of each program, makes a stream
//! for each elementary stream in PMT order (the order in which FFmpeg
//! creates them), and names the codec from the stream type, the
//! registration descriptor, and the other descriptors, as
//! `mpegts_set_stream_info` and `ff_parse_mpeg2_descriptor`. After the
//! first PMT, a PID with PES packets that no PMT lists also becomes a
//! stream (`auto_guess`).

use std::collections::HashMap;

use super::Session;
use super::duration::{self, EndPacket};
use super::guess::Scope;
use super::pes::{PesAssembler, PesPacket};
use crate::codec::{self, CodecConfig};
use crate::demux::{Demuxed, StreamState};
use crate::info::StreamKind;
use crate::input::{self, Input};
use crate::source::SourceKind;
use crate::{ReadVideoInfoOptions, VideoFormat};

/// The size of a TS packet without the M2TS or Reed-Solomon bytes.
const TS_PACKET_SIZE: usize = 188;

/// The packet sizes that the demuxer accepts, in the order of preference.
const PACKET_SIZES: [usize; 3] = [188, 192, 204];

/// The bytes that the packet size detection reads (`PROBE_PACKET_MAX_BUF`).
const PROBE_BYTES: usize = 8192;

/// `MAX_SECTION_SIZE`.
const MAX_SECTION_SIZE: usize = 4096;

/// The most bytes that a resync skips (`resync_size`).
const RESYNC_SIZE: u64 = 65536;

/// The PIDs of the tables.
const PAT_PID: u16 = 0;

/// The stream type of PES private data.
const PRIVATE_DATA: u8 = 0x06;

/// The codec and the kind of a stream.
type Codec = (StreamKind, &'static str);

/// `ISO_types`.
fn iso_type(stream_type: u8) -> Option<Codec> {
    use StreamKind::{Audio, Video};
    Some(match stream_type {
        0x01 | 0x02 => (Video, "mpeg2video"),
        0x03 | 0x04 => (Audio, "mp3"),
        0x0f | 0x1c => (Audio, "aac"),
        0x10 => (Video, "mpeg4"),
        0x1b | 0x20 => (Video, "h264"),
        0x21 => (Video, "jpeg2000"),
        0x24 => (Video, "hevc"),
        0x33 => (Video, "vvc"),
        0x42 => (Video, "cavs"),
        0xd1 => (Video, "dirac"),
        0xd2 => (Video, "avs2"),
        0xd4 => (Video, "avs3"),
        0xea => (Video, "vc1"),
        _ => return None,
    })
}

/// `HDMV_types`, for programs with the registration `HDMV` or `HDPR`.
fn hdmv_type(stream_type: u8) -> Option<Codec> {
    use StreamKind::{Audio, Subtitle};
    Some(match stream_type {
        0x80 => (Audio, "pcm_bluray"),
        0x81 => (Audio, "ac3"),
        0x82 | 0x85 | 0x86 | 0xa2 => (Audio, "dts"),
        0x83 => (Audio, "truehd"),
        0x84 | 0xa1 => (Audio, "eac3"),
        0x90 => (Subtitle, "hdmv_pgs_subtitle"),
        0x92 => (Subtitle, "hdmv_text_subtitle"),
        _ => return None,
    })
}

/// `MISC_types` and `HLS_SAMPLE_ENC_types`.
fn misc_type(stream_type: u8) -> Option<Codec> {
    use StreamKind::{Audio, Video};
    Some(match stream_type {
        0x81 | 0xc1 => (Audio, "ac3"),
        0x8a => (Audio, "dts"),
        0xdb => (Video, "h264"),
        0xcf => (Audio, "aac"),
        0xc2 => (Audio, "eac3"),
        _ => return None,
    })
}

/// `REGD_types`: the codec of a registration descriptor.
fn registration_type(tag: &[u8; 4]) -> Option<Codec> {
    use StreamKind::{Audio, Data, Video};
    Some(match tag {
        b"drac" => (Video, "dirac"),
        b"AC-3" => (Audio, "ac3"),
        b"AC-4" => (Audio, "ac4"),
        b"BSSD" => (Audio, "s302m"),
        b"DTS1" | b"DTS2" | b"DTS3" => (Audio, "dts"),
        b"EAC3" => (Audio, "eac3"),
        b"HEVC" => (Video, "hevc"),
        b"VVC " => (Video, "vvc"),
        b"KLVA" => (Data, "klv"),
        b"VANC" => (Data, "smpte_2038"),
        b"ID3 " => (Data, "timed_id3"),
        b"VC-1" => (Video, "vc1"),
        b"Opus" => (Audio, "opus"),
        _ => return None,
    })
}

/// `METADATA_types`.
fn metadata_type(tag: &[u8; 4]) -> Option<Codec> {
    Some(match tag {
        b"KLVA" => (StreamKind::Data, "klv"),
        b"ID3 " => (StreamKind::Data, "timed_id3"),
        _ => return None,
    })
}

/// `DESC_types`: the codec of a descriptor of a private data stream.
fn descriptor_type(tag: u8) -> Option<Codec> {
    use StreamKind::{Audio, Subtitle};
    Some(match tag {
        0x6a => (Audio, "ac3"),
        0x7a => (Audio, "eac3"),
        0x7b => (Audio, "dts"),
        0x56 => (Subtitle, "dvb_teletext"),
        0x59 => (Subtitle, "dvb_subtitle"),
        _ => return None,
    })
}

/// The CRC-32 of MPEG-2 sections (polynomial 0x04C11DB7, not reflected).
fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in data {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// The ffprobe `codec_tag_string` of a codec tag (`av_fourcc2str`), or
/// `None` for the tag 0.
fn tag_string(tag: u32) -> Option<String> {
    if tag == 0 {
        return None;
    }
    let mut text = String::new();
    for byte in tag.to_le_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'.' | b'_' | b'-') {
            text.push(char::from(byte));
        } else {
            text.push_str(&format!("[{byte}]"));
        }
    }
    Some(text)
}

/// The packet layout: the packet size and the offset of the first sync
/// byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    size: usize,
    sync: u64,
}

/// Finds the packet size and the first packet, as `get_packet_size`: the
/// size and the start with the longest run of sync bytes.
fn detect_layout(data: &[u8]) -> Option<Layout> {
    let mut best: Option<(usize, Layout)> = None;
    for &size in &PACKET_SIZES {
        for start in 0..size.min(data.len()) {
            if data.get(start) != Some(&0x47) {
                continue;
            }
            let run = (start..data.len())
                .step_by(size)
                .take_while(|&i| data.get(i) == Some(&0x47))
                .count();
            if best.is_none_or(|(b, _)| run > b) {
                best = Some((
                    run,
                    Layout {
                        size,
                        sync: start as u64,
                    },
                ));
            }
        }
    }
    best.filter(|(run, _)| *run >= 1).map(|(_, layout)| layout)
}

/// A section being assembled (`write_section_data`).
#[derive(Clone, Debug, Default)]
struct Section {
    data: Vec<u8>,
    ended: bool,
}

impl Section {
    /// Adds bytes; returns the sections with a valid CRC that end in them.
    fn push(&mut self, data: &[u8], start: bool) -> Vec<Vec<u8>> {
        if start {
            self.data.clear();
            self.ended = false;
        } else if self.ended {
            return Vec::new();
        }
        let room = MAX_SECTION_SIZE.saturating_sub(self.data.len());
        self.data.extend_from_slice(&data[..data.len().min(room)]);
        let mut done = Vec::new();
        let mut offset = 0;
        while offset < MAX_SECTION_SIZE && self.data.get(offset).is_some_and(|&b| b != 0xff) {
            let Some(header) = self.data.get(offset..offset + 3) else {
                break;
            };
            let len = (usize::from(u16::from_be_bytes([header[1], header[2]])) & 0xfff) + 3;
            if len > MAX_SECTION_SIZE {
                break;
            }
            let Some(section) = self.data.get(offset..offset + len) else {
                self.ended = false;
                break;
            };
            self.ended = true;
            if crc32(section) == 0 {
                done.push(section.to_vec());
            }
            offset += len;
        }
        done
    }
}

/// What a PID carries.
#[derive(Clone, Debug)]
enum Filter {
    /// A PAT or a PMT.
    Section {
        section: Section,
        /// The version and CRC of the last section that was handled.
        last: Option<(u8, u32)>,
        pmt: bool,
    },
    /// PES packets.
    Pes {
        assembler: PesAssembler,
        /// The stream, once a PMT or a PES header made it.
        stream: Option<usize>,
        /// The AC-3 stream of an HDMV TrueHD PID.
        sub_stream: Option<usize>,
        /// The stream type of the PMT; 0 for a guessed PID.
        stream_type: u8,
    },
}

/// The demuxer state.
struct Ts {
    layout: Layout,
    filters: HashMap<u16, Filter>,
    /// A PMT with streams was read: the header phase of FFmpeg ends.
    header_done: bool,
    /// PES PIDs that no PMT lists become streams.
    auto_guess: bool,
    /// New streams are not made (the end passes).
    skip_changes: bool,
    /// The continuity counter of each PID.
    counters: HashMap<u16, u8>,
}

/// Reads an MPEG-TS file.
pub(crate) fn read(
    input: &mut Input<'_>,
    options: &ReadVideoInfoOptions,
) -> input::Result<Demuxed> {
    let format = VideoFormat::MpegTs;
    let probe = input.peek(0, PROBE_BYTES)?.to_vec();
    let Some(layout) = detect_layout(&probe) else {
        return input::invalid(format, "no MPEG-TS sync byte");
    };
    let mut session = Session::new(format, options);
    let mut ts = Ts {
        layout,
        filters: HashMap::from([(
            PAT_PID,
            Filter::Section {
                section: Section::default(),
                last: None,
                pmt: false,
            },
        )]),
        header_done: false,
        auto_guess: false,
        skip_changes: false,
        counters: HashMap::new(),
    };
    let mut offset = layout.sync;
    // The header phase: until the first PMT, up to `probe_size` bytes.
    let mut header_bytes = 0u64;
    while !ts.header_done && header_bytes < options.probe_size {
        let Some(next) = ts.packet(input, &mut session, offset, Mode::Head)? else {
            break;
        };
        header_bytes += next - offset;
        offset = next;
    }
    ts.auto_guess = true;
    // The first-packet step.
    let mut at_end = false;
    while !session.head_done() {
        let Some(next) = ts.packet(input, &mut session, offset, Mode::Head)? else {
            at_end = true;
            break;
        };
        session.count(next - offset);
        offset = next;
    }
    // At the end of the input, FFmpeg flushes the demuxer and the parsers,
    // and the analysis sees their last packets.
    if at_end {
        ts.flush(&mut session, Mode::Head);
        session.flush();
    }
    let mut timings;
    if options.scan {
        if !at_end {
            while let Some(next) = ts.packet(input, &mut session, offset, Mode::Head)? {
                offset = next;
            }
            ts.flush(&mut session, Mode::Head);
            session.flush();
        }
        timings = session.timings();
    } else if let (Some(size), false) = (input.size(), input.kind() == SourceKind::Forward) {
        timings = session.timings();
        ts.skip_changes = true;
        duration::end_passes(&mut timings, size, |start, f| {
            let packets = ts.tail(input, &mut session, start)?;
            for packet in &packets {
                if !f(packet) {
                    break;
                }
            }
            Ok(())
        })?;
    } else {
        ts.skip_changes = true;
        while !at_end {
            match ts.packet(input, &mut session, offset, Mode::End)? {
                Some(next) => offset = next,
                None => at_end = true,
            }
        }
        ts.flush(&mut session, Mode::End);
        timings = session.timings();
        let size = input.size().unwrap_or(offset);
        let end = std::mem::take(&mut session.end);
        duration::end_passes(&mut timings, size, |start, f| {
            for packet in end.from(start) {
                if !f(packet) {
                    break;
                }
            }
            Ok(())
        })?;
    }
    let size = input.size();
    Ok(session.finish(timings, size))
}

/// What the demuxer does with the PES packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The header phase and the first-packet step (and `scan`): every
    /// packet goes to the session.
    Head,
    /// A read to the end: the PES packets become end packets.
    End,
}

impl Ts {
    /// Reads the TS packet at `offset`, after a resync when needed.
    /// Returns the offset of the next packet, or `None` at the end of the
    /// input.
    fn packet(
        &mut self,
        input: &mut Input<'_>,
        session: &mut Session<'_>,
        offset: u64,
        mode: Mode,
    ) -> input::Result<Option<u64>> {
        let mut offset = offset;
        let mut packet = [0u8; TS_PACKET_SIZE];
        loop {
            let data = input.peek(offset, TS_PACKET_SIZE)?;
            if data.len() < TS_PACKET_SIZE {
                if !data.is_empty() {
                    session.truncated = true;
                }
                return Ok(None);
            }
            if data[0] == 0x47 {
                packet.copy_from_slice(data);
                break;
            }
            match self.resync(input, offset)? {
                Some(next) => offset = next,
                None => return Ok(None),
            }
        }
        input.tick(self.layout.size as u64)?;
        self.handle(session, &packet, offset, mode)?;
        Ok(Some(offset + self.layout.size as u64))
    }

    /// Finds the next sync byte after `offset` that a sync byte follows
    /// one packet later.
    fn resync(&mut self, input: &mut Input<'_>, offset: u64) -> input::Result<Option<u64>> {
        let size = self.layout.size as u64;
        let mut pos = offset + 1;
        while pos < offset + RESYNC_SIZE {
            let window = input.peek(pos, 4096)?.to_vec();
            if window.is_empty() {
                return Ok(None);
            }
            for (i, &byte) in window.iter().enumerate() {
                if byte != 0x47 {
                    continue;
                }
                let candidate = pos + i as u64;
                let next = input.peek(candidate + size, 1)?;
                if next.is_empty() || next[0] == 0x47 {
                    return Ok(Some(candidate));
                }
            }
            input.tick(window.len() as u64)?;
            pos += window.len() as u64;
        }
        Ok(None)
    }

    /// `handle_packet`.
    fn handle(
        &mut self,
        session: &mut Session<'_>,
        packet: &[u8; TS_PACKET_SIZE],
        offset: u64,
        mode: Mode,
    ) -> input::Result<()> {
        let pid = u16::from_be_bytes([packet[1], packet[2]]) & 0x1fff;
        let start = packet[1] & 0x40 != 0;
        if !self.filters.contains_key(&pid) {
            if !(self.auto_guess && start && !self.skip_changes) || pid == 0x1fff {
                return Ok(());
            }
            self.filters.insert(
                pid,
                Filter::Pes {
                    assembler: PesAssembler::default(),
                    stream: None,
                    sub_stream: None,
                    stream_type: 0,
                },
            );
        }
        let afc = (packet[3] >> 4) & 3;
        if afc == 0 {
            return Ok(());
        }
        let has_adaptation = afc & 2 != 0;
        let has_payload = afc & 1 != 0;
        let discontinuity = has_adaptation && packet[4] != 0 && packet[5] & 0x80 != 0;
        let cc = packet[3] & 0xf;
        let last = self.counters.insert(pid, cc);
        let cc_ok = pid == 0x1fff
            || discontinuity
            || last.is_none_or(|last| {
                let expected = if has_payload { (last + 1) & 0xf } else { last };
                expected == cc
            });
        let mut p = 4;
        if has_adaptation {
            p += 1 + usize::from(packet[4]);
        }
        if p >= TS_PACKET_SIZE || !has_payload {
            return Ok(());
        }
        let payload = &packet[p..];
        let Some(filter) = self.filters.get_mut(&pid) else {
            return Ok(());
        };
        match filter {
            Filter::Section { section, .. } => {
                let mut sections = Vec::new();
                if start {
                    let len = usize::from(payload[0]);
                    let rest = &payload[1..];
                    if len > rest.len() {
                        return Ok(());
                    }
                    if len > 0 && cc_ok {
                        sections.extend(section.push(&rest[..len], false));
                    }
                    if len < rest.len() {
                        sections.extend(section.push(&rest[len..], true));
                    }
                } else if cc_ok {
                    sections.extend(section.push(payload, false));
                }
                for data in sections {
                    self.section(session, pid, &data)?;
                }
            }
            Filter::Pes { assembler, .. } => {
                let packets = assembler.push(payload, start, offset);
                for packet in packets {
                    self.pes(session, pid, packet, mode)?;
                }
            }
        }
        Ok(())
    }

    /// Gives the PES packets that are not complete to the session, at the
    /// end of the input.
    fn flush(&mut self, session: &mut Session<'_>, mode: Mode) {
        let mut pids: Vec<u16> = self.filters.keys().copied().collect();
        pids.sort_unstable();
        for pid in pids {
            let packet = match self.filters.get_mut(&pid) {
                Some(Filter::Pes { assembler, .. }) => assembler.flush(),
                _ => None,
            };
            if let Some(packet) = packet {
                let _ = self.pes(session, pid, packet, mode);
            }
        }
    }

    /// Handles a complete PES packet of `pid`.
    fn pes(
        &mut self,
        session: &mut Session<'_>,
        pid: u16,
        packet: PesPacket,
        mode: Mode,
    ) -> input::Result<()> {
        let Some(Filter::Pes {
            stream, sub_stream, ..
        }) = self.filters.get(&pid)
        else {
            return Ok(());
        };
        let (stream, sub_stream) = (*stream, *sub_stream);
        let index = match stream {
            Some(index) => index,
            None => {
                if self.skip_changes || packet.stream_id == 0xbe {
                    return Ok(());
                }
                // A PID that no PMT lists: the codec comes from the payload.
                let mut state = StreamState::new(StreamKind::Data);
                state.stream.id = Some(u64::from(pid));
                let index = session.add_stream(state, Some(Scope::Any))?;
                if let Some(Filter::Pes { stream, .. }) = self.filters.get_mut(&pid) {
                    *stream = Some(index);
                }
                index
            }
        };
        let index = match (sub_stream, packet.extended_stream_id) {
            (Some(sub), Some(0x76)) => sub,
            _ => index,
        };
        let size = packet.payload.len() as u64;
        match mode {
            Mode::Head => {
                session.pes(index, packet.payload, packet.pts, packet.dts, packet.offset);
            }
            Mode::End => session.end_packet(index, packet.pts, packet.dts, packet.offset, size),
        }
        Ok(())
    }

    /// Handles a PSI section of `pid`.
    fn section(&mut self, session: &mut Session<'_>, pid: u16, data: &[u8]) -> input::Result<()> {
        let Some(Filter::Section { last, pmt, .. }) = self.filters.get_mut(&pid) else {
            return Ok(());
        };
        let is_pmt = *pmt;
        // parse_section_header: table ID, length, ID, version, current_next.
        if data.len() < 12 {
            return Ok(());
        }
        let table_id = data[0];
        let version = (data[5] >> 1) & 0x1f;
        let current = data[5] & 1 != 0;
        let crc = u32::from_be_bytes([
            data[data.len() - 4],
            data[data.len() - 3],
            data[data.len() - 2],
            data[data.len() - 1],
        ]);
        if !current {
            return Ok(());
        }
        // skip_identical.
        if *last == Some((version, crc)) {
            return Ok(());
        }
        *last = Some((version, crc));
        let body = &data[8..data.len() - 4];
        match (is_pmt, table_id) {
            (false, 0x00) => {
                self.pat(body);
                Ok(())
            }
            (true, 0x02) => self.pmt(session, pid, body),
            _ => Ok(()),
        }
    }

    /// `pat_cb`: opens a PMT filter for each program.
    fn pat(&mut self, body: &[u8]) {
        if self.skip_changes {
            return;
        }
        for entry in body.as_chunks::<4>().0 {
            let program = u16::from_be_bytes([entry[0], entry[1]]);
            let pmt_pid = u16::from_be_bytes([entry[2], entry[3]]) & 0x1fff;
            if program == 0 || pmt_pid == PAT_PID {
                continue;
            }
            let is_section = matches!(
                self.filters.get(&pmt_pid),
                Some(Filter::Section { pmt: true, .. })
            );
            if !is_section {
                self.filters.insert(
                    pmt_pid,
                    Filter::Section {
                        section: Section::default(),
                        last: None,
                        pmt: true,
                    },
                );
            }
        }
    }

    /// `pmt_cb`: makes the streams of a program.
    fn pmt(&mut self, session: &mut Session<'_>, pmt_pid: u16, body: &[u8]) -> input::Result<()> {
        if self.skip_changes {
            return Ok(());
        }
        let Some(info) = body.get(2..4) else {
            return Ok(());
        };
        let info_len = usize::from(u16::from_be_bytes([info[0], info[1]]) & 0xfff);
        let mut program_registration = None;
        let mut p = 4;
        let mut left = info_len;
        while left >= 2 {
            let (Some(&tag), Some(&len)) = (body.get(p), body.get(p + 1)) else {
                break;
            };
            p += 2;
            left -= 2;
            let len = usize::from(len);
            if len > left {
                break;
            }
            left -= len;
            if tag == 0x05
                && len >= 4
                && let Some(reg) = body.get(p..p + 4)
            {
                program_registration = Some([reg[0], reg[1], reg[2], reg[3]]);
            }
            p += len;
        }
        p += left;
        if p >= body.len() {
            return Ok(());
        }
        self.header_done = true;
        let hdmv = matches!(program_registration.as_ref(), Some(b"HDMV" | b"HDPR"));
        let cuei = program_registration == Some(*b"CUEI");
        while let Some(entry) = body.get(p..p + 5) {
            let stream_type = entry[0];
            let pid = u16::from_be_bytes([entry[1], entry[2]]) & 0x1fff;
            let desc_len = usize::from(u16::from_be_bytes([entry[3], entry[4]]) & 0xfff);
            p += 5;
            let Some(descriptors) = body.get(p..p + desc_len) else {
                break;
            };
            p += desc_len;
            if pid == pmt_pid {
                break;
            }
            self.es(session, stream_type, pid, descriptors, hdmv, cuei)?;
        }
        Ok(())
    }

    /// Makes the stream of one elementary stream of a PMT, or updates it.
    fn es(
        &mut self,
        session: &mut Session<'_>,
        stream_type: u8,
        pid: u16,
        descriptors: &[u8],
        hdmv: bool,
        cuei: bool,
    ) -> input::Result<()> {
        let is_pes = !(stream_type == 0x13 || (stream_type == 0x86 && cuei));
        let existing = match self.filters.get(&pid) {
            Some(Filter::Pes {
                stream,
                stream_type,
                ..
            }) => Some((*stream, *stream_type)),
            _ => None,
        };
        let index;
        let new_info;
        // The stream was made by this PMT.
        let mut new_stream = false;
        if let Some((stream, old_type)) = existing {
            index = match stream {
                Some(index) => index,
                None => {
                    let mut state = StreamState::new(StreamKind::Data);
                    state.stream.id = Some(u64::from(pid));
                    new_stream = true;
                    session.add_stream(state, None)?
                }
            };
            new_info = old_type == 0;
        } else if is_pes {
            let mut state = StreamState::new(StreamKind::Data);
            state.stream.id = Some(u64::from(pid));
            index = session.add_stream(state, None)?;
            new_info = true;
        } else {
            if self.filters.contains_key(&pid) {
                return Ok(());
            }
            let mut state = StreamState::new(StreamKind::Data);
            state.stream.id = Some(u64::from(pid));
            if stream_type == 0x86 && cuei {
                state.stream.codec = Some("scte_35".into());
            }
            index = session.add_stream(state, None)?;
            self.filters.insert(
                pid,
                Filter::Section {
                    section: Section::default(),
                    last: None,
                    pmt: false,
                },
            );
            describe(session, index, stream_type, descriptors, false);
            return Ok(());
        }
        let codec_of = |session: &Session<'_>| {
            session
                .streams
                .get(index)
                .map(|state| (state.stream.kind(), state.stream.codec.clone()))
        };
        let old_codec = codec_of(session);
        let mut sub_stream = None;
        if new_info {
            sub_stream = set_stream_info(session, index, pid, stream_type, hdmv)?;
        } else if let Some(Filter::Pes { sub_stream: s, .. }) = self.filters.get(&pid) {
            sub_stream = *s;
        }
        let needs_guess = describe(session, index, stream_type, descriptors, true);
        if let Some(sub) = sub_stream
            && let (Some(main), true) = (session.streams.get(index), sub < session.len())
        {
            let tag = main.stream.codec_tag.clone();
            if let Some(state) = session.streams.get_mut(sub) {
                state.stream.codec_tag = tag;
            }
        }
        // A PMT of a new version describes the streams again. FFmpeg sets
        // the stream info only for a new PES context (`pmt_cb`), and
        // closes the parser only when the codec changes
        // (`read_frame_internal`): the parser keeps its buffered frame and
        // the timestamps of a stream whose codec stays.
        if new_stream || new_info || codec_of(session) != old_codec {
            let guessing = session
                .tracks
                .get(index)
                .and_then(|track| track.pending.as_ref())
                .is_some_and(|pending| pending.scope.is_some());
            if guessing && !needs_guess {
                // A descriptor gave the codec of a stream that FFmpeg
                // probes: it ends the probe (`request_probe` 0), and the
                // packets that the probe held go to the new codec.
                session.end_guess(index, None);
            } else {
                // A guess in progress keeps its packets.
                if !guessing && let Some(track) = session.tracks.get_mut(index) {
                    track.pending = needs_guess.then(|| super::Pending {
                        scope: Some(Scope::Any),
                        ..super::Pending::default()
                    });
                }
                session.reset_codec(index);
            }
        }
        match self.filters.get_mut(&pid) {
            Some(Filter::Pes {
                stream,
                sub_stream: s,
                stream_type: t,
                ..
            }) => {
                *stream = Some(index);
                *s = sub_stream;
                *t = stream_type;
            }
            _ => {
                self.filters.insert(
                    pid,
                    Filter::Pes {
                        assembler: PesAssembler::default(),
                        stream: Some(index),
                        sub_stream,
                        stream_type,
                    },
                );
            }
        }
        Ok(())
    }

    /// Reads the PES packets from `start` to the end of the input, after a
    /// seek, for the end passes.
    fn tail(
        &mut self,
        input: &mut Input<'_>,
        session: &mut Session<'_>,
        start: u64,
    ) -> input::Result<Vec<EndPacket>> {
        for filter in self.filters.values_mut() {
            match filter {
                Filter::Pes { assembler, .. } => assembler.reset(),
                Filter::Section { section, .. } => *section = Section::default(),
            }
        }
        self.counters.clear();
        let mut offset = if start <= self.layout.sync {
            self.layout.sync
        } else {
            match input.peek(start, 1)?.first() {
                Some(&0x47) => start,
                Some(_) => match self.resync(input, start)? {
                    Some(offset) => offset,
                    None => return Ok(Vec::new()),
                },
                None => return Ok(Vec::new()),
            }
        };
        session.end = Default::default();
        while let Some(next) = self.packet(input, session, offset, Mode::End)? {
            offset = next;
        }
        self.flush(session, Mode::End);
        let end = std::mem::take(&mut session.end);
        Ok(end.from(0).copied().collect())
    }
}

/// `mpegts_set_stream_info`: the codec from the stream type. Returns the
/// AC-3 stream of an HDMV TrueHD PID.
fn set_stream_info(
    session: &mut Session<'_>,
    index: usize,
    pid: u16,
    stream_type: u8,
    hdmv: bool,
) -> input::Result<Option<usize>> {
    let mut codec = iso_type(stream_type);
    let mut sub_stream = None;
    if hdmv && codec.is_none() {
        codec = hdmv_type(stream_type);
        if stream_type == 0x83 {
            let mut state = StreamState::new(StreamKind::Audio);
            state.stream.id = Some(u64::from(pid));
            state.stream.codec = Some("ac3".into());
            sub_stream = Some((state, ()));
        }
    }
    if codec.is_none() {
        codec = misc_type(stream_type);
    }
    if let Some(state) = session.streams.get_mut(index) {
        state.stream.codec_tag = tag_string(u32::from(stream_type));
        if let Some((kind, name)) = codec {
            if state.stream.kind() != kind {
                state.stream.details = crate::info::Stream::new(kind).details;
            }
            state.stream.codec = Some(name.to_owned());
        } else if stream_type == PRIVATE_DATA {
            state.stream.codec = Some("bin_data".to_owned());
        }
        state.stream.codec_long_name = None;
    }
    match sub_stream {
        Some((state, ())) => Ok(Some(session.add_stream(state, None)?)),
        None => Ok(None),
    }
}

/// `ff_parse_mpeg2_descriptor` for the descriptors of a stream. Returns
/// `true` when the codec of a private data stream is still unknown, so
/// FFmpeg probes the payload.
fn describe(
    session: &mut Session<'_>,
    index: usize,
    stream_type: u8,
    descriptors: &[u8],
    pes: bool,
) -> bool {
    let Some(state) = session.streams.get_mut(index) else {
        return false;
    };
    let stream = &mut state.stream;
    // The codec is not known, or FFmpeg would still probe it.
    let mut probing =
        pes && (stream.codec.is_none() || stream.codec.as_deref() == Some("bin_data"));
    let set_codec = |stream: &mut crate::info::Stream, (kind, name): Codec| {
        if stream.kind() != kind {
            stream.details = crate::info::Stream::new(kind).details;
        }
        stream.codec = Some(name.to_owned());
        stream.codec_long_name = None;
    };
    let mut opus = None;
    let mut dovi = None;
    let mut p = 0;
    while let (Some(&tag), Some(&len)) = (descriptors.get(p), descriptors.get(p + 1)) {
        let Some(body) = descriptors.get(p + 2..p + 2 + usize::from(len)) else {
            break;
        };
        p += 2 + usize::from(len);
        if probing
            && stream_type == PRIVATE_DATA
            && let Some(codec) = descriptor_type(tag)
        {
            set_codec(stream, codec);
            probing = false;
        }
        match tag {
            0x02 => {
                if body.first().is_some_and(|b| b & 1 != 0) {
                    stream.disposition.still_image = true;
                }
            }
            0x56 | 0x59 => {
                let unit = if tag == 0x56 { 5 } else { 8 };
                if body.is_empty() || body.len() % unit != 0 {
                    if !body.is_empty() {
                        break;
                    }
                    continue;
                }
                let mut codes = Vec::new();
                for entry in body.chunks_exact(unit) {
                    codes.push(crate::tags::decode_text(&entry[..3]));
                    if tag == 0x59 && (0x20..=0x25).contains(&entry[3]) {
                        stream.disposition.hearing_impaired = true;
                    }
                }
                stream.tags.set("language", codes.join(","));
            }
            0x0a => {
                let mut codes = Vec::new();
                for entry in body.as_chunks::<4>().0 {
                    codes.push(crate::tags::decode_text(&entry[..3]));
                    match entry[3] {
                        0x01 => stream.disposition.clean_effects = true,
                        0x02 => stream.disposition.hearing_impaired = true,
                        0x03 => {
                            stream.disposition.visual_impaired = true;
                            stream.disposition.descriptions = true;
                        }
                        _ => {}
                    }
                }
                if body.len() >= 4 && body[0] != 0 {
                    stream.tags.insert("language", codes.join(","));
                }
            }
            0x05 => {
                if let Some(reg) = body.get(..4) {
                    let fourcc = [reg[0], reg[1], reg[2], reg[3]];
                    stream.codec_tag = tag_string(u32::from_le_bytes(fourcc));
                    if probing && let Some(codec) = registration_type(&fourcc) {
                        set_codec(stream, codec);
                        probing = false;
                    }
                }
            }
            0x26 => {
                let mut b = body;
                if b.get(..2) == Some(&[0xff, 0xff]) {
                    b = b.get(6..).unwrap_or(&[]);
                } else {
                    b = b.get(2..).unwrap_or(&[]);
                }
                if b.first() == Some(&0xff)
                    && let Some(reg) = b.get(1..5)
                {
                    let fourcc = [reg[0], reg[1], reg[2], reg[3]];
                    stream.codec_tag = tag_string(u32::from_le_bytes(fourcc));
                    if stream.codec.is_none()
                        && let Some(codec) = metadata_type(&fourcc)
                    {
                        set_codec(stream, codec);
                    }
                }
            }
            0x7f => {
                let Some(&ext) = body.first() else {
                    break;
                };
                if ext == 0x80
                    && stream.codec.as_deref() == Some("opus")
                    && let Some(&code) = body.get(1)
                    && code <= 8
                {
                    opus.get_or_insert(code);
                }
                if ext == 0x06 {
                    let Some(&flags) = body.get(1) else {
                        break;
                    };
                    if flags & 0x80 == 0 {
                        stream.disposition.dependent = true;
                    }
                    match (flags >> 2) & 0x1f {
                        0x01 => {
                            stream.disposition.visual_impaired = true;
                            stream.disposition.descriptions = true;
                        }
                        0x02 => stream.disposition.hearing_impaired = true,
                        0x03 => stream.disposition.visual_impaired = true,
                        _ => {}
                    }
                    if flags & 1 != 0
                        && let Some(code) = body.get(2..5)
                        && code[0] != 0
                    {
                        stream.tags.set("language", crate::tags::decode_text(code));
                    }
                }
            }
            0x6a | 0x7a => {
                if body.first().is_some_and(|b| b & 0x80 != 0)
                    && body.get(1).is_some_and(|c| (c & 0x38) >> 3 == 0x02)
                {
                    stream.disposition.descriptions = true;
                }
            }
            0xb0 => {
                if let Some(record) = dovi_record(body) {
                    dovi = Some(record);
                }
            }
            _ => {}
        }
        if p >= descriptors.len() {
            break;
        }
    }
    if let Some(code) = opus
        && matches!(state.codec.config, CodecConfig::None)
    {
        state.codec.config = CodecConfig::Opus(opus_head(code));
        // FFmpeg updates the codec context from the new extradata
        // (`need_context_update`).
        codec::apply_config(&mut state.stream, &mut state.codec);
    }
    if dovi.is_some() {
        state.codec.dolby_vision_config = dovi;
    }
    let stream = &mut state.stream;
    if let Some(value) = stream.tags.get("language") {
        let first = value.split(',').next().unwrap_or("").to_owned();
        stream.language = (!first.is_empty()).then_some(first);
        stream.language_tag = None;
    }
    probing
}

/// The `OpusHead` that FFmpeg makes for an Opus stream from the channel
/// configuration of the DVB extension descriptor.
fn opus_head(code: u8) -> Vec<u8> {
    const STREAMS: [u8; 9] = [1, 1, 1, 2, 2, 3, 4, 4, 5];
    const COUPLED: [u8; 9] = [1, 0, 1, 1, 2, 2, 2, 3, 3];
    const MAPS: [&[u8]; 8] = [
        &[0],
        &[0, 1],
        &[0, 2, 1],
        &[0, 1, 2, 3],
        &[0, 4, 1, 2, 3],
        &[0, 4, 1, 2, 3, 5],
        &[0, 4, 1, 2, 3, 5, 6],
        &[0, 6, 1, 2, 3, 4, 5, 7],
    ];
    let channels = if code == 0 { 2 } else { code };
    let mut head = b"OpusHead".to_vec();
    head.extend([1, channels, 0x38, 0x01]);
    head.extend(48000u32.to_le_bytes());
    head.extend([0, 0]);
    let family = if code == 0 {
        255
    } else {
        u8::from(channels > 2)
    };
    head.push(family);
    if family != 0 {
        let i = usize::from(code);
        head.push(STREAMS[i]);
        head.push(COUPLED[i]);
        head.extend_from_slice(MAPS[usize::from(channels - 1).min(7)]);
    }
    head
}

/// A Dolby Vision configuration record (`dvcC` layout) from the DOVI video
/// stream descriptor.
fn dovi_record(body: &[u8]) -> Option<Vec<u8>> {
    let head = body.get(..4)?;
    let bl_present = head[3] & 1 != 0;
    let rest = if bl_present {
        &body[4..]
    } else {
        body.get(6..)?
    };
    let compatibility = rest.first().map_or(0, |b| b >> 4);
    let mut record = head.to_vec();
    record.push(compatibility << 4);
    Some(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_packet_sizes() {
        let mut ts = vec![0u8; 188 * 5];
        for i in 0..5 {
            ts[i * 188] = 0x47;
        }
        assert_eq!(detect_layout(&ts), Some(Layout { size: 188, sync: 0 }));
        let mut m2ts = vec![0u8; 192 * 5];
        for i in 0..5 {
            m2ts[i * 192 + 4] = 0x47;
        }
        assert_eq!(detect_layout(&m2ts), Some(Layout { size: 192, sync: 4 }));
        let mut rs = vec![0u8; 204 * 5];
        for i in 0..5 {
            rs[i * 204] = 0x47;
        }
        assert_eq!(detect_layout(&rs), Some(Layout { size: 204, sync: 0 }));
        assert_eq!(detect_layout(&[0; 100]), None);
    }

    #[test]
    fn checks_section_crcs() {
        // The PAT of an FFmpeg MPEG-TS file.
        let pat = [
            0x00, 0xb0, 0x0d, 0x00, 0x01, 0xc1, 0x00, 0x00, 0x00, 0x01, 0xf0, 0x00, 0x2a, 0xb1,
            0x04, 0xb2,
        ];
        assert_eq!(crc32(&pat), 0);
        let mut section = Section::default();
        let mut data = pat.to_vec();
        data.extend([0xff; 8]);
        assert_eq!(section.push(&data[..10], true).len(), 0);
        assert_eq!(section.push(&data[10..], false), [pat.to_vec()]);
        let mut bad = pat;
        bad[9] ^= 1;
        assert!(Section::default().push(&bad, true).is_empty());
    }

    /// Makes a stream of `stream_type` with `descriptors`, as a PMT entry.
    fn stream(stream_type: u8, descriptors: &[u8], hdmv: bool) -> crate::info::Stream {
        let options = ReadVideoInfoOptions::default();
        let mut session = Session::new(VideoFormat::MpegTs, &options);
        let index = session
            .add_stream(StreamState::new(StreamKind::Data), None)
            .unwrap();
        set_stream_info(&mut session, index, 0x30, stream_type, hdmv).unwrap();
        describe(&mut session, index, stream_type, descriptors, true);
        session.streams.swap_remove(index).stream
    }

    #[test]
    fn reads_descriptors() {
        // A DVB subtitling descriptor for the hard of hearing.
        let s = stream(
            PRIVATE_DATA,
            &[0x59, 8, b'd', b'e', b'u', 0x20, 0, 1, 0, 1],
            false,
        );
        assert_eq!(s.codec.as_deref(), Some("dvb_subtitle"));
        assert_eq!(s.kind(), StreamKind::Subtitle);
        assert_eq!(s.language.as_deref(), Some("deu"));
        assert!(s.disposition.hearing_impaired);
        // A teletext descriptor with two languages.
        let teletext = [
            0x56, 10, b'e', b'n', b'g', 0x09, 0x00, b'f', b'r', b'e', 0x10, 0x00,
        ];
        let s = stream(PRIVATE_DATA, &teletext, false);
        assert_eq!(s.codec.as_deref(), Some("dvb_teletext"));
        assert_eq!(s.tags.get("language"), Some("eng,fre"));
        assert_eq!(s.language.as_deref(), Some("eng"));
        // Registration descriptors.
        let s = stream(PRIVATE_DATA, &[0x05, 4, b'O', b'p', b'u', b's'], false);
        assert_eq!(
            (s.kind(), s.codec.as_deref()),
            (StreamKind::Audio, Some("opus"))
        );
        assert_eq!(s.codec_tag.as_deref(), Some("Opus"));
        let s = stream(0x15, &[0x05, 4, b'K', b'L', b'V', b'A'], false);
        assert_eq!(
            (s.kind(), s.codec.as_deref()),
            (StreamKind::Data, Some("klv"))
        );
        // A registration of a known stream type keeps the codec.
        let s = stream(0x1b, &[0x05, 4, b'H', b'E', b'V', b'C'], false);
        assert_eq!(s.codec.as_deref(), Some("h264"));
        // An AC-3 descriptor, and an ISO 639 descriptor with audio type 2.
        let s = stream(
            PRIVATE_DATA,
            &[0x6a, 1, 0x00, 0x0a, 4, b's', b'p', b'a', 0x02],
            false,
        );
        assert_eq!(s.codec.as_deref(), Some("ac3"));
        assert_eq!(s.language.as_deref(), Some("spa"));
        assert!(s.disposition.hearing_impaired);
        // Blu-ray stream types need the HDMV registration.
        let s = stream(0x90, &[], true);
        assert_eq!(s.codec.as_deref(), Some("hdmv_pgs_subtitle"));
        let s = stream(0x90, &[], false);
        assert_eq!(s.codec, None);
        // Private data without a known descriptor: FFmpeg probes it.
        let s = stream(PRIVATE_DATA, &[], false);
        assert_eq!(s.codec.as_deref(), Some("bin_data"));
    }

    #[test]
    fn names_tags_and_codecs() {
        assert_eq!(tag_string(0x1b).as_deref(), Some("[27][0][0][0]"));
        assert_eq!(
            tag_string(u32::from_le_bytes(*b"HEVC")).as_deref(),
            Some("HEVC")
        );
        assert_eq!(tag_string(0), None);
        assert_eq!(iso_type(0x24), Some((StreamKind::Video, "hevc")));
        assert_eq!(
            hdmv_type(0x90),
            Some((StreamKind::Subtitle, "hdmv_pgs_subtitle"))
        );
        assert_eq!(
            registration_type(b"ID3 "),
            Some((StreamKind::Data, "timed_id3"))
        );
        assert_eq!(
            descriptor_type(0x59),
            Some((StreamKind::Subtitle, "dvb_subtitle"))
        );
        assert_eq!(opus_head(2).len(), 19);
        assert_eq!(opus_head(6).len(), 27);
        assert_eq!(
            dovi_record(&[1, 0, 0x10, 0x35, 0x10]),
            Some(vec![1, 0, 0x10, 0x35, 0x10])
        );
    }
}
