//! Sample entry and codec configuration parsing for MP4 sound tracks.

use crate::flac::StreamInfo;
use crate::info::Codec;
use crate::input::Reader;

use super::inner_boxes;

/// The fields of the sample entry of the sound track.
#[derive(Debug, Default)]
pub(super) struct SampleEntry {
    pub(super) codec: Option<Codec>,
    pub(super) sample_rate: Option<u32>,
    pub(super) channels: Option<u16>,
    pub(super) bits_per_sample: Option<u16>,
    pub(super) bitrate: Option<u32>,
    /// The object type of the decoder configuration is MPEG-1 or MPEG-2
    /// audio, which can be any layer.
    pub(super) mpeg_audio: bool,
}

/// Parses the one-based sample description selected from an `stsd` box.
pub(super) fn sample_entry(stsd: &[u8], description: u32) -> Option<SampleEntry> {
    let mut entry = SampleEntry::default();
    let index = usize::try_from(description.checked_sub(1)?).ok()?;
    let (kind, body) = inner_boxes(stsd.get(8..)?).nth(index)?;
    let mut reader = Reader::new(body);
    let fields = reader.skip(8).and_then(|()| {
        let version = reader.u16_be()?;
        reader.skip(6)?;
        let channels = reader.u16_be()?;
        let sample_size = reader.u16_be()?;
        reader.skip(4)?;
        let rate = reader.u32_be()? >> 16;
        Some((version, channels, sample_size, rate))
    });
    let (version, channels, mut sample_size, rate) = fields?;
    let mut lpcm_flags = None;
    entry.channels = Some(channels);
    entry.sample_rate = Some(rate).filter(|&r| r > 0);
    let mut children_offset = 28;
    // The ISO AudioSampleEntryV1 (ISO/IEC 14496-12) has its boxes after the
    // common fields, for example an srat box with a rate above 65535 Hz.
    // The QuickTime sound description version 1 has 16 more bytes first.
    let iso_v1 = matches!(&kind, b"ipcm" | b"fpcm") || body.get(32..36) == Some(b"srat".as_slice());
    match version {
        1 if iso_v1 => {}
        1 => children_offset += 16,
        2 => {
            // QuickTime sound description version 2: a 64-bit floating-point
            // sample rate and a 32-bit channel count.
            let mut reader = Reader::new(body.get(32..).unwrap_or(&[]));
            if let (Some(rate), Some(channels)) = (reader.u64_be(), reader.u32_be()) {
                let rate = f64::from_bits(rate);
                if rate.is_finite() && rate >= 1.0 && rate < f64::from(u32::MAX) {
                    entry.sample_rate = Some(rate.round() as u32);
                }
                entry.channels = u16::try_from(channels).ok();
            }
            // The bits of each channel of uncompressed audio, then the
            // format flags of lpcm.
            if let Some(bits) = reader.skip(4).and_then(|()| reader.u32_be()) {
                sample_size = u16::try_from(bits).unwrap_or(0);
            }
            lpcm_flags = reader.u32_be();
            children_offset += 36;
        }
        _ => {}
    }
    entry.codec = match &kind {
        b"mp4a" => Some(Codec::Aac),
        b"alac" => Some(Codec::Alac),
        b"fLaC" => Some(Codec::Flac),
        b"Opus" => Some(Codec::Opus),
        b".mp3" => Some(Codec::Mp3),
        // `raw ` is unsigned 8-bit PCM in QuickTime.
        b"lpcm" | b"sowt" | b"twos" | b"raw " | b"in24" | b"in32" | b"ipcm" => Some(Codec::Pcm),
        b"fl32" | b"fl64" | b"fpcm" => Some(Codec::PcmFloat),
        b"alaw" => Some(Codec::Alaw),
        b"ulaw" => Some(Codec::Ulaw),
        _ => None,
    };
    // The flag kLinearPCMFormatFlagIsFloat (bit 0) of the lpcm format
    // flags marks floating-point samples.
    if &kind == b"lpcm" && lpcm_flags.is_some_and(|f| f & 1 != 0) {
        entry.codec = Some(Codec::PcmFloat);
    }
    // The type of these QuickTime formats sets the sample size. The sample
    // size field of their sample entry can have the placeholder value 16.
    match &kind {
        b"raw " => sample_size = 8,
        b"in24" => sample_size = 24,
        b"in32" | b"fl32" => sample_size = 32,
        b"fl64" => sample_size = 64,
        _ => {}
    }
    if matches!(entry.codec, Some(Codec::Pcm | Codec::PcmFloat)) && sample_size > 0 {
        entry.bits_per_sample = Some(sample_size);
    }
    config_boxes(&mut entry, body.get(children_offset..).unwrap_or(&[]), true);
    Some(entry)
}

/// Reads the codec configuration boxes of a sample entry. QuickTime puts
/// them in a `wave` box, so look in one `wave` box when `wave` is true.
fn config_boxes(entry: &mut SampleEntry, boxes: &[u8], wave: bool) {
    for (child, data) in inner_boxes(boxes) {
        match &child {
            b"wave" if wave => config_boxes(entry, data, false),
            // The sampling rate box of AudioSampleEntryV1: version and
            // flags, then the rate.
            b"srat" => {
                let mut reader = Reader::new(data);
                if let Some(rate) = reader.skip(4).and_then(|()| reader.u32_be()) {
                    entry.sample_rate = Some(rate).filter(|&r| r > 0).or(entry.sample_rate);
                }
            }
            // The PCM configuration of ipcm and fpcm (ISO/IEC 23003-5):
            // version and flags, format flags, and the sample size.
            b"pcmC" => {
                if let Some(&bits) = data.get(5).filter(|&&b| b > 0) {
                    entry.bits_per_sample = Some(u16::from(bits));
                }
            }
            b"esds" => esds(entry, data.get(4..).unwrap_or(&[])),
            b"alac" => {
                // Version and flags, frame length, compatible version, bit
                // depth, three tuning values, channels, maximum run, maximum
                // frame size, average bitrate, sample rate.
                let mut reader = Reader::new(data);
                let fields = reader.skip(9).and_then(|()| {
                    let bits = reader.u8()?;
                    reader.skip(3)?;
                    let channels = reader.u8()?;
                    reader.skip(6)?;
                    Some((bits, channels, reader.u32_be()?, reader.u32_be()?))
                });
                if let Some((bits, channels, avg, rate)) = fields {
                    entry.bits_per_sample = Some(u16::from(bits));
                    entry.channels = Some(u16::from(channels));
                    entry.bitrate = Some(avg).filter(|&b| b > 0);
                    entry.sample_rate = Some(rate).filter(|&r| r > 0).or(entry.sample_rate);
                }
            }
            b"dfLa" => {
                // Version and flags, then FLAC metadata blocks. The first is
                // STREAMINFO.
                if let Some(info) = data.get(8..).and_then(StreamInfo::parse) {
                    entry.sample_rate = Some(info.sample_rate);
                    entry.channels = Some(info.channels);
                    entry.bits_per_sample = Some(info.bits_per_sample);
                }
            }
            b"dOps" => {
                if let Some(&channels) = data.get(1) {
                    entry.channels = Some(u16::from(channels));
                }
                entry.sample_rate = Some(48_000);
            }
            _ => {}
        }
    }
}

/// Reads an MPEG-4 descriptor: a tag, a length of up to 4 bytes of 7 bits,
/// and the body.
fn descriptor<'a>(reader: &mut Reader<'a>) -> Option<(u8, &'a [u8])> {
    let tag = reader.u8()?;
    let mut len = 0usize;
    for _ in 0..4 {
        let b = reader.u8()?;
        len = (len << 7) | usize::from(b & 0x7f);
        if b & 0x80 == 0 {
            break;
        }
    }
    Some((tag, reader.bytes(len)?))
}

/// Parses an `esds` box body after its version and flags.
fn esds(entry: &mut SampleEntry, data: &[u8]) {
    let mut reader = Reader::new(data);
    let Some((0x03, es)) = descriptor(&mut reader) else {
        return;
    };
    let mut reader = Reader::new(es);
    let Some(flags) = reader.skip(2).and_then(|()| reader.u8()) else {
        return;
    };
    let skipped = (|| {
        if flags & 0x80 != 0 {
            reader.skip(2)?;
        }
        if flags & 0x40 != 0 {
            let len = reader.u8()?;
            reader.skip(usize::from(len))?;
        }
        if flags & 0x20 != 0 {
            reader.skip(2)?;
        }
        Some(())
    })();
    if skipped.is_none() {
        return;
    }
    while let Some((tag, body)) = descriptor(&mut reader) {
        if tag != 0x04 {
            continue;
        }
        let mut config = Reader::new(body);
        let Some(object_type) = config.u8() else {
            return;
        };
        if matches!(object_type, 0x69 | 0x6b) {
            entry.codec = Some(Codec::Mp3);
            entry.mpeg_audio = true;
        }
        // Stream type, buffer size, maximum bitrate.
        if let Some(avg) = config.skip(8).and_then(|()| config.u32_be()) {
            entry.bitrate = Some(avg).filter(|&b| b > 0);
        }
        if let Some((0x05, asc)) = descriptor(&mut config) {
            audio_specific_config(entry, asc);
        }
        return;
    }
}

/// Reads bits from a byte slice, the most significant bit first.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    /// The number of bits after the position.
    fn remaining(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.pos)
    }

    fn read(&mut self, n: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..n {
            let byte = self.data.get(self.pos / 8)?;
            value = (value << 1) | u32::from((byte >> (7 - self.pos % 8)) & 1);
            self.pos += 1;
        }
        Some(value)
    }

    /// Reads a sampling frequency index and, for index 15, the frequency.
    fn sample_rate(&mut self) -> Option<u32> {
        match self.read(4)? {
            15 => self.read(24),
            index => [
                96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000,
                7350,
            ]
            .get(index as usize)
            .copied(),
        }
    }
}

/// Reads the sample rate and the channels of an AAC AudioSpecificConfig.
pub(super) fn audio_specific_config(entry: &mut SampleEntry, data: &[u8]) {
    let mut bits = Bits { data, pos: 0 };
    let parsed = (|| {
        let mut object_type = bits.read(5)?;
        if object_type == 31 {
            object_type = 32 + bits.read(6)?;
        }
        let mut rate = bits.sample_rate()?;
        let mut channels = bits.read(4)?;
        // Parametric Stereo makes two output channels from one channel.
        let mut ps = false;
        // Explicit hierarchical SBR or PS signaling (object types 5 and
        // 29): the extension sampling frequency is the output sample rate.
        if matches!(object_type, 5 | 29) {
            rate = bits.sample_rate()?;
            ps = object_type == 29;
        } else if (1..=4).contains(&object_type) && channels != 0 {
            // The GASpecificConfig: the frame length flag, the core coder
            // flag and delay, and the extension flag. Then an optional
            // backward-compatible extension. A configuration that ends
            // early has no extension.
            let extension = (|| {
                bits.read(1)?;
                if bits.read(1)? == 1 {
                    bits.read(14)?;
                }
                if bits.read(1)? == 1 {
                    // extensionFlag3
                    bits.read(1)?;
                }
                if bits.remaining() < 16 || bits.read(11)? != 0x2b7 || bits.read(5)? != 5 {
                    return None;
                }
                // SBR, with its output rate, then maybe the PS extension.
                if bits.read(1)? == 0 {
                    return None;
                }
                let rate = bits.sample_rate()?;
                let ps = bits.remaining() >= 12 && bits.read(11)? == 0x548 && bits.read(1)? == 1;
                Some((rate, ps))
            })();
            if let Some((extension_rate, extension_ps)) = extension {
                rate = extension_rate;
                ps = extension_ps;
            }
        }
        if ps && channels == 1 {
            channels = 2;
        }
        Some((rate, channels))
    })();
    if let Some((rate, channels)) = parsed {
        // The rate field of the sample entry has 16 bits, so a writer
        // stores a smaller rate there for 88.2 kHz and 96 kHz. With
        // implicit SBR signaling, the sample entry has the output rate and
        // the configuration has the lower core rate. Thus the higher rate
        // is correct in both cases.
        if rate > 0 && entry.sample_rate.is_none_or(|current| rate > current) {
            entry.sample_rate = Some(rate);
        }
        match channels {
            1..=6 => entry.channels = Some(channels as u16),
            7 => entry.channels = Some(8),
            _ => {}
        }
    }
}
