// The public type definitions of @swc/anyfiles-font. See index.js.

import type { ReadableStream } from 'node:stream/web'

import type { DetectedFormat } from './binding.js'

export { detectPrefixLenSync, detectSync, supportedFormats } from './binding.js'
export type { DetectedFormat } from './binding.js'

/**
 * Identifies the font format of `data` from its leading bytes, on the
 * thread pool. Copies only the leading bytes that `detectPrefixLenSync` asks
 * for, so the caller can change `data` after the call.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detect(data: Uint8Array): Promise<DetectedFormat | null>

/**
 * Identifies the font format of the file at `path` on the thread pool. Reads
 * only the leading bytes that `detectPrefixLenSync` asks for.
 *
 * Returns `null` when the format is not recognized. Rejects with an `Error`
 * whose `code` is the errno name, for example `ENOENT`, when the file cannot
 * be read.
 */
export declare function detectFile(path: string | URL): Promise<DetectedFormat | null>

/**
 * Identifies the font format of the file at `path`. Reads only the leading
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
 * Identifies the font format of a stream. Reads chunks until it has the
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

/** Immutable snapshot. Use openFont to construct it. */
export declare class FontFile {
  private constructor()
  readonly format: FontFormat
  readonly faceCount: number
  private readonly _fontFile: unknown
}
export type FontInput = Uint8Array | ArrayBuffer | string | URL
export type FontSource = FontInput | FontFile
export type CmapPolicy = 'unicode' | 'harfbuzz' | 'legacy'
type OwnedBuffer = ReturnType<typeof Buffer.alloc>
export type FontFormat = 'ttf' | 'otf' | 'ttc' | 'woff' | 'woff2'
export type OutputFormat = 'sfnt' | 'woff' | 'woff2'
export type Outline = 'glyf' | 'cff' | 'cff2'
export type FaceSelector = number | string
/** Inclusive Unicode scalar endpoints. */
export type UnicodeRange = readonly [number, number]
export type AxisSetting = number | { min?: number, max?: number, default?: number }
export interface NominalGlyph {
  readonly variation: 'default' | 'alternate' | 'unsupported' | null
  readonly id: number | null
  readonly name: string | null
  readonly advanceWidth: number | null
  readonly codePoints: readonly number[]
}
export interface LayoutRecord {
  readonly table: "GSUB" | "GPOS"
  readonly script: string
  readonly language: string | null
  readonly requiredFeature: string | null
  readonly features: readonly string[]
}
export interface FontPalette {
  readonly index: number
  readonly flags: number
  readonly nameId: number | null
  readonly colors: readonly number[]
  readonly entryNameIds: readonly (number | null)[]
}
export interface StatAxis {
  readonly ordering: number
  readonly nameId: number
  readonly tag: string
}
export interface StatCoordinate {
  readonly axisIndex: number
  readonly value: number
}
export interface StatValue {
  readonly format: number
  readonly nameId: number
  readonly flags: number
  readonly coordinates: readonly StatCoordinate[]
  readonly rangeMin: number | null
  readonly rangeMax: number | null
  readonly linkedValue: number | null
}
export interface FontStat {
  readonly fallbackNameId: number | null
  readonly axes: readonly StatAxis[]
  readonly values: readonly StatValue[]
}
export interface FontFace {
  readonly legacyFamilyName: string | null
  readonly legacySubfamilyName: string | null
  readonly index: number
  readonly postscriptName: string | null
  readonly familyName: string | null
  readonly subfamilyName: string | null
}
export interface NameRecord {
  readonly nameId: number
  readonly platformId: number
  readonly encodingId: number
  readonly languageId: number
  readonly language: string | null
  readonly value: string | null
}
export interface FontAxis {
  readonly tag: string
  readonly nameId: number
  readonly name: string | null
  readonly min: number
  readonly default: number
  readonly max: number
  readonly hidden: boolean
}
export interface FontInstance {
  readonly name: string | null
  readonly nameId: number
  readonly postscriptName: string | null
  readonly coordinates: Readonly<Record<string, number>>
}
export interface FontInfo {
  readonly bestFamilyName: string | null
  readonly bestSubfamilyName: string | null
  readonly bestFullName: string | null
  readonly typoAscent: number | null
  readonly typoDescent: number | null
  readonly typoLineGap: number | null
  readonly winAscent: number | null
  readonly winDescent: number | null
  readonly fsSelection: number | null
  readonly familyClass: number | null
  readonly fixedPitch: boolean | null
  readonly useTypoMetrics: boolean | null
  readonly panose: readonly number[] | null
  readonly effectiveAscent: number
  readonly effectiveDescent: number
  readonly effectiveLineGap: number
  readonly fontRevision: number
  readonly created: bigint
  readonly modified: bigint
  readonly designLanguages: readonly string[]
  readonly supportedLanguages: readonly string[]
  readonly layout: readonly LayoutRecord[]
  readonly stat: FontStat | null
  readonly palettes: readonly FontPalette[]
  readonly face: FontFace
  readonly format: FontFormat
  readonly outline: Outline | null
  readonly fullName: string | null
  readonly version: string | null
  readonly copyright: string | null
  readonly names: readonly NameRecord[]
  readonly unitsPerEm: number
  readonly numGlyphs: number
  readonly ascent: number
  readonly descent: number
  readonly lineGap: number
  readonly underlinePosition: number | null
  readonly underlineThickness: number | null
  readonly italicAngle: number | null
  readonly capHeight: number | null
  readonly xHeight: number | null
  readonly bbox: readonly [number, number, number, number]
  readonly weightClass: number | null
  readonly widthClass: number | null
  readonly italic: boolean
  readonly embeddingFlags: number | null
  readonly axes: readonly FontAxis[]
  readonly instances: readonly FontInstance[]
  readonly features: readonly string[]
  readonly tables: readonly string[]
}
export interface VariationCoverage {
  readonly selector: number
  readonly ranges: readonly UnicodeRange[]
}
export interface FontCoverage {
  readonly ranges: readonly UnicodeRange[]
  readonly variations: readonly VariationCoverage[]
}
export interface FontCoveragePlan {
  readonly ranges: readonly UnicodeRange[]
  readonly unicodeRange: string | null
  readonly missingCodePoints: readonly number[]
  readonly fallbackText: string
}
/** Split text by nominal coverage. Does not shape text or resolve variation sequences. */
export declare function planFontCoverage(source: FontSource, options: FaceOptions & { readonly text: string }): Promise<FontCoveragePlan>
/** The synchronous form of planFontCoverage. */
export declare function planFontCoverageSync(source: FontSource, options: FaceOptions & { readonly text: string }): FontCoveragePlan
export interface GlyphReadOptions extends FaceOptions {
  readonly text?: string
  readonly resolveVariations?: boolean
}
export interface FaceOptions {
  readonly cmap?: CmapPolicy
  readonly face?: FaceSelector
}
export interface ReadOptions {
  readonly featureLanguage?: string
  readonly featureScript?: string
  readonly includePalettes?: boolean
  readonly face?: FaceSelector
  readonly language?: string
}
export interface ConvertOptions {
  /** Compression effort for WOFF2 output, from 0 to 11. Default: 8. */
  readonly woff2Quality?: number
  /** Keep all faces (the default), or set false to extract face zero. Do not combine with face. */
  readonly collection?: boolean
  readonly format: OutputFormat
  readonly face?: FaceSelector
}
export interface SubsetOptions {
  /** Compression effort for WOFF2 output, from 0 to 11. Default: 8. */
  readonly woff2Quality?: number
  readonly nameLanguageIds?: readonly number[]
  readonly downgradeCff2?: boolean
  readonly updateInstanceNames?: boolean
  readonly allVariationSequences?: boolean
  readonly bidiClosure?: boolean
  readonly legacyNames?: boolean
  readonly cmap?: CmapPolicy
  readonly face?: FaceSelector
  readonly format?: OutputFormat
  readonly text?: string
  readonly ranges?: readonly UnicodeRange[]
  readonly glyphIds?: readonly number[]
  readonly glyphNames?: readonly string[]
  readonly allGlyphs?: boolean
  readonly features?: readonly string[]
  readonly scripts?: readonly string[]
  readonly axes?: Readonly<Record<string, AxisSetting>>
  readonly retainGlyphIds?: boolean
  readonly retainGlyphNames?: boolean
  readonly hinting?: boolean
  readonly notdefOutline?: boolean
  readonly layoutClosure?: boolean
  readonly nameIds?: readonly number[]
  readonly dropTables?: readonly string[]
  readonly missingUnicode?: 'ignore' | 'error'
  readonly missingGlyph?: 'ignore' | 'error'
}
/** Snapshot one font source for repeated calls. Runs on the thread pool. */
export declare function openFont(source: FontInput): Promise<FontFile>
/** Snapshot one font source for repeated calls. Blocks the caller. */
export declare function openFontSync(source: FontInput): FontFile
/** Read nominal glyph identities, names, Unicode values and advances. Runs on the thread pool. */
export declare function readFontGlyphs(source: FontSource, options?: GlyphReadOptions): Promise<readonly NominalGlyph[]>
/** Read nominal glyph identities, names, Unicode values and advances. Blocks the caller. */
export declare function readFontGlyphsSync(source: FontSource, options?: GlyphReadOptions): readonly NominalGlyph[]
/** List faces in collection order with localized family and style. Runs on the thread pool. */
export declare function listFontFaces(source: FontSource, options?: { language?: string }): Promise<readonly FontFace[]>
/** List faces in collection order with localized family and style. Blocks the caller. */
export declare function listFontFacesSync(source: FontSource, options?: { language?: string }): readonly FontFace[]
/** Read metadata for one face. Runs on the thread pool. */
export declare function readFontInfo(source: FontSource, options?: ReadOptions): Promise<FontInfo>
/** Read metadata for one face. Blocks the caller. */
export declare function readFontInfoSync(source: FontSource, options?: ReadOptions): FontInfo
/** Read nominal Unicode and variation-sequence coverage for one face. Runs on the thread pool. */
export declare function readFontCoverage(source: FontSource, options?: FaceOptions): Promise<FontCoverage>
/** Read nominal Unicode and variation-sequence coverage for one face. Blocks the caller. */
export declare function readFontCoverageSync(source: FontSource, options?: FaceOptions): FontCoverage
/** Write one complete face or repackage an entire collection. Runs on the thread pool. */
export declare function convertFont(source: FontSource, options: ConvertOptions): Promise<OwnedBuffer>
/** Write one complete face or repackage an entire collection. Blocks the caller. */
export declare function convertFontSync(source: FontSource, options: ConvertOptions): OwnedBuffer
/** Build a deployable single-face font from a union of selectors. Runs on the thread pool. */
export declare function subsetFont(source: FontSource, options: SubsetOptions): Promise<OwnedBuffer>
/** Build a deployable single-face font from a union of selectors. Blocks the caller. */
export declare function subsetFontSync(source: FontSource, options: SubsetOptions): OwnedBuffer
