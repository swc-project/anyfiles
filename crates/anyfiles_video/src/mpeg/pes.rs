//! PES packets: the timestamps of the PES header, and the assembly of the
//! PES packets of an MPEG-TS PID from its TS packets, as `mpegts_push_data`
//! of FFmpeg 7.0.2.

/// `PES_START_SIZE`: the stream ID and the length after the start code.
const PES_START_SIZE: usize = 6;

/// The largest PES packet that FFmpeg keeps (`max_packet_size`, 204800 by
/// default). A longer packet of unknown length is cut into packets of this
/// size; the later parts have no timestamps.
pub(crate) const MAX_PES_SIZE: usize = 204_800;

/// The stream IDs whose PES packets have no PES header after the length:
/// program stream map, private stream 2, ECM, EMM, program stream
/// directory, DSM-CC, and H.222.1 type E.
fn has_no_header(stream_id: u8) -> bool {
    matches!(stream_id, 0xbc | 0xbf | 0xf0 | 0xf1 | 0xff | 0xf2 | 0xf8)
}

/// `ff_parse_pes_pts`: the 33-bit timestamp of five PES header bytes.
pub(crate) fn parse_pts(b: &[u8]) -> Option<i64> {
    let b = b.get(..5)?;
    let high = i64::from((b[0] >> 1) & 7) << 30;
    let mid = i64::from(u16::from_be_bytes([b[1], b[2]]) >> 1) << 15;
    let low = i64::from(u16::from_be_bytes([b[3], b[4]]) >> 1);
    Some(high | mid | low)
}

/// A PES packet of an MPEG-TS PID.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PesPacket {
    /// The PES stream ID.
    pub(crate) stream_id: u8,
    /// The extended stream ID of the PES extension 2, when present.
    pub(crate) extended_stream_id: Option<u8>,
    /// The presentation timestamp.
    pub(crate) pts: Option<i64>,
    /// The decoding timestamp; equal to the PTS when the header has only a
    /// PTS.
    pub(crate) dts: Option<i64>,
    /// The payload.
    pub(crate) payload: Vec<u8>,
    /// The file offset of the first TS packet of the PES packet.
    pub(crate) offset: u64,
}

/// The state of `mpegts_push_data`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// Waiting for the start of a PES packet.
    #[default]
    Skip,
    /// Reading the PES header.
    Header,
    /// Reading the payload.
    Payload,
}

/// The PES assembly of one PID.
#[derive(Clone, Debug, Default)]
pub(crate) struct PesAssembler {
    state: State,
    /// The header bytes so far.
    header: Vec<u8>,
    /// The size of the whole PES header, once known.
    header_size: usize,
    /// `PES_packet_length`; 0 for an unbounded packet.
    packet_length: usize,
    /// The packet that is being read.
    packet: PesPacket,
}

impl PesAssembler {
    /// Adds the payload of a TS packet. `start` is the
    /// `payload_unit_start_indicator`. Returns the PES packets that are
    /// complete.
    pub(crate) fn push(&mut self, data: &[u8], start: bool, offset: u64) -> Vec<PesPacket> {
        let mut done = Vec::new();
        if start {
            if self.state == State::Payload && !self.packet.payload.is_empty() {
                done.push(self.take());
            }
            self.reset();
            self.state = State::Header;
            self.packet.offset = offset;
        }
        let mut rest = data;
        while !rest.is_empty() {
            match self.state {
                State::Skip => break,
                State::Header => rest = self.read_header(rest),
                State::Payload => {
                    let mut max = MAX_PES_SIZE;
                    if self.packet_length > 0
                        && self.packet_length + PES_START_SIZE > self.header_size
                    {
                        max = self.packet_length + PES_START_SIZE - self.header_size;
                    }
                    let mut take = rest.len();
                    let len = self.packet.payload.len();
                    if len > 0 && len + take > max {
                        done.push(self.take());
                        self.packet_length = 0;
                    } else if len == 0 && take > max {
                        // A short PES packet in a padded TS packet.
                        take = max;
                    }
                    self.packet.payload.extend_from_slice(&rest[..take]);
                    rest = &[];
                    if self.packet_length > 0
                        && self.header_size + self.packet.payload.len()
                            == self.packet_length + PES_START_SIZE
                    {
                        done.push(self.take());
                        self.state = State::Skip;
                    }
                }
            }
        }
        done
    }

    /// Returns the packet that is being read, at the end of the input.
    pub(crate) fn flush(&mut self) -> Option<PesPacket> {
        let packet =
            (self.state == State::Payload && !self.packet.payload.is_empty()).then(|| self.take());
        self.reset();
        packet
    }

    /// Forgets the packet that is being read, after a seek.
    pub(crate) fn reset(&mut self) {
        self.state = State::Skip;
        self.header.clear();
        self.header_size = 0;
        self.packet_length = 0;
        self.packet = PesPacket::default();
    }

    /// Takes the packet that is being read; the next packet has no
    /// timestamps until a new PES header.
    fn take(&mut self) -> PesPacket {
        let offset = self.packet.offset;
        let stream_id = self.packet.stream_id;
        let packet = std::mem::take(&mut self.packet);
        self.packet.offset = offset;
        self.packet.stream_id = stream_id;
        packet
    }

    /// Reads header bytes, and returns the bytes after the header.
    fn read_header<'a>(&mut self, data: &'a [u8]) -> &'a [u8] {
        let need = if self.header.len() < 9 {
            9
        } else {
            self.header_size.max(9)
        };
        let take = need.saturating_sub(self.header.len()).min(data.len());
        self.header.extend_from_slice(&data[..take]);
        let rest = &data[take..];
        if self.header.len() >= PES_START_SIZE && self.header_size == 0 {
            if self.header.get(..3) != Some(&[0, 0, 1]) {
                // A table, or data that is not a PES packet.
                self.state = State::Skip;
                return &[];
            }
            let stream_id = self.header[3];
            self.packet.stream_id = stream_id;
            self.packet_length = usize::from(u16::from_be_bytes([self.header[4], self.header[5]]));
            if stream_id == 0xbe {
                // Padding.
                self.state = State::Skip;
                return &[];
            }
            if has_no_header(stream_id) {
                self.header_size = PES_START_SIZE;
                self.state = State::Payload;
                // The bytes after the 6 start bytes are payload.
                let extra = self.header.split_off(PES_START_SIZE);
                self.packet.payload = extra;
                return rest;
            }
        }
        if self.header.len() < 9 {
            return rest;
        }
        if self.header_size == 0 {
            self.header_size = usize::from(self.header[8]) + 9;
            if self.header.len() < self.header_size {
                return self.read_header(rest);
            }
        }
        if self.header.len() < self.header_size {
            return rest;
        }
        self.parse_header();
        self.state = State::Payload;
        rest
    }

    /// Reads the timestamps and the extended stream ID of the header.
    fn parse_header(&mut self) {
        let flags = self.header.get(7).copied().unwrap_or(0);
        let mut r = 9;
        let (mut pts, mut dts) = (None, None);
        if flags & 0xc0 == 0x80 {
            pts = self.header.get(r..).and_then(parse_pts);
            dts = pts;
            r += 5;
        } else if flags & 0xc0 == 0xc0 {
            pts = self.header.get(r..).and_then(parse_pts);
            dts = self.header.get(r + 5..).and_then(parse_pts);
            r += 10;
        }
        self.packet.pts = pts;
        self.packet.dts = dts;
        self.packet.extended_stream_id = None;
        if flags & 1 != 0 {
            let Some(&ext) = self.header.get(r) else {
                return;
            };
            r += 1;
            let mut skip = usize::from((ext >> 4) & 0xb);
            skip += skip & 0x9;
            r += skip;
            if ext & 0x41 == 0x01
                && r + 2 <= self.header_size
                && let (Some(&a), Some(&b)) = (self.header.get(r), self.header.get(r + 1))
                && a & 0x7f > 0
                && b & 0x80 == 0
            {
                self.packet.extended_stream_id = Some(b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PES header with a PTS and a DTS.
    fn header(stream_id: u8, length: u16, pts: i64, dts: i64) -> Vec<u8> {
        let ts = |marker: u8, t: i64| {
            [
                (marker << 4) | (((t >> 30) as u8 & 7) << 1) | 1,
                (t >> 22) as u8,
                (((t >> 15) as u8) << 1) | 1,
                (t >> 7) as u8,
                ((t as u8) << 1) | 1,
            ]
        };
        let mut h = vec![0, 0, 1, stream_id];
        h.extend(length.to_be_bytes());
        h.extend([0x80, 0xc0, 10]);
        h.extend(ts(3, pts));
        h.extend(ts(1, dts));
        h
    }

    #[test]
    fn reads_timestamps() {
        assert_eq!(parse_pts(&[0x21, 0, 1, 0, 1]), Some(0));
        let h = header(0xe0, 0, 0x1_2345_6789, 90000);
        assert_eq!(parse_pts(&h[9..]), Some(0x1_2345_6789));
        assert_eq!(parse_pts(&h[14..]), Some(90000));
        assert_eq!(parse_pts(&[1]), None);
    }

    #[test]
    fn assembles_packets() {
        let mut pes = PesAssembler::default();
        let mut first = header(0xe0, 0, 3600, 0);
        first.extend([1, 2, 3]);
        // The header is split over two TS packets.
        assert!(pes.push(&first[..5], true, 0).is_empty());
        assert!(pes.push(&first[5..], false, 188).is_empty());
        assert!(pes.push(&[4, 5], false, 376).is_empty());
        let done = pes.push(&header(0xe0, 0, 7200, 3600), true, 564);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].payload, [1, 2, 3, 4, 5]);
        assert_eq!((done[0].pts, done[0].dts), (Some(3600), Some(0)));
        assert_eq!(done[0].offset, 0);
        // Nothing after the second header: no packet.
        assert_eq!(pes.flush(), None);

        // A packet with a known length ends without the next start.
        let mut audio = header(0xc0, 13 + 2, 100, 100);
        audio.extend([9, 9, 0xff, 0xff]);
        let done = pes.push(&audio, true, 0);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].payload, [9, 9]);
        assert!(pes.push(&[1, 2, 3], false, 188).is_empty());
    }

    #[test]
    fn survives_random_data() {
        let mut seed = 7u32;
        let mut pes = PesAssembler::default();
        for round in 0..2000 {
            let data: Vec<u8> = (0..(round % 190))
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    if seed.is_multiple_of(3) {
                        0
                    } else {
                        seed as u8
                    }
                })
                .collect();
            let mut data = data;
            if round % 4 == 0 && data.len() > 3 {
                data[..3].copy_from_slice(&[0, 0, 1]);
            }
            pes.push(&data, round % 3 == 0, round as u64);
        }
        pes.flush();
    }
}
