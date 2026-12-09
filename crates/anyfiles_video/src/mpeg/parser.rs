//! The FFmpeg video parsers of MPEG-TS and MPEG-PS streams: they split the
//! PES payloads into frames (access units), and give each frame the
//! timestamps of the PES packet where it starts.
//!
//! The demuxers of FFmpeg set `need_parsing` for every stream, so the
//! packets that `avformat_find_stream_info` and ffprobe see are the frames
//! of the parser, not the PES packets. This module follows FFmpeg 7.0.2:
//! `av_parser_parse2`, `ff_fetch_timestamp`, and `ff_combine_frame`
//! (libavcodec/parser.c), and the `find_frame_end` function of the MPEG-1/2
//! (mpegvideo_parser.c), MPEG-4 Part 2 (mpeg4video_parser.c), H.264
//! (h264_parser.c), HEVC (hevc_parser.c), and VVC (vvc_parser.c) parsers.

/// `AV_PARSER_PTS_NB`: the number of PES packets whose timestamps the
/// parser keeps.
const PTS_NB: usize = 16;

/// The offset of the first byte. FFmpeg starts at the file position of the
/// first packet; any value above 0 behaves the same.
const BASE_OFFSET: i64 = 1;

/// The MPEG-1/2 start codes of `find_frame_end`.
const PICTURE_START_CODE: u32 = 0x100;
const SLICE_MIN_START_CODE: u32 = 0x101;
const SLICE_MAX_START_CODE: u32 = 0x1af;
const SEQ_END_CODE: u32 = 0x1b7;
const SEQ_START_CODE: u32 = 0x1b3;
const EXT_START_CODE: u32 = 0x1b5;

/// The codec of a [`FrameParser`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParserKind {
    /// MPEG-1 and MPEG-2 video.
    Mpeg12,
    /// MPEG-4 Part 2.
    Mpeg4,
    /// H.264.
    H264,
    /// HEVC.
    Hevc,
    /// VVC.
    Vvc,
}

impl ParserKind {
    /// The parser of the FFmpeg codec `codec`, when this module has it.
    pub(crate) fn of(codec: &str) -> Option<Self> {
        Some(match codec {
            "mpeg1video" | "mpeg2video" => Self::Mpeg12,
            "mpeg4" => Self::Mpeg4,
            "h264" => Self::H264,
            "hevc" => Self::Hevc,
            "vvc" => Self::Vvc,
            _ => return None,
        })
    }
}

/// A frame of the parser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Frame {
    /// The bytes of the frame.
    pub(crate) data: Vec<u8>,
    /// The presentation timestamp from the PES packet.
    pub(crate) pts: Option<i64>,
    /// The decoding timestamp from the PES packet.
    pub(crate) dts: Option<i64>,
}

/// The timestamps of one PES packet (`cur_frame_offset`, `cur_frame_end`,
/// `cur_frame_pts`, `cur_frame_dts`).
#[derive(Clone, Copy, Debug, Default)]
struct Descriptor {
    offset: i64,
    end: i64,
    pts: Option<i64>,
    dts: Option<i64>,
}

/// The state of the parser of one stream.
#[derive(Clone, Debug)]
pub(crate) struct FrameParser {
    kind: ParserKind,
    /// The most bytes that a frame may have; a longer frame is cut.
    limit: usize,
    /// The bytes of the frame so far (`ParseContext.buffer`).
    buffer: Vec<u8>,
    /// `ParseContext.state`.
    state: u32,
    /// `ParseContext.state64`.
    state64: u64,
    /// `ParseContext.frame_start_found`.
    frame_start_found: u8,
    /// The H.264 parser: the bytes of `first_mb_in_slice` so far.
    history: Vec<u8>,
    /// The H.264 parser: the last `first_mb_in_slice`.
    last_mb: u64,
    /// The PES packets: `cur_frame_*` and `cur_frame_start_index`.
    ring: [Descriptor; PTS_NB],
    ring_index: usize,
    started: bool,
    cur_offset: i64,
    frame_offset: i64,
    next_frame_offset: i64,
    fetch: bool,
    pts: Option<i64>,
    dts: Option<i64>,
}

impl FrameParser {
    /// Makes the parser of `kind`. A frame is cut at `limit` bytes.
    pub(crate) fn new(kind: ParserKind, limit: usize) -> Self {
        Self {
            kind,
            limit: limit.max(1),
            buffer: Vec::new(),
            state: u32::MAX,
            state64: u64::MAX,
            frame_start_found: 0,
            history: Vec::new(),
            last_mb: 0,
            ring: [Descriptor::default(); PTS_NB],
            ring_index: 0,
            started: false,
            cur_offset: 0,
            frame_offset: 0,
            next_frame_offset: 0,
            fetch: true,
            pts: None,
            dts: None,
        }
    }

    /// Gives the payload of a PES packet to the parser, as the
    /// `parse_packet` loop of libavformat/demux.c. Returns the frames that
    /// end in it.
    pub(crate) fn push(&mut self, data: &[u8], pts: Option<i64>, dts: Option<i64>) -> Vec<Frame> {
        let mut frames = Vec::new();
        let (mut pts, mut dts) = (pts, dts);
        let mut rest = data;
        let mut stalls = 0;
        while !rest.is_empty() {
            let (consumed, frame) = self.parse(rest, pts, dts);
            pts = None;
            dts = None;
            rest = rest.get(consumed..).unwrap_or(&[]);
            // A parser that makes no progress keeps the rest for the next
            // frame, so the loop ends on any input.
            stalls = if consumed == 0 { stalls + 1 } else { 0 };
            frames.extend(frame);
            if stalls > 2 {
                self.buffer.extend_from_slice(rest);
                break;
            }
        }
        frames
    }

    /// Returns the last frame at the end of the stream.
    pub(crate) fn flush(&mut self) -> Option<Frame> {
        self.parse(&[], None, None).1
    }

    /// `av_parser_parse2`. Returns the bytes of `buf` that were used and the
    /// frame that ended.
    fn parse(&mut self, buf: &[u8], pts: Option<i64>, dts: Option<i64>) -> (usize, Option<Frame>) {
        if !self.started {
            self.started = true;
            self.cur_offset = BASE_OFFSET;
            self.next_frame_offset = BASE_OFFSET;
        }
        let len = i64::try_from(buf.len()).unwrap_or(i64::MAX);
        let current = self.ring[self.ring_index];
        if !buf.is_empty() && self.cur_offset.saturating_add(len) != current.end {
            self.ring_index = (self.ring_index + 1) % PTS_NB;
            self.ring[self.ring_index] = Descriptor {
                offset: self.cur_offset,
                end: self.cur_offset.saturating_add(len),
                pts,
                dts,
            };
        }
        if self.fetch {
            self.fetch = false;
            self.fetch_timestamp(0, false, false);
        }
        let next = match self.kind {
            ParserKind::Mpeg12 => self.mpeg12_find_frame_end(buf),
            ParserKind::Mpeg4 => self.mpeg4_find_frame_end(buf),
            ParserKind::H264 => self.h264_find_frame_end(buf),
            ParserKind::Hevc => self.hevc_find_frame_end(buf),
            ParserKind::Vvc => self.vvc_find_frame_end(buf),
        };
        // A frame that grows past the limit ends here.
        let next = match next {
            None if self.buffer.len().saturating_add(buf.len()) > self.limit => {
                Some(isize::try_from(buf.len()).unwrap_or(isize::MAX))
            }
            next => next,
        };
        let Some(data) = self.combine(next, buf) else {
            self.advance(buf.len());
            return (buf.len(), None);
        };
        if data.is_empty() {
            // An empty frame is no output.
            let used = usize::try_from(next.unwrap_or(0)).unwrap_or(0);
            self.advance(used);
            return (used, None);
        }
        let next = next.unwrap_or(0);
        if self.kind == ParserKind::H264 && next < 0 {
            // `h264_parse` runs the frame end search over the bytes that
            // belong to the next frame, to update its state.
            let tail = self.buffer.clone();
            self.h264_find_frame_end(&tail);
        }
        let next64 = i64::try_from(next).unwrap_or(0);
        self.frame_offset = self.next_frame_offset;
        self.next_frame_offset = self.cur_offset.saturating_add(next64);
        self.fetch = true;
        let used = usize::try_from(next).unwrap_or(0);
        self.advance(used);
        let frame = Frame {
            data,
            pts: self.pts,
            dts: self.dts,
        };
        (used, Some(frame))
    }

    /// Moves the current offset over `used` bytes of input.
    fn advance(&mut self, used: usize) {
        self.cur_offset = self
            .cur_offset
            .saturating_add(i64::try_from(used).unwrap_or(i64::MAX));
    }

    /// `ff_fetch_timestamp`: takes the timestamps of the PES packet at
    /// `off` bytes after the current offset.
    fn fetch_timestamp(&mut self, off: i64, remove: bool, fuzzy: bool) {
        if !fuzzy {
            self.pts = None;
            self.dts = None;
        }
        let position = self.cur_offset.saturating_add(off);
        for entry in &mut self.ring {
            if position >= entry.offset
                && (self.frame_offset < entry.offset
                    || (self.frame_offset == 0 && self.next_frame_offset == 0))
                && entry.end != 0
            {
                if !fuzzy || entry.dts.is_some() {
                    self.dts = entry.dts;
                    self.pts = entry.pts;
                }
                if remove {
                    entry.offset = i64::MAX;
                }
                if position < entry.end {
                    break;
                }
            }
        }
    }

    /// `ff_combine_frame`: adds `buf` to the frame, and returns the frame
    /// when `next` is its end. A negative `next` ends the frame before
    /// `buf`: the last bytes of the buffer go to the next frame.
    fn combine(&mut self, next: Option<isize>, buf: &[u8]) -> Option<Vec<u8>> {
        let next = match next {
            None if buf.is_empty() => 0,
            None => {
                self.buffer.extend_from_slice(buf);
                return None;
            }
            Some(next) => next,
        };
        if next >= 0 {
            let take = usize::try_from(next).unwrap_or(0).min(buf.len());
            let mut frame = std::mem::take(&mut self.buffer);
            frame.extend_from_slice(buf.get(..take).unwrap_or(&[]));
            return Some(frame);
        }
        let back = next.unsigned_abs().min(self.buffer.len());
        let keep = self.buffer.len() - back;
        let overread = self.buffer.split_off(keep);
        let frame = std::mem::replace(&mut self.buffer, overread);
        for &byte in &self.buffer {
            self.state = (self.state << 8) | u32::from(byte);
            self.state64 = (self.state64 << 8) | u64::from(byte);
        }
        Some(frame)
    }

    /// `mpeg1_find_frame_end` of mpegvideo_parser.c, with the timestamp
    /// fetch at each picture start code.
    fn mpeg12_find_frame_end(&mut self, buf: &[u8]) -> Option<isize> {
        if buf.is_empty() {
            return Some(0);
        }
        let len = buf.len() as isize;
        let mut state = self.state;
        let mut i: isize = 0;
        while i < len {
            if self.frame_start_found & 1 != 0 {
                let byte = buf.get(i as usize).copied().unwrap_or(0);
                if state == EXT_START_CODE && (byte & 0xf0) != 0x80 {
                    self.frame_start_found -= 1;
                } else if state == EXT_START_CODE + 2 {
                    if byte & 3 == 3 {
                        self.frame_start_found = 0;
                    } else {
                        self.frame_start_found = (self.frame_start_found + 1) & 3;
                    }
                }
                state = state.wrapping_add(1);
            } else {
                i = find_start_code(buf, i as usize, &mut state) as isize - 1;
                let fsf = self.frame_start_found;
                if fsf == 0 && (SLICE_MIN_START_CODE..=SLICE_MAX_START_CODE).contains(&state) {
                    i += 1;
                    self.frame_start_found = 4;
                }
                if state == SEQ_END_CODE {
                    self.frame_start_found = 0;
                    self.state = u32::MAX;
                    return Some(i + 1);
                }
                if self.frame_start_found == 2 && state == SEQ_START_CODE {
                    self.frame_start_found = 0;
                }
                if self.frame_start_found < 4 && state == EXT_START_CODE {
                    self.frame_start_found += 1;
                }
                if self.frame_start_found == 4
                    && (state & 0xffff_ff00) == 0x100
                    && !(SLICE_MIN_START_CODE..=SLICE_MAX_START_CODE).contains(&state)
                {
                    self.frame_start_found = 0;
                    self.state = u32::MAX;
                    return Some(i - 3);
                }
                if self.frame_start_found == 0 && state == PICTURE_START_CODE {
                    self.fetch_timestamp(i as i64 - 3, true, i > 3);
                }
            }
            i += 1;
        }
        self.state = state;
        None
    }

    /// `mpeg4_find_frame_end` of mpeg4video_parser.c.
    fn mpeg4_find_frame_end(&mut self, buf: &[u8]) -> Option<isize> {
        let mut state = self.state;
        let mut i = 0usize;
        if self.frame_start_found == 0 {
            while i < buf.len() {
                state = (state << 8) | u32::from(buf[i]);
                if state == 0x1b6 {
                    i += 1;
                    self.frame_start_found = 1;
                    break;
                }
                i += 1;
            }
        }
        if self.frame_start_found != 0 {
            // EOF considered as end of frame.
            if buf.is_empty() {
                return Some(0);
            }
            while i < buf.len() {
                state = (state << 8) | u32::from(buf[i]);
                if (state & 0xffff_ff00) == 0x100 {
                    self.frame_start_found = 0;
                    self.state = u32::MAX;
                    return Some(i as isize - 3);
                }
                i += 1;
            }
        }
        self.state = state;
        None
    }

    /// `h264_find_frame_end` of h264_parser.c, for Annex B data.
    fn h264_find_frame_end(&mut self, buf: &[u8]) -> Option<isize> {
        let mut state = self.state;
        if state > 13 {
            state = 7;
        }
        let len = buf.len();
        let mut i = 0usize;
        while i < len {
            let byte = buf[i];
            if state == 7 {
                i += buf[i..].iter().position(|&b| b == 0).unwrap_or(len - i);
                if i < len {
                    state = 2;
                }
            } else if state <= 2 {
                if byte == 1 {
                    state ^= 5;
                } else if byte != 0 {
                    state = 7;
                } else {
                    state >>= 1;
                }
            } else if state <= 5 {
                match byte & 0x1f {
                    6..=9 => {
                        if self.frame_start_found != 0 {
                            return Some(self.h264_found(i as isize + 1, state));
                        }
                        state = 7;
                    }
                    1 | 2 | 5 => {
                        state += 8;
                        i += 1;
                        continue;
                    }
                    _ => state = 7,
                }
            } else {
                let last_mb = self.last_mb;
                self.history.push(byte);
                if let Some(mb) = first_mb(&self.history) {
                    self.last_mb = mb;
                    if self.frame_start_found != 0 {
                        if mb <= last_mb {
                            let start = i as isize + 1 - self.history.len() as isize;
                            self.history.clear();
                            return Some(self.h264_found(start, state));
                        }
                    } else {
                        self.frame_start_found = 1;
                    }
                    self.history.clear();
                    state = 7;
                }
            }
            i += 1;
        }
        self.state = state;
        None
    }

    /// The `found:` label of `h264_find_frame_end`.
    fn h264_found(&mut self, i: isize, state: u32) -> isize {
        self.state = 7;
        self.frame_start_found = 0;
        i - (state & 5) as isize
    }

    /// `hevc_find_frame_end` of hevc_parser.c.
    fn hevc_find_frame_end(&mut self, buf: &[u8]) -> Option<isize> {
        for (i, &byte) in buf.iter().enumerate() {
            self.state64 = (self.state64 << 8) | u64::from(byte);
            if (self.state64 >> 24) & 0xff_ffff != 1 {
                continue;
            }
            let nut = ((self.state64 >> 17) & 0x3f) as u8;
            let end = i as isize
                - if (self.state64 >> 48) & 0xff == 0 {
                    6
                } else {
                    5
                };
            if (32..=37).contains(&nut)
                || nut == 39
                || (41..=44).contains(&nut)
                || (48..=55).contains(&nut)
            {
                if self.frame_start_found != 0 {
                    self.frame_start_found = 0;
                    return Some(end);
                }
            } else if (nut <= 9 || (16..=21).contains(&nut)) && byte >> 7 != 0 {
                // A slice with first_slice_segment_in_pic_flag.
                if self.frame_start_found == 0 {
                    self.frame_start_found = 1;
                } else {
                    self.frame_start_found = 0;
                    return Some(end);
                }
            }
        }
        None
    }

    /// `find_frame_end` of vvc_parser.c.
    fn vvc_find_frame_end(&mut self, buf: &[u8]) -> Option<isize> {
        for (i, &byte) in buf.iter().enumerate() {
            self.state64 = (self.state64 << 8) | u64::from(byte);
            if (self.state64 >> 24) & 0xff_ffff != 1 {
                continue;
            }
            let code_len = if (self.state64 >> 24) & 0xffff_ffff == 1 {
                4
            } else {
                3
            };
            let nut = ((self.state64 >> 11) & 0x1f) as u8;
            let end = i as isize - (code_len + 2);
            // OPI 12 to PREFIX_APS 17 without PH 19, AUD 20, PREFIX_SEI 23
            // before a frame, and 26, 28, 29.
            let starts_unit = ((12..=17).contains(&nut) && nut != 19)
                || nut == 20
                || (nut == 23 && self.frame_start_found == 0)
                || matches!(nut, 26 | 28 | 29);
            if starts_unit {
                if self.frame_start_found != 0 {
                    self.frame_start_found = 0;
                    return Some(end);
                }
            } else if nut == 19 || ((nut <= 3 || (7..=10).contains(&nut)) && byte >> 7 != 0) {
                // A picture header, or a slice with the picture header in
                // its slice header.
                if self.frame_start_found == 0 {
                    self.frame_start_found = 1;
                } else {
                    self.frame_start_found = 0;
                    return Some(end);
                }
            }
        }
        None
    }
}

/// `avpriv_find_start_code` from `buf[from..]`: returns the position after
/// the byte that completes a start code, or the end of `buf`. `state` holds
/// the last four bytes.
pub(crate) fn find_start_code(buf: &[u8], from: usize, state: &mut u32) -> usize {
    let end = buf.len();
    let mut p = from;
    if p >= end {
        return end;
    }
    for _ in 0..3 {
        let tmp = *state << 8;
        *state = tmp.wrapping_add(u32::from(buf[p]));
        p += 1;
        if tmp == 0x100 || p == end {
            return p;
        }
    }
    while p < end {
        let at = |k: usize| buf.get(p - k).copied().unwrap_or(0);
        if at(1) > 1 {
            p += 3;
        } else if at(2) != 0 {
            p += 2;
        } else if at(3) != 0 || at(1) != 1 {
            p += 1;
        } else {
            p += 1;
            break;
        }
    }
    let p = p.min(end) - 4;
    let word = buf.get(p..p + 4).unwrap_or(&[0; 4]);
    *state = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
    p + 4
}

/// The `first_mb_in_slice` of the bytes after an H.264 slice NAL header, as
/// `h264_find_frame_end` reads it: `None` until the bytes hold the whole
/// code (with at least one bit after it) or 6 bytes.
fn first_mb(history: &[u8]) -> Option<u64> {
    let bits = history.len() * 8;
    let bit = |n: usize| -> u64 {
        history
            .get(n / 8)
            .map_or(0, |b| u64::from((b >> (7 - n % 8)) & 1))
    };
    // get_ue_golomb_long: up to 31 leading zeros.
    let mut zeros = 0;
    while zeros < 32 && bit(zeros) == 0 {
        zeros += 1;
    }
    let mut value = 0u64;
    for n in 0..=zeros {
        value = (value << 1) | bit(zeros + n);
    }
    let used = 2 * zeros + 1;
    (bits > used || history.len() > 5).then(|| value.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An H.264 access unit: an AUD, and an IDR slice with
    /// `first_mb_in_slice` 0.
    fn h264_au(slice_type: u8) -> Vec<u8> {
        let mut au = vec![0, 0, 0, 1, 0x09, 0xf0, 0, 0, 0, 1, 0x65, 0x88, slice_type];
        au.extend_from_slice(&[0x11; 20]);
        au
    }

    #[test]
    fn splits_h264_access_units() {
        let mut parser = FrameParser::new(ParserKind::H264, 1 << 20);
        let a = h264_au(0x80);
        let b = h264_au(0x84);
        assert!(parser.push(&a, Some(100), Some(90)).is_empty());
        let frames = parser.push(&b, Some(200), Some(190));
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].data, a);
        assert_eq!((frames[0].pts, frames[0].dts), (Some(100), Some(90)));
        let last = parser.flush().unwrap();
        assert_eq!(last.data, b);
        assert_eq!((last.pts, last.dts), (Some(200), Some(190)));
    }

    /// An MPEG-2 frame: a picture header, a picture coding extension of a
    /// frame picture, and one slice.
    fn mpeg2_frame() -> Vec<u8> {
        let mut frame = vec![0, 0, 1, 0x00, 0x00, 0x0f, 0xff, 0xf8];
        frame.extend_from_slice(&[0, 0, 1, 0xb5, 0x8f, 0xff, 0xf3, 0x80, 0x80]);
        frame.extend_from_slice(&[0, 0, 1, 0x01, 0x12, 0x34, 0x56]);
        frame
    }

    #[test]
    fn takes_timestamps_at_mpeg_picture_start_codes() {
        // Two frames in one PES packet, and a third in the next packet:
        // the second frame has no timestamps of its own.
        let mut parser = FrameParser::new(ParserKind::Mpeg12, 1 << 20);
        let mut first = mpeg2_frame();
        first.extend(mpeg2_frame());
        let mut frames = parser.push(&first, Some(3000), Some(0));
        frames.extend(parser.push(&mpeg2_frame(), Some(6000), Some(3000)));
        frames.extend(parser.flush());
        let times: Vec<_> = frames.iter().map(|f| (f.pts, f.dts)).collect();
        assert_eq!(
            times,
            [
                (Some(3000), Some(0)),
                (None, None),
                (Some(6000), Some(3000))
            ]
        );
        assert!(frames.iter().all(|f| f.data == mpeg2_frame()));
    }

    #[test]
    fn splits_hevc_and_vvc_units() {
        // HEVC: an AUD (35) and a slice (1) with first_slice_segment_in_pic.
        let au = [
            0, 0, 0, 1, 0x46, 0x01, 0x50, 0, 0, 1, 0x02, 0x01, 0x80, 0x55,
        ];
        let mut parser = FrameParser::new(ParserKind::Hevc, 1 << 20);
        assert!(parser.push(&au, Some(1), Some(1)).is_empty());
        let frames = parser.push(&au, Some(2), Some(2));
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].data, au);
        // VVC: an AUD (20) and a slice (1) with the picture header.
        let au = [
            0, 0, 0, 1, 0x00, 0xa1, 0x10, 0, 0, 1, 0x00, 0x09, 0x80, 0x55,
        ];
        let mut parser = FrameParser::new(ParserKind::Vvc, 1 << 20);
        assert!(parser.push(&au, Some(1), Some(1)).is_empty());
        assert_eq!(parser.push(&au, Some(2), Some(2)).len(), 1);
    }

    #[test]
    fn cuts_long_frames() {
        let mut parser = FrameParser::new(ParserKind::Mpeg4, 64);
        let frames = parser.push(&[0x11; 100], None, None);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].data.len(), 100);
    }

    #[test]
    fn finds_start_codes() {
        let mut state = u32::MAX;
        let data = [0xff, 0, 0, 1, 0xb3, 9, 9];
        assert_eq!(find_start_code(&data, 0, &mut state), 5);
        assert_eq!(state, 0x1b3);
        assert_eq!(find_start_code(&data, 5, &mut state), 7);
        assert_eq!(find_start_code(&[], 0, &mut state), 0);
        assert_eq!(first_mb(&[0x80]), Some(0));
        assert_eq!(first_mb(&[0x40]), Some(1));
        assert_eq!(first_mb(&[0x00]), None);
    }

    #[test]
    fn survives_random_data() {
        let mut seed = 0x1234_5678u32;
        for kind in [
            ParserKind::Mpeg12,
            ParserKind::Mpeg4,
            ParserKind::H264,
            ParserKind::Hevc,
            ParserKind::Vvc,
        ] {
            let mut parser = FrameParser::new(kind, 4096);
            for round in 0..200 {
                let data: Vec<u8> = (0..round % 300)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        // Many zeros and ones make start codes.
                        match seed % 4 {
                            0 => 0,
                            1 => 1,
                            _ => (seed >> 8) as u8,
                        }
                    })
                    .collect();
                parser.push(&data, Some(round as i64), None);
            }
            parser.flush();
        }
    }
}
