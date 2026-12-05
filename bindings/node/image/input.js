'use strict'

// The functions that take a file path or a stream. Each family package has a
// copy of this file. Keep the copies equal.

const { isAbsolute, resolve } = require('node:path')
const { ReadableStream } = require('node:stream/web')
const { fileURLToPath } = require('node:url')

const { __napiBindingTarget } = require('./binding.js')

// The WebAssembly build reads files through WASI. WASI resolves a relative
// path against the root directory and not against the working directory of
// the process, so this build gets an absolute path.
const wasi = __napiBindingTarget === 'wasm32-wasi'

// Describes a value for an error message, as Node.js does.
function describe(value) {
  if (value === null) return 'null'
  if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer) {
    return `an instance of ${Object.prototype.toString.call(value).slice(8, -1)}`
  }
  if (Array.isArray(value)) return 'an array'
  if (typeof value === 'object') return 'an object'
  return `type ${typeof value}`
}

function invalidType(name, expected, value) {
  const error = new TypeError(`The ${name} must be ${expected}. Received ${describe(value)}`)
  error.code = 'ERR_INVALID_ARG_TYPE'
  return error
}

function isUint8Array(value) {
  return ArrayBuffer.isView(value) && Object.prototype.toString.call(value) === '[object Uint8Array]'
}

// Converts a path argument to a string. A `URL` must use the `file:` scheme.
function toPath(path) {
  if (typeof path === 'string') {
    // An empty path stays empty, so that it gives ENOENT as in Node.js.
    return wasi && path !== '' && !isAbsolute(path) ? resolve(path) : path
  }
  if (path instanceof URL) return fileURLToPath(path)
  throw invalidType('"path" argument', 'of type string or an instance of URL', path)
}

// Wraps the native function of a synchronous file function.
function fileFunctionSync(fn) {
  return function fileFunctionSync(path) {
    return fn(toPath(path))
  }
}

// Wraps the native function of an asynchronous file function. The function
// always returns a promise.
function fileFunction(fn) {
  return async function fileFunction(path) {
    return fn(toPath(path))
  }
}

// Returns an object that reads the chunks of a ReadableStream or of an async
// iterable, for example a Node.js Readable.
function chunkReader(stream) {
  if (stream !== null && typeof stream === 'object' && typeof stream.getReader === 'function') {
    const reader = stream.getReader()
    return {
      next: () => reader.read(),
      cancel: (reason) => reader.cancel(reason),
    }
  }
  if (stream !== null && typeof stream === 'object' && typeof stream[Symbol.asyncIterator] === 'function') {
    const iterator = stream[Symbol.asyncIterator]()
    return {
      next: () => iterator.next(),
      cancel: async (reason) => {
        if (typeof iterator.return === 'function') await iterator.return(reason)
      },
    }
  }
  throw invalidType('"stream" argument', 'a ReadableStream or an async iterable', stream)
}

function concat(chunks, length) {
  const out = new Uint8Array(length)
  let offset = 0
  for (const chunk of chunks) {
    out.set(chunk, offset)
    offset += chunk.length
  }
  return out
}

// Reads chunks until there are `prefixLen(prefix)` bytes or the input ends.
// `prefixLen` can ask for more bytes when it gets more bytes.
async function readPrefix(reader, prefixLen) {
  let prefix = new Uint8Array(0)
  let need = prefixLen(prefix)
  const chunks = []
  let length = 0
  for (;;) {
    while (length < need) {
      const next = await reader.next()
      if (next.done) return { prefix: concat(chunks, length), done: true }
      const chunk = next.value
      if (!isUint8Array(chunk)) {
        const error = invalidType('chunks of the stream', 'Uint8Array objects', chunk)
        await reader.cancel(error).catch(() => {})
        throw error
      }
      // Copy the chunk: an async iterable can reuse its buffer for the next
      // chunk.
      chunks.push(chunk.slice())
      length += chunk.length
    }
    prefix = concat(chunks, length)
    chunks.length = 0
    chunks.push(prefix)
    const more = prefixLen(prefix)
    if (more <= length) return { prefix, done: false }
    need = more
  }
}

// Returns a ReadableStream that gives `prefix` and then the rest of the
// chunks of `reader`.
function prepend(prefix, reader, done) {
  let prefixSent = prefix.length === 0
  return new ReadableStream({
    async pull(controller) {
      if (!prefixSent) {
        prefixSent = true
        controller.enqueue(prefix)
        return
      }
      if (done) {
        controller.close()
        return
      }
      const next = await reader.next()
      if (next.done) {
        controller.close()
      } else {
        controller.enqueue(next.value)
      }
    },
    cancel(reason) {
      if (!done) return reader.cancel(reason)
    },
  })
}

// Makes a stream function. It reads the prefix that `prefixLen` asks for,
// calls `detect` on it, and returns the result and a stream with all of the
// bytes of the input.
function streamFunction(prefixLen, detect) {
  return async function streamFunction(stream) {
    const reader = chunkReader(stream)
    const { prefix, done } = await readPrefix(reader, prefixLen)
    return { result: detect(prefix), stream: prepend(prefix, reader, done) }
  }
}

module.exports = { fileFunction, fileFunctionSync, streamFunction, toPath }
