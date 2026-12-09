// The public type definitions of @swc/anyfiles-video. See index.js.

import type { ReadableStream as NodeReadableStream } from 'node:stream/web'

import type { DetectedFormat } from './binding.js'

export { detectPrefixLenSync, detectSync, supportedFormats } from './binding.js'
export type { DetectedFormat } from './binding.js'

/**
 * Identifies the video format of `data` from its leading bytes, on the
 * thread pool. Copies only the leading bytes that `detectPrefixLenSync` asks
 * for, so the caller can change `data` after the call.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detect(data: Uint8Array): Promise<DetectedFormat | null>

/**
 * Identifies the video format of the file at `path` on the thread pool. Reads
 * only the leading bytes that `detectPrefixLenSync` asks for.
 *
 * Returns `null` when the format is not recognized. Rejects with an `Error`
 * whose `code` is the errno name, for example `ENOENT`, when the file cannot
 * be read.
 */
export declare function detectFile(path: string | URL): Promise<DetectedFormat | null>

/**
 * Identifies the video format of the file at `path`. Reads only the leading
 * bytes that `detectPrefixLenSync` asks for.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detectFileSync(path: string | URL): DetectedFormat | null

/** The result of `detectStream`. */
export interface DetectStreamResult {
  /** The format, or `null` when the format is not recognized. */
  result: DetectedFormat | null
  /** A stream that gives all of the bytes of the input. */
  stream: NodeReadableStream<Uint8Array>
}

/**
 * Identifies the video format of a stream. Reads chunks until it has the
 * bytes that `detectPrefixLenSync` asks for or the input ends.
 *
 * The returned `stream` gives all of the bytes of the input, including the
 * bytes that the function read. Use it in place of the input stream.
 */
export declare function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
): Promise<DetectStreamResult>

// `Blob`, `ReadableStream`, and `AbortSignal` are the global types, so DOM
// and Node.js values both type-check (no import from node:buffer or
// node:stream/web).

/** The identifier of a video container format. M4A and other audio-only ISO BMFF files are 'mp4'. */
export type VideoFormat = 'mp4' | 'mov' | '3gp' | 'webm' | 'mkv' | 'avi' | 'flv' | 'ts' | 'mpg'

export type VideoErrorCode =
  | 'ERR_UNSUPPORTED_FORMAT'
  | 'ERR_VIDEO_DECODE'
  | 'ERR_VIDEO_LIMIT'
  | 'ERR_INVALID_ARG_VALUE'
  | 'ERR_INVALID_ARG_TYPE'

/** What `detect` of `@swc/anyfiles` found for a file that this package cannot read. */
export interface DetectedFile {
  family: 'image' | 'audio' | 'video' | 'font' | 'archive' | 'pdf' | 'office'
  format: string
  mimeType: string
}

/** An error of this package. Check `code` to find the kind of error. */
export interface VideoError extends Error {
  code: VideoErrorCode
  /** The container format, when it is known. */
  format?: VideoFormat
  /**
   * For ERR_UNSUPPORTED_FORMAT: the family and format of the file, when
   * `detect` of `@swc/anyfiles` knows it, for example an MP3 or a PNG file.
   * Null when the file is unknown.
   */
  detected?: DetectedFile | null
}

export interface FormatSupport {
  format: VideoFormat
  mimeType: string
  /** The FFmpeg long name, for example 'QuickTime / MOV'. */
  longName: string
  /** `readVideoInfo` can read files of the format. */
  readInfo: boolean
}
export declare const formatSupport: readonly FormatSupport[]

/** The default value of `maxHeaderBytes`: 268435456 (256 MiB). */
export declare const DEFAULT_MAX_HEADER_BYTES: number
/** The default value of `probeSize`: 5000000, as ffprobe. */
export declare const DEFAULT_PROBE_SIZE: number

export interface Rational {
  numerator: number
  denominator: number
}

export type StreamKind = 'video' | 'audio' | 'subtitle' | 'data' | 'attachment'

/**
 * FFmpeg codec descriptor names (`codec_name` of ffprobe; PyAV
 * `codec.canonical_name`, not PyAV `codec.name` or `stream.name`, which are
 * the decoder, for example 'libdav1d'). The
 * union lists common names for autocompletion; any FFmpeg codec name can
 * occur.
 */
export type VideoCodecName =
  | 'h264' | 'hevc' | 'vvc' | 'av1' | 'vp8' | 'vp9' | 'mpeg4' | 'mpeg2video' | 'mpeg1video'
  | 'h263' | 'prores' | 'dnxhd' | 'mjpeg' | 'jpeg2000' | 'dvvideo' | 'ffv1' | 'cfhd' | 'qtrle'
  | 'theora' | 'flv1' | 'vp6f' | 'msmpeg4v3' | 'wmv3' | 'vc1' | 'png' | 'rawvideo'
  | (string & {})
export type AudioCodecName =
  | 'aac' | 'mp3' | 'mp2' | 'mp1' | 'ac3' | 'eac3' | 'dts' | 'truehd' | 'opus' | 'vorbis' | 'flac' | 'alac'
  | 'pcm_s16le' | 'pcm_s16be' | 'pcm_s24le' | 'pcm_s24be' | 'pcm_s32le' | 'pcm_f32le' | 'pcm_u8'
  | 'pcm_alaw' | 'pcm_mulaw' | 'amr_nb' | 'amr_wb' | 'adpcm_ima_qt' | 'nellymoser' | 'speex'
  | (string & {})
export type SubtitleCodecName =
  | 'mov_text' | 'webvtt' | 'subrip' | 'ass' | 'ssa' | 'dvb_subtitle' | 'dvd_subtitle'
  | 'hdmv_pgs_subtitle' | 'eia_608' | 'ttml' | 'dvb_teletext' | 'arib_caption'
  | (string & {})

/** The flags of a stream, with the meaning of the FFmpeg disposition flags. */
export interface Disposition {
  default: boolean
  dub: boolean
  original: boolean
  comment: boolean
  lyrics: boolean
  karaoke: boolean
  forced: boolean
  hearingImpaired: boolean
  visualImpaired: boolean
  cleanEffects: boolean
  /** The stream is a cover image: an MP4 `covr` image or a Matroska image attachment. */
  attachedPicture: boolean
  timedThumbnails: boolean
  captions: boolean
  descriptions: boolean
  metadata: boolean
  dependent: boolean
  stillImage: boolean
  nonDiegetic: boolean
  /** The stream has several layers, for example MV-HEVC spatial video. */
  multilayer: boolean
}

/** A file attached to the container. */
export interface Attachment {
  fileName: string | null
  mimeType: string
  description: string | null
  size: number
  /** The data when `options.attachmentData` is true. Otherwise null. */
  data: Buffer | null
}

interface StreamBase {
  /** The index of the stream. Equal to the FFmpeg stream index (`-map 0:<index>`). */
  index: number
  /** The MP4 track ID, the Matroska track number, the MPEG-TS PID, or the MPEG-PS stream ID. */
  id: number | null
  kind: StreamKind
  /** The FFmpeg long name of the codec, for example 'H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10'. */
  codecLongName: string | null
  /** The sample-entry type, the FourCC, or the Matroska CodecID, for example 'avc1', 'encv', or 'V_VP9'. */
  codecTag: string | null
  /** The RFC 6381 codec string in the form of the W3C WebCodecs codec registry, for example 'avc1.64001f', 'mp4a.40.2', 'opus'. */
  codecString: string | null
  /** The profile with the FFmpeg name, for example 'High', 'Main 10', 'LC', 'HE-AAC', 'DTS-HD MA + DTS:X'. */
  profile: string | null
  /** The level as text: '4.1' (H.264), '5.1' (HEVC, VVC), '5.0' (AV1 seq_level_idx 12), '4.1' (VP9), 'Main' or 'High' (MPEG-2), '1b' (H.264 level 1b). */
  level: string | null
  /** The level as the integer of ffprobe `level`: 41 (H.264 4.1), 153 (HEVC 5.1), 12 (AV1 seq_level_idx), 41 (VP9). */
  levelIdc: number | null
  /** The time base of the timestamps, for example 1/90000. For MP4, 1/`mdhd` timescale. */
  timeBase: Rational | null
  /** The time of the first sample in seconds, after the edit list. */
  startTime: number | null
  /** `startTime` in `timeBase` units (ffprobe `start_pts`). */
  startPts: number | null
  /** The duration in seconds. */
  duration: number | null
  /** `duration` in `timeBase` units (ffprobe `duration_ts`). */
  durationTs: number | null
  /** The average bitrate in bits per second. */
  bitrate: number | null
  /** The number of frames (video) or packets (other kinds). See "Frame counts" in Behavior. */
  frameCount: number | null
  /** The size of the stream data in bytes. */
  size: number | null
  /** The ISO 639-2 language code as FFmpeg reports it, for example 'eng' or 'und'. Null when the container has no language. */
  language: string | null
  /** The language as a normalized BCP 47 tag with the shortest subtags, for example 'en' or 'pt-BR'. Null for 'und'. */
  languageTag: string | null
  /** The Matroska track name or the MP4 user-data name. */
  title: string | null
  disposition: Disposition
  /** The stream is encrypted (MP4 `encv`/`enca`, Matroska ContentEncryption). */
  encrypted: boolean
  /** The attachment data, for an attached picture or an attachment stream. */
  attachment: Attachment | null
  /** The metadata of the stream: the FFmpeg metadata dictionary. See "Tags" in Behavior. */
  tags: Record<string, string>
}

export interface MasteringDisplay {
  /** CIE 1931 xy chromaticity of the primaries and the white point. */
  red: [number, number]
  green: [number, number]
  blue: [number, number]
  whitePoint: [number, number]
  /** Luminance in cd/m². */
  minLuminance: number
  maxLuminance: number
}

export interface ContentLightLevel {
  /** MaxCLL in cd/m². */
  maxCll: number
  /** MaxFALL in cd/m². */
  maxFall: number
}

export interface DolbyVisionConfig {
  profile: number
  level: number
  rpuPresent: boolean
  elPresent: boolean
  blPresent: boolean
  blSignalCompatibilityId: number
}

export type HdrFormat = 'hdr10' | 'hdr10+' | 'hlg' | 'dolby-vision'

/** Stereo 3D, with the names that ffprobe prints (`av_stereo3d_type_name` and related functions). */
export interface Stereo3d {
  type:
    | '2D' | 'side by side' | 'top and bottom' | 'frame alternate' | 'checkerboard'
    | 'side by side (quincunx subsampling)' | 'interleaved lines' | 'interleaved columns' | 'unspecified'
  /** The right view comes first. */
  inverted: boolean
  view: 'packed' | 'left' | 'right' | 'unspecified'
  primaryEye: 'none' | 'left' | 'right'
  /** Apple spatial video (`vexu`): the camera baseline in micrometers, and the values in the units of FFmpeg. Null when absent. */
  baseline: number | null
  horizontalDisparityAdjustment: Rational | null
  horizontalFieldOfView: Rational | null
}

/** Spherical (360°) video, with the names that ffprobe prints. */
export interface Spherical {
  projection: 'equirectangular' | 'cubemap' | 'tiled equirectangular' | 'half equirectangular' | 'rectilinear' | 'fisheye' | 'parametric immersive' | (string & {})
  /** Degrees. */
  yaw: number
  pitch: number
  roll: number
  /** Tiled equirectangular bounds (left, top, right, bottom), or null. */
  bounds: [number, number, number, number] | null
  /** Cubemap padding in pixels, or null. */
  padding: number | null
}

export interface VideoStream extends StreamBase {
  kind: 'video'
  codec: VideoCodecName | null
  /** The coded width after the cropping that the codec signals. Null when unknown. */
  width: number | null
  height: number | null
  /**
   * The size that a player shows: `width` × the sample aspect ratio, then
   * swapped when `rotation` is 90 or 270. Width rounded to the nearest
   * integer, height unchanged.
   */
  displayWidth: number | null
  displayHeight: number | null
  sampleAspectRatio: Rational | null
  displayAspectRatio: Rational | null
  /** Degrees clockwise to turn the coded picture so that it is upright. ffprobe `side_data_list[].rotation` −90 is 90 here. */
  rotation: 0 | 90 | 180 | 270
  /** The display matrix also mirrors the picture horizontally. */
  mirrored: boolean
  /** The average frame rate (ffprobe `avg_frame_rate`, PyAV `average_rate`) as a number. See "Frame rates" in Behavior. */
  frameRate: number | null
  /** The average frame rate as a rational. */
  frameRateRational: Rational | null
  /** The base frame rate (ffprobe `r_frame_rate`, PyAV `base_rate`), with the rules of FFmpeg. */
  baseFrameRate: Rational | null
  /** The frame rate of `av_guess_frame_rate` (PyAV `guessed_rate`, imageio `fps`). */
  guessedFrameRate: Rational | null
  /** CFR or VFR with the rules of MediaInfo (`FrameRate_Mode`). See "Frame rates" in Behavior. Null when unknown. */
  variableFrameRate: boolean | null
  bitDepth: number | null
  chromaSubsampling: '4:2:0' | '4:2:2' | '4:4:4' | '4:0:0' | null
  /** The FFmpeg pixel format, for example 'yuv420p' or 'yuv420p10le'. Never a 'yuvj' format: full range is in `colorRange`. */
  pixelFormat: string | null
  /** FFmpeg color names (ffprobe `color_primaries`, `color_transfer`, `color_space`, `color_range`). */
  colorPrimaries: string | null
  colorTransfer: string | null
  colorSpace: string | null
  colorRange: 'tv' | 'pc' | null
  /** Every HDR format of the stream, for example ['dolby-vision', 'hdr10', 'hdr10+']. Empty for SDR. See "HDR" in Behavior for the rule of each value. */
  hdrFormats: HdrFormat[]
  masteringDisplay: MasteringDisplay | null
  contentLightLevel: ContentLightLevel | null
  dolbyVision: DolbyVisionConfig | null
  /** 'main' or 'high' for HEVC, VVC, and AV1. */
  tier: 'main' | 'high' | null
  hasBFrames: boolean | null
  interlaced: boolean | null
  /** The FFmpeg field order: 'progressive', 'tt', 'bb', 'tb', or 'bt'. */
  fieldOrder: 'progressive' | 'tt' | 'bb' | 'tb' | 'bt' | null
  /** The video has an alpha channel: an alpha pixel format or the Matroska `AlphaMode` element. */
  hasAlpha: boolean | null
  /** The video carries closed captions that FFmpeg exports as A/53 side data, as ffprobe `closed_captions`: `GA94` cc_data in H.264/HEVC SEI or MPEG-2 user data, and the MPEG-2 SCTE-20, DVD (`CC`), and Dish formats, and AV1 ITU-T T.35 metadata. From the first packets; null when `firstPackets` is false. This equals `closed_captions` of ffprobe up to 7.1, which looked at the first decoded frames; ffprobe 8.0 and later print it only with `-analyze_frames`, which decodes the whole file, so a file whose captions start late gives true there and false here. */
  closedCaptions: boolean | null
  stereo3d: Stereo3d | null
  spherical: Spherical | null
}

export interface AudioStream extends StreamBase {
  kind: 'audio'
  codec: AudioCodecName | null
  sampleRate: number | null
  channels: number | null
  /** The FFmpeg channel layout name, for example 'mono', 'stereo', '5.1(side)', '7.1'. */
  channelLayout: string | null
  /** The bits of each stored sample for PCM and lossless codecs. Null for lossy codecs. */
  bitsPerSample: number | null
}

export interface SubtitleStream extends StreamBase {
  kind: 'subtitle'
  codec: SubtitleCodecName | null
}

export interface DataStream extends StreamBase {
  kind: 'data'
  /** The FFmpeg codec name, for example 'bin_data' for a `gpmd` track. Null when FFmpeg has no codec for the tag, for example `tmcd`; `codecTag` then has the tag. */
  codec: string | null
}

export interface AttachmentStream extends StreamBase {
  kind: 'attachment'
  /** 'ttf', 'otf', or null. */
  codec: string | null
}

export type Stream = VideoStream | AudioStream | SubtitleStream | DataStream | AttachmentStream

export interface Chapter {
  /** The chapter ID in the container (Matroska ChapterUID, or the position for MP4). */
  id: number
  start: number
  end: number
  title: string | null
  tags: Record<string, string>
}

export interface Location {
  latitude: number
  longitude: number
  altitude: number | null
}

interface VideoInfoBase {
  format: VideoFormat
  /** The FFmpeg long name of the format. */
  formatLongName: string
  /** The MIME type. For the MP4 family, 'audio/mp4' when there is no video stream other than attached pictures. */
  mimeType: string
  /** The `codecs` parameter: the `codecString` of each stream that has one, in order, joined with ','. Null when none has one. */
  codecs: string | null
  /** The size of the input in bytes. Null for a stream or a source without a size until the end is reached. */
  size: number | null
  /** The input ends before the end that the container declares, for example a cut upload. */
  truncated: boolean
  /** The duration in seconds (ffprobe `format.duration`). */
  duration: number | null
  /** The container stores the duration, or `scan` measured it. False for an estimate. */
  durationExact: boolean
  startTime: number | null
  /** The overall bitrate: size × 8 / duration. */
  bitrate: number | null
  /** Every stream, in FFmpeg stream order. */
  streams: Stream[]
  /**
   * The default video stream, or the first video stream that is not an
   * attached picture. The same object as the item of `streams`, not a copy.
   */
  video: VideoStream | null
  /** The default audio stream, or the first audio stream. The same object as the item of `streams`, not a copy. */
  audio: AudioStream | null
  /** The metadata of the container: the FFmpeg metadata dictionary. See "Tags" in Behavior. */
  tags: Record<string, string>
  /** The creation time as an ISO 8601 string in UTC with milliseconds. Null when missing or 0. */
  creationTime: string | null
  modificationTime: string | null
  location: Location | null
  /** The start timecode, 'HH:MM:SS:FF' or 'HH:MM:SS;FF' for drop frame. */
  timecode: string | null
  chapters: Chapter[]
}

/** MP4, M4A, MOV, and 3GP. */
export interface Mp4Info extends VideoInfoBase {
  format: 'mp4' | 'mov' | '3gp'
  /** The major brand with its padding, for example 'qt  '. Null for a QuickTime file without `ftyp`. */
  majorBrand: string | null
  minorVersion: number | null
  compatibleBrands: string[]
  /** The `moov` box comes before the first `mdat` box. */
  fastStart: boolean
  /** The `moov` box has an `mvex` box: the file is fragmented or is an init segment. */
  fragmented: boolean
  /**
   * For a fragmented MP4: true when the values that come from fragments
   * (average frame rate, stream bitrates and sizes, `frameCount`,
   * `variableFrameRate`) cover every fragment; false when they come from the
   * first fragment only (see "Fragments" in Behavior). Call again with
   * `scan: true` when it is false and whole-file values are needed. True for a
   * file that is not fragmented.
   */
  allFragmentsRead: boolean
  /** The time scale of the `mvhd` box. */
  timescale: number
}

export interface MatroskaInfo extends VideoInfoBase {
  format: 'webm' | 'mkv'
  docType: string
  docTypeVersion: number
  muxingApp: string | null
  writingApp: string | null
}

export interface OtherVideoInfo extends VideoInfoBase {
  format: 'avi' | 'flv' | 'ts' | 'mpg'
}

export type VideoInfo = Mp4Info | MatroskaInfo | OtherVideoInfo

export interface ReadVideoInfoOptions {
  /** Accept only these formats. Default: all. */
  formats?: readonly VideoFormat[] | null
  /** Read the tags of the container, the streams, and the chapters. Default: true. */
  tags?: boolean | null
  /** Read the chapters. Default: true. */
  chapters?: boolean | null
  /** Read the data of attachments and attached pictures into `attachment.data`. Default: false. */
  attachmentData?: boolean | null
  /** Read the first packets of each stream. See "First packets" in Behavior. Default: true. */
  firstPackets?: boolean | null
  /**
   * The most input bytes that the first-packet step reads, counted from the
   * position where the step starts in the file, while it looks for the
   * parameter sets and the first access unit of every stream. Like ffprobe
   * `-probesize`, it is one total for all streams. Default: 5000000.
   */
  probeSize?: number | null
  /**
   * Read the packet headers of the whole file to measure the values that
   * the container does not store: the duration, the frame counts, the
   * stream sizes and bitrates, and an average frame rate that no other
   * source gives. For a fragmented MP4 it reads every `moof` for every
   * input (see "Fragments" in Behavior). Default: false.
   */
  scan?: boolean | null
  /** The maximum size of a header that the function reads into memory, for example the `moov` box. Default: 268435456. */
  maxHeaderBytes?: number | null
  /** Async functions only. Stops the read and rejects with `signal.reason`. */
  signal?: AbortSignal | null
}

/**
 * A random-access source, for example an object in S3 read with HTTP range
 * requests. The function asks for aligned blocks of at least 256 KiB and
 * keeps recent blocks, so small header reads do not become many requests.
 * See "Reads" in Behavior.
 */
export interface VideoSource {
  /** The size in bytes, when known. Without it, reads that need the end of the file read forward to the end. */
  size?: number | null
  /** The smallest read in bytes. Default: 262144. A larger value means fewer, larger requests. */
  blockSize?: number | null
  /** Reads `length` bytes at `offset`. May return more bytes; returns fewer only at the end of the source. */
  read(offset: number, length: number): Promise<Uint8Array> | Uint8Array
}

/**
 * Reads the container metadata and the stream metadata of the video file in
 * `data` on the thread pool. Does not decode media data. Copies `data`
 * before it returns, so the caller can change `data` after the call.
 *
 * Rejects with ERR_UNSUPPORTED_FORMAT for a file that is not a video file
 * that the function can read, ERR_VIDEO_DECODE for a header that is not
 * valid, and ERR_VIDEO_LIMIT for a header or a count over the limits.
 */
export declare function readVideoInfo(data: Uint8Array, options?: ReadVideoInfoOptions | null): Promise<VideoInfo>
/** The synchronous form of `readVideoInfo`. It throws the errors that `readVideoInfo` rejects with. */
export declare function readVideoInfoSync(data: Uint8Array, options?: Omit<ReadVideoInfoOptions, 'signal'> | null): VideoInfo
/**
 * Reads the info of the video file at `path` on the thread pool, as
 * `readVideoInfo` does. Reads only the ranges that it needs.
 *
 * `path` is a string or a `file:` URL. Another URL, and a string that
 * starts with `http://` or `https://`, fail with ERR_INVALID_ARG_VALUE:
 * read a network file with `readVideoInfoSource`. When the file cannot be read, rejects with an
 * `Error` whose `code` is the errno name (`ENOENT`, `EACCES`, `EISDIR`) or
 * `ERR_IO`, as the other file functions of anyfiles.
 */
export declare function readVideoInfoFile(path: string | URL, options?: ReadVideoInfoOptions | null): Promise<VideoInfo>
/** The synchronous form of `readVideoInfoFile`. */
export declare function readVideoInfoFileSync(path: string | URL, options?: Omit<ReadVideoInfoOptions, 'signal'> | null): VideoInfo
/**
 * Reads a forward-only stream, for example a Node.js `Readable`, a web
 * `ReadableStream`, or `(await fetch(url)).body`. When it has the info, it
 * cancels a `ReadableStream` or calls `return()` on the iterator, so the rest
 * of the stream is not read. `return()` destroys a Node.js `Readable`. To
 * also keep the bytes, pass one branch of `Readable.toWeb(req).tee()` (or of
 * `stream.tee()` for a web stream), or pipe the `Readable` into two
 * `PassThrough` streams.
 */
export declare function readVideoInfoStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: ReadVideoInfoOptions | null,
): Promise<VideoInfo>
/**
 * Reads a random-access source or a `Blob` (for example a `File` from
 * `request.formData()` or `fs.openAsBlob`). An error that `source.read`
 * throws or rejects with passes through unchanged.
 */
export declare function readVideoInfoSource(source: VideoSource | Blob, options?: ReadVideoInfoOptions | null): Promise<VideoInfo>
