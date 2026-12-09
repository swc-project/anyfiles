//! The sample description (`stsd`) of a track: the codec, the container
//! values of the codec, and the codec configuration boxes, as
//! `ff_mov_read_stsd_entries` of FFmpeg reads them.

use super::boxes::{Atoms, FourCc, c_string, full};
use super::codec_tags::{self, lpcm_codec, mov_codec_id, object_type_codec};
use super::metadata::mac_string;
use crate::codec::CodecConfig;
use crate::codec::video::color;
use crate::info::{
    ColorRange, ContentLightLevel, FieldOrder, MasteringDisplay, Rational, Spherical, Stereo3d,
    StreamKind,
};
use crate::input::Reader;
use crate::tags::decode_text;

/// The `tmcd` sample description.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TimecodeEntry {
    /// The flags: 0x1 drop frame, 0x2 24-hour maximum, 0x4 negative
    /// times.
    pub(super) flags: u32,
    /// The time scale.
    pub(super) timescale: u32,
    /// The frame duration in time-scale units.
    pub(super) frame_duration: u32,
    /// The number of frames per second (rounded).
    pub(super) frames: u8,
}

/// The color boxes (`colr`, `vpcC`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Color {
    pub(super) primaries: Option<&'static str>,
    pub(super) transfer: Option<&'static str>,
    pub(super) matrix: Option<&'static str>,
    pub(super) range: Option<ColorRange>,
}

/// What the first sample description of a track gives.
#[derive(Clone, Debug, Default)]
pub(super) struct SampleEntry {
    /// The sample-entry type: `codecTag`.
    pub(super) format: FourCc,
    /// The original type from `frma` for an encrypted entry, else
    /// `format`.
    pub(super) original: FourCc,
    /// The entry is `encv` or `enca`.
    pub(super) encrypted: bool,
    /// The FFmpeg codec.
    pub(super) codec: Option<&'static str>,
    /// The vendor of a video or audio entry.
    pub(super) vendor: Option<FourCc>,
    /// The compressor name of a video entry.
    pub(super) encoder: Option<String>,
    /// The coded width of a video entry.
    pub(super) width: u32,
    /// The coded height of a video entry.
    pub(super) height: u32,
    /// The channels of an audio entry.
    pub(super) channels: u32,
    /// The sample rate of an audio entry.
    pub(super) sample_rate: u32,
    /// `bits_per_coded_sample`.
    pub(super) bits_per_coded_sample: u32,
    /// The bytes of one PCM frame of all channels (`sc->sample_size`).
    pub(super) sample_size: u32,
    /// The codec extradata (`avcC`, `hvcC`, `glbl`, the `esds`
    /// DecoderSpecificInfo, and so on).
    pub(super) extradata: Option<Vec<u8>>,
    /// The bodies of the codec configuration boxes.
    pub(super) dac3: Option<Vec<u8>>,
    pub(super) dec3: Option<Vec<u8>>,
    pub(super) ddts: Option<Vec<u8>>,
    pub(super) dfla: Option<Vec<u8>>,
    pub(super) dops: Option<Vec<u8>>,
    pub(super) alac: Option<Vec<u8>>,
    pub(super) vpcc: Option<Vec<u8>>,
    /// The `objectTypeIndication` of `esds`.
    pub(super) object_type: Option<u8>,
    /// The average bit rate of `esds`.
    pub(super) esds_bitrate: Option<u32>,
    /// The average bit rate of `btrt`.
    pub(super) btrt_bitrate: Option<u32>,
    /// The Dolby Vision configuration record.
    pub(super) dolby_vision: Option<Vec<u8>>,
    /// The color of `colr` or `vpcC`.
    pub(super) color: Option<Color>,
    /// The sample aspect ratio of `pasp`.
    pub(super) sample_aspect_ratio: Option<Rational>,
    /// The field order of `fiel`.
    pub(super) field_order: Option<FieldOrder>,
    /// `mdcv` or `SmDm`.
    pub(super) mastering_display: Option<MasteringDisplay>,
    /// `clli` or `CoLL`.
    pub(super) content_light_level: Option<ContentLightLevel>,
    /// `st3d` or `vexu`.
    pub(super) stereo3d: Option<Stereo3d>,
    /// `sv3d`.
    pub(super) spherical: Option<Spherical>,
    /// The channel layout of `chan`: the channel count and the name.
    pub(super) channel_layout: Option<(u32, Option<String>)>,
    /// The `tmcd` description.
    pub(super) timecode: Option<TimecodeEntry>,
    /// The reel name of a `tmcd` description.
    pub(super) reel_name: Option<String>,
    /// The audio is not part of the scene (`SAND`).
    pub(super) non_diegetic: bool,
}

/// What [`read_stsd`] needs to know about the file and the track.
#[derive(Clone, Copy, Debug)]
pub(super) struct EntryContext {
    /// The major brand is not `qt  `.
    pub(super) isom: bool,
    /// The compatible brands have `qt  `.
    pub(super) qt_compatible: bool,
    /// The `mdhd` time scale.
    pub(super) timescale: u32,
    /// The FFmpeg atom depth of the `stsd` box (`atom_depth` of
    /// `MOVContext`): 1 for a top-level box, 6 for `moov/trak/mdia/minf/stbl/stsd`.
    pub(super) depth: u32,
}

/// The deepest FFmpeg atom depth whose child boxes `mov_read_default`
/// reads. FFmpeg fails the file for a deeper box ("Atoms too deeply
/// nested").
const MAX_ATOM_DEPTH: u32 = 10;

/// Reads the `stsd` box of a track. `kind` is the kind from the handler
/// and `codec` the codec from the handler (`m1a `); both change as FFmpeg
/// changes them. Returns `None` when the box has no valid entry.
pub(super) fn read_stsd(
    body: &[u8],
    kind: &mut StreamKind,
    codec: Option<&'static str>,
    cx: EntryContext,
) -> Option<SampleEntry> {
    let (stsd_version, _, rest) = full(body)?;
    let mut r = Reader::new(rest);
    let entries = r.u32_be()?;
    if entries == 0 || entries as usize > body.len() / 8 || entries > 1024 {
        return None;
    }
    let mut er = Reader::new(r.rest());
    let size = er.u32_be()? as usize;
    let format = er.array::<4>()?;
    if size <= 7 {
        return None;
    }
    let entry = r.rest().get(..size.min(r.rest().len()))?;
    let mut e = SampleEntry {
        format,
        original: format,
        encrypted: matches!(&format, b"encv" | b"enca"),
        ..SampleEntry::default()
    };
    e.codec = mov_codec_id(kind, codec.is_some(), format).or(codec);
    let children = match kind {
        StreamKind::Video => read_video(&mut e, entry),
        StreamKind::Audio => read_audio(&mut e, entry, stsd_version, cx),
        StreamKind::Subtitle => {
            e.extradata = entry.get(16..).map(<[u8]>::to_vec);
            &[]
        }
        _ => {
            read_data(&mut e, entry);
            &[]
        }
    };
    read_children(&mut e, kind, children, cx.depth);
    finalize(&mut e, *kind, cx);
    Some(e)
}

/// Reads a video sample entry (`mov_parse_stsd_video`). Returns the child
/// boxes.
fn read_video<'a>(e: &mut SampleEntry, entry: &'a [u8]) -> &'a [u8] {
    let mut r = Reader::new(entry.get(20..).unwrap_or(&[]));
    e.vendor = r.array::<4>();
    let mut r = Reader::new(entry.get(32..).unwrap_or(&[]));
    e.width = u32::from(r.u16_be().unwrap_or(0));
    e.height = u32::from(r.u16_be().unwrap_or(0));
    if let Some(&len) = entry.get(50) {
        let len = usize::from(len.min(31));
        let name = mac_string(c_string(entry.get(51..51 + len).unwrap_or(&[])));
        if name.starts_with("Sorenson H263") && &e.format == b"H263" {
            e.codec = Some("flv1");
        }
        if !name.is_empty() {
            e.encoder = Some(name);
        }
    }
    e.bits_per_coded_sample = u32::from(
        Reader::new(entry.get(82..).unwrap_or(&[]))
            .u16_be()
            .unwrap_or(0),
    );
    entry.get(86..).unwrap_or(&[])
}

/// Reads an audio sample entry (`mov_parse_stsd_audio`). Returns the
/// child boxes.
fn read_audio<'a>(
    e: &mut SampleEntry,
    entry: &'a [u8],
    stsd_version: u8,
    cx: EntryContext,
) -> &'a [u8] {
    let mut r = Reader::new(entry.get(16..).unwrap_or(&[]));
    let version = r.u16_be().unwrap_or(0);
    r.skip(2);
    e.vendor = r.array::<4>();
    e.channels = u32::from(r.u16_be().unwrap_or(0));
    e.bits_per_coded_sample = u32::from(r.u16_be().unwrap_or(0));
    let audio_cid = r.i16_be().unwrap_or(0);
    r.skip(2);
    e.sample_rate = r.u32_be().unwrap_or(0) >> 16;
    let mut children = entry.get(36..).unwrap_or(&[]);
    let mut samples_per_frame = 0;
    if !cx.isom || cx.qt_compatible || (stsd_version == 0 && version > 0) {
        if version == 1 {
            samples_per_frame = r.u32_be().unwrap_or(0);
            children = entry.get(52..).unwrap_or(&[]);
        } else if version == 2 {
            r.skip(4);
            let rate = r.u64_be().map(f64::from_bits).unwrap_or(0.0);
            e.sample_rate = if rate.is_finite() && rate > 0.0 && rate < f64::from(u32::MAX) {
                rate as u32
            } else {
                0
            };
            e.channels = r.u32_be().unwrap_or(0);
            r.skip(4);
            e.bits_per_coded_sample = r.u32_be().unwrap_or(0);
            let flags = r.u32_be().unwrap_or(0);
            r.skip(4);
            samples_per_frame = r.u32_be().unwrap_or(0);
            if &e.format == b"lpcm" {
                e.codec = lpcm_codec(e.bits_per_coded_sample, flags);
            }
            children = entry.get(72..).unwrap_or(&[]);
        }
    }
    let _ = (audio_cid, samples_per_frame);
    if e.format == [0; 4] {
        let mut kind = StreamKind::Audio;
        if e.bits_per_coded_sample == 8 {
            e.codec = mov_codec_id(&mut kind, false, *b"raw ");
        } else if e.bits_per_coded_sample == 16 {
            e.codec = mov_codec_id(&mut kind, false, *b"twos");
        }
    }
    e.codec = match (e.codec, e.bits_per_coded_sample) {
        (Some("pcm_s8" | "pcm_u8"), 16) => Some("pcm_s16be"),
        (Some("pcm_s16le" | "pcm_s16be"), 8) => Some("pcm_s8"),
        (Some("pcm_s16be"), 24) => Some("pcm_s24be"),
        (Some("pcm_s16le"), 24) => Some("pcm_s24le"),
        (Some("pcm_s16be"), 32) => Some("pcm_s32be"),
        (Some("pcm_s16le"), 32) => Some("pcm_s32le"),
        (codec, _) => codec,
    };
    pcm_sizes(e);
    children
}

/// Sets `bits_per_coded_sample` and the PCM frame size from the codec, as
/// `av_get_bits_per_sample`.
fn pcm_sizes(e: &mut SampleEntry) {
    let bits = e.codec.map_or(0, pcm_bits);
    if bits > 0 {
        e.bits_per_coded_sample = bits;
        e.sample_size = (bits >> 3).saturating_mul(e.channels);
    }
}

/// `av_get_bits_per_sample` for the PCM codecs.
pub(super) fn pcm_bits(codec: &str) -> u32 {
    match codec {
        "pcm_alaw" | "pcm_mulaw" | "pcm_s8" | "pcm_u8" => 8,
        "pcm_s16be" | "pcm_s16le" | "pcm_u16be" | "pcm_u16le" => 16,
        "pcm_s24be" | "pcm_s24le" | "pcm_u24be" | "pcm_u24le" => 24,
        "pcm_s32be" | "pcm_s32le" | "pcm_u32be" | "pcm_u32le" | "pcm_f32be" | "pcm_f32le" => 32,
        "pcm_s64be" | "pcm_s64le" | "pcm_f64be" | "pcm_f64le" => 64,
        _ => 0,
    }
}

/// Reads a data sample entry (`mov_parse_stsd_data`): only `tmcd`.
fn read_data(e: &mut SampleEntry, entry: &[u8]) {
    if &e.format != b"tmcd" {
        return;
    }
    let Some(extra) = entry.get(16..) else {
        return;
    };
    if extra.len() <= 16 {
        return;
    }
    let mut r = Reader::new(extra.get(4..).unwrap_or(&[]));
    let (Some(flags), Some(timescale), Some(frame_duration), Some(frames)) =
        (r.u32_be(), r.u32_be(), r.u32_be(), r.u8())
    else {
        return;
    };
    e.timecode = Some(TimecodeEntry {
        flags,
        timescale,
        frame_duration,
        frames,
    });
    if extra.len() > 30 {
        let mut r = Reader::new(extra.get(18..).unwrap_or(&[]));
        let (Some(len), Some(kind), Some(str_size)) = (r.u32_be(), r.array::<4>(), r.u16_be())
        else {
            return;
        };
        let str_size = usize::from(str_size);
        if &kind == b"name"
            && extra.len() as u64 >= u64::from(len) + 18
            && str_size > 0
            && extra.len() >= str_size + 30
            && extra.get(30).is_some_and(|&b| b != 0)
            && let Some(name) = extra.get(30..30 + str_size)
        {
            e.reel_name = Some(decode_text(c_string(name)));
        }
    }
}

/// Reads the child boxes of a sample entry and of its `wave` and `sinf`
/// boxes. `depth` is the FFmpeg atom depth of the box whose body `data` is
/// (the `stsd` box for the sample entry). As the track walk, the read stops
/// at the FFmpeg depth limit, so deep nesting cannot overflow the stack.
fn read_children(e: &mut SampleEntry, kind: &mut StreamKind, data: &[u8], depth: u32) {
    if depth > MAX_ATOM_DEPTH {
        return;
    }
    for atom in Atoms::new(data) {
        let body = atom.body;
        match &atom.kind {
            b"avcC" | b"hvcC" | b"av1C" | b"glbl" | b"evcC" | b"vvcC" | b"SMI " | b"jp2h"
            | b"strf" | b"dvc1" => {
                let body = if &atom.kind == b"vvcC" {
                    body.get(4..).unwrap_or(&[])
                } else {
                    body
                };
                if e.extradata.as_ref().is_none_or(|x| x.len() <= 1) {
                    e.extradata = Some(body.to_vec());
                    if &atom.kind == b"hvcC" && &e.format == b"dvh1" {
                        e.codec = Some("hevc");
                    }
                }
            }
            b"esds" => read_esds(e, body),
            b"dac3" => e.dac3 = Some(body.to_vec()),
            b"dec3" => e.dec3 = Some(body.to_vec()),
            b"ddts" => e.ddts = Some(body.to_vec()),
            b"dfLa" => e.dfla = full(body).map(|(_, _, rest)| rest.to_vec()),
            b"dOps" => e.dops = Some(body.to_vec()),
            b"alac" => e.alac = Some(body.to_vec()),
            b"vpcC" => {
                if let Some((1, _, rest)) = full(body) {
                    let mut r = Reader::new(rest);
                    r.skip(2);
                    let (Some(range), Some(p), Some(t), Some(m)) = (r.u8(), r.u8(), r.u8(), r.u8())
                    else {
                        continue;
                    };
                    e.color = Some(Color {
                        primaries: color::primaries(p),
                        transfer: color::transfer(t),
                        matrix: color::matrix(m),
                        range: Some(if range & 1 != 0 {
                            ColorRange::Pc
                        } else {
                            ColorRange::Tv
                        }),
                    });
                    e.vpcc = Some(rest.to_vec());
                }
            }
            b"wave" | b"sinf" | b"schi" => read_children(e, kind, body, depth + 1),
            b"frma" => {
                if let Some(original) = Reader::new(body).array::<4>()
                    && e.encrypted
                {
                    let codec = mov_codec_id(kind, false, original);
                    if e.codec.is_none() || e.codec == codec {
                        e.codec = codec;
                        e.original = original;
                    }
                }
            }
            b"enda" => {
                let value = Reader::new(body).u16_be().unwrap_or(0);
                if value & 0xFF == 1 {
                    e.codec = e.codec.map(codec_tags::little_endian);
                }
            }
            b"pcmC" => read_pcmc(e, body),
            b"chan" => read_chan(e, body),
            b"colr" => read_colr(e, body),
            b"pasp" => {
                let mut r = Reader::new(body);
                if let (Some(num), Some(den)) = (r.i32_be(), r.i32_be())
                    && den != 0
                {
                    e.sample_aspect_ratio = Rational::new(i64::from(num), i64::from(den));
                }
            }
            b"fiel" => {
                let value = Reader::new(body).u16_be().unwrap_or(0);
                e.field_order = match (value >> 8, value & 0xFF) {
                    (1, _) => Some(FieldOrder::Progressive),
                    (2, 0x01) => Some(FieldOrder::Tt),
                    (2, 0x06) => Some(FieldOrder::Bb),
                    (2, 0x09) => Some(FieldOrder::Tb),
                    (2, 0x0E) => Some(FieldOrder::Bt),
                    _ => None,
                };
            }
            b"btrt" => {
                let mut r = Reader::new(body);
                r.skip(8);
                e.btrt_bitrate = r.u32_be().filter(|&rate| rate > 0);
            }
            b"mdcv" => read_mdcv(e, body),
            b"SmDm" => read_smdm(e, body),
            b"clli" => read_clli(e, body),
            b"CoLL" => {
                if let Some((0, _, rest)) = full(body) {
                    read_clli(e, rest);
                }
            }
            b"st3d" => read_st3d(e, body),
            b"sv3d" => read_sv3d(e, body),
            b"vexu" => read_vexu(e, body),
            b"hfov" => {
                let value = Reader::new(body).u32_be();
                let stereo = e.stereo3d.get_or_insert_with(new_stereo);
                stereo.horizontal_field_of_view =
                    value.and_then(|v| Rational::new(i64::from(v), 1000));
            }
            b"dvcC" | b"dvvC" | b"dvwC" => {
                if e.dolby_vision.is_none() {
                    e.dolby_vision = Some(body[..body.len().min(24)].to_vec());
                }
            }
            b"SAND" if body.first() == Some(&0) => e.non_diegetic = true,
            _ => {}
        }
    }
}

/// Reads an `esds` box (`ff_mov_read_esds`).
fn read_esds(e: &mut SampleEntry, body: &[u8]) {
    let mut r = Reader::new(body);
    r.skip(4);
    let descriptor = |r: &mut Reader<'_>| -> Option<(u8, usize)> {
        let tag = r.u8()?;
        let mut len = 0usize;
        for _ in 0..4 {
            let c = r.u8()?;
            len = (len << 7) | usize::from(c & 0x7F);
            if c & 0x80 == 0 {
                break;
            }
        }
        Some((tag, len))
    };
    let Some((tag, _)) = descriptor(&mut r) else {
        return;
    };
    if tag == 3 {
        r.skip(2);
        let flags = r.u8().unwrap_or(0);
        if flags & 0x80 != 0 {
            r.skip(2);
        }
        if flags & 0x40 != 0 {
            let len = r.u8().unwrap_or(0);
            r.skip(usize::from(len));
        }
        if flags & 0x20 != 0 {
            r.skip(2);
        }
    } else {
        r.skip(2);
    }
    let Some((4, _)) = descriptor(&mut r) else {
        return;
    };
    let (Some(oti), Some(_), Some(_), Some(_), Some(avg)) =
        (r.u8(), r.u8(), r.u24_be(), r.u32_be(), r.u32_be())
    else {
        return;
    };
    e.object_type = Some(oti);
    e.esds_bitrate = Some(avg);
    if let Some(codec) = object_type_codec(oti) {
        e.codec = Some(codec);
    }
    let Some((5, len)) = descriptor(&mut r) else {
        return;
    };
    if oti == 0x69 || oti == 0x6B || len == 0 {
        return;
    }
    let Some(dsi) = r.bytes(len.min(r.remaining())) else {
        return;
    };
    if e.extradata.as_ref().is_none_or(|x| x.len() <= 1) {
        e.extradata = Some(dsi.to_vec());
    }
    if e.codec == Some("aac") {
        // mp4_audio_types: MP3onMP4 and ALS have their own codecs. FFmpeg
        // maps the object type that `avpriv_mpeg4audio_get_config2` gives,
        // so explicit PS (AOT 29) over AAC stays AAC. A config that the
        // parser cannot read keeps its first object type.
        let aot = crate::codec::audio::mp4_audio_object_type(dsi).unwrap_or_else(|| {
            let mut bits = crate::input::BitReader::new(dsi);
            let aot = bits.u32(5).unwrap_or(0);
            if aot == 31 {
                32 + bits.u32(6).unwrap_or(0)
            } else {
                aot
            }
        });
        e.codec = match aot {
            29 | 32..=34 => Some("mp3on4"),
            36 => Some("mp4als"),
            _ => Some("aac"),
        };
    }
}

/// Reads a `pcmC` box of an `ipcm` or `fpcm` entry.
fn read_pcmc(e: &mut SampleEntry, body: &[u8]) {
    let Some((0, 0, rest)) = full(body) else {
        return;
    };
    let mut r = Reader::new(rest);
    let (Some(flags), Some(size)) = (r.u8(), r.u8()) else {
        return;
    };
    let codec = match (&e.original, size) {
        (b"fpcm", 32) => "pcm_f32be",
        (b"fpcm", 64) => "pcm_f64be",
        (b"ipcm", 16) => "pcm_s16be",
        (b"ipcm", 24) => "pcm_s24be",
        (b"ipcm", 32) => "pcm_s32be",
        _ => return,
    };
    e.codec = Some(if flags & 1 != 0 {
        codec_tags::little_endian(codec)
    } else {
        codec
    });
    e.bits_per_coded_sample = pcm_bits(codec);
}

/// The channel layouts of the `chan` layout tags (`mov_ch_layout_map`):
/// the tag and the FFmpeg channel of each channel (255 is an ambisonic
/// channel, 254 a channel with no FFmpeg counterpart).
const CHANNEL_LAYOUTS: &[(u32, &[u8])] = &[
    (0x00640001, &[2]),
    (0x00650002, &[0, 1]),
    (0x00660002, &[0, 1]),
    (0x006A0002, &[0, 1]),
    (0x00680002, &[0, 1]),
    (0x00690002, &[0, 1]),
    (0x00670002, &[29, 30]),
    (0x00950002, &[2, 3]),
    (0x00710003, &[0, 1, 2]),
    (0x00720003, &[2, 0, 1]),
    (0x00960003, &[0, 2, 1]),
    (0x00830003, &[0, 1, 8]),
    (0x00850003, &[0, 1, 3]),
    (0x006B0004, &[255, 255, 255, 255]),
    (0x006C0004, &[0, 1, 4, 5]),
    (0x00730004, &[0, 1, 2, 8]),
    (0x00740004, &[2, 0, 1, 8]),
    (0x00970004, &[0, 2, 1, 8]),
    (0x00840004, &[0, 1, 9, 10]),
    (0x00860004, &[0, 1, 3, 8]),
    (0x00990004, &[0, 1, 8, 3]),
    (0x00880004, &[0, 1, 2, 3]),
    (0x00980004, &[0, 2, 1, 3]),
    (0x00A80004, &[2, 0, 1, 3]),
    (0x006D0005, &[0, 1, 4, 5, 2]),
    (0x00750005, &[0, 1, 2, 9, 10]),
    (0x00760005, &[0, 1, 9, 10, 2]),
    (0x00770005, &[0, 2, 1, 9, 10]),
    (0x00780005, &[2, 0, 1, 9, 10]),
    (0x00870005, &[0, 1, 3, 9, 10]),
    (0x008A0005, &[0, 1, 9, 10, 3]),
    (0x00890005, &[0, 1, 2, 3, 8]),
    (0x009A0005, &[0, 2, 1, 8, 3]),
    (0x00A90005, &[2, 0, 1, 8, 3]),
    (0x006E0006, &[0, 1, 4, 5, 2, 8]),
    (0x00AC0006, &[2, 8, 0, 1, 4, 5]),
    (0x00790006, &[0, 1, 2, 3, 9, 10]),
    (0x007A0006, &[0, 1, 9, 10, 2, 3]),
    (0x007B0006, &[0, 2, 1, 9, 10, 3]),
    (0x007C0006, &[2, 0, 1, 9, 10, 3]),
    (0x008B0006, &[0, 1, 9, 10, 2, 8]),
    (0x008D0006, &[2, 0, 1, 9, 10, 8]),
    (0x009B0006, &[0, 2, 1, 9, 10, 8]),
    (0x00AA0006, &[6, 7, 0, 1, 9, 10]),
    (0x00AB0006, &[2, 0, 1, 4, 5, 11]),
    (0x007D0007, &[0, 1, 2, 3, 9, 10, 8]),
    (0x008E0007, &[2, 0, 1, 9, 10, 8, 3]),
    (0x009D0007, &[0, 2, 1, 9, 10, 3, 8]),
    (0x00B60007, &[2, 0, 1, 9, 10, 3, 8]),
    (0x008C0007, &[0, 1, 9, 10, 2, 4, 5]),
    (0x008F0007, &[2, 0, 1, 9, 10, 4, 5]),
    (0x009C0007, &[0, 2, 1, 9, 10, 4, 5]),
    (0x00940007, &[0, 1, 9, 10, 2, 6, 7]),
    (0x00B00007, &[6, 2, 7, 0, 1, 9, 10]),
    (0x009E0007, &[0, 2, 1, 9, 10, 3, 11]),
    (0x009F0007, &[0, 2, 1, 9, 10, 3, 13]),
    (0x00AD0007, &[6, 7, 0, 1, 9, 10, 3]),
    (0x00AE0007, &[2, 0, 1, 4, 5, 11, 3]),
    (0x00AF0007, &[2, 8, 0, 1, 4, 5, 3]),
    (0x006F0008, &[0, 1, 4, 5, 2, 8, 9, 10]),
    (0x00900008, &[2, 0, 1, 9, 10, 4, 5, 8]),
    (0x00700008, &[0, 1, 4, 5, 12, 14, 15, 17]),
    (0x007E0008, &[0, 1, 2, 3, 9, 10, 6, 7]),
    (0x007F0008, &[2, 6, 7, 0, 1, 9, 10, 3]),
    (0x00810008, &[0, 1, 9, 10, 2, 3, 6, 7]),
    (0x00A10008, &[0, 2, 1, 9, 10, 3, 6, 7]),
    (0x00B10008, &[6, 2, 7, 0, 1, 9, 10, 3]),
    (0x00800008, &[0, 1, 2, 3, 9, 10, 4, 5]),
    (0x00A00008, &[0, 2, 1, 9, 10, 3, 4, 5]),
    (0x00820008, &[0, 1, 2, 3, 9, 10, 29, 30]),
    (0x00A20008, &[0, 2, 1, 9, 10, 3, 33, 34]),
    (0x00A30008, &[0, 2, 1, 9, 10, 3, 31, 32]),
    (0x00A40008, &[0, 2, 1, 9, 10, 3, 12, 14]),
    (0x00A50008, &[0, 2, 1, 9, 10, 3, 8, 11]),
    (0x00A60008, &[0, 2, 1, 9, 10, 3, 8, 13]),
    (0x00A70008, &[0, 2, 1, 9, 10, 3, 11, 13]),
    (0x00B20008, &[6, 7, 0, 1, 9, 10, 4, 5]),
    (0x00B30008, &[6, 2, 7, 0, 1, 9, 8, 10]),
    (0x00B40009, &[6, 7, 0, 1, 9, 10, 4, 5, 3]),
    (0x00B50009, &[6, 2, 7, 0, 1, 9, 8, 10, 3]),
    (
        0x00910010,
        &[0, 1, 2, 13, 33, 34, 9, 10, 12, 14, 31, 32, 254, 8, 3, 35],
    ),
    (
        0x00920015,
        &[
            0, 1, 2, 13, 33, 34, 9, 10, 12, 14, 31, 32, 254, 8, 3, 35, 6, 7, 254, 254, 254,
        ],
    ),
];

/// Reads a `chan` box (`ff_mov_read_chan`).
fn read_chan(e: &mut SampleEntry, body: &[u8]) {
    if body.len() < 16 {
        return;
    }
    let mut r = Reader::new(body.get(4..).unwrap_or(&[]));
    let (Some(tag), Some(bitmap), Some(count)) = (r.u32_be(), r.u32_be(), r.u32_be()) else {
        return;
    };
    if (r.remaining() as u64) < u64::from(count) * 20 {
        return;
    }
    let current = e.channel_layout.as_ref().map_or(e.channels, |(c, _)| *c);
    let channels: Vec<u8> = if tag == 0 {
        let count = if current > 0 {
            count.min(current)
        } else {
            count
        };
        let mut ids = Vec::new();
        for _ in 0..count {
            let label = r.u32_be().unwrap_or(0);
            r.skip(16);
            ids.push(match label {
                1..=18 => (label - 1) as u8,
                35 => 31,
                36 => 32,
                37 => 35,
                38 => 29,
                39 => 30,
                _ => 254,
            });
        }
        let total = if current > 0 { current } else { count };
        ids.resize(total as usize, 254);
        ids
    } else if tag == 1 << 16 {
        if (current == 0 || bitmap.count_ones() == current) && bitmap < 0x40000 {
            e.channel_layout = Some((
                bitmap.count_ones(),
                crate::codec::audio::channel_layout_name(u64::from(bitmap)),
            ));
        }
        return;
    } else if tag & 0xFFFF != 0 {
        let count = tag & 0xFFFF;
        if current != 0 && current != count {
            return;
        }
        match CHANNEL_LAYOUTS.iter().find(|(t, _)| *t == tag) {
            Some((_, ids)) => ids.to_vec(),
            None => return,
        }
    } else {
        return;
    };
    // The canonical layout: a native mask when the channels are in native
    // order, else no name.
    let mut mask = 0u64;
    let mut last: i32 = -1;
    let mut native = true;
    for &id in &channels {
        if id >= 64 || i32::from(id) <= last {
            native = false;
            break;
        }
        last = i32::from(id);
        mask |= 1 << id;
    }
    let name = if native {
        crate::codec::audio::channel_layout_name(mask)
    } else {
        None
    };
    e.channel_layout = Some((channels.len() as u32, name));
}

/// Reads a `colr` box (`mov_read_colr`).
fn read_colr(e: &mut SampleEntry, body: &[u8]) {
    let mut r = Reader::new(body);
    let Some(kind) = r.array::<4>() else {
        return;
    };
    if &kind != b"nclx" && &kind != b"nclc" {
        return;
    }
    let (Some(p), Some(t), Some(m)) = (r.u16_be(), r.u16_be(), r.u16_be()) else {
        return;
    };
    let range = if &kind == b"nclx" {
        Some(if r.u8().unwrap_or(0) >> 7 != 0 {
            ColorRange::Pc
        } else {
            ColorRange::Tv
        })
    } else {
        None
    };
    let code = |v: u16, f: fn(u8) -> Option<&'static str>| u8::try_from(v).ok().and_then(f);
    e.color = Some(Color {
        primaries: code(p, color::primaries),
        transfer: code(t, color::transfer),
        matrix: code(m, color::matrix),
        range,
    });
}

/// Reads an `mdcv` box (`mov_read_mdcv`): green, blue, red, in units of
/// 0.00002, and the luminance in units of 0.0001 cd/m².
fn read_mdcv(e: &mut SampleEntry, body: &[u8]) {
    if body.len() < 24 || e.mastering_display.is_some() {
        return;
    }
    let mut r = Reader::new(body);
    let mut xy = || {
        let x = f64::from(r.u16_be().unwrap_or(0)) / 50000.0;
        let y = f64::from(r.u16_be().unwrap_or(0)) / 50000.0;
        (x, y)
    };
    let green = xy();
    let blue = xy();
    let red = xy();
    let white_point = xy();
    let max = f64::from(r.u32_be().unwrap_or(0)) / 10000.0;
    let min = f64::from(r.u32_be().unwrap_or(0)) / 10000.0;
    e.mastering_display = Some(MasteringDisplay {
        red,
        green,
        blue,
        white_point,
        min_luminance: min,
        max_luminance: max,
    });
}

/// Reads an `SmDm` box (`mov_read_smdm`): red, green, blue in 16.16, the
/// maximum luminance in 24.8, and the minimum in 18.14.
fn read_smdm(e: &mut SampleEntry, body: &[u8]) {
    let Some((0, _, rest)) = full(body) else {
        return;
    };
    if e.mastering_display.is_some() {
        return;
    }
    let mut r = Reader::new(rest);
    let mut xy = || {
        let x = f64::from(r.u16_be().unwrap_or(0)) / 65536.0;
        let y = f64::from(r.u16_be().unwrap_or(0)) / 65536.0;
        (x, y)
    };
    let red = xy();
    let green = xy();
    let blue = xy();
    let white_point = xy();
    let max = f64::from(r.u32_be().unwrap_or(0)) / 256.0;
    let min = f64::from(r.u32_be().unwrap_or(0)) / 16384.0;
    e.mastering_display = Some(MasteringDisplay {
        red,
        green,
        blue,
        white_point,
        min_luminance: min,
        max_luminance: max,
    });
}

/// Reads the body of a `clli` box or of a `CoLL` box after its version.
fn read_clli(e: &mut SampleEntry, body: &[u8]) {
    if e.content_light_level.is_some() {
        return;
    }
    let mut r = Reader::new(body);
    if let (Some(cll), Some(fall)) = (r.u16_be(), r.u16_be()) {
        e.content_light_level = Some(ContentLightLevel {
            max_cll: u32::from(cll),
            max_fall: u32::from(fall),
        });
    }
}

/// A stereo description with the defaults of `av_stereo3d_alloc`.
fn new_stereo() -> Stereo3d {
    Stereo3d {
        kind: "2D",
        inverted: false,
        view: "packed",
        primary_eye: "none",
        baseline: None,
        horizontal_disparity_adjustment: None,
        horizontal_field_of_view: None,
    }
}

/// Reads an `st3d` box (`mov_read_st3d`).
fn read_st3d(e: &mut SampleEntry, body: &[u8]) {
    let Some((_, _, rest)) = full(body) else {
        return;
    };
    let kind = match rest.first() {
        Some(0) => "2D",
        Some(1) => "top and bottom",
        Some(2) => "side by side",
        _ => return,
    };
    if e.stereo3d.is_none() {
        e.stereo3d = Some(Stereo3d {
            kind,
            ..new_stereo()
        });
    }
}

/// Reads a `vexu` box of Apple spatial video, as FFmpeg 7.1 does: the
/// eye views (`eyes/stri`), the camera baseline (`cams/blin`, in
/// micrometers), and the disparity adjustment (`cmfy/dadj`, in units of
/// 0.0001).
fn read_vexu(e: &mut SampleEntry, body: &[u8]) {
    let mut stereo = e.stereo3d.take().unwrap_or_else(new_stereo);
    for atom in Atoms::new(body) {
        match &atom.kind {
            b"eyes" => {
                for child in Atoms::new(atom.body) {
                    if &child.kind == b"stri"
                        && let Some((_, _, rest)) = full(child.body)
                        && let Some(&flags) = rest.first()
                    {
                        let left = flags & 0x01 != 0;
                        let right = flags & 0x02 != 0;
                        if left && right {
                            stereo.kind = "unspecified";
                            stereo.view = "packed";
                        } else if left {
                            stereo.view = "left";
                        } else if right {
                            stereo.view = "right";
                        }
                        stereo.inverted = flags & 0x08 != 0;
                    }
                }
            }
            b"cams" => {
                for child in Atoms::new(atom.body) {
                    if &child.kind == b"blin"
                        && let Some((_, _, rest)) = full(child.body)
                    {
                        stereo.baseline = Reader::new(rest).u32_be();
                    }
                }
            }
            b"cmfy" => {
                for child in Atoms::new(atom.body) {
                    if &child.kind == b"dadj"
                        && let Some((_, _, rest)) = full(child.body)
                    {
                        stereo.horizontal_disparity_adjustment = Reader::new(rest)
                            .i32_be()
                            .and_then(|v| Rational::new(i64::from(v), 10000));
                    }
                }
            }
            _ => {}
        }
    }
    e.stereo3d = Some(stereo);
}

/// Reads an `sv3d` box (`mov_read_sv3d`).
fn read_sv3d(e: &mut SampleEntry, body: &[u8]) {
    let mut r = Reader::new(body);
    let (Some(size), Some(tag)) = (r.u32_be(), r.array::<4>()) else {
        return;
    };
    let size = size as usize;
    if size <= 12 || size > body.len() || &tag != b"svhd" {
        return;
    }
    if r.u8() != Some(0) || r.skip(3 + size - 12).is_none() {
        return;
    }
    let (Some(_), Some(tag)) = (r.u32_be(), r.array::<4>()) else {
        return;
    };
    if &tag != b"proj" {
        return;
    }
    let (Some(_), Some(tag)) = (r.u32_be(), r.array::<4>()) else {
        return;
    };
    if &tag != b"prhd" || r.u8() != Some(0) || r.skip(3).is_none() {
        return;
    }
    let (Some(yaw), Some(pitch), Some(roll)) = (r.i32_be(), r.i32_be(), r.i32_be()) else {
        return;
    };
    let (Some(_), Some(tag), Some(0)) = (r.u32_be(), r.array::<4>(), r.u8()) else {
        return;
    };
    r.skip(3);
    let (projection, bounds, padding) = match &tag {
        b"cbmp" => {
            if r.u32_be() != Some(0) {
                return;
            }
            ("cubemap", None, r.u32_be())
        }
        b"equi" => {
            let (Some(t), Some(b), Some(l), Some(rt)) =
                (r.u32_be(), r.u32_be(), r.u32_be(), r.u32_be())
            else {
                return;
            };
            if b >= u32::MAX - t || rt >= u32::MAX - l {
                return;
            }
            if l != 0 || t != 0 || rt != 0 || b != 0 {
                ("tiled equirectangular", Some([l, t, rt, b]), None)
            } else {
                ("equirectangular", None, None)
            }
        }
        _ => return,
    };
    let angle = |v: i32| f64::from(v) / 65536.0;
    e.spherical = Some(Spherical {
        projection,
        yaw: angle(yaw),
        pitch: angle(pitch),
        roll: angle(roll),
        bounds,
        padding,
    });
}

/// `mov_finalize_stsd_codec`: the fixed values of some codecs.
fn finalize(e: &mut SampleEntry, kind: StreamKind, cx: EntryContext) {
    if kind == StreamKind::Audio && e.sample_rate == 0 && cx.timescale > 1 {
        e.sample_rate = cx.timescale;
    }
    match e.codec {
        Some("qcelp") => {
            e.channels = 1;
            if &e.format != b"Qclp" {
                e.sample_rate = 8000;
            }
        }
        Some("amr_nb") => {
            e.channels = 1;
            e.sample_rate = 8000;
        }
        Some("amr_wb") => {
            e.channels = 1;
            e.sample_rate = 16000;
        }
        _ => {}
    }
}

/// The codec configuration of the entry for the codec parsers, and the
/// NAL unit length size of AVC, HEVC, and VVC.
pub(super) fn codec_config(e: &SampleEntry) -> (CodecConfig, Option<u8>) {
    let extra = e.extradata.clone();
    match (e.codec, extra) {
        (Some("h264"), Some(x)) => {
            let n = x.get(4).map(|b| (b & 3) + 1);
            (CodecConfig::Avc(x), n)
        }
        (Some("hevc"), Some(x)) => {
            let n = x.get(21).map(|b| (b & 3) + 1);
            (CodecConfig::Hevc(x), n)
        }
        (Some("vvc"), Some(x)) => {
            let n = x.first().map(|b| ((b >> 1) & 3) + 1);
            (CodecConfig::Vvc(x), n)
        }
        (Some("av1"), Some(x)) => (CodecConfig::Av1(x), None),
        (Some("aac" | "mp4als"), Some(x)) => (CodecConfig::Aac(x), None),
        (Some("mpeg4"), Some(x)) => (CodecConfig::Mpeg4Visual(x), None),
        (Some("vp8" | "vp9"), _) if e.vpcc.is_some() => {
            (CodecConfig::Vp(e.vpcc.clone().unwrap_or_default()), None)
        }
        (Some("ac3"), _) if e.dac3.is_some() => {
            (CodecConfig::Ac3(e.dac3.clone().unwrap_or_default()), None)
        }
        (Some("eac3"), _) if e.dec3.is_some() => {
            (CodecConfig::Eac3(e.dec3.clone().unwrap_or_default()), None)
        }
        (Some("dts"), _) if e.ddts.is_some() => {
            (CodecConfig::Dts(e.ddts.clone().unwrap_or_default()), None)
        }
        (Some("flac"), _) if e.dfla.is_some() => {
            (CodecConfig::Flac(e.dfla.clone().unwrap_or_default()), None)
        }
        (Some("opus"), _) if e.dops.is_some() => {
            (CodecConfig::Opus(e.dops.clone().unwrap_or_default()), None)
        }
        (Some("alac"), _) if e.alac.is_some() => {
            (CodecConfig::Alac(e.alac.clone().unwrap_or_default()), None)
        }
        (_, Some(x)) => (CodecConfig::Other(x), None),
        _ => (CodecConfig::None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cx() -> EntryContext {
        EntryContext {
            isom: true,
            qt_compatible: false,
            timescale: 48000,
            depth: 6,
        }
    }

    #[test]
    fn reads_audio_entries() {
        // An mp4a entry of 2 channels at 48 kHz with an esds of AAC LC.
        let mut entry = Vec::new();
        entry.extend_from_slice(&[0, 0, 0, 0]);
        entry.extend_from_slice(b"mp4a");
        entry.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        entry.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        entry.extend_from_slice(&[0, 2, 0, 16, 0, 0, 0, 0, 0xBB, 0x80, 0, 0]);
        let esds = [
            0, 0, 0, 0, 3, 25, 0, 1, 0, 4, 17, 0x40, 0x15, 0, 0, 0, 0, 0, 0xFA, 0, 0, 0, 0xFA, 0,
            5, 2, 0x11, 0x90, 6, 1, 2,
        ];
        entry.extend_from_slice(&(8 + esds.len() as u32).to_be_bytes());
        entry.extend_from_slice(b"esds");
        entry.extend_from_slice(&esds);
        let len = entry.len() as u32;
        entry[..4].copy_from_slice(&len.to_be_bytes());
        let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stsd.extend_from_slice(&entry);
        let mut kind = StreamKind::Audio;
        let e = read_stsd(&stsd, &mut kind, None, cx()).unwrap();
        assert_eq!(e.codec, Some("aac"));
        assert_eq!(e.channels, 2);
        assert_eq!(e.sample_rate, 48000);
        assert_eq!(e.object_type, Some(0x40));
        assert_eq!(e.esds_bitrate, Some(64000));
        assert_eq!(e.extradata.as_deref(), Some(&[0x11, 0x90][..]));
        assert_eq!(codec_config(&e).0, CodecConfig::Aac(vec![0x11, 0x90]));
    }

    #[test]
    fn reads_color_boxes() {
        let mut e = SampleEntry::default();
        let mut kind = StreamKind::Video;
        let mut data = Vec::new();
        data.extend_from_slice(b"\0\0\0\x13colrnclx\0\x09\0\x10\0\x09\x80");
        data.extend_from_slice(b"\0\0\0\x10pasp\0\0\0\x04\0\0\0\x03");
        data.extend_from_slice(b"\0\0\0\x0afiel\x02\x0e");
        data.extend_from_slice(b"\0\0\0\x0cclli\x03\xe8\x01\x90");
        read_children(&mut e, &mut kind, &data, 6);
        let color = e.color.unwrap();
        assert_eq!(color.primaries, Some("bt2020"));
        assert_eq!(color.transfer, Some("smpte2084"));
        assert_eq!(color.matrix, Some("bt2020nc"));
        assert_eq!(color.range, Some(ColorRange::Pc));
        assert_eq!(e.sample_aspect_ratio, Rational::new(4, 3));
        assert_eq!(e.field_order, Some(FieldOrder::Bt));
        assert_eq!(
            e.content_light_level,
            Some(ContentLightLevel {
                max_cll: 1000,
                max_fall: 400
            })
        );
    }

    /// `n` nested boxes of type `kind`, each in the body of the one before.
    fn nested(kind: &[u8; 4], n: u32) -> Vec<u8> {
        let mut data = Vec::with_capacity(n as usize * 8);
        for i in 0..n {
            data.extend_from_slice(&(8 * (n - i)).to_be_bytes());
            data.extend_from_slice(kind);
        }
        data
    }

    #[test]
    fn stops_at_the_atom_depth_limit() {
        // Deep nesting must not overflow the stack of the test thread.
        for kind in [b"wave", b"sinf", b"schi"] {
            let mut e = SampleEntry::default();
            let mut kind_ = StreamKind::Audio;
            read_children(&mut e, &mut kind_, &nested(kind, 100_000), 6);
        }
        // FFmpeg reads a box in 4 nested `sinf` boxes of a sample entry in
        // `stbl`, and fails the file at 5; this function then ignores it.
        let btrt = b"\0\0\0\x14btrt\0\0\0\0\0\0\0\0\0\0\x03\xe8";
        for (levels, expected) in [(4, Some(1000)), (5, None)] {
            let mut data = btrt.to_vec();
            for _ in 0..levels {
                let mut outer = (8 + data.len() as u32).to_be_bytes().to_vec();
                outer.extend_from_slice(b"sinf");
                outer.extend_from_slice(&data);
                data = outer;
            }
            let mut e = SampleEntry::default();
            let mut kind = StreamKind::Audio;
            read_children(&mut e, &mut kind, &data, 6);
            assert_eq!(e.btrt_bitrate, expected, "{levels} levels");
        }
    }

    #[test]
    fn reads_channel_layouts() {
        let mut e = SampleEntry {
            channels: 6,
            ..SampleEntry::default()
        };
        // kAudioChannelLayoutTag_MPEG_5_1_A: L R C LFE Ls Rs.
        let body = [0, 0, 0, 0, 0, 0x79, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0];
        read_chan(&mut e, &body);
        assert_eq!(e.channel_layout, Some((6, Some("5.1(side)".to_owned()))));
        // A bitmap.
        let mut e = SampleEntry {
            channels: 2,
            ..SampleEntry::default()
        };
        let body = [0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0];
        read_chan(&mut e, &body);
        assert_eq!(e.channel_layout, Some((2, Some("stereo".to_owned()))));
    }
}
