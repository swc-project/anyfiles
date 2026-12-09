//! The `moov` box: the movie header, the tracks, the movie extends box,
//! and the metadata of the movie.

use super::boxes::{Atoms, full};
use super::fragments::{Trex, read_trex};
use super::metadata::{self, Metadata, format_time, mov_time};
use super::track::{Track, TrackContext, read_trak};
use crate::input::Reader;

/// The identity display matrix.
pub(super) const IDENTITY: [i32; 9] = [1 << 16, 0, 0, 0, 1 << 16, 0, 0, 0, 1 << 30];

/// What the `moov` box gives.
#[derive(Clone, Debug)]
pub(super) struct Movie {
    /// The `mvhd` time scale (at least 1).
    pub(super) timescale: u32,
    /// The `mvhd` time scale as stored.
    pub(super) stored_timescale: u32,
    /// The `mvhd` duration.
    pub(super) duration: u64,
    /// The creation time in seconds since the Unix epoch.
    pub(super) creation_time: Option<i64>,
    /// The modification time in seconds since the Unix epoch.
    pub(super) modification_time: Option<i64>,
    /// The tracks in file order.
    pub(super) tracks: Vec<Track>,
    /// The movie has an `mvex` box.
    pub(super) fragmented: bool,
    /// The `trex` boxes.
    pub(super) trex: Vec<Trex>,
    /// The `mehd` fragment duration in the movie time scale.
    pub(super) fragment_duration: Option<u64>,
    /// The `tref/chap` track IDs.
    pub(super) chapter_tracks: Vec<u32>,
}

/// Reads a `moov` box. Returns an error message when the movie has more
/// than 1024 tracks.
pub(super) fn read_moov(
    body: &[u8],
    md: &mut Metadata,
    qt_compatible: bool,
) -> Result<Movie, &'static str> {
    let mut movie = Movie {
        timescale: 1,
        stored_timescale: 0,
        duration: 0,
        creation_time: None,
        modification_time: None,
        tracks: Vec::new(),
        fragmented: false,
        trex: Vec::new(),
        fragment_duration: None,
        chapter_tracks: Vec::new(),
    };
    let mut matrix = IDENTITY;
    for atom in Atoms::new(body) {
        match &atom.kind {
            b"mvhd" => read_mvhd(&mut movie, &mut matrix, md, atom.body),
            b"trak" => {
                if movie.tracks.len() >= metadata::MAX_ENTRIES {
                    return Err("more than 1024 tracks");
                }
                md.tracks = movie.tracks.len() + 1;
                let cx = TrackContext {
                    isom: md.isom,
                    qt_compatible,
                    movie_matrix: matrix,
                };
                let track = read_trak(atom.body, md, cx, &mut movie.chapter_tracks);
                movie.tracks.push(track);
            }
            b"mvex" => {
                movie.fragmented = true;
                for child in Atoms::new(atom.body) {
                    match &child.kind {
                        b"trex" => {
                            if let Some(trex) = read_trex(child.body)
                                && movie.trex.len() < metadata::MAX_ENTRIES
                            {
                                movie.trex.push(trex);
                            }
                        }
                        b"mehd" => {
                            if let Some((version, _, rest)) = full(child.body) {
                                let mut r = Reader::new(rest);
                                movie.fragment_duration = if version == 1 {
                                    r.u64_be()
                                } else {
                                    r.u32_be().map(u64::from)
                                };
                            }
                        }
                        _ => {}
                    }
                }
            }
            b"udta" => metadata::read_udta(md, atom.body),
            b"meta" => metadata::read_meta(md, atom.body, false),
            _ => {}
        }
        if md.over_limit {
            return Err("more than 1024 tags, chapters, or pictures");
        }
    }
    Ok(movie)
}

/// Reads an `mvhd` box (`mov_read_mvhd`).
fn read_mvhd(movie: &mut Movie, matrix: &mut [i32; 9], md: &mut Metadata, body: &[u8]) {
    let Some((version, _, rest)) = full(body) else {
        return;
    };
    let mut r = Reader::new(rest);
    let (created, modified) = if version == 1 {
        (r.u64_be(), r.u64_be())
    } else {
        (r.u32_be().map(u64::from), r.u32_be().map(u64::from))
    };
    movie.creation_time = created.and_then(|t| mov_time(version, t));
    movie.modification_time = modified.and_then(|t| mov_time(version, t));
    if let Some(time) = movie.creation_time {
        md.tags.insert("creation_time", format_time(time));
    }
    let timescale = r.u32_be().unwrap_or(0);
    movie.stored_timescale = timescale;
    movie.timescale = if (timescale as i32) <= 0 {
        1
    } else {
        timescale
    };
    movie.duration = if version == 1 {
        r.u64_be().unwrap_or(0)
    } else {
        u64::from(r.u32_be().unwrap_or(0))
    };
    if r.skip(4 + 2 + 10).is_none() {
        return;
    }
    let mut values = [0i32; 9];
    for value in &mut values {
        let Some(v) = r.i32_be() else {
            return;
        };
        *value = v;
    }
    *matrix = values;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_movie_headers() {
        let mut mvhd = vec![0u8; 4];
        mvhd.extend_from_slice(&0xE257_E770u32.to_be_bytes());
        mvhd.extend_from_slice(&0xE257_E770u32.to_be_bytes());
        mvhd.extend_from_slice(&1000u32.to_be_bytes());
        mvhd.extend_from_slice(&2500u32.to_be_bytes());
        mvhd.extend_from_slice(&[0; 16]);
        for v in IDENTITY {
            mvhd.extend_from_slice(&v.to_be_bytes());
        }
        mvhd.extend_from_slice(&[0; 28]);
        let mut moov = Vec::new();
        moov.extend_from_slice(&(8 + mvhd.len() as u32).to_be_bytes());
        moov.extend_from_slice(b"mvhd");
        moov.extend_from_slice(&mvhd);
        moov.extend_from_slice(b"\0\0\0\x10mvex\0\0\0\x08mehd");
        let mut md = Metadata::default();
        let movie = read_moov(&moov, &mut md, false).unwrap();
        assert_eq!(movie.timescale, 1000);
        assert_eq!(movie.duration, 2500);
        assert!(movie.fragmented);
        assert_eq!(movie.creation_time, Some(1_714_566_896));
        assert_eq!(
            md.tags.get("creation_time"),
            Some("2024-05-01T12:34:56.000000Z")
        );
    }
}
