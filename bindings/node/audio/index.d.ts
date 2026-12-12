// The public type definitions of @swc/anyfiles-audio. See index.js.

import type { ReadableStream } from 'node:stream/web'

import type { DetectedFormat } from './binding.js'

export { detectPrefixLenSync, detectSync, supportedFormats } from './binding.js'
export type { DetectedFormat } from './binding.js'

/** The identifier of an audio format. */
export type AudioFormat = 'mp3' | 'aac' | 'm4a' | 'flac' | 'wav' | 'aiff' | 'opus' | 'ogg' | 'midi' | 'amr'

/** The `code` of an error of this package. */
export type AudioErrorCode =
  | 'ERR_UNSUPPORTED_FORMAT'
  | 'ERR_AUDIO_DECODE'
  | 'ERR_AUDIO_LIMIT'
  | 'ERR_INVALID_ARG_VALUE'
  | 'ERR_INVALID_ARG_TYPE'

/**
 * An error of this package. The functions do not export a class: check
 * `code` to find the kind of error.
 */
export interface AudioError extends Error {
  code: AudioErrorCode
  /** The format that the error is about, when it is known. */
  format?: AudioFormat
}

/** The operations that are available for a format. */
export interface FormatSupport {
  format: AudioFormat
  mimeType: string
  /** `readAudioInfo` can read files of the format. */
  readInfo: boolean
  /** The tags of files of the format can be written. False for every format today. */
  writeTags: boolean
}

/** The operations that are available for each format that `detect` identifies. */
export declare const formatSupport: readonly Readonly<FormatSupport>[]

/** The default value of `maxTagBytes`: 67108864 (64 MiB). */
export declare const DEFAULT_MAX_TAG_BYTES: number

/** The codec of the audio stream. */
export type AudioCodec =
  | 'mp2'
  | 'mp3'
  | 'aac'
  | 'alac'
  | 'flac'
  | 'vorbis'
  | 'opus'
  | 'speex'
  | 'pcm'
  | 'pcm-float'
  | 'alaw'
  | 'ulaw'
  | 'amr-nb'
  | 'amr-wb'

/**
 * A normalized tag key. The same key has the same meaning in every tag
 * format. The keys are stable.
 */
export type TagKey =
  | 'title'
  | 'artist'
  | 'album'
  | 'album-artist'
  | 'track-number'
  | 'track-total'
  | 'disc-number'
  | 'disc-total'
  | 'date'
  | 'genre'
  | 'composer'
  | 'comment'
  | 'lyrics'
  | 'compilation'
  | 'bpm'
  | 'isrc'
  | 'copyright'
  | 'publisher'
  | 'encoder'

/**
 * Normalized tags: each key that the file has, with all of its values in the
 * order of the file. A future function that writes tags will take this form.
 */
export type AudioTags = { [K in TagKey]?: string[] }

/** The first value of each common tag. A tag that the file does not have is null. */
export interface CommonTags {
  title: string | null
  artist: string | null
  album: string | null
  albumArtist: string | null
  trackNumber: number | null
  trackTotal: number | null
  discNumber: number | null
  discTotal: number | null
  /** The release date, as the file stores it, for example '2024' or '2024-05-01'. */
  date: string | null
  /** The first four digits of `date`. */
  year: number | null
  genre: string | null
  composer: string | null
  comment: string | null
  lyrics: string | null
  compilation: boolean | null
  bpm: number | null
  isrc: string | null
  copyright: string | null
  publisher: string | null
  encoder: string | null
}

/** The type of a picture, from the picture types of ID3v2 and FLAC. */
export type PictureType =
  | 'other'
  | 'file-icon'
  | 'other-file-icon'
  | 'front-cover'
  | 'back-cover'
  | 'leaflet'
  | 'media'
  | 'lead-artist'
  | 'artist'
  | 'conductor'
  | 'band'
  | 'composer'
  | 'lyricist'
  | 'recording-location'
  | 'during-recording'
  | 'during-performance'
  | 'screen-capture'
  | 'bright-colored-fish'
  | 'illustration'
  | 'band-logo'
  | 'publisher-logo'

/** A picture in a tag, for example the front cover. */
export interface Picture {
  pictureType: PictureType
  /** The MIME type. When the tag does not give it, the detected MIME type or ''. */
  mimeType: string
  description: string
  /** The size of the picture data in bytes. */
  size: number
  /** Data for the selected index, or all pictures in 'data' mode without an index. Otherwise null. */
  data: Buffer | null
}

/** The kind of a tag block. */
export type TagBlockKind = 'id3v2' | 'id3v1' | 'ape' | 'vorbis-comment' | 'mp4-ilst' | 'riff-info' | 'aiff-text'

/** A text entry of a tag block, with the key that the format uses, for example 'TIT2' or '©nam'. */
export interface TagEntry {
  key: string
  values: string[]
}

/** A tag block of the file, with its text entries in the order of the file. */
export interface TagBlock {
  kind: TagBlockKind
  /** The version of the tag format, for example '2.4' for ID3v2.4. */
  version: string | null
  entries: TagEntry[]
}

interface AudioInfoBase {
  format: AudioFormat
  mimeType: string
  codec: AudioCodec | null
  /** The duration in seconds. */
  duration: number | null
  /** True when the file stores the duration. False when it is an estimate from the bitrate. */
  durationExact: boolean
  /**
   * The number of samples in each channel. Null when `durationExact` is
   * false, and for a chained Ogg file whose streams have different sample
   * rates.
   */
  sampleFrames: number | null
  /** The sample rate in Hz. */
  sampleRate: number | null
  channels: number | null
  /** The number of bits of each sample, for a lossless codec. */
  bitsPerSample: number | null
  /** The average bitrate in bits per second. */
  bitrate: number | null
  /** The first value of each common tag. */
  common: CommonTags
  /** The normalized tags of every tag block. */
  tags: AudioTags
  /** The pictures of every tag block, in the order of the file. */
  pictures: Picture[]
  /** The tag blocks, in the order of the file. */
  tagBlocks: TagBlock[]
}

/** The info of an MP3 file. */
export interface Mp3Info extends AudioInfoBase {
  format: 'mp3'
  mpegVersion: '1' | '2' | '2.5'
  layer: number
  channelMode: 'stereo' | 'joint-stereo' | 'dual-channel' | 'mono'
  /** The header in the first frame that stores the number of frames. */
  vbrHeader: 'xing' | 'info' | 'vbri' | null
  /** The encoder in the LAME tag, for example 'LAME3.100'. */
  encoder: string | null
}

/** The info of a FLAC file. */
export interface FlacInfo extends AudioInfoBase {
  format: 'flac'
  /** The MD5 hash of the decoded audio in hexadecimal, or null when the encoder did not compute it. */
  md5: string | null
}

/** The info of a format that has no format-specific fields. */
export interface OtherAudioInfo extends AudioInfoBase {
  format: Exclude<AudioFormat, 'mp3' | 'flac'>
}

/** The properties of the audio stream and the tags of an audio file. `format` selects the type. */
export type AudioInfo = Mp3Info | FlacInfo | OtherAudioInfo

export interface ReadAudioInfoOptions {
  /** Accept only these formats. Default: every format that readAudioInfo can read. */
  formats?: readonly AudioFormat[] | null | undefined
  /** Read the tags. When false, skip tags and blocks. Only pictureIndex requests pictures. Default: true. */
  tags?: boolean | null | undefined
  /**
   * 'none' skips pictures. 'info' reads the type, the MIME type, the
   * description, and the size of each picture. 'data' also reads the data.
   * Default: 'info'.
   */
  pictures?: 'none' | 'info' | 'data' | null | undefined
  /** Override pictures and return data only for this zero-based picture index, even with tags: false. */
  pictureIndex?: number | null | undefined
  /**
   * How to find a duration that the file does not store. 'fast' estimates it
   * from the bitrate. 'exact' counts the frames of the whole file. This affects ADTS,
   * AMR, and MP3 without a Xing or VBRI header. Default: 'fast'.
   */
  duration?: 'fast' | 'exact' | null | undefined
  /**
   * The maximum size of a tag block or a picture that the function reads
   * into memory. A larger one fails with ERR_AUDIO_LIMIT. Default:
   * 67108864 (64 MiB).
   */
  maxTagBytes?: number | null | undefined
}

/**
 * Reads the properties of the audio stream and the tags of an audio file on
 * the thread pool. Detects the format with `detect`. Does not decode the
 * audio. When `detect` finds no format, also reads an MP3 file with other
 * data between the ID3v2 tag and the first frame, and an MPEG-4 file with
 * another brand, for example `isom`, that has a sound track and no video
 * track.
 *
 * A tag that is not valid does not make the function fail: the result keeps
 * the entries before the problem. A stream header that is not valid fails
 * with ERR_AUDIO_DECODE.
 */
export declare function readAudioInfo(data: Uint8Array, options?: ReadAudioInfoOptions | null): Promise<AudioInfo>
/** The synchronous form of `readAudioInfo`. */
export declare function readAudioInfoSync(data: Uint8Array, options?: ReadAudioInfoOptions | null): AudioInfo
/**
 * Reads the info of the audio file at `path` on the thread pool. Reads only
 * the byte ranges that it needs: the headers, the tags, and for Ogg files the
 * last page.
 *
 * Rejects with an `Error` whose `code` is the errno name, for example
 * `ENOENT`, when the file cannot be read, and with the error of
 * `readAudioInfo` for a format error.
 */
export declare function readAudioInfoFile(path: string | URL, options?: ReadAudioInfoOptions | null): Promise<AudioInfo>
/** The synchronous form of `readAudioInfoFile`. */
export declare function readAudioInfoFileSync(path: string | URL, options?: ReadAudioInfoOptions | null): AudioInfo

/**
 * Identifies the audio format of `data` from its leading bytes, on the
 * thread pool. Copies only the leading bytes that `detectPrefixLenSync` asks
 * for, so the caller can change `data` after the call.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detect(data: Uint8Array): Promise<DetectedFormat | null>

/**
 * Identifies the audio format of the file at `path` on the thread pool. Reads
 * only the leading bytes that `detectPrefixLenSync` asks for.
 *
 * Returns `null` when the format is not recognized. Rejects with an `Error`
 * whose `code` is the errno name, for example `ENOENT`, when the file cannot
 * be read.
 */
export declare function detectFile(path: string | URL): Promise<DetectedFormat | null>

/**
 * Identifies the audio format of the file at `path`. Reads only the leading
 * bytes that `detectPrefixLenSync` asks for.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detectFileSync(path: string | URL): DetectedFormat | null

/** The result of `detectStream`. */
export interface DetectStreamResult {
  /** True when detection read the entire input. */
  complete: boolean
  /** The format, or `null` when the format is not recognized. */
  result: DetectedFormat | null
  /** A stream that gives all of the bytes of the input. */
  stream: ReadableStream<Uint8Array>
}

/**
 * Identifies the audio format of a stream. Reads chunks until it has the
 * bytes that `detectPrefixLenSync` asks for or the input ends.
 * Complete mode buffers the entire input up to `maxInputBytes`.
 *
 * The returned `stream` gives all of the bytes of the input, including the
 * bytes that the function read. Use it in place of the input stream.
 */
export declare function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<DetectStreamResult>
