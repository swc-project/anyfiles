// Types that every anyformat Node.js package shares. See index.js.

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

/** Returns true for a `Uint8Array`, for example a `Buffer`. */
export declare function isUint8Array(value: unknown): value is Uint8Array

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

/** The result of a stream function. */
export interface StreamResult<T> {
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
): (stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>) => Promise<StreamResult<T>>
