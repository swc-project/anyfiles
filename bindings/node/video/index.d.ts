// The public type definitions of @swc/anyfiles-video. See index.js.

import type { ReadableStream } from 'node:stream/web'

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
 * Identifies the video format of the file at `path` on the thread pool.
 * Reads only the leading bytes that `detectPrefixLenSync` asks for.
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
  /** True when detection read the entire input. */
  complete: boolean
  /** The format, or `null` when the format is not recognized. */
  result: DetectedFormat | null
  /** A stream that gives all of the bytes of the input. */
  stream: ReadableStream<Uint8Array>
}

/**
 * Identifies the video format of a stream. Reads chunks until it has the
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

/** Movie headers. Durations are seconds. The bitrate includes the container. */
export interface VideoInfo {
  format: 'mp4' | 'mov' | '3gp'
  duration: number | null
  bitrate: number | null
  fastStart: boolean | null
  tracks: VideoTrack[]
}

/** One track in movie order, including non-video tracks. */
export interface VideoTrack {
  id: number
  handler: string
  codec: string | null
  duration: number | null
  language: string | null
  width: number | null
  height: number | null
  displayWidth: number | null
  displayHeight: number | null
  rotation: 0 | 90 | 180 | 270 | null
  frameRate: [number, number] | null
  variableFrameRate: boolean | null
}

/** Copies the input before the worker starts. Use the file variant for large inputs. */
export declare function readVideoInfo(data: Uint8Array): Promise<VideoInfo>
export declare function readVideoInfoSync(data: Uint8Array): VideoInfo
export declare function readVideoInfoFile(path: string | URL): Promise<VideoInfo>
export declare function readVideoInfoFileSync(path: string | URL): VideoInfo
