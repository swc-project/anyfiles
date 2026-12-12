//! Movie and track metadata from ISO base media files and QuickTime movies.
//! See Apple's QuickTime File Format specification: movie, track, media,
//! sample description and time-to-sample atoms. No decoder is involved.
#![deny(unsafe_code)]

use anyfiles::source::{ByteSource, FileSource};
use anyfiles::video::{VideoFormat, detect_source};
use serde::Serialize;
use std::io::{self, ErrorKind, Result};
use std::path::Path;

/// Metadata declared by the movie. Unknown values are absent.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    /// The detected container identifier.
    pub format: &'static str,
    /// Movie presentation duration in seconds, not including unknown durations.
    pub duration: Option<f64>,
    /// Average bitrate of the entire file in bits per second.
    pub bitrate: Option<f64>,
    /// Whether the movie precedes the first media data atom.
    pub fast_start: Option<bool>,
    /// Tracks in container order.
    pub tracks: Vec<Track>,
}

/// A track and the first sample description it declares.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    /// Track identifier.
    pub id: u32,
    /// Media handler identifier, for example `vide` or `soun`.
    pub handler: String,
    /// Sample entry identifier, not the decoded format of encrypted content.
    pub codec: Option<String>,
    /// Media duration in seconds before edits.
    pub duration: Option<f64>,
    /// Packed three-letter language code, if present.
    pub language: Option<String>,
    /// Width in the video sample entry.
    pub width: Option<u16>,
    /// Height in the video sample entry.
    pub height: Option<u16>,
    /// Track presentation width after a recognized rotation.
    pub display_width: Option<f64>,
    /// Track presentation height after a recognized rotation.
    pub display_height: Option<f64>,
    /// Clockwise degrees for a pure quarter-turn matrix.
    pub rotation: Option<u16>,
    /// Average samples per second as a reduced numerator and denominator.
    pub frame_rate: Option<[u64; 2]>,
    /// Whether nonempty runs have different sample durations.
    pub variable_frame_rate: Option<bool>,
}

fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "invalid or incomplete movie header")
}

#[derive(Clone, Copy)]
struct Atom {
    kind: [u8; 4],
    start: u64,
    end: u64,
}

struct Reader<'a> {
    src: &'a mut dyn ByteSource,
    budget: usize,
    runs: usize,
}

impl Reader<'_> {
    fn bytes<const N: usize>(&mut self, atom: Atom, offset: u64) -> Result<[u8; N]> {
        let mut pos = atom.start.checked_add(offset).ok_or_else(invalid)?;
        if pos > atom.end || atom.end - pos < N as u64 {
            return Err(invalid());
        }
        let mut buf = [0; N];
        let mut rest = &mut buf[..];
        while !rest.is_empty() {
            let n = self.src.read_at(pos, rest)?;
            if n == 0 {
                return Err(invalid());
            }
            rest = rest.get_mut(n..).ok_or_else(invalid)?;
            pos += n as u64;
        }
        Ok(buf)
    }
    fn word(&mut self, a: Atom, offset: u64) -> Result<u32> {
        Ok(u32::from_be_bytes(self.bytes(a, offset)?))
    }
    fn next(&mut self, parent: &mut Atom) -> Result<Atom> {
        self.budget = self.budget.checked_sub(1).ok_or_else(invalid)?;
        let size = self.word(*parent, 0)?;
        let kind = self.bytes(*parent, 4)?;
        let (size, header) = match size {
            0 => (parent.end - parent.start, 8),
            1 => (u64::from_be_bytes(self.bytes(*parent, 8)?), 16),
            n => (u64::from(n), 8),
        };
        if size < header || size > parent.end - parent.start {
            return Err(invalid());
        }
        let start = parent.start + header;
        parent.start += size;
        Ok(Atom {
            kind,
            start,
            end: parent.start,
        })
    }
    fn children(&mut self, mut a: Atom) -> Result<Vec<Atom>> {
        let mut result = vec![];
        while a.start < a.end {
            result.push(self.next(&mut a)?)
        }
        Ok(result)
    }
    fn clock(&mut self, a: Atom) -> Result<(u32, Option<f64>, u64)> {
        let (offset, ticks, after) = match self.bytes::<1>(a, 0)? {
            [0] => {
                let t = self.word(a, 16)?;
                (12, (t != u32::MAX).then_some(u64::from(t)), 20)
            }
            [1] => {
                let t = u64::from_be_bytes(self.bytes(a, 24)?);
                (20, (t != u64::MAX).then_some(t), 32)
            }
            _ => return Err(invalid()),
        };
        let scale = self.word(a, offset)?;
        if scale == 0 {
            return Err(invalid());
        }
        Ok((
            scale,
            ticks
                .filter(|&n| n != 0)
                .map(|n| n as f64 / f64::from(scale)),
            after,
        ))
    }
    fn track(&mut self, a: Atom) -> Result<Track> {
        let children = self.children(a)?;
        let tk = required(&children, b"tkhd")?;
        let (id_offset, matrix) = match self.bytes::<1>(tk, 0)? {
            [0] => (12, 40),
            [1] => (20, 52),
            _ => return Err(invalid()),
        };
        let id = self.word(tk, id_offset)?;
        let media = self.children(required(&children, b"mdia")?)?;
        let handler = fourcc(self.bytes(required(&media, b"hdlr")?, 8)?);
        let md = required(&media, b"mdhd")?;
        let (scale, duration, after) = self.clock(md)?;
        let code = u16::from_be_bytes(self.bytes(md, after)?);
        let letters = [10, 5, 0].map(|shift| ((code >> shift) & 31) as u8 + 96);
        let language = (code < 0x8000 && letters.iter().all(u8::is_ascii_lowercase))
            .then(|| letters.into_iter().map(char::from).collect());
        let mut t = Track {
            id,
            handler,
            duration,
            language,
            ..Track::default()
        };
        if t.handler == "vide" {
            let mut m = [0; 9];
            for (i, v) in m.iter_mut().enumerate() {
                *v = self.word(tk, matrix + i as u64 * 4)? as i32;
            }
            const ONE: i32 = 65536;
            const NEG: i32 = -65536;
            t.rotation = match m {
                [ONE, 0, 0, 0, ONE, 0, _, _, 1073741824] => Some(0),
                [0, ONE, 0, NEG, 0, 0, _, _, 1073741824] => Some(90),
                [NEG, 0, 0, 0, NEG, 0, _, _, 1073741824] => Some(180),
                [0, NEG, 0, ONE, 0, 0, _, _, 1073741824] => Some(270),
                _ => None,
            };
            let mut w = self.word(tk, matrix + 36)?;
            let mut h = self.word(tk, matrix + 40)?;
            if matches!(t.rotation, Some(90 | 270)) {
                std::mem::swap(&mut w, &mut h)
            }
            if t.rotation.is_some() && w != 0 && h != 0 {
                t.display_width = Some(f64::from(w) / 65536.);
                t.display_height = Some(f64::from(h) / 65536.);
            }
        }
        let Some(minf) = find(&media, b"minf") else {
            return Ok(t);
        };
        let Some(stbl) = find(&self.children(minf)?, b"stbl") else {
            return Ok(t);
        };
        let table = self.children(stbl)?;
        if let Some(mut a) = find(&table, b"stsd")
            && self.word(a, 4)? != 0
        {
            a.start += 8;
            let entry = self.next(&mut a)?;
            t.codec = Some(fourcc(entry.kind));
            if t.handler == "vide" {
                let w = u16::from_be_bytes(self.bytes(entry, 24)?);
                let h = u16::from_be_bytes(self.bytes(entry, 26)?);
                t.width = (w != 0).then_some(w);
                t.height = (h != 0).then_some(h);
            }
        }
        if t.handler == "vide"
            && let Some(a) = find(&table, b"stts")
        {
            self.timing(a, scale, &mut t)?;
        }
        Ok(t)
    }
    fn timing(&mut self, a: Atom, scale: u32, t: &mut Track) -> Result<()> {
        let count = self.word(a, 4)?;
        if u64::from(count) * 8 > a.end - a.start - 8 {
            return Err(invalid());
        }
        // Large or fragmented sample tables need not prevent reading other fields.
        if count as usize > self.runs {
            return Ok(());
        }
        self.runs -= count as usize;
        let (mut frames, mut ticks) = (0u64, 0u64);
        let mut first = None;
        let mut variable = false;
        for i in 1..=u64::from(count) {
            let n = u64::from(self.word(a, i * 8)?);
            let delta = self.word(a, i * 8 + 4)?;
            if n == 0 {
                continue;
            }
            if delta == 0 {
                return Ok(());
            }
            variable |= *first.get_or_insert(delta) != delta;
            frames += n;
            ticks = ticks
                .checked_add(n * u64::from(delta))
                .ok_or_else(invalid)?;
        }
        if ticks != 0
            && let Some(rate) = frames.checked_mul(u64::from(scale))
        {
            let (mut x, mut y) = (rate, ticks);
            while y != 0 {
                (x, y) = (y, x % y);
            }
            let ratio = [rate / x, ticks / x];
            if ratio.iter().all(|&n| n < 1 << 53) {
                t.frame_rate = Some(ratio);
            }
            t.variable_frame_rate = Some(variable);
        }
        Ok(())
    }
}
fn fourcc(bytes: [u8; 4]) -> String {
    bytes.into_iter().map(char::from).collect()
}
fn find(atoms: &[Atom], kind: &[u8; 4]) -> Option<Atom> {
    atoms.iter().find(|a| &a.kind == kind).copied()
}
fn required(atoms: &[Atom], kind: &[u8; 4]) -> Result<Atom> {
    find(atoms, kind).ok_or_else(invalid)
}

/// Reads a movie from bytes or a random-access source. Skips media payloads
/// after detection. Limits traversal to 65,536 atom headers and 1,024 tracks.
pub fn read_info(src: &mut dyn ByteSource) -> Result<VideoInfo> {
    let format = match detect_source(src)? {
        Some(f @ (VideoFormat::Mp4 | VideoFormat::Mov | VideoFormat::ThreeGp)) => f,
        _ => {
            return Err(io::Error::new(
                ErrorKind::Unsupported,
                "expected an MP4, MOV, or 3GP movie",
            ));
        }
    };
    let len = src.len();
    let mut r = Reader {
        src,
        budget: 65536,
        runs: 65536,
    };
    let top = r.children(Atom {
        kind: *b"root",
        start: 0,
        end: len,
    })?;
    let movie = required(&top, b"moov")?;
    let fast_start = find(&top, b"mdat").map(|media| movie.start < media.start);
    let atoms = r.children(movie)?;
    let (_, duration, _) = r.clock(required(&atoms, b"mvhd")?)?;
    let mut tracks = vec![];
    for &a in atoms.iter().filter(|a| &a.kind == b"trak") {
        if tracks.len() >= 1024 {
            return Err(invalid());
        }
        tracks.push(r.track(a)?);
    }
    Ok(VideoInfo {
        format: format.as_str(),
        duration,
        bitrate: duration.map(|d| len as f64 * 8. / d),
        fast_start,
        tracks,
    })
}

/// Reads a movie from a file without loading the entire file into memory.
pub fn read_info_file(path: impl AsRef<Path>) -> Result<VideoInfo> {
    read_info(&mut FileSource::open(path)?)
}

#[cfg(test)]
mod tests;
