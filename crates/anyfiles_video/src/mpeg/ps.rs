//! The MPEG-PS demuxer (MPEG-1 system streams, MPEG-2 program streams, DVD
//! VOB files), as libavformat/mpeg.c of FFmpeg 7.0.2.
//!
//! A program stream has no table of its streams: FFmpeg makes a stream for
//! each new stream ID when its first PES packet arrives, in that order. The
//! codec comes from the program stream map when the file has one, else from
//! the stream ID and, for private stream 1, the sub-stream ID: AC-3
//! (0x80–0x87), DTS (0x88–0x8f), LPCM (0xa0–0xaf), and DVD subtitles
//! (0x20–0x3f).

use std::collections::HashMap;

use super::Session;
use super::duration::{self, EndPacket};
use super::guess::Scope;
use super::pes::parse_pts;
use crate::demux::{Demuxed, StreamState};
use crate::info::{AudioDetails, StreamDetails, StreamKind};
use crate::input::{self, Input};
use crate::source::SourceKind;
use crate::{ReadVideoInfoOptions, VideoFormat};

/// The start codes of the system layer.
const PACK_START_CODE: u32 = 0x1ba;
const SYSTEM_HEADER_START_CODE: u32 = 0x1bb;
const PROGRAM_STREAM_MAP: u32 = 0x1bc;
const PRIVATE_STREAM_1: u32 = 0x1bd;
const PADDING_STREAM: u32 = 0x1be;
const PRIVATE_STREAM_2: u32 = 0x1bf;

/// The bytes that the start code search reads at once. It is small, so a
/// forward-only input keeps the blocks of the packet that is found.
const SCAN_CHUNK: usize = 2048;

/// A PES packet of a program stream.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Packet {
    /// The stream ID as FFmpeg sets `st->id`: the start code, or the
    /// sub-stream ID of private stream 1.
    id: u32,
    pts: Option<i64>,
    dts: Option<i64>,
    /// The file offset of the start code.
    offset: u64,
    /// The file offset and the size of the payload.
    payload: (u64, u64),
    /// The first bytes of an LPCM payload are a DVD LPCM header.
    pcm_dvd: bool,
}

/// The demuxer state (`MpegDemuxContext`).
#[derive(Clone, Debug)]
struct Ps {
    /// The stream type of each stream ID of the program stream map.
    psm: [u8; 256],
    /// 1: a Sofdec file; -1: not; 0: not known yet.
    sofdec: i8,
    /// The private stream 2 packets are DVD navigation packets.
    dvd: bool,
    /// The stream of each stream ID.
    streams: HashMap<u32, usize>,
    /// New streams are not made (a read to the end in one pass).
    skip_changes: bool,
    /// The largest end offset that a packet length declares. A source
    /// without a size knows its size only after the read reaches the end.
    declared_end: u64,
}

/// Reads an MPEG-PS file.
pub(crate) fn read(
    input: &mut Input<'_>,
    options: &ReadVideoInfoOptions,
) -> input::Result<Demuxed> {
    let format = VideoFormat::MpegPs;
    let mut session = Session::new(format, options);
    let mut ps = Ps {
        psm: [0; 256],
        sofdec: 0,
        dvd: false,
        streams: HashMap::new(),
        skip_changes: false,
        declared_end: 0,
    };
    let mut offset = 0;
    if input.peek(0, 6)? == b"Sofdec" {
        ps.sofdec = 1;
        offset = 6;
    }
    let mut at_end = false;
    while !session.head_done() {
        let Some((packet, next)) = ps.next(input, offset)? else {
            at_end = true;
            break;
        };
        session.count(next - offset);
        offset = next;
        ps.packet(input, &mut session, packet, true)?;
    }
    // At the end of the input, FFmpeg flushes the demuxer and the parsers,
    // and the analysis sees their last packets.
    if at_end {
        session.flush();
    }
    let mut timings;
    if options.scan {
        if !at_end {
            while let Some((packet, next)) = ps.next(input, offset)? {
                offset = next;
                ps.packet(input, &mut session, packet, true)?;
            }
            session.flush();
        }
        timings = session.timings();
    } else if let (Some(size), false) = (input.size(), input.kind() == SourceKind::Forward) {
        timings = session.timings();
        duration::end_passes(&mut timings, size, |start, f| {
            let packets = ps.tail(input, &mut session, start)?;
            for packet in &packets {
                if !f(packet) {
                    break;
                }
            }
            Ok(())
        })?;
    } else {
        ps.skip_changes = true;
        while !at_end {
            match ps.next(input, offset)? {
                Some((packet, next)) => {
                    offset = next;
                    ps.packet(input, &mut session, packet, false)?;
                }
                None => at_end = true,
            }
        }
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
    if size.is_some_and(|size| ps.declared_end > size) {
        session.truncated = true;
    }
    Ok(session.finish(timings, size))
}

impl Ps {
    /// `mpegps_read_pes_header` and the first part of
    /// `mpegps_read_packet`: finds the next PES packet at or after
    /// `offset`. Returns it and the offset after it, or `None` at the end
    /// of the input.
    fn next(&mut self, input: &mut Input<'_>, offset: u64) -> input::Result<Option<(Packet, u64)>> {
        let mut pos = offset;
        loop {
            let Some((code, at)) = find_start_code(input, pos)? else {
                return Ok(None);
            };
            pos = at + 4;
            match code {
                PACK_START_CODE | SYSTEM_HEADER_START_CODE => continue,
                PADDING_STREAM => {
                    let len = read_u16(input, pos)?;
                    pos += 2 + u64::from(len.unwrap_or(0));
                    continue;
                }
                PROGRAM_STREAM_MAP => {
                    pos = self.psm(input, pos)?;
                    continue;
                }
                PRIVATE_STREAM_2 => {
                    let Some(len) = read_u16(input, pos)? else {
                        return Ok(None);
                    };
                    let end = pos + 2 + u64::from(len);
                    if self.sofdec == 0 {
                        let data = input.read(pos + 2, u64::from(len))?;
                        self.detect_dvd(&data);
                        if !self.dvd {
                            pos = end;
                            continue;
                        }
                    } else if !self.dvd {
                        pos = end;
                        continue;
                    }
                    self.declared_end = self.declared_end.max(end);
                    let packet = Packet {
                        id: PRIVATE_STREAM_2,
                        pts: None,
                        dts: None,
                        offset: at,
                        payload: (pos + 2, u64::from(len)),
                        pcm_dvd: false,
                    };
                    return Ok(Some((packet, end)));
                }
                0x1c0..=0x1df | 0x1e0..=0x1ef | PRIVATE_STREAM_1 | 0x1fd => {}
                _ => continue,
            }
            let header = input.peek(pos, 300)?.to_vec();
            match parse_header(code, &header) {
                Header::Packet {
                    id,
                    pts,
                    dts,
                    skip,
                    len,
                    raw_ac3,
                } => {
                    let start = pos + 2 + skip as u64;
                    let mut payload_start = start;
                    let mut len = len;
                    let mut pcm_dvd = false;
                    if (0x80..=0xcf).contains(&id) {
                        if len < 4 {
                            pos = start + len as u64;
                            continue;
                        }
                        if !raw_ac3 {
                            payload_start += 3;
                            len -= 3;
                            if (0xb0..=0xbf).contains(&id) {
                                payload_start += 1;
                                len = len.saturating_sub(1);
                            } else if (0xa0..=0xaf).contains(&id) {
                                let lpcm = input.peek(payload_start, 3)?;
                                pcm_dvd = lpcm.len() == 3 && lpcm[2] == 0x80;
                            }
                        }
                    }
                    let end = payload_start + len as u64;
                    self.declared_end = self.declared_end.max(end);
                    let packet = Packet {
                        id,
                        pts,
                        dts,
                        offset: at,
                        payload: (payload_start, len as u64),
                        pcm_dvd,
                    };
                    return Ok(Some((packet, end)));
                }
                Header::Redo => {}
                Header::Retry => {
                    // error_redo: search again from the byte after the code.
                }
            }
        }
    }

    /// Reads a program stream map; returns the offset after it.
    fn psm(&mut self, input: &mut Input<'_>, pos: u64) -> input::Result<u64> {
        let Some(len) = read_u16(input, pos)? else {
            return Ok(pos);
        };
        let data = input.read(pos + 2, u64::from(len))?;
        let info_len = data
            .get(2..4)
            .map_or(0, |b| usize::from(u16::from_be_bytes([b[0], b[1]])));
        let mut map_len = i64::from(len) - info_len as i64 - 10;
        let mut p = 4 + info_len + 2;
        while map_len >= 4 {
            let Some(entry) = data.get(p..p + 4) else {
                break;
            };
            let es_info = usize::from(u16::from_be_bytes([entry[2], entry[3]]));
            self.psm[usize::from(entry[1])] = entry[0];
            p += 4 + es_info;
            map_len -= 4 + es_info as i64;
        }
        Ok(pos + 2 + u64::from(len))
    }

    /// The DVD and Sofdec detection of the first private stream 2 packet.
    fn detect_dvd(&mut self, data: &[u8]) {
        let len = data.len();
        let sofdec = len >= 6
            && data[..len - 5]
                .iter()
                .position(|&b| b == b'S')
                .is_some_and(|i| data.get(i + 1..i + 6) == Some(b"ofdec"));
        self.sofdec = if sofdec { 1 } else { -1 };
        if sofdec {
            return;
        }
        let bcd = |b: u8| (b >> 4) * 10 + (b & 0x0f);
        let time_ok = |at: usize| {
            let (Some(&h), Some(&m), Some(&s)) = (data.get(at), data.get(at + 1), data.get(at + 2))
            else {
                return false;
            };
            bcd(h) <= 23
                && bcd(m) <= 59
                && bcd(s) <= 59
                && h & 0x0f < 10
                && m & 0x0f < 10
                && s & 0x0f < 10
        };
        let be32 = |at: usize| {
            data.get(at..at + 4)
                .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        };
        if len == 980 && data[0] == 0 {
            self.dvd = time_ok(0x19) && be32(0x11) >= be32(0x0d);
        } else if len == 1018 && data[0] == 1 {
            self.dvd = time_ok(0x1d);
        }
    }

    /// The rest of `mpegps_read_packet`: finds or makes the stream of a
    /// packet, and gives its payload to the session (`head`), or records
    /// it as an end packet.
    fn packet(
        &mut self,
        input: &mut Input<'_>,
        session: &mut Session<'_>,
        packet: Packet,
        head: bool,
    ) -> input::Result<()> {
        let Some(index) = self.stream(session, &packet)? else {
            return Ok(());
        };
        let (mut start, mut len) = packet.payload;
        let is_mlp = session
            .streams
            .get(index)
            .is_some_and(|s| s.stream.codec.as_deref() == Some("mlp"));
        if (0xa0..=0xaf).contains(&packet.id) && is_mlp {
            if len < 6 {
                return Ok(());
            }
            start += 6;
            len -= 6;
        }
        if head {
            let payload = input.read(start, len)?;
            input.tick(len)?;
            session.pes(index, payload, packet.pts, packet.dts, packet.offset);
        } else {
            session.end_packet(index, packet.pts, packet.dts, packet.offset, len);
        }
        Ok(())
    }

    /// Returns the stream of a packet, and makes it when it is new.
    fn stream(
        &mut self,
        session: &mut Session<'_>,
        packet: &Packet,
    ) -> input::Result<Option<usize>> {
        if let Some(&index) = self.streams.get(&packet.id) {
            return Ok(Some(index));
        }
        if self.skip_changes {
            return Ok(None);
        }
        let id = packet.id;
        let es_type = self.psm[(id & 0xff) as usize];
        use StreamKind::{Audio, Data, Subtitle, Video};
        let (kind, codec, guess): (StreamKind, Option<&str>, Option<Scope>) = match es_type {
            0x01 | 0x02 => (Video, Some("mpeg2video"), None),
            0x03 | 0x04 => (Audio, Some("mp3"), None),
            0x0f => (Audio, Some("aac"), None),
            0x10 => (Video, Some("mpeg4"), None),
            0x1b => (Video, Some("h264"), None),
            0x24 => (Video, Some("hevc"), None),
            0x33 => (Video, Some("vvc"), None),
            0x81 => (Audio, Some("ac3"), None),
            0x90 => (Audio, Some("pcm_alaw"), None),
            _ => match id {
                0x1e0..=0x1ef => (Video, None, Some(Scope::Video)),
                PRIVATE_STREAM_2 => (Data, Some("dvd_nav_packet"), None),
                0x1c0..=0x1df => (
                    Audio,
                    Some(if self.sofdec > 0 { "adpcm_adx" } else { "mp2" }),
                    None,
                ),
                0x80..=0x87 | 0xc0..=0xcf => (Audio, Some("ac3"), None),
                0x88..=0x8f | 0x98..=0x9f => (Audio, Some("dts"), None),
                0xa0..=0xaf => (
                    Audio,
                    Some(if packet.pcm_dvd { "pcm_dvd" } else { "mlp" }),
                    None,
                ),
                0xb0..=0xbf => (Audio, Some("truehd"), None),
                0x20..=0x3f => (Subtitle, Some("dvd_subtitle"), None),
                0xfd55..=0xfd5f => (Video, Some("vc1"), None),
                _ => return Ok(None),
            },
        };
        let mut state = StreamState::new(kind);
        state.stream.id = Some(u64::from(id));
        state.stream.codec = codec.map(str::to_owned);
        if es_type == 0x90 {
            state.stream.details = StreamDetails::Audio(AudioDetails {
                sample_rate: Some(8000),
                channels: Some(1),
                channel_layout: Some("mono".into()),
                bits_per_sample: None,
            });
        }
        let index = session.add_stream(state, guess)?;
        self.streams.insert(id, index);
        Ok(Some(index))
    }

    /// Reads the PES packets from `start` to the end of the input, after a
    /// seek, for the end passes. New streams are made, as FFmpeg does.
    fn tail(
        &mut self,
        input: &mut Input<'_>,
        session: &mut Session<'_>,
        start: u64,
    ) -> input::Result<Vec<EndPacket>> {
        session.end = Default::default();
        let mut offset = start;
        while let Some((packet, next)) = self.next(input, offset)? {
            offset = next;
            self.packet(input, session, packet, false)?;
        }
        let end = std::mem::take(&mut session.end);
        Ok(end.from(0).copied().collect())
    }
}

/// The result of [`parse_header`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Header {
    /// A PES packet: its stream ID, timestamps, the header bytes after the
    /// length, the payload length, and whether it is raw AC-3 in private
    /// stream 1 (without the DVD sub-stream header).
    Packet {
        id: u32,
        pts: Option<i64>,
        dts: Option<i64>,
        skip: usize,
        len: usize,
        raw_ac3: bool,
    },
    /// Not a PES packet: search on after the start code (`goto redo`).
    Redo,
    /// A bad header: search on after the start code (`goto error_redo`).
    Retry,
}

/// Parses the PES header after the start code `code`: `data` starts with
/// the packet length.
fn parse_header(code: u32, data: &[u8]) -> Header {
    let Some(len) = data
        .get(..2)
        .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
    else {
        return Header::Retry;
    };
    let mut len = len;
    let mut p = 2;
    let (mut pts, mut dts) = (None, None);
    let mut id = code;
    let byte = |p: usize| data.get(p).copied();
    // Stuffing.
    let mut c;
    loop {
        if len < 1 {
            return Header::Retry;
        }
        let Some(b) = byte(p) else {
            return Header::Retry;
        };
        c = b;
        p += 1;
        len -= 1;
        if c != 0xff {
            break;
        }
    }
    if c & 0xc0 == 0x40 {
        // MPEG-1 buffer scale and size.
        p += 1;
        let Some(b) = byte(p) else {
            return Header::Retry;
        };
        c = b;
        p += 1;
        len = len.saturating_sub(2);
    }
    if c & 0xe0 == 0x20 {
        let mut ts = vec![c];
        ts.extend(data.get(p..p + 4).unwrap_or(&[]));
        pts = parse_pts(&ts);
        dts = pts;
        p += 4;
        len = len.saturating_sub(4);
        if c & 0x10 != 0 {
            dts = data.get(p..).and_then(parse_pts);
            p += 5;
            len = len.saturating_sub(5);
        }
    } else if c & 0xc0 == 0x80 {
        let (Some(mut flags), Some(header_len)) = (byte(p), byte(p + 1)) else {
            return Header::Retry;
        };
        p += 2;
        len = len.saturating_sub(2);
        let mut header_len = usize::from(header_len);
        if header_len > len {
            return Header::Retry;
        }
        len -= header_len;
        let mut h = p;
        if flags & 0x80 != 0 {
            pts = data.get(h..).and_then(parse_pts);
            dts = pts;
            h += 5;
            header_len = header_len.saturating_sub(5);
            if flags & 0x40 != 0 {
                dts = data.get(h..).and_then(parse_pts);
                h += 5;
                header_len = header_len.saturating_sub(5);
            }
        }
        if flags & 0x3f != 0 && header_len == 0 {
            flags &= 0xc0;
        }
        if flags & 0x01 != 0 {
            let mut ext = byte(h).unwrap_or(0);
            h += 1;
            header_len = header_len.saturating_sub(1);
            let mut skip = usize::from((ext >> 4) & 0xb);
            skip += skip & 0x9;
            if ext & 0x40 != 0 || skip > header_len {
                ext = 0;
                skip = 0;
            }
            h += skip;
            header_len -= skip;
            if ext & 0x01 != 0 {
                let ext2_len = byte(h).unwrap_or(0);
                h += 1;
                header_len = header_len.saturating_sub(1);
                if ext2_len & 0x7f > 0 {
                    let id_ext = byte(h).unwrap_or(0);
                    if id_ext & 0x80 == 0 {
                        id = ((id & 0xff) << 8) | u32::from(id_ext);
                    }
                    h += 1;
                    header_len = header_len.saturating_sub(1);
                }
            }
        }
        p = h + header_len;
    } else if c != 0x0f {
        return Header::Redo;
    }
    let mut raw_ac3 = false;
    if code == PRIVATE_STREAM_1 {
        let Some(sub) = byte(p) else {
            return Header::Retry;
        };
        if sub == 0x0b && byte(p + 1) == Some(0x77) {
            // Raw AC-3: the sync word stays in the payload.
            id = 0x80;
            raw_ac3 = true;
        } else {
            id = u32::from(sub);
            p += 1;
            len = len.saturating_sub(1);
        }
    }
    Header::Packet {
        id,
        pts,
        dts,
        skip: p - 2,
        len,
        raw_ac3,
    }
}

/// Reads a big-endian `u16` at `pos`.
fn read_u16(input: &mut Input<'_>, pos: u64) -> input::Result<Option<u16>> {
    let data = input.peek(pos, 2)?;
    Ok(data.get(..2).map(|b| u16::from_be_bytes([b[0], b[1]])))
}

/// Finds the next start code `00 00 01 xx` at or after `pos`. Returns the
/// code (0x100 + xx) and its offset.
fn find_start_code(input: &mut Input<'_>, pos: u64) -> input::Result<Option<(u32, u64)>> {
    let mut pos = pos;
    loop {
        let chunk = input.peek(pos, SCAN_CHUNK)?;
        if chunk.len() < 4 {
            return Ok(None);
        }
        let len = chunk.len();
        if let Some(i) = chunk.windows(3).position(|w| w == [0, 0, 1])
            && i + 3 < len
        {
            let code = 0x100 | u32::from(chunk[i + 3]);
            return Ok(Some((code, pos + i as u64)));
        }
        // Keep the last 3 bytes: a start code can span the chunks.
        let step = (len - 3) as u64;
        input.tick(step)?;
        pos += step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The five bytes of a PES timestamp with the marker `marker`.
    fn ts(marker: u8, t: i64) -> [u8; 5] {
        [
            (marker << 4) | (((t >> 30) as u8 & 7) << 1) | 1,
            (t >> 22) as u8,
            (((t >> 15) as u8) << 1) | 1,
            (t >> 7) as u8,
            ((t as u8) << 1) | 1,
        ]
    }

    #[test]
    fn parses_pes_headers() {
        // MPEG-2: PTS and DTS, and 3 payload bytes.
        let mut h = vec![0x00, 0x10, 0x81, 0xc0, 0x0a];
        h.extend(ts(3, 98_015));
        h.extend(ts(1, 95_012));
        h.extend([0xaa, 0xbb, 0xcc]);
        assert_eq!(
            parse_header(0x1e0, &h),
            Header::Packet {
                id: 0x1e0,
                pts: Some(98_015),
                dts: Some(95_012),
                skip: 13,
                len: 3,
                raw_ac3: false,
            }
        );
        // MPEG-1: stuffing, buffer size, and a PTS.
        let mut h = vec![0x00, 0x0c, 0xff, 0x40, 0x10];
        h.extend(ts(2, 0));
        h.extend([0xaa; 4]);
        assert_eq!(
            parse_header(0x1c0, &h),
            Header::Packet {
                id: 0x1c0,
                pts: Some(0),
                dts: Some(0),
                skip: 8,
                len: 4,
                raw_ac3: false,
            }
        );
        // MPEG-1 without timestamps.
        assert!(matches!(
            parse_header(0x1c0, &[0x00, 0x02, 0x0f, 0xaa]),
            Header::Packet { len: 1, .. }
        ));
        // Private stream 1 with a sub-stream ID, and raw AC-3.
        let h = [0x00, 0x08, 0x81, 0x00, 0x00, 0x80, 0x01, 0x00, 0x01, 0x0b];
        assert!(matches!(
            parse_header(PRIVATE_STREAM_1, &h),
            Header::Packet {
                id: 0x80,
                skip: 4,
                len: 4,
                raw_ac3: false,
                ..
            }
        ));
        let h = [0x00, 0x05, 0x81, 0x00, 0x00, 0x0b, 0x77];
        assert!(matches!(
            parse_header(PRIVATE_STREAM_1, &h),
            Header::Packet {
                id: 0x80,
                len: 2,
                raw_ac3: true,
                ..
            }
        ));
        assert_eq!(parse_header(0x1e0, &[0x00]), Header::Retry);
        assert_eq!(parse_header(0x1e0, &[0x00, 0x02, 0x15, 0x00]), Header::Redo);
    }

    #[test]
    fn detects_dvd_navigation_packets() {
        let mut ps = Ps {
            psm: [0; 256],
            sofdec: 0,
            dvd: false,
            streams: HashMap::new(),
            skip_changes: false,
            declared_end: 0,
        };
        let mut pci = vec![0u8; 980];
        pci[0x11] = 1;
        ps.detect_dvd(&pci);
        assert!(ps.dvd);
        assert_eq!(ps.sofdec, -1);
        let mut other = ps.clone();
        other.dvd = false;
        other.detect_dvd(b"xxSofdecxx");
        assert_eq!(other.sofdec, 1);
        assert!(!other.dvd);
    }
}
