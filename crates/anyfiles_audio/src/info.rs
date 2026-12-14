//! The format-independent entry points of `read_info`.

use std::io;
use std::path::Path;

use anyfiles::source::{ByteSource, FileSource};

use crate::input::{Failure, Input, Result};
use crate::tags::{CommonTags, ParsedBlock, Picture, TagBlock, TagMap, define_ids, merge};
use crate::{AudioError, AudioFormat, id3v2};

define_ids! {
    /// The codec of the audio stream.
    pub enum Codec {
        /// MPEG-1/2 Audio Layer II.
        Mp2 => "mp2",
        /// MPEG-1/2 Audio Layer III.
        Mp3 => "mp3",
        /// Advanced Audio Coding.
        Aac => "aac",
        /// Apple Lossless Audio Codec.
        Alac => "alac",
        /// Free Lossless Audio Codec.
        Flac => "flac",
        /// Vorbis.
        Vorbis => "vorbis",
        /// Opus.
        Opus => "opus",
        /// Speex.
        Speex => "speex",
        /// Linear PCM with integer samples.
        Pcm => "pcm",
        /// Linear PCM with floating-point samples.
        PcmFloat => "pcm-float",
        /// G.711 A-law.
        Alaw => "alaw",
        /// G.711 μ-law.
        Ulaw => "ulaw",
        /// Adaptive Multi-Rate narrowband.
        AmrNb => "amr-nb",
        /// Adaptive Multi-Rate wideband.
        AmrWb => "amr-wb",
    }
}

define_ids! {
    /// What `read_info` does with pictures.
    #[derive(Default)]
    pub enum PictureMode {
        /// Do not read pictures.
        None => "none",
        /// Read the type, the MIME type, the description, and the size of
        /// each picture, but not its data.
        #[default]
        Info => "info",
        /// Also read the data of each picture.
        Data => "data",
    }
}

define_ids! {
    /// How `read_info` finds the duration of a file that does not store it.
    #[derive(Default)]
    pub enum DurationMode {
        /// Estimate the duration from the bitrate. Fast, and exact for
        /// constant-bitrate files.
        #[default]
        Fast => "fast",
        /// Count the frames of the whole file. Reads the whole file.
        Exact => "exact",
    }
}

define_ids! {
    /// The version of MPEG audio.
    pub enum MpegVersion {
        /// MPEG-1.
        V1 => "1",
        /// MPEG-2.
        V2 => "2",
        /// MPEG-2.5.
        V2_5 => "2.5",
    }
}

define_ids! {
    /// The channel mode of MPEG audio.
    pub enum ChannelMode {
        /// Stereo.
        Stereo => "stereo",
        /// Joint stereo.
        JointStereo => "joint-stereo",
        /// Two independent mono channels.
        DualChannel => "dual-channel",
        /// Mono.
        Mono => "mono",
    }
}

define_ids! {
    /// The header in the first frame of an MP3 file that stores the number of
    /// frames.
    pub enum VbrHeader {
        /// A Xing header: a variable-bitrate file.
        Xing => "xing",
        /// An Info header: the Xing header of a constant-bitrate file.
        Info => "info",
        /// A VBRI header of the Fraunhofer encoder.
        Vbri => "vbri",
    }
}

/// The fields of an MP3 file.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Mp3Details {
    /// The MPEG version.
    pub mpeg_version: MpegVersion,
    /// The layer: 1, 2, or 3.
    pub layer: u8,
    /// The channel mode.
    pub channel_mode: ChannelMode,
    /// The header that stores the number of frames.
    pub vbr_header: Option<VbrHeader>,
    /// The encoder in the LAME tag, for example `LAME3.100`.
    pub encoder: Option<String>,
}

/// The fields of a FLAC file.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FlacDetails {
    /// The MD5 hash of the decoded audio, in lowercase hexadecimal, or
    /// `None` when the encoder did not compute it.
    pub md5: Option<String>,
}

/// The fields of [`AudioInfo`] that only one format has.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FormatDetails {
    /// The fields of an MP3 file.
    Mp3(Mp3Details),
    /// The fields of a FLAC file.
    Flac(FlacDetails),
}

/// The properties of the audio stream and the tags of an audio file.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct AudioInfo {
    /// The format of the file.
    pub format: AudioFormat,
    /// The codec of the audio stream, when it is known.
    pub codec: Option<Codec>,
    /// The duration in seconds.
    pub duration: Option<f64>,
    /// True when the file stores the duration or the number of samples.
    /// False when the duration is an estimate from the bitrate.
    pub duration_exact: bool,
    /// The number of samples in each channel. `Some` only when
    /// `duration_exact` is true. `None` for a chained Ogg file whose
    /// streams have different sample rates.
    pub sample_frames: Option<u64>,
    /// The sample rate in Hz.
    pub sample_rate: Option<u32>,
    /// The number of channels.
    pub channels: Option<u16>,
    /// The number of bits of each sample, for a lossless codec.
    pub bits_per_sample: Option<u16>,
    /// The average bitrate in bits per second.
    pub bitrate: Option<u32>,
    /// The normalized tags, merged from every tag block.
    pub tags: TagMap,
    /// The pictures of every tag block, in the order of the file.
    pub pictures: Vec<Picture>,
    /// The tag blocks, in the order of the file.
    pub tag_blocks: Vec<TagBlock>,
    /// The fields that only this format has.
    pub details: Option<FormatDetails>,
}

impl AudioInfo {
    /// Returns the first value of each common tag.
    pub fn common(&self) -> CommonTags {
        CommonTags::from_tags(&self.tags)
    }
}

/// The default value of [`ReadInfoOptions::max_tag_bytes`]: 64 MiB.
pub const DEFAULT_MAX_TAG_BYTES: u64 = 64 << 20;

/// Options of [`read_info`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReadInfoOptions {
    /// Accept only these formats. `None` accepts every format.
    pub formats: Option<Vec<AudioFormat>>,
    /// Return text tags and native tag blocks. When false, skip pictures
    /// too unless `picture_index` is set.
    pub tags: bool,
    /// What to do with pictures.
    pub pictures: PictureMode,
    /// Override `pictures` to return descriptors with data only for the given
    /// zero-based index in file order. Out-of-range indices load no data.
    pub picture_index: Option<u32>,
    /// How to find a duration that the file does not store.
    pub duration: DurationMode,
    /// The maximum size of a tag block or a picture that the function reads
    /// into memory. The same limit applies separately to decoded text,
    /// normalized genre storage, and picture data, each for all the ID3v2
    /// tags of a file together, and to the text values of an APE tag.
    /// Exceeding a limit returns [`AudioError::Limit`].
    pub max_tag_bytes: u64,
}

impl Default for ReadInfoOptions {
    fn default() -> Self {
        Self {
            formats: None,
            tags: true,
            pictures: PictureMode::Info,
            picture_index: None,
            duration: DurationMode::Fast,
            max_tag_bytes: DEFAULT_MAX_TAG_BYTES,
        }
    }
}

/// Which operations are available for a format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FormatSupport {
    /// The format.
    pub format: AudioFormat,
    /// `read_info` can read files of the format.
    pub read_info: bool,
    /// Tags of files of the format can be written. No format supports this
    /// yet.
    pub write_tags: bool,
}

/// Returns the operations that are available for `format`.
pub const fn format_support(format: AudioFormat) -> FormatSupport {
    FormatSupport {
        format,
        read_info: matches!(
            format,
            AudioFormat::Mp3
                | AudioFormat::M4a
                | AudioFormat::Flac
                | AudioFormat::Wav
                | AudioFormat::Aiff
                | AudioFormat::Opus
                | AudioFormat::Ogg
                | AudioFormat::Aac
                | AudioFormat::Amr
                | AudioFormat::Midi
        ),
        write_tags: false,
    }
}

/// Reads the properties of the audio stream and the tags of an audio file.
/// Detects the format with `anyfiles::audio::detect`. Does not decode the
/// audio. When `detect` finds no format, also reads an MP3 file with other
/// data between the ID3v2 tag and the first frame, and an MPEG-4 file with
/// another brand, for example `isom`, that has a sound track and no video
/// track.
///
/// A tag that is not valid does not make the function fail: the function
/// keeps the entries before the problem. A stream header that is not valid
/// is an [`AudioError::Decode`] error.
pub fn read_info(
    data: &[u8],
    options: &ReadInfoOptions,
) -> std::result::Result<AudioInfo, AudioError> {
    let mut source = data;
    // A slice gives no I/O errors.
    read_info_source(&mut source, options)
        .unwrap_or(Err(AudioError::UnsupportedFormat { format: None }))
}

/// Reads the info of the audio file in `source`, as [`read_info`] does on
/// the bytes of the whole input.
///
/// Reads only the ranges that it needs: the headers, the tags, and for Ogg
/// files the last page. Full scans can occur for MIDI, for ADTS and AMR in
/// exact mode, for an MP3 file without
/// a Xing or VBRI header when `options.duration` is
/// [`DurationMode::Exact`], for a chained Ogg file, and for an Ogg file with
/// more than one stream at the start, for example a video stream. A
/// Skeleton stream does not count. The outer result has the I/O errors, and
/// the inner result has the errors of [`read_info`].
pub fn read_info_source<S: ByteSource + ?Sized>(
    source: &mut S,
    options: &ReadInfoOptions,
) -> io::Result<std::result::Result<AudioInfo, AudioError>> {
    let mut source = Unsized(source);
    let mut input = Input::new(&mut source);
    match read(&mut input, options) {
        Ok(info) => Ok(Ok(info)),
        Err(Failure::Audio(error)) => Ok(Err(error)),
        Err(Failure::Io(error)) => Err(error),
    }
}

/// Reads the info of the audio file at `path`. See [`read_info_source`].
pub fn read_info_file(
    path: impl AsRef<Path>,
    options: &ReadInfoOptions,
) -> io::Result<std::result::Result<AudioInfo, AudioError>> {
    read_info_source(&mut FileSource::open(path)?, options)
}

/// A sized wrapper of a source that can be unsized, so that it can be a
/// `dyn ByteSource`.
struct Unsized<'a, S: ?Sized>(&'a mut S);

impl<S: ByteSource + ?Sized> ByteSource for Unsized<'_, S> {
    fn len(&self) -> u64 {
        self.0.len()
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read_at(offset, buf)
    }
}

fn read(input: &mut Input<'_>, options: &ReadInfoOptions) -> Result<AudioInfo> {
    // The ID3v2 tags at the start. Some taggers write a second tag right
    // after the first.
    let mut id3_tags = Vec::new();
    let mut id3_len = 0;
    while let Some(len) = id3v2::tag_len(input.peek(id3_len, 10)?) {
        id3_tags.push((id3_len, len));
        id3_len += len;
    }
    let probe = input.peek(id3_len, 4096)?;
    let unknown = || Err(AudioError::UnsupportedFormat { format: None }.into());
    // When detection fails, try the formats that detection can miss. The
    // format is a guess, so a decode error means an unknown format.
    let (format, guess) = match anyfiles::audio::detect(probe) {
        Some(format) => (format, false),
        // An MPEG-4 file whose brand is not an audio brand, for example
        // `isom`.
        None if probe.get(4..8) == Some(b"ftyp") => (AudioFormat::M4a, true),
        // An MP3 file with other data between the ID3v2 tag and the first
        // frame. The MP3 reader searches for the frame.
        None if id3_len > 0 => (AudioFormat::Mp3, true),
        None => return unknown(),
    };
    let allowed = options
        .formats
        .as_ref()
        .is_none_or(|formats| formats.contains(&format));
    if guess && !allowed {
        return unknown();
    }
    if !allowed || !format_support(format).read_info {
        return Err(AudioError::UnsupportedFormat {
            format: Some(format),
        }
        .into());
    }

    let mut cx = Context {
        input,
        options,
        format,
        guess,
        blocks: Vec::new(),
        id3v2_budget: None,
        picture_bytes: 0,
        leading_blocks: 0,
        leading_unread: guess,
    };
    if guess && format == AudioFormat::M4a && !crate::mp4::has_only_audio(&mut cx, id3_len)? {
        return unknown();
    }
    // Read the tags of a guessed format after its stream, so that the
    // stream decides the format first.
    if !guess {
        for &(offset, len) in &id3_tags {
            cx.read_id3v2(offset, len)?;
        }
    }
    let stream = match read_stream(&mut cx, id3_len) {
        Err(Failure::Audio(AudioError::Decode { .. })) if guess => return unknown(),
        result => result?,
    };
    if guess {
        let trailing = cx.blocks.len();
        cx.leading_blocks = trailing;
        cx.leading_unread = false;
        for &(offset, len) in &id3_tags {
            cx.read_id3v2(offset, len)?;
        }
        // The ID3v2 tags come first in the file.
        let added = cx.blocks.len() - trailing;
        cx.blocks.rotate_right(added);
    }
    // Resolve indices only after restoring file order. A guessed stream can
    // yield trailing tags before the ID3v2 blocks at the start of the file.
    let mut tags = merge(std::mem::take(&mut cx.blocks));
    if let Some(index) = options.picture_index {
        for (i, picture) in tags.pictures.iter_mut().enumerate() {
            let offset = picture.payload_offset.take();
            if i != index as usize {
                picture.data = None;
            } else if let Some(offset) = offset {
                let data = cx.read_tag(offset, picture.size)?;
                if data.len() as u64 != picture.size {
                    return cx.invalid("truncated picture payload");
                }
                picture.data = Some(data);
            }
        }
    }
    if !options.tags {
        tags.tags.clear();
        tags.blocks.clear();
    }
    Ok(AudioInfo {
        format,
        codec: stream.codec,
        duration: stream.duration,
        duration_exact: stream.duration_exact,
        sample_frames: stream.sample_frames,
        sample_rate: stream.sample_rate,
        channels: stream.channels,
        bits_per_sample: stream.bits_per_sample,
        bitrate: stream.bitrate,
        tags: tags.tags,
        pictures: tags.pictures,
        tag_blocks: tags.blocks,
        details: stream.details,
    })
}

/// Reads the stream of the file in the format of `cx`, from `start`.
fn read_stream(cx: &mut Context<'_, '_>, start: u64) -> Result<Stream> {
    match cx.format {
        AudioFormat::Mp3 => crate::mp3::read(cx, start),
        AudioFormat::Flac => crate::flac::read(cx, start),
        AudioFormat::Ogg | AudioFormat::Opus => crate::ogg::read(cx, start),
        AudioFormat::M4a => crate::mp4::read(cx, start),
        AudioFormat::Wav => crate::wav::read(cx, start),
        AudioFormat::Aiff => crate::aiff::read(cx, start),
        AudioFormat::Aac | AudioFormat::Amr => crate::frames::read(cx, start),
        AudioFormat::Midi => crate::midi::read(cx, start),
        format => Err(AudioError::UnsupportedFormat {
            format: Some(format),
        }
        .into()),
    }
}

/// The state of `read_info` that the format parsers share.
pub(crate) struct Context<'i, 'a> {
    pub(crate) input: &'i mut Input<'a>,
    pub(crate) options: &'i ReadInfoOptions,
    pub(crate) format: AudioFormat,
    /// The format is a guess, because detection did not find it.
    pub(crate) guess: bool,
    /// The parsed tag blocks, in the order of the file.
    pub(crate) blocks: Vec<ParsedBlock>,
    /// The budget that all the ID3v2 tags of the file share.
    pub(crate) id3v2_budget: Option<id3v2::Budget>,
    /// The size of the picture data that the ID3v2 tags kept.
    pub(crate) picture_bytes: u64,
    /// The index in `blocks` of the first block that is in the order of the
    /// file without a rotation: the ID3v2 blocks that a guessed format
    /// reads after its stream come first in the file.
    pub(crate) leading_blocks: usize,
    /// A guessed format has not read the ID3v2 tags at the start of the file
    /// yet, or an MP3 has not read the APE tag before an appended ID3v2 tag
    /// yet, so the file-order index of a picture in a tag that it read from
    /// the stream is not known.
    pub(crate) leading_unread: bool,
}

impl Context<'_, '_> {
    /// Returns a decode error of the format.
    pub(crate) fn invalid<T>(&self, message: &str) -> Result<T> {
        crate::input::invalid(self.format, message)
    }

    pub(crate) fn tags(&self) -> bool {
        self.options.tags || self.options.picture_index.is_some()
    }

    pub(crate) fn pictures(&self) -> PictureMode {
        if self.options.picture_index.is_some() {
            PictureMode::Data
        } else if self.options.tags {
            self.options.pictures
        } else {
            PictureMode::None
        }
    }

    pub(crate) fn id3v2_options(&self) -> id3v2::ParseOptions {
        id3v2::ParseOptions {
            pictures: self.pictures(),
            max_tag_bytes: self.options.max_tag_bytes,
        }
    }

    /// Returns a limit error when `size` is larger than `max_tag_bytes`.
    pub(crate) fn check_limit(&self, size: u64) -> Result<()> {
        if size > self.options.max_tag_bytes {
            return Err(AudioError::Limit {
                format: self.format,
                size,
                max_tag_bytes: self.options.max_tag_bytes,
            }
            .into());
        }
        Ok(())
    }

    /// Reads a tag of `len` bytes at `offset` after a check of the limit.
    /// The result is shorter when the file ends first.
    pub(crate) fn read_tag(&mut self, offset: u64, len: u64) -> Result<Vec<u8>> {
        self.check_limit(len)?;
        Ok(self.input.read(offset, len)?)
    }

    /// Reads the ID3v2 tag of `len` bytes at `offset`, when the options ask
    /// for tags.
    pub(crate) fn read_id3v2(&mut self, offset: u64, len: u64) -> Result<()> {
        if !self.tags() {
            return Ok(());
        }
        // A large tag usually has a picture. Skip its data when the options
        // do not ask for it.
        let mut pictures = Vec::new();
        let targeted = self.options.picture_index.is_some();
        let skipped = if (targeted || self.pictures() != PictureMode::Data)
            && len > id3v2::SKIP_PICTURES_MIN
        {
            id3v2::read_without_picture_data(
                self.input,
                offset,
                len,
                if targeted {
                    PictureMode::Info
                } else {
                    self.pictures()
                },
                self.options.max_tag_bytes,
            )?
        } else {
            None
        };
        let data = match skipped {
            Some(id3v2::Skipped::Tag(data, skipped_pictures)) => {
                pictures = skipped_pictures;
                if !targeted {
                    for picture in &mut pictures {
                        picture.payload_offset = None;
                    }
                }
                data
            }
            Some(id3v2::Skipped::TooLarge(size)) => return self.check_limit(size),
            None => self.read_tag(offset, len)?,
        };
        let options = self.id3v2_options();
        let budget = self
            .id3v2_budget
            .get_or_insert_with(|| id3v2::Budget::new(options.max_tag_bytes));
        match id3v2::parse_with_budget(&data, options, budget) {
            Ok(Some(mut parsed)) => {
                // A tag that is read before the tags that precede it in the
                // file keeps its picture data and does not charge it, because
                // the index of its pictures is not known yet. `read_info` drops
                // the data of the unselected pictures. The size of the tag
                // limits the data.
                let deferred = self.leading_unread && self.options.picture_index.is_some();
                if let Some(index) = self.options.picture_index.filter(|_| !deferred) {
                    // Keep the data of a picture only when it can be the
                    // selected one, so that the other pictures do not use
                    // the limit.
                    let before: usize = self.blocks[self.leading_blocks..]
                        .iter()
                        .map(|block| block.pictures.len())
                        .sum();
                    for (i, picture) in parsed.pictures.iter_mut().enumerate() {
                        if (before + i) as u64 != u64::from(index) {
                            picture.data = None;
                        }
                    }
                }
                parsed.pictures.extend(pictures);
                // The tags of a file can each have picture data.
                for picture in parsed.pictures.iter().filter(|_| !deferred) {
                    let kept = picture.data.as_ref().map_or(0, Vec::len);
                    self.picture_bytes = self.picture_bytes.saturating_add(kept as u64);
                }
                self.check_limit(self.picture_bytes)?;
                self.blocks.push(parsed);
            }
            Ok(None) => {}
            Err(id3v2::TooLarge(size)) => self.check_limit(size)?,
        }
        Ok(())
    }
}

/// The properties of the audio stream that a format parser finds.
#[derive(Debug, Default)]
pub(crate) struct Stream {
    pub(crate) codec: Option<Codec>,
    pub(crate) sample_rate: Option<u32>,
    pub(crate) channels: Option<u16>,
    pub(crate) bits_per_sample: Option<u16>,
    pub(crate) sample_frames: Option<u64>,
    pub(crate) duration: Option<f64>,
    pub(crate) duration_exact: bool,
    pub(crate) bitrate: Option<u32>,
    pub(crate) details: Option<FormatDetails>,
}

impl Stream {
    /// Sets the exact number of samples in each channel. Needs a sample
    /// rate.
    pub(crate) fn set_sample_frames(&mut self, frames: u64) {
        if let Some(rate) = self.sample_rate.filter(|&rate| rate > 0) {
            self.sample_frames = Some(frames);
            self.duration = Some(frames as f64 / f64::from(rate));
            self.duration_exact = true;
        }
    }

    /// Sets a duration that comes from stored sample counts, without one
    /// number of samples: the streams of a chained Ogg file with different
    /// sample rates.
    pub(crate) fn set_exact_duration(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds >= 0.0 {
            self.sample_frames = None;
            self.duration = Some(seconds);
            self.duration_exact = true;
        }
    }

    /// Sets an estimated duration.
    pub(crate) fn set_estimated_duration(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds >= 0.0 {
            self.sample_frames = None;
            self.duration = Some(seconds);
            self.duration_exact = false;
        }
    }

    /// Sets the bitrate from the size of the audio data, when the bitrate is
    /// not known and the duration is.
    pub(crate) fn set_bitrate_from_size(&mut self, bytes: u64) {
        if self.bitrate.is_none()
            && let Some(duration) = self.duration.filter(|&d| d > 0.0)
        {
            self.bitrate = bitrate(bytes as f64 * 8.0 / duration);
        }
    }
}

/// Rounds a bitrate in bits per second.
pub(crate) fn bitrate(value: f64) -> Option<u32> {
    (value.is_finite() && value > 0.0 && value < f64::from(u32::MAX)).then(|| value.round() as u32)
}
