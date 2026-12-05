// The public type definitions of @swc/anyformat. See index.js.

/** A format family. */
export type Family = 'image' | 'audio' | 'video' | 'font' | 'pdf' | 'office'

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

/** The options of `detect` and `detectSync`. */
export interface DetectOptions {
  /** Limit the detection to these families. Default: every family. */
  families?: readonly Family[] | null
}

/**
 * Identifies the format of `data` from its leading bytes, on the thread pool.
 * Tries the families in the order image, video, audio, font, pdf, office, and
 * returns the first match. Copies only the leading bytes that the families
 * need, so the caller can change `data` after the call.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detect(data: Uint8Array, options?: DetectOptions | null): Promise<DetectedFile | null>

/** The synchronous form of `detect`. */
export declare function detectSync(data: Uint8Array, options?: DetectOptions | null): DetectedFile | null

/**
 * Every format that `detect` can return, grouped by family in the order that
 * `detect` tries the families. The array and its objects are frozen.
 */
export declare const supportedFormats: readonly Readonly<DetectedFile>[]
