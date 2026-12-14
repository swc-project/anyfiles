// The public type definitions of @swc/anyfiles-archive. See index.js.

import type { ReadableStream } from 'node:stream/web'

import type { DetectedFormat } from './binding.js'

export { detectPrefixLenSync, detectSync, supportedFormats } from './binding.js'
export type { DetectedFormat } from './binding.js'

/**
 * Identifies the archive format of `data`. Copies the prefix for the thread
 * pool. When a ZIP data descriptor stops prefix detection, copies the whole
 * input, so that the thread pool can check the central directory.
 *
 * Returns `null` when the format is not recognized.
 */
export declare function detect(data: Uint8Array): Promise<DetectedFormat | null>

/**
 * Identifies the archive format of the file at `path` on the thread pool. Reads the prefix and may check
 * the ZIP central directory.
 *
 * Returns `null` when the format is not recognized. Rejects with an `Error`
 * whose `code` is the errno name, for example `ENOENT`, when the file cannot
 * be read.
 */
export declare function detectFile(path: string | URL): Promise<DetectedFormat | null>

/**
 * Identifies the archive format of the file at `path`. Reads the prefix and may check
 * the ZIP central directory.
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
 * Identifies the archive format of a stream. Reads chunks until it has the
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

import type { Buffer } from 'node:buffer'
export type ArchiveFormat = 'zip' | 'tar' | 'tar.gz'
export type ArchivePath = string | URL
export type ArchiveChunks = AsyncIterable<Uint8Array> | ReadableStream<Uint8Array>
export type EntryKind = 'file' | 'directory' | 'symlink' | 'hardlink' | 'other'
export interface ArchiveEntry {
  /** Total members when known, including duplicate names. */
  readonly entryCount: number | null
  readonly index: number
  readonly name: string
  readonly kind: EntryKind
  readonly size: bigint
  readonly mtime: Date | null
  readonly mode: number | null
  readonly linkTarget: string | null
  readonly rawComment: Uint8Array | null
  readonly dosAttributes: number | null
  readonly compressedSize: bigint | null
  readonly crc32: number | null
  readonly comment: string | null
  readonly compression: string | null
}
export interface ArchiveLimits {
  maxEntries?: number
  maxInputBytes?: bigint
  maxEntryBytes?: bigint
  maxTotalBytes?: bigint
}
export interface OpenOptions {
  format?: ArchiveFormat
  limits?: ArchiveLimits
  tarEncoding?: string
  zipEncoding?: string
  zipCommentEncoding?: string
  zipTimestamp?: 'auto' | 'dos'
  dosTimezone?: 'utc' | 'local'
  zipSeparators?: 'strict' | 'windows'
}
export type EntryKey = number | string
export interface RangeSource {
  readonly size: bigint
  readAt(offset: bigint, length: number): Promise<Uint8Array>
}
export type AsyncArchiveReader = Omit<ArchiveReader, `${string}Sync`>
export type LocalSource = Uint8Array | ArchivePath | import('node:fs/promises').FileHandle
export type ArchiveSource = LocalSource | ArchiveChunks | RangeSource
export function openArchive(source: LocalSource | ArchiveChunks, options?: OpenOptions): Promise<ArchiveReader>
export function openArchive(source: ArchiveSource, options?: OpenOptions): Promise<AsyncArchiveReader>
export function openArchiveSync(source: LocalSource, options?: OpenOptions): ArchiveReader
/** Per-entry indexes and transformed file bytes. Use one report per extraction. */
export class ExtractionReport {
  readonly written: readonly number[]
  readonly skipped: readonly number[]
  readonly failed: readonly number[]
  readonly deferred: readonly number[]
  readonly bytesWritten: bigint
}
export interface ExtractOptions {
  report?: ExtractionReport
  transform?: (entry: ArchiveEntry, input: ReadableStream<Uint8Array>) => ArchiveChunks | Promise<ArchiveChunks>
  entries?: readonly EntryKey[]
  stripComponents?: number
  ifExists?: 'error' | 'replace' | 'skip' | 'keep-newer'
  mapEntry?: (entry: ArchiveEntry) => { name?: string, mode?: number } | false
  links?: 'reject' | 'skip' | 'safe'
  permissions?: 'archive' | 'default' | 'executable'
  preserveMtime?: boolean
}
export type SyncExtractOptions = Omit<ExtractOptions, 'transform'> & {
  transform?: (entry: ArchiveEntry, input: Iterable<Uint8Array>) => Iterable<Uint8Array>
}
/** Extract the input directly. Select or rename individual entries with mapEntry. */
export function extractArchive(source: ArchiveSource, destination: ArchivePath,
  options?: OpenOptions & Omit<ExtractOptions, 'entries'>): Promise<void>
export function extractArchiveSync(source: LocalSource | Iterable<Uint8Array>, destination: ArchivePath,
  options?: OpenOptions & Omit<SyncExtractOptions, 'entries'>): void
export interface MemberOptions { followLinks?: boolean }
export interface RangeOptions extends MemberOptions { start?: bigint, end?: bigint }
export interface ArchiveReader {
  readonly entryCount: number
  readonly format: ArchiveFormat
  readonly comment: string | null
  readonly rawComment: Uint8Array | null
  /** Look up one index or the last member with this name. */
  entry(key: EntryKey): Promise<ArchiveEntry>
  entrySync(key: EntryKey): ArchiveEntry
  has(key: EntryKey): Promise<boolean>
  hasSync(key: EntryKey): boolean
  findAll(name: string): Promise<readonly ArchiveEntry[]>
  findAllSync(name: string): readonly ArchiveEntry[]
  /** Convert one record at a time while the reader is open. */
  iterEntries(): AsyncIterableIterator<ArchiveEntry>
  iterEntriesSync(): IterableIterator<ArchiveEntry>
  /** Return metadata in archive order, including duplicates. */
  entries(): Promise<readonly ArchiveEntry[]>
  entriesSync(): readonly ArchiveEntry[]
  /** Read one file. A numeric key is its zero-based index. */
  read(key: EntryKey, options?: MemberOptions): Promise<Buffer>
  readSync(key: EntryKey, options?: MemberOptions): Buffer
  /** Read a half-open byte range. The first iteration opens the member. */
  chunksSync(key: EntryKey, options?: RangeOptions): IterableIterator<Uint8Array>
  /** Open a bounded-memory file stream. */
  stream(key: EntryKey, options?: RangeOptions): Promise<ReadableStream<Uint8Array>>
  /** Check all supported members to EOF. Throw on the first failure. */
  verify(): Promise<void>
  verifySync(): void
  /** Keep destination directories in place for the entire extraction. */
  extract(destination: ArchivePath, options?: ExtractOptions): Promise<void>
  extractSync(destination: ArchivePath, options?: SyncExtractOptions): void
  close(): Promise<void>
  closeSync(): void
}
export type ArchiveErrorCode = 'UNSUPPORTED_FORMAT' | 'UNSUPPORTED_FEATURE' | 'INVALID_ARCHIVE' | 'INTEGRITY' | 'LIMIT_EXCEEDED' | 'ENTRY_NOT_FOUND' | 'WRONG_ENTRY_KIND' | 'UNSAFE_PATH' | 'CLOSED'
export interface ArchiveError extends Error { code: ArchiveErrorCode, index?: number, entryName?: string }

export interface EntryMetadata {
  mode?: number
  mtime?: Date
  comment?: string | Uint8Array
  dosAttributes?: number
  level?: number
  compression?: 'store' | 'deflate'
}
export type TreeFilter = (name: string, kind: EntryKind) => boolean
export type WriteEntry = EntryMetadata & (
  | { name?: string, from: AsyncArchiveReader, key: EntryKey }
  | { name: string, data: Uint8Array | ArchiveChunks, size?: bigint }
  | { name: string, produce: (sink: import('node:stream').Writable) => Promise<void>, size?: bigint }
  | { name: string, path: ArchivePath, recursive?: boolean, followLinks?: boolean, filter?: TreeFilter }
  | { name: string, kind: 'directory' }
  | { name: string, kind: 'symlink' | 'hardlink', target: string }
)
export type SyncWriteEntry = Exclude<WriteEntry, { data: unknown } | { from: unknown } | { produce: unknown }> |
  (EntryMetadata & { name?: string, from: ArchiveReader, key: EntryKey }) |
  (EntryMetadata & { name: string, produce: (sink: { write(chunk: Uint8Array): void }) => void, size?: bigint }) |
  (EntryMetadata & { name: string, data: Uint8Array, size?: bigint })
export interface CreateOptions {
  format: ArchiveFormat
  level?: number
  comment?: string | Uint8Array
  tarEncoding?: string
  zipEncoding?: string
  onProgress?: (name: string, consumed: bigint, size: bigint | null) => void
  onEntry?: (entry: ArchiveEntry) => void
  reproducible?: boolean
  limits?: ArchiveLimits
  zip64?: 'auto' | 'always'
  zipDataDescriptors?: 'auto' | 'never'
}
export type ArchiveEntries = Iterable<WriteEntry> | AsyncIterable<WriteEntry>
/** Return a complete archive in memory. */
export function createArchive(entries: ArchiveEntries, options: CreateOptions): Promise<Buffer>
export function createArchiveSync(entries: Iterable<SyncWriteEntry>, options: CreateOptions): Buffer
/** Publish to a file only after the writer finishes. */
export function createArchiveFile(path: ArchivePath, entries: ArchiveEntries, options: CreateOptions & { exclusive?: boolean }): Promise<void>
export function createArchiveFileSync(path: ArchivePath, entries: Iterable<SyncWriteEntry>, options: CreateOptions & { exclusive?: boolean }): void
/** Produce archive bytes with downstream backpressure. */
export function createArchiveStream(entries: ArchiveEntries, options: CreateOptions): Promise<ReadableStream<Uint8Array>>
export function createArchiveStreamSync(entries: Iterable<SyncWriteEntry>, options: CreateOptions): IterableIterator<Uint8Array>
/** Inspect the layout before streaming a fixed entry list. */
export interface PreparedArchive {
  readonly contentLength: bigint | null
  readonly lastModified: Date | null
  stream(): Promise<ReadableStream<Uint8Array>>
}
export function prepareArchive(entries: ArchiveEntries, options: CreateOptions): Promise<PreparedArchive>
/** Process entries one at a time. The current file's stream is valid until advance. */
export interface ScannedEntry extends ArchiveEntry { stream(): Promise<ReadableStream<Uint8Array>> }
export interface ScanCursor extends AsyncIterableIterator<ScannedEntry> {
  readonly entryCount: number | null
}
export function scanArchive(source: ArchiveSource, options?: OpenOptions): Promise<ScanCursor>
/** Iterate directly on the calling thread. Close an unfinished cursor with return(). */
export interface SyncScannedEntry extends ArchiveEntry { chunksSync(): IterableIterator<Uint8Array> }
export interface SyncScanCursor extends IterableIterator<SyncScannedEntry> {
  readonly entryCount: number | null
}
export function scanArchiveSync(source: LocalSource | Iterable<Uint8Array>, options?: OpenOptions): SyncScanCursor
