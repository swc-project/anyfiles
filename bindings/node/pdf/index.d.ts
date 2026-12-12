// The public type definitions of @swc/anyfiles-pdf. See index.js.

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

export interface DetectedFormat { format: 'pdf', mimeType: 'application/pdf' }
export declare function supportedFormats(): 'pdf'[]
export declare function detectPrefixLenSync(data: Uint8Array): number
export declare function detect(data: Uint8Array): Promise<DetectedFormat | null>
export declare function detectSync(data: Uint8Array): DetectedFormat | null
export declare function detectFile(path: string | URL): Promise<DetectedFormat | null>
export declare function detectFileSync(path: string | URL): DetectedFormat | null
export type DetectStreamResult = Omit<IsPdfStreamResult, 'result'> & { result: DetectedFormat | null }
export type DetectVersionStreamResult = Omit<IsPdfStreamResult, 'result'> & { result: string | null }
export declare function detectStream(...args: Parameters<typeof isPdfStream>): Promise<DetectStreamResult>
export declare function detectVersionStream(...args: Parameters<typeof isPdfStream>): Promise<DetectVersionStreamResult>

/** The result of `isPdfStream`. */
export interface IsPdfStreamResult {
  /** True when detection read the entire input. */
  complete: boolean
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
  options?: import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<IsPdfStreamResult>

/**
 * A Buffer that this package returns. It is backed by an ArrayBuffer, never a
 * SharedArrayBuffer.
 */
type OwnedBuffer = ReturnType<typeof Buffer.alloc>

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

/** The pages of one input of `mergePdfs`. */
export interface PdfPart {
  /** The PDF file. */
  data: PdfSource
  /** The pages to copy, in order. Default: all pages. */
  pages?: PageSelection | null | undefined
  /** An angle in degrees, clockwise, a multiple of 90. Default: 0. */
  rotate?: number | null | undefined
  /**
   * 'add' turns each copied page by `rotate` in addition to its current
   * rotation. 'set' sets the rotation of each copied page to `rotate`.
   * Default: 'add'.
   */
  rotateMode?: 'add' | 'set' | null | undefined
  /**
   * The password of `data`. It applies to every part with the same source,
   * so give it once. Default: the password that another part with the same
   * source gives, or the empty password when no part gives one. `null` and
   * `undefined` do not conflict with a password; two parts of one source with
   * two different passwords fail with ERR_INVALID_ARG_VALUE.
   */
  password?: PdfPassword | null | undefined
  /**
   * Add an outline item (bookmark) with this title that points at the first
   * copied page of this part. The outline items of `data` that are copied
   * with this part become its children. Default: null.
   */
  outline?: string | null | undefined
  /**
   * Copy the outline items of `data` with this part. Default: the `outlines`
   * option of `mergePdfs`; a value set here overrides the option. For the
   * base document, only the value of `inputs[base]` counts: false removes
   * the base document's outline; on the other parts of the base document it
   * has no effect.
   */
  outlines?: boolean | null | undefined
  /**
   * true: this part is a separate copy of its source. Its outline items,
   * links, named destinations, and form fields refer to its own pages, as if
   * it came from another file. The file is still read and parsed once, and
   * the content streams and resources are still shared.
   * false: parts with the same source share one copy of the outline and
   * the named destinations, and links point at the first occurrence of a
   * page; the form widgets of later occurrences follow `formFields` (see
   * "Repeated sources" in the API documentation). Default: false.
   */
  separate?: boolean | null | undefined
}

/** An input of `mergePdfs`: all pages of a file, or the pages of a part. */
export type PdfInput = PdfSource | PdfPart

/** The options of each function that writes a PDF file. */
export interface PdfWriteOptions {
  /**
   * Write the objects in compressed object streams and the cross-reference
   * table as a stream (PDF 1.5). false writes a classic cross-reference
   * table. Default: with a base document, as the base document does (so a
   * PDF/A-1 file stays without object streams); without a base document,
   * true; false when `version` is lower than "1.5".
   */
  objectStreams?: boolean | null | undefined
  /**
   * The version in the header of the output, for example "1.7". Default: the
   * highest version of the inputs, and at least "1.5" when the output has
   * object streams. A version lower than "1.5" together with
   * `objectStreams: true` fails with ERR_INVALID_ARG_VALUE.
   */
  version?: string | null | undefined
}

/** The options of each function that copies pages to a new page list. */
export interface PdfCopyOptions extends PdfWriteOptions {
  /**
   * The default of `PdfPart.outlines`: copy the outline items that point at
   * copied pages. A part that sets its own `outlines` overrides it, also
   * `inputs[base]`. false, with no part that sets true: the output has no
   * outline items from the inputs, also with a base document; only the
   * `outline` items of the parts. Default: true.
   */
  outlines?: boolean | null | undefined
  /**
   * true: each page keeps the label that it had in a labeled input. false:
   * the output has no page labels, also with a base document. Default: true.
   */
  pageLabels?: boolean | null | undefined
  /**
   * What to do when a copied form field has the same full name as a field
   * from another input, or from another copy of the same page. 'rename' adds
   * `_2`, `_3`, and so on to the name of the later top-level field, so that
   * the fields keep separate values. 'join' makes the fields one field with
   * the value of the first field. Default: 'rename'.
   */
  formFields?: 'rename' | 'join' | null | undefined
}

export interface MergePdfsOptions extends PdfCopyOptions {
  /**
   * The index in `inputs` of the base document. The output keeps all of the
   * document-level data of the base document, as `selectPages` does, and
   * adds the pages of the other inputs to it. `inputs[base]` is always part of
   * the base document. When it is not `separate`, every other part with the
   * same source that is not `separate` is part of it too; when it is
   * `separate`, no other part is. The base document brings all of its
   * document-level data, also its embedded files, JavaScript, open action,
   * and structure tree; no option copies only its Info and XMP. A negative index counts from the end, as in Python.
   * An index that is not in `inputs` fails with ERR_INVALID_ARG_VALUE. null
   * makes a new document that has only the data that belongs to the copied
   * pages. Default: null.
   */
  base?: number | null | undefined
}

/**
 * Copies the pages of the inputs, in order, to a new PDF file. The function
 * copies the input buffers before it starts, so the caller can change them
 * after the call.
 */
export declare function mergePdfs(inputs: readonly PdfInput[], options?: MergePdfsOptions | null): Promise<OwnedBuffer>
/** The synchronous form of `mergePdfs`. */
export declare function mergePdfsSync(inputs: readonly PdfInput[], options?: MergePdfsOptions | null): OwnedBuffer

export interface SelectPagesOptions extends PdfCopyOptions {
  /** The password of `data`. Default: the empty password. */
  password?: PdfPassword | null | undefined
}

/**
 * Makes a copy of the document with only the selected pages, in the order of
 * the selection. Use it to extract, reorder, reverse, or duplicate pages. The
 * output keeps all document-level data. `selectPages(data, pages)` is the
 * same as `mergePdfs([{ data, pages }], { base: 0 })`.
 */
export declare function selectPages(data: PdfSource, pages: PageSelection, options?: SelectPagesOptions | null): Promise<OwnedBuffer>
/** The synchronous form of `selectPages`. */
export declare function selectPagesSync(data: PdfSource, pages: PageSelection, options?: SelectPagesOptions | null): OwnedBuffer

/** Select pages from one-based range text, resolving the page count in the same read. */
export declare function selectPageRanges(data: PdfSource, text: string, options?: SelectPagesOptions | null): Promise<OwnedBuffer>
/** The synchronous form of `selectPageRanges`. */
export declare function selectPageRangesSync(data: PdfSource, text: string, options?: SelectPagesOptions | null): OwnedBuffer

export interface RemovePagesOptions extends PdfWriteOptions {
  /** The password of `data`. Default: the empty password. */
  password?: PdfPassword | null | undefined
}

/**
 * Removes the selected pages. The other pages keep their order and their
 * page labels. The output keeps all document-level data.
 */
export declare function removePages(data: PdfSource, pages: PageSelection, options?: RemovePagesOptions | null): Promise<OwnedBuffer>
/** The synchronous form of `removePages`. */
export declare function removePagesSync(data: PdfSource, pages: PageSelection, options?: RemovePagesOptions | null): OwnedBuffer

export interface SplitPdfOptions extends PdfCopyOptions {
  /**
   * One output file for each selection. Each selection must select one page
   * or more. Default: one file for each page.
   */
  ranges?: readonly PageSelection[] | null | undefined
  /**
   * One output file for each `every` pages, in order. The last file can have
   * fewer pages. Do not set it together with `ranges`.
   */
  every?: number | null | undefined
  /** The password of `data`. Default: the empty password. */
  password?: PdfPassword | null | undefined
  /**
   * true: each output is `selectPages` of the input, with all of its
   * document-level data, embedded files too, so each output repeats them.
   * false: each output is a new document with only the data that belongs to
   * its pages, as `mergePdfs` without `base` makes. Default: false.
   */
  documentData?: boolean | null | undefined
}

/** Splits a PDF file into new PDF files. */
export declare function splitPdf(data: PdfSource, options?: SplitPdfOptions | null): Promise<OwnedBuffer[]>
/** The synchronous form of `splitPdf`. */
export declare function splitPdfSync(data: PdfSource, options?: SplitPdfOptions | null): OwnedBuffer[]

/**
 * The angles of `rotatePages`: one angle for the pages of `options.pages`; a
 * map from a page index to the angle of that page; or an array whose item `i`
 * is the angle of page `i` (`null`, `undefined`, and holes leave a page
 * unchanged). A key of a `Record` that is not an integer fails with
 * ERR_INVALID_ARG_VALUE; for a pdf-lib `degrees()` object the message says
 * to pass its `angle`. An angle that is not a number fails with
 * ERR_INVALID_ARG_TYPE.
 */
export type PageAngles =
  | number
  | readonly (number | null | undefined)[]
  | Readonly<Record<number, number>>
  | ReadonlyMap<number, number>

export interface RotatePagesOptions extends PdfWriteOptions {
  /**
   * The pages to rotate when `angles` is a number. A page that the selection
   * gives twice is rotated once. Default: all pages. Must not be set when
   * `angles` is a map or an array.
   */
  pages?: PageSelection | null | undefined
  /**
   * 'add' turns each page by its angle in addition to its current rotation.
   * 'set' sets the rotation of each page to its angle. Default: 'add'.
   */
  mode?: 'add' | 'set' | null | undefined
  /** The password of `data`. Default: the empty password. */
  password?: PdfPassword | null | undefined
}

/**
 * Rotates pages clockwise. Each angle is in degrees and a multiple of 90.
 * Changes only the rotation attribute of the pages, not their content. The
 * output keeps all document-level data.
 */
export declare function rotatePages(data: PdfSource, angles: number, options?: RotatePagesOptions | null): Promise<OwnedBuffer>
export declare function rotatePages(
  data: PdfSource,
  angles: Exclude<PageAngles, number>,
  options?: (RotatePagesOptions & { pages?: null | undefined }) | null,
): Promise<OwnedBuffer>
/** For a value of the union type `PageAngles`; `pages` must not be set. */
export declare function rotatePages(
  data: PdfSource,
  angles: PageAngles,
  options?: (RotatePagesOptions & { pages?: null | undefined }) | null,
): Promise<OwnedBuffer>
/** The synchronous form of `rotatePages`. */
export declare function rotatePagesSync(data: PdfSource, angles: number, options?: RotatePagesOptions | null): OwnedBuffer
export declare function rotatePagesSync(
  data: PdfSource,
  angles: Exclude<PageAngles, number>,
  options?: (RotatePagesOptions & { pages?: null | undefined }) | null,
): OwnedBuffer
export declare function rotatePagesSync(
  data: PdfSource,
  angles: PageAngles,
  options?: (RotatePagesOptions & { pages?: null | undefined }) | null,
): OwnedBuffer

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

/** Document properties and the page count without per-page geometry. Dates are PDF text. */
export interface PdfSummary {
  version: string
  pageCount: number
  encrypted: boolean
  repaired: boolean
  title: string | null
  author: string | null
  subject: string | null
  keywords: string | null
  creator: string | null
  producer: string | null
  creationDate: string | null
  modDate: string | null
}
export declare function readPdfSummary(data: PdfSource, options?: ReadPdfInfoOptions | null): Promise<PdfSummary>
export declare function readPdfSummarySync(data: PdfSource, options?: ReadPdfInfoOptions | null): PdfSummary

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
