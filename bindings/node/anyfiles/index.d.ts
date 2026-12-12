// The public type definitions of @swc/anyfiles. See index.js.

/// <reference types="node" />

import type { ReadableStream } from 'node:stream/web'

/** A format family. */
export type Family = 'image' | 'audio' | 'video' | 'font' | 'archive' | 'pdf' | 'office'

/** A file format identified by `detect`, with its family. */
export interface DetectedFile {
  /** The family of the format. */
  family: Family
  /**
   * The identifier of the format in its family, for example `"png"`. It is
   * the same as the `format` of the `detect` function of the family. The
   * identifier of PDF files is `"pdf"`.
   */
  format: string
  /** The most common MIME type of the format. */
  mimeType: string
  /**
   * The usual file extensions of the format, without a dot, for example
   * `["jpg", "jpeg"]`. The first extension is the most common one.
   */
  extensions: string[]
}

/** The options of the detection functions. */
export interface DetectOptions {
  /** Limit the detection to these families. Default: every family. */
  families?: readonly Family[] | null
}

/**
 * Identifies the format of `data` from its leading bytes, on the thread pool.
 * Tries the families in the order image, video, audio, font, archive, pdf,
 * office, and returns the first match. Copies the prefix for the thread pool.
 * Checks the XLSX central directory before returning when a ZIP data
 * descriptor stops prefix detection.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detect(data: Uint8Array | import('node:buffer').Blob, options?: DetectOptions | null): Promise<DetectedFile | null>

/** The synchronous form of `detect`. */
export declare function detectSync(data: Uint8Array, options?: DetectOptions | null): DetectedFile | null

/**
 * The prefix length requested by the families in `options.families`.
 * A ZIP data descriptor can require a separate directory check.
 * The value can grow when more bytes are available. The maximum value is
 * 16 MiB. The value is 0 when `options.families` is empty.
 */
export declare function detectPrefixLenSync(data: Uint8Array, options?: DetectOptions | null): number

/**
 * Identifies the format of the file at `path` on the thread pool. Reads the prefix and may check
 * the ZIP central directory.
 *
 * Returns `null` when the format is not recognized. Rejects with an `Error`
 * whose `code` is the errno name, for example `ENOENT`, when the file cannot
 * be read.
 */
export declare function detectFile(path: string | URL, options?: DetectOptions | null): Promise<DetectedFile | null>

/**
 * Identifies the format of the file at `path`. Reads the prefix and may check
 * the ZIP central directory.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detectFileSync(path: string | URL, options?: DetectOptions | null): DetectedFile | null

/** The result of `detectStream`. */
export interface DetectStreamResult {
  /** True when detection read the entire input. */
  complete: boolean
  /** The format, or `null` when the format is not recognized. */
  result: DetectedFile | null
  /** A stream that gives all of the bytes of the input. */
  stream: ReadableStream<Uint8Array>
}

/**
 * Identifies the format of a stream. Reads chunks until it has the bytes
 * that `detectPrefixLenSync` asks for or the input ends.
 * Complete mode buffers the entire input up to `maxInputBytes`.
 *
 * The returned `stream` gives all of the bytes of the input, including the
 * bytes that the function read. Use it in place of the input stream.
 */
export declare function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: DetectOptions & import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<DetectStreamResult>

/**
 * Every format that `detect` can return, grouped by family in the order that
 * `detect` tries the families. The array and its objects are frozen.
 */
export declare const supportedFormats: readonly Readonly<Omit<DetectedFile, 'extensions'> & { extensions: readonly string[] }>[]
