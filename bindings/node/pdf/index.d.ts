// The public type definitions of @swc/anyformat-pdf. See index.js.

/// <reference types="node" />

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

/** The `code` of an error of the page functions. */
export type PdfErrorCode =
  | 'ERR_PDF_PARSE'
  | 'ERR_PDF_PASSWORD'
  | 'ERR_PDF_UNSUPPORTED'
  | 'ERR_PDF_PAGE_INDEX'
  | 'ERR_INVALID_ARG_VALUE'
  | 'ERR_INVALID_ARG_TYPE'
  | 'ERR_INVALID_URL_SCHEME'

/**
 * An error of this package. The functions do not export a class: check
 * `code` to find the kind of error.
 */
export interface PdfError extends Error {
  code: PdfErrorCode
  /**
   * The index of the input in `mergePdfs` that caused the error, also for
   * ERR_INVALID_URL_SCHEME and argument errors of one input.
   */
  input?: number
  /**
   * ERR_PDF_PAGE_INDEX: the page index as the caller gave it, not
   * normalized (`selectPages(data, -20)` on 15 pages gives -20). From
   * `parsePageRanges`, the index that the text gives (`"r20"` gives -20).
   */
  page?: number
  /** ERR_PDF_PAGE_INDEX: the number of pages of the document. */
  pageCount?: number
}

/**
 * The error for a file path that cannot be read. `code` is the errno name,
 * for example `ENOENT`, or `ERR_IO` for an error that has no errno name.
 */
export interface PdfFileError extends Error {
  code: string
  /** The path of the file. */
  path: string
  /** The index of the input in `mergePdfs` whose file cannot be read. */
  input?: number
}

/**
 * A PDF file: its bytes, or the path of the file. A string is a path, not
 * the content of a file or a URL. A string that starts with `%PDF`, `JVBER`
 * (base64 of `%PDF`), `data:`, `http://`, or `https://` fails with
 * ERR_INVALID_ARG_VALUE and a hint: `Buffer.from(text, 'base64')` for base64,
 * `Buffer.from(text.slice(text.indexOf(',') + 1), 'base64')` for a data URI,
 * and `new Uint8Array(await (await fetch(url)).arrayBuffer())` for a URL. To
 * pass a path that starts with one of these prefixes, write `./` in front of
 * it or pass `pathToFileURL(path)`. A `URL` must use the `file:` scheme;
 * another scheme fails with ERR_INVALID_URL_SCHEME, as in `fs.readFile`.
 */
export type PdfSource = Uint8Array | ArrayBuffer | string | URL

/**
 * A range of 0-based page indices with the rules of a Python slice: `start`
 * is included and `end` is excluded. A negative value counts from the end:
 * -1 is the last page. `null` and `undefined` mean the default. `step` must
 * not be 0. Defaults: `step` is 1. With a positive step, `start` is 0 and
 * `end` is the page count. With a negative step, `start` is the last page and
 * `end` is before the first page, so `{ step: -1 }` selects all pages in
 * reverse order. Values outside the document are clamped, as in Python.
 */
export interface PageRange {
  /**
   * An integer, `Infinity`, or `-Infinity` (clamped). NaN or a finite
   * non-integer fails with ERR_INVALID_ARG_VALUE.
   */
  start?: number | null | undefined
  /** As `start`. */
  end?: number | null | undefined
  /**
   * A non-zero finite integer. 0, NaN, a non-integer, or an infinite step
   * fails with ERR_INVALID_ARG_VALUE.
   */
  step?: number | null | undefined
}

/**
 * Selects pages in a given order. A number is a 0-based page index, an
 * integer; a negative index counts from the end. NaN, a non-integer, or an
 * infinite index fails with ERR_INVALID_ARG_VALUE. An array concatenates its items. A
 * page can occur more than once. `{}` selects all pages.
 */
export type PageSelection = number | PageRange | readonly (number | PageRange)[]

export interface ParsePageRangesOptions {
  /**
   * The page count of the document, an integer from 0 to 2^20. Another
   * value fails with ERR_INVALID_ARG_VALUE. With it, the function also
   * accepts the items that need the page count, and it fails with
   * ERR_PDF_PAGE_INDEX for a page number larger than the page count.
   * Default: null.
   */
  pageCount?: number | null | undefined
}

/**
 * Parses a page selection that a person typed, with 1-based page numbers, for
 * example `"1-3, 5, 8-"`, to a 0-based selection:
 * `[{ start: 0, end: 3 }, 4, { start: 7 }]`. The grammar is in "Page
 * selection text" of the API documentation. It reads the page-range text of print dialogs, PDFium,
 * pdf-merger-js, and qpdf; qpdf text has its qpdf meaning. Throws
 * ERR_INVALID_ARG_VALUE for a text that is not valid, and for a text that
 * needs `pageCount` when `pageCount` is not given.
 */
export declare function parsePageRanges(text: string, options: ParsePageRangesOptions & { pageCount: number }): number[]
export declare function parsePageRanges(text: string, options?: ParsePageRangesOptions | null): (number | PageRange)[]

/**
 * A password to open an encrypted PDF. See "Encryption" in the API
 * documentation for the encoding.
 */
export type PdfPassword = string | Uint8Array

/** A rectangle in PDF user space. `x` and `y` are the lower-left corner. */
export interface PdfRect {
  x: number
  y: number
  width: number
  height: number
}

/**
 * The boxes and the rotation of a page. The boxes are in user space units,
 * before rotation, with inherited values resolved. See "Page boxes" in the
 * API documentation for missing and invalid boxes.
 */
export interface PdfPageInfo {
  /**
   * The width of the page as a viewer shows it, in points (1/72 inch): the
   * width of `cropBox` times `userUnit`, or its height times `userUnit` when
   * `rotation` is 90 or 270. It is not the media box width.
   */
  width: number
  /** The height of the page as a viewer shows it, in points. See `width`. */
  height: number
  /** The clockwise rotation of the page: 0, 90, 180, or 270. */
  rotation: 0 | 90 | 180 | 270
  /** The media box. */
  mediaBox: PdfRect
  /** The crop box, intersected with the media box. Default: the media box. */
  cropBox: PdfRect
  /** The bleed box, intersected with the media box. Default: the crop box. */
  bleedBox: PdfRect
  /** The trim box, intersected with the media box. Default: the crop box. */
  trimBox: PdfRect
  /** The art box, intersected with the media box. Default: the crop box. */
  artBox: PdfRect
  /** The size of a user space unit in points. Default: 1. */
  userUnit: number
  /**
   * The boxes that the page, or a `/Pages` node above it, defines with a
   * valid value, in this order: 'media', 'crop', 'bleed', 'trim', 'art'. A
   * box that is not in the list has its default value. Use it to find out,
   * for example, whether a page has a trim box (PDF/X).
   */
  definedBoxes: readonly ('media' | 'crop' | 'bleed' | 'trim' | 'art')[]
}

/** The result of `readPdfInfo`. */
export interface PdfInfo {
  /** The version of the PDF header, for example "1.7". */
  version: string
  /** The number of pages: `pages.length`. */
  pageCount: number
  /**
   * true when the file has an encryption dictionary, also when the empty
   * password opens it (a file with only an owner password).
   */
  encrypted: boolean
  /**
   * true when the parser had to reconstruct the cross-reference table,
   * because the file is damaged.
   */
  repaired: boolean
  /**
   * One item for each page, in page order, from a walk of the page tree.
   * `pages.length` is the page count that every page function uses; the
   * `/Count` entries of the file are not used.
   */
  pages: PdfPageInfo[]
}

export interface ReadPdfInfoOptions {
  /** The password of an encrypted file. Default: the empty password. */
  password?: PdfPassword | null | undefined
}

/**
 * Reads the version, the page count, and the boxes and rotations of the
 * pages. Rejects with ERR_PDF_PASSWORD when the password, or the empty
 * password, does not open the file.
 */
export declare function readPdfInfo(data: PdfSource, options?: ReadPdfInfoOptions | null): Promise<PdfInfo>
/** The synchronous form of `readPdfInfo`. */
export declare function readPdfInfoSync(data: PdfSource, options?: ReadPdfInfoOptions | null): PdfInfo
