//! The codec of a stream from its payload, for the streams whose container
//! data does not name the codec: an MPEG-TS private data stream without a
//! known descriptor, a PID that no PMT lists, and an MPEG-PS video stream
//! without a program stream map. FFmpeg probes these streams with its raw
//! demuxers (`set_codec_from_probe_data`); this module checks the sync
//! patterns of the same formats.

use crate::info::StreamKind;

/// The most payload bytes that the guess reads.
pub(crate) const MAX_PROBE_BYTES: usize = 1 << 20;

/// A codec that the payload has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Guess {
    /// The FFmpeg codec name.
    pub(crate) codec: &'static str,
    /// The kind of the stream.
    pub(crate) kind: StreamKind,
}

/// What kinds of codecs a guess may return.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Video codecs only (an MPEG-PS video stream).
    Video,
    /// Audio and video codecs.
    Any,
}

/// Guesses the codec of `data`, the payloads of the first packets of a
/// stream. Returns `None` when no format matches.
pub(crate) fn guess(data: &[u8], scope: Scope) -> Option<Guess> {
    let video = |codec| {
        Some(Guess {
            codec,
            kind: StreamKind::Video,
        })
    };
    let audio = |codec| {
        Some(Guess {
            codec,
            kind: StreamKind::Audio,
        })
    };
    if let Some(codec) = video_codec(data) {
        return video(codec);
    }
    if scope == Scope::Video {
        return None;
    }
    if frames(data, adts_frame) >= 3 {
        return audio("aac");
    }
    if frames(data, ac3_frame) >= 2 {
        // bsid > 10 is E-AC-3.
        let bsid = data
            .windows(6)
            .find(|w| w[0] == 0x0b && w[1] == 0x77)
            .map_or(0, |w| w[5] >> 3);
        return audio(if bsid > 10 { "eac3" } else { "ac3" });
    }
    if data.windows(4).any(|w| w == [0x7f, 0xfe, 0x80, 0x01]) {
        return audio("dts");
    }
    if frames(data, latm_frame) >= 3 {
        return audio("aac_latm");
    }
    if frames(data, mpa_frame) >= 3 {
        return audio("mp3");
    }
    None
}

/// The video codec of Annex B or MPEG video data: the first start code that
/// only one format uses.
fn video_codec(data: &[u8]) -> Option<&'static str> {
    let mut pos = 0;
    let mut checked = 0;
    while let Some(offset) = data.get(pos..)?.windows(3).position(|w| w == [0, 0, 1]) {
        let code_pos = pos + offset + 3;
        let code = *data.get(code_pos)?;
        let next = data.get(code_pos + 1).copied().unwrap_or(0);
        pos = code_pos + 1;
        checked += 1;
        if checked > 64 {
            return None;
        }
        match code {
            // A sequence header: MPEG-1 video unless a sequence extension
            // follows, as the MPEG video parser decides.
            0xb3 => return Some(mpeg12_codec(data.get(pos..).unwrap_or(&[]))),
            // A GOP: MPEG-1/2 video.
            0xb8 => return Some("mpeg2video"),
            // A visual object sequence or a VOP: MPEG-4 Part 2.
            0xb0 | 0xb6 => return Some("mpeg4"),
            0x20..=0x2f => return Some("mpeg4"),
            _ => {}
        }
        // The NAL unit header of H.264: an AUD, an SPS, or an IDR slice.
        if matches!(code, 0x09 | 0x27 | 0x47 | 0x67 | 0x25 | 0x45 | 0x65) {
            return Some("h264");
        }
        // HEVC: a VPS, an SPS, or an AUD with layer 0 and a temporal ID.
        if matches!(code, 0x40 | 0x42 | 0x46) && next == 0x01 {
            return Some("hevc");
        }
    }
    None
}

/// `mpeg1video` or `mpeg2video` for the bytes after a sequence header
/// start code: MPEG-2 when the next start code is a sequence extension.
fn mpeg12_codec(data: &[u8]) -> &'static str {
    let next = data
        .windows(5)
        .find(|w| w[0] == 0 && w[1] == 0 && w[2] == 1)
        .map(|w| (w[3], w[4] >> 4));
    match next {
        Some((0xb5, 1)) | None => "mpeg2video",
        Some(_) => "mpeg1video",
    }
}

/// Counts the frames that follow each other from the first sync of
/// `data`, with the frame size function `size`.
fn frames(data: &[u8], size: fn(&[u8]) -> Option<usize>) -> usize {
    let mut best = 0;
    for start in 0..data.len().min(4096) {
        let mut pos = start;
        let mut count = 0;
        while let Some(len) = data.get(pos..).and_then(size) {
            count += 1;
            pos += len;
            if count >= 3 {
                return count;
            }
        }
        best = best.max(count);
    }
    best
}

/// The size of the ADTS frame at the start of `data`.
pub(crate) fn adts_frame(data: &[u8]) -> Option<usize> {
    let h = data.get(..7)?;
    if h[0] != 0xff || h[1] & 0xf6 != 0xf0 || (h[2] >> 2) & 0xf > 12 {
        return None;
    }
    let len = (usize::from(h[3] & 3) << 11) | (usize::from(h[4]) << 3) | usize::from(h[5] >> 5);
    (len >= 7).then_some(len)
}

/// The size of the AC-3 or E-AC-3 frame at the start of `data`.
pub(crate) fn ac3_frame(data: &[u8]) -> Option<usize> {
    let h = data.get(..6)?;
    if h[0] != 0x0b || h[1] != 0x77 {
        return None;
    }
    let bsid = h[5] >> 3;
    if bsid > 10 {
        if bsid > 16 {
            return None;
        }
        let words = ((usize::from(h[2] & 7) << 8) | usize::from(h[3])) + 1;
        return Some(words * 2);
    }
    let fscod = h[4] >> 6;
    let frmsizecod = usize::from(h[4] & 0x3f);
    if fscod == 3 || frmsizecod > 37 {
        return None;
    }
    /// The kbit/s of each `frmsizecod / 2`.
    const RATES: [usize; 19] = [
        32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
    ];
    let rate = RATES[frmsizecod / 2];
    let words = match fscod {
        0 => rate * 2,
        1 => rate * 320 / 147 + (frmsizecod & 1),
        _ => rate * 3,
    };
    Some(words * 2)
}

/// The size of the LOAS (AudioSyncStream) frame at the start of `data`.
fn latm_frame(data: &[u8]) -> Option<usize> {
    let h = data.get(..3)?;
    if h[0] != 0x56 || h[1] & 0xe0 != 0xe0 {
        return None;
    }
    Some(3 + ((usize::from(h[1] & 0x1f) << 8) | usize::from(h[2])))
}

/// The size of the MPEG audio frame at the start of `data`.
pub(crate) fn mpa_frame(data: &[u8]) -> Option<usize> {
    let h = data.get(..4)?;
    let header = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
    if header & 0xffe0_0000 != 0xffe0_0000 {
        return None;
    }
    let version = (header >> 19) & 3;
    let layer = (header >> 17) & 3;
    let rate_index = ((header >> 12) & 0xf) as usize;
    let sr_index = ((header >> 10) & 3) as usize;
    let padding = ((header >> 9) & 1) as usize;
    if version == 1 || layer == 0 || rate_index == 0 || rate_index == 15 || sr_index == 3 {
        return None;
    }
    let lsf = version != 3;
    const RATES: [[[u16; 15]; 3]; 2] = [
        [
            [
                0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
            ],
            [
                0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
            ],
            [
                0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ],
        ],
        [
            [
                0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
            ],
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        ],
    ];
    const SAMPLE_RATES: [usize; 3] = [44100, 48000, 32000];
    let layer_index = (3 - layer) as usize;
    let kbps = usize::from(RATES[usize::from(lsf)][layer_index][rate_index]);
    let mut sample_rate = SAMPLE_RATES[sr_index];
    if lsf {
        sample_rate /= 2;
        if version == 0 {
            sample_rate /= 2;
        }
    }
    let size = match layer_index {
        0 => (kbps * 12000 / sample_rate + padding) * 4,
        1 => kbps * 144_000 / sample_rate + padding,
        _ if lsf => kbps * 72_000 / sample_rate + padding,
        _ => kbps * 144_000 / sample_rate + padding,
    };
    (size >= 4).then_some(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repeat(frame: &[u8], len: usize, count: usize) -> Vec<u8> {
        let mut data = Vec::new();
        for _ in 0..count {
            let mut f = frame.to_vec();
            f.resize(len, 0x55);
            data.extend(f);
        }
        data
    }

    #[test]
    fn guesses_audio_codecs() {
        // An ADTS header of a 32-byte frame.
        let adts = repeat(&[0xff, 0xf1, 0x4c, 0x80, 0x04, 0x1f, 0xfc], 32, 4);
        assert_eq!(guess(&adts, Scope::Any).unwrap().codec, "aac");
        assert_eq!(guess(&adts, Scope::Video), None);
        // AC-3 at 48 kHz, 96 kbit/s: 384 bytes.
        let ac3 = repeat(&[0x0b, 0x77, 0, 0, 0x0c, 0x40], 384, 3);
        assert_eq!(guess(&ac3, Scope::Any).unwrap().codec, "ac3");
        // MPEG-1 layer II, 128 kbit/s, 48 kHz: 384 bytes.
        let mp2 = repeat(&[0xff, 0xfd, 0x84, 0x00], 384, 4);
        assert_eq!(guess(&mp2, Scope::Any).unwrap().codec, "mp3");
        assert_eq!(mpa_frame(&[0xff, 0xfb, 0x90, 0x64]), Some(417));
        let dts = [0, 0x7f, 0xfe, 0x80, 0x01, 0];
        assert_eq!(guess(&dts, Scope::Any).unwrap().codec, "dts");
        assert_eq!(guess(b"plain text", Scope::Any), None);
    }

    #[test]
    fn guesses_video_codecs() {
        let g = |d: &[u8]| guess(d, Scope::Video).map(|g| g.codec);
        assert_eq!(g(&[0, 0, 1, 0xb3, 0x16, 0]), Some("mpeg2video"));
        assert_eq!(
            g(&[0, 0, 1, 0xb3, 0x16, 0, 0, 0, 1, 0xb5, 0x14]),
            Some("mpeg2video")
        );
        assert_eq!(
            g(&[0, 0, 1, 0xb3, 0x16, 0, 0, 0, 1, 0xb8, 0x00]),
            Some("mpeg1video")
        );
        assert_eq!(g(&[0, 0, 0, 1, 0x09, 0xf0, 0, 0, 1, 0x67]), Some("h264"));
        assert_eq!(g(&[0, 0, 0, 1, 0x46, 0x01, 0x50]), Some("hevc"));
        assert_eq!(g(&[0, 0, 1, 0xb0, 0x01]), Some("mpeg4"));
        assert_eq!(g(&[1, 2, 3]), None);
    }
}
