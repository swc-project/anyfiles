//! The values that need sample data: the `tmcd` timecode
//! (`mov_read_timecode_track`) and the titles of a QuickTime chapter track
//! (`mov_read_chapters`), and the ends of chapters
//! (`compute_chapters_end`).

use super::sample_entry::TimecodeEntry;
use crate::input::Reader;
use crate::tags::decode_text;

/// Formats the first sample of a `tmcd` track, a frame number, as
/// `HH:MM:SS:FF` (`HH:MM:SS;FF` for drop frame).
pub(super) fn timecode(entry: &TimecodeEntry, sample: &[u8]) -> Option<String> {
    let value = Reader::new(sample).u32_be()?;
    let (num, den) = (i64::from(entry.timescale), i64::from(entry.frame_duration));
    let mut frames = i64::from(entry.frames);
    if num == 0 || den == 0 || frames == 0 {
        return None;
    }
    let rounded = (num + den / 2) / den;
    if frames == num / den {
        frames = rounded;
    }
    let value = super::streams::rescale(i64::from(value), rounded, frames)?;
    let drop = entry.flags & 1 != 0;
    let fps = rounded;
    if fps <= 0 || (drop && fps % 30 != 0) {
        return None;
    }
    Some(make_timecode(
        value,
        fps,
        drop,
        entry.flags & 2 != 0,
        entry.flags & 4 != 0,
    ))
}

/// `av_timecode_make_string`.
fn make_timecode(frame: i64, fps: i64, drop: bool, max24: bool, negative: bool) -> String {
    let mut frame = frame;
    if drop && fps % 30 == 0 {
        let drop_frames = fps / 30 * 2;
        let per_10min = fps / 30 * 17982;
        let d = frame / per_10min;
        let m = frame % per_10min;
        frame += 9 * drop_frames * d + drop_frames * ((m - drop_frames) / (per_10min / 10)).max(0);
    }
    let mut sign = "";
    if frame < 0 {
        frame = -frame;
        if negative {
            sign = "-";
        }
    }
    let ff = frame % fps;
    let ss = frame / fps % 60;
    let mm = frame / (fps * 60) % 60;
    let mut hh = frame / (fps * 3600);
    if max24 {
        hh %= 24;
    }
    let width = if fps > 10000 {
        5
    } else if fps > 1000 {
        4
    } else if fps > 100 {
        3
    } else {
        2
    };
    let separator = if drop { ';' } else { ':' };
    format!("{sign}{hh:02}:{mm:02}:{ss:02}{separator}{ff:0width$}")
}

/// The title of a sample of a QuickTime chapter track: a 16-bit length
/// and the text, in UTF-16 when it starts with a byte order mark. `None`
/// when the length does not fit in the sample.
pub(super) fn chapter_title(sample: &[u8], size: usize) -> Option<String> {
    let mut r = Reader::new(sample);
    let len = usize::from(r.u16_be()?);
    if len > size.saturating_sub(2) {
        return None;
    }
    if len == 0 {
        return Some(String::new());
    }
    let text = r.rest().get(..len.min(r.remaining())).unwrap_or(&[]);
    match text {
        [0xFE, 0xFF, rest @ ..] => Some(utf16(rest, u16::from_be_bytes)),
        [0xFF, 0xFE, rest @ ..] => Some(utf16(rest, u16::from_le_bytes)),
        _ => Some(decode_text(super::boxes::c_string(text))),
    }
}

/// Decodes UTF-16 text up to the first NUL.
fn utf16(bytes: &[u8], f: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| f(c))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// A chapter while the demuxer collects them: the ID, the start and the
/// end in seconds, and the title.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PendingChapter {
    pub(super) id: u64,
    pub(super) start: f64,
    pub(super) end: Option<f64>,
    pub(super) title: String,
}

/// Fills the missing ends as `compute_chapters_end`: the start of the next
/// chapter, else the end of the file, else the start.
pub(super) fn chapter_ends(chapters: &mut [PendingChapter], file_end: Option<f64>) {
    let starts: Vec<f64> = chapters.iter().map(|c| c.start).collect();
    for chapter in chapters.iter_mut() {
        if chapter.end.is_some() {
            continue;
        }
        let next = starts
            .iter()
            .copied()
            .filter(|&s| s > chapter.start)
            .fold(None, |min: Option<f64>, s| {
                Some(min.map_or(s, |m| m.min(s)))
            });
        chapter.end = Some(
            next.or(file_end.filter(|&e| e > 0.0))
                .unwrap_or(chapter.start),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_timecodes() {
        let entry = TimecodeEntry {
            flags: 0,
            timescale: 12800,
            frame_duration: 512,
            frames: 25,
        };
        assert_eq!(
            timecode(&entry, &90000u32.to_be_bytes()).as_deref(),
            Some("01:00:00:00")
        );
        let drop = TimecodeEntry {
            flags: 1,
            timescale: 30000,
            frame_duration: 1001,
            frames: 30,
        };
        assert_eq!(
            timecode(&drop, &107892u32.to_be_bytes()).as_deref(),
            Some("01:00:00;00")
        );
        assert_eq!(
            timecode(&drop, &1800u32.to_be_bytes()).as_deref(),
            Some("00:01:00;02")
        );
        let bad = TimecodeEntry { frames: 0, ..entry };
        assert_eq!(timecode(&bad, &[0, 0, 0, 1]), None);
    }

    #[test]
    fn reads_chapter_titles() {
        assert_eq!(
            chapter_title(b"\0\x05Intro\0\0\0\x0cencd", 19).as_deref(),
            Some("Intro")
        );
        assert_eq!(
            chapter_title(b"\0\x06\xfe\xff\0A\0B", 8).as_deref(),
            Some("AB")
        );
        assert_eq!(chapter_title(b"\0\x09abc", 5), None);
        let mut chapters = vec![
            PendingChapter {
                id: 0,
                start: 0.0,
                end: None,
                title: String::new(),
            },
            PendingChapter {
                id: 1,
                start: 0.5,
                end: None,
                title: String::new(),
            },
        ];
        chapter_ends(&mut chapters, Some(1.0));
        assert_eq!(chapters[0].end, Some(0.5));
        assert_eq!(chapters[1].end, Some(1.0));
    }
}
