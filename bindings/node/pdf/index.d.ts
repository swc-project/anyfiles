// The public type definitions of @swc/anyformat-pdf. See index.js.

import type { ReadableStream } from 'node:stream/web'

export { detectVersionSync, isPdfSync } from './binding.js'

/**
 * Returns `true` when `data` starts with a PDF file header, on the thread
 * pool. Copies only the first 1031 bytes, so the caller can change `data`
 * after the call.
 */
export declare function isPdf(data: Uint8Array): Promise<boolean>

/**
 * Reads the version, for example `"1.7"`, from the PDF header of `data`, on
 * the thread pool. Copies only the first 1031 bytes, so the caller can
 * change `data` after the call.
 *
 * Returns `null` when the first 1024 bytes of `data` do not contain a PDF
 * header.
 */
export declare function detectVersion(data: Uint8Array): Promise<string | null>

/**
 * Reads the version, for example `"1.7"`, from the PDF header of the file at
 * `path`, on the thread pool. Reads only the first 1031 bytes.
 *
 * Returns `null` when the first 1024 bytes of the file do not contain a PDF
 * header. Rejects with an `Error` whose `code` is the errno name, for example
 * `ENOENT`, when the file cannot be read.
 */
export declare function detectVersionFile(path: string | URL): Promise<string | null>

/**
 * Reads the version, for example `"1.7"`, from the PDF header of the file at
 * `path`. Reads only the first 1031 bytes.
 *
 * Returns `null` when the first 1024 bytes of the file do not contain a PDF
 * header.
 */
export declare function detectVersionFileSync(path: string | URL): string | null

/**
 * Returns `true` when the file at `path` starts with a PDF file header, on
 * the thread pool. Reads only the first 1031 bytes.
 */
export declare function isPdfFile(path: string | URL): Promise<boolean>

/**
 * Returns `true` when the file at `path` starts with a PDF file header.
 * Reads only the first 1031 bytes.
 */
export declare function isPdfFileSync(path: string | URL): boolean

/** The result of `isPdfStream`. */
export interface IsPdfStreamResult {
  /** `true` when the input starts with a PDF file header. */
  result: boolean
  /** A stream that gives all of the bytes of the input. */
  stream: ReadableStream<Uint8Array>
}

/**
 * Tells if a stream starts with a PDF file header. Reads chunks until it has
 * 1031 bytes or the input ends.
 *
 * The returned `stream` gives all of the bytes of the input, including the
 * bytes that the function read. Use it in place of the input stream.
 */
export declare function isPdfStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
): Promise<IsPdfStreamResult>
