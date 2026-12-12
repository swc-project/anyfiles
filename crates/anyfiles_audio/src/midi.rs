//! Standard MIDI Files. Track zero supplies the tempo map for simultaneous tracks.
use crate::AudioFormat::Midi;
use crate::info::{Context, Stream};
use crate::input::{Input, Result, invalid};

struct Track<'a, 'b> {
    input: &'a mut Input<'b>,
    pos: u64,
    end: u64,
}
impl Track<'_, '_> {
    fn byte(&mut self) -> Result<u8> {
        if self.pos >= self.end {
            return invalid(Midi, "truncated MIDI event");
        }
        let Some(&b) = self.input.peek(self.pos, 1)?.first() else {
            return invalid(Midi, "missing MIDI data");
        };
        self.pos += 1;
        Ok(b)
    }
    fn variable(&mut self) -> Result<u64> {
        let mut n = 0;
        for _ in 0..4 {
            let b = self.byte()?;
            n = n * 128 + u64::from(b & 127);
            if b < 128 {
                return Ok(n);
            }
        }
        invalid(Midi, "invalid MIDI variable-length quantity")
    }
    fn scan(&mut self, mut tempo: Option<&mut Tempo>) -> Result<u64> {
        let mut tick = 0;
        let mut running = None;
        loop {
            tick += self.variable()?;
            let first = self.byte()?;
            match first {
                0xff | 0xf0 | 0xf7 => {
                    running = None;
                    let kind = if first == 0xff {
                        Some(self.byte()?)
                    } else {
                        None
                    };
                    let size = self.variable()?;
                    if size > self.end - self.pos {
                        return invalid(Midi, "MIDI event exceeds track length");
                    }
                    match kind {
                        Some(0x2f) if size == 0 && self.pos == self.end => return Ok(tick),
                        Some(0x2f) => return invalid(Midi, "invalid end-of-track event"),
                        Some(0x51) => {
                            if size != 3 {
                                return invalid(Midi, "invalid tempo length");
                            }
                            let micros =
                                u32::from_be_bytes([0, self.byte()?, self.byte()?, self.byte()?]);
                            if micros == 0 {
                                return invalid(Midi, "zero MIDI tempo");
                            }
                            if let Some(t) = tempo.as_deref_mut() {
                                t.advance(tick);
                                t.micros = micros;
                            }
                        }
                        _ => self.pos += size,
                    }
                }
                0..=0xef => {
                    if first >= 128 {
                        running = Some(first);
                    }
                    let Some(status) = running else {
                        return invalid(Midi, "missing running status");
                    };
                    let count = if matches!(status >> 4, 12 | 13) { 1 } else { 2 };
                    for _ in usize::from(first < 128)..count {
                        if self.byte()? >= 128 {
                            return invalid(Midi, "expected MIDI data byte");
                        }
                    }
                }
                _ => return invalid(Midi, "invalid MIDI status"),
            }
        }
    }
}
struct Tempo {
    tick: u64,
    micros: u32,
    total: u128,
}
impl Tempo {
    fn advance(&mut self, tick: u64) {
        self.total += u128::from(tick - self.tick) * u128::from(self.micros);
        self.tick = tick;
    }
}

pub(crate) fn read(cx: &mut Context<'_, '_>, start: u64) -> Result<Stream> {
    let header = cx.input.peek(start, 14)?;
    let &[_, _, _, _, a, b, c, d, 0, format, hi, lo, x, y] = header else {
        return cx.invalid("invalid MIDI header");
    };
    let len = u64::from(u32::from_be_bytes([a, b, c, d]));
    let tracks = u16::from_be_bytes([hi, lo]);
    let division = u16::from_be_bytes([x, y]);
    if len < 6
        || len > cx.input.len() - start - 8
        || format > 2
        || tracks == 0
        || (format == 0 && tracks != 1)
        || division == 0
    {
        return cx.invalid("invalid MIDI file parameters");
    }
    let mut pos = start + 8 + len;
    let mut longest = 0;
    let mut tempo = Tempo {
        tick: 0,
        micros: 500000,
        total: 0,
    };
    let mut index = 0;
    while index < tracks {
        let &[p, q, r, s, a, b, c, d] = cx.input.peek(pos, 8)? else {
            return cx.invalid("missing MIDI track");
        };
        pos += 8;
        let size = u64::from(u32::from_be_bytes([a, b, c, d]));
        if size > cx.input.len() - pos {
            return cx.invalid("truncated MIDI chunk");
        }
        let end = pos + size;
        if &[p, q, r, s] == b"MTrk" {
            let mut track = Track {
                input: cx.input,
                pos,
                end,
            };
            longest = longest.max(track.scan((index == 0).then_some(&mut tempo))?);
            index += 1;
        }
        pos = end;
    }
    let seconds = if x & 128 == 0 {
        tempo.advance(longest);
        tempo.total as f64 / 1e6 / f64::from(division)
    } else {
        let rate = match x as i8 {
            -24 => 24.,
            -25 => 25.,
            -29 => 30000. / 1001.,
            -30 => 30.,
            _ => return cx.invalid("invalid SMPTE rate"),
        };
        if y == 0 {
            return cx.invalid("zero ticks per frame");
        }
        longest as f64 / rate / f64::from(y)
    };
    let mut stream = Stream::default();
    if format != 2 {
        stream.set_exact_duration(seconds)
    }
    Ok(stream)
}
#[cfg(test)]
mod tests {
    use crate::{ReadInfoOptions, read_info};
    #[test]
    fn simultaneous_tracks_with_tempo_change_and_running_status() {
        let mut data = b"MThd\0\0\0\x06\0\x01\0\x02\0\x60".to_vec();
        for track in [
            &b"\x60\xff\x51\x03\x0f\x42\x40\0\xff\x2f\0"[..],
            b"\0\x90\x40\x40\x81\x40\x40\0\0\xff\x2f\0",
        ] {
            data.extend(b"MTrk");
            data.extend((track.len() as u32).to_be_bytes());
            data.extend(track);
        }
        let info = read_info(&data, &ReadInfoOptions::default()).unwrap();
        assert_eq!(info.duration, Some(1.5));
        assert!(info.duration_exact);
        assert_eq!(info.sample_rate, None);
        for end in 0..data.len() {
            assert!(read_info(&data[..end], &ReadInfoOptions::default()).is_err());
        }
    }
}
