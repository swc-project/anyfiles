// Types that every anyfiles Node.js package shares. See index.js.

import type { ReadableStream } from 'node:stream/web'

/** Describes a value for an error message, as Node.js does. */
export declare function describe(value: unknown): string

/**
 * Returns a `TypeError` with the code `ERR_INVALID_ARG_TYPE`. Its message is
 * `The <name> must be <expected>. Received <description of value>`.
 */
export declare function invalidType(name: string, expected: string, value: unknown): TypeError & {
  code: 'ERR_INVALID_ARG_TYPE'
}

/** Check that the first argument is a byte array. Use with `wrap`. */
export declare function checkData(args: unknown[]): void

/** Returns true for a `Uint8Array`, for example a `Buffer`. */
export declare function isUint8Array(value: unknown): value is Uint8Array

/** A value type of an option: its description and its check. */
export interface ValueType {
  readonly name: string
  test(value: unknown): boolean
}

/** A string option. */
export declare const STRING: ValueType
/** A number option. */
export declare const NUMBER: ValueType
/** A boolean option. */
export declare const BOOLEAN: ValueType
/** An option that is an array of strings. */
export declare const STRINGS: ValueType

/**
 * A value of the value type `or`, or an options object of the schema
 * `options`. `required` maps the options that must be present to
 * descriptions of their types.
 */
export interface UnionType {
  readonly or: ValueType
  readonly options: OptionsSchema
  readonly required?: Readonly<Record<string, string>>
}

/** Maps the names of the options of an options object to their types. */
export interface OptionsSchema {
  readonly [name: string]: ValueType | UnionType | OptionsSchema
}

/**
 * Reports an argument of a wrong type as Node.js does: returns a `TypeError`
 * with the code `ERR_INVALID_ARG_TYPE` for a type error of napi-rs. Returns
 * other errors as they are.
 */
export declare function normalizeError(error: unknown): unknown

/**
 * Replaces the stack frames of an `Error` with the frames of `stack`, the
 * `stack` of an object that `Error.captureStackTrace` filled at the call.
 * Returns other values as they are.
 */
export declare function withStack<E>(error: E, stack: string | undefined): E

/**
 * Returns a plain copy of an options object with the options of `schema`.
 * Leaves out an option that is null or undefined. Throws a `TypeError` with
 * the code `ERR_INVALID_ARG_TYPE` for an option of a wrong type. `name`
 * names the object in error messages, for example `options`.
 */
export declare function normalizeOptions(
  options: unknown,
  schema: OptionsSchema,
  name: string,
): Record<string, unknown> | undefined

/**
 * Wraps a native function. `prepare` checks and copies the arguments before
 * the options. `optionsIndex` is the position of the options argument, and
 * `schema` describes it. A truthy `required` makes the options argument
 * required; an object also lists the options that must be present.
 *
 * The returned function reports argument errors as Node.js does. When
 * `isAsync` is true, it always returns a promise, and its errors have the
 * stack frames of the call.
 */
export declare function wrap<F extends (...args: any[]) => any>(
  fn: F,
  isAsync: boolean,
  prepare?: ((args: unknown[]) => void) | null,
  optionsIndex?: number,
  schema?: OptionsSchema | null,
  required?: boolean | Readonly<Record<string, string>>,
): (...args: any[]) => ReturnType<F>

/**
 * The exports of the generated `binding.js` of a package. The generated
 * loader sets `__napiBindingTarget` to the build that it loaded, for example
 * `'wasm32-wasi'` for the WebAssembly build.
 */
export interface Binding {
  readonly __napiBindingTarget?: string
}

/**
 * Converts a path argument to a string. A `URL` must use the `file:` scheme.
 * Throws a `TypeError` with the code `ERR_INVALID_ARG_TYPE` for a value of
 * another type.
 *
 * When `binding` is the WebAssembly build, a relative path becomes absolute,
 * because WASI resolves a relative path against the root directory.
 */
export declare function toPath(path: string | URL, binding?: Binding): string

/**
 * Wraps the native function of a synchronous file function. The returned
 * function converts its path argument with `toPath`. `binding` is the
 * exports of the generated `binding.js` that `fn` comes from.
 */
export declare function fileFunctionSync<T>(
  fn: (path: string) => T,
  binding?: Binding,
): (path: string | URL) => T

/**
 * Wraps the native function of an asynchronous file function. The returned
 * function converts its path argument with `toPath` and always returns a
 * promise. `binding` is the exports of the generated `binding.js` that `fn`
 * comes from.
 */
export declare function fileFunction<T>(
  fn: (path: string) => T | Promise<T>,
  binding?: Binding,
): (path: string | URL) => Promise<T>

/** Reads the chunks of a stream. See `chunkReader`. */
export interface ChunkReader {
  /** Reads the next chunk. */
  next(): Promise<IteratorResult<Uint8Array>>
  /**
   * Cancels a `ReadableStream`, or calls `return` on the iterator of an
   * async iterable. Also releases the lock of the reader.
   */
  cancel(reason?: unknown): Promise<void>
  /** Releases the lock of the reader of a `ReadableStream`. Call it only when no read is pending. */
  release(): void
}

/**
 * Returns an object that reads the chunks of a `ReadableStream` or of an
 * async iterable, for example a Node.js `Readable`. Throws a `TypeError`
 * with the code `ERR_INVALID_ARG_TYPE` for a value of another type. The
 * chunks are not checked.
 */
export declare function chunkReader(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
): ChunkReader

/** Complete detection buffers the input up to the specified byte limit. */
export type StreamDetectionOptions =
  | { mode?: 'prefix'; maxInputBytes?: never }
  | { mode: 'complete'; maxInputBytes: number }

/** The result of a stream function. */
export interface StreamResult<T> {
  /** True if detection read through the end of the input. */
  complete: boolean
  /** The result of `detect` for the prefix of the input. */
  result: T
  /** A stream that gives all of the bytes of the input. */
  stream: ReadableStream<Uint8Array>
}

/**
 * Makes a stream function. The function reads chunks until it has the
 * number of bytes that `prefixLen` asks for or the input ends. `prefixLen`
 * can ask for more bytes when it gets more bytes. Then the function calls
 * `detect` on the prefix.
 */
export declare function streamFunction<T>(
  prefixLen: (prefix: Uint8Array) => number,
  detect: (prefix: Uint8Array) => T,
): (stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>, options?: StreamDetectionOptions | null) => Promise<StreamResult<T>>
