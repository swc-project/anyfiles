'use strict'

// Helpers for the functions that take a file path or a stream.

const { isAbsolute, resolve } = require('node:path')
const { ReadableStream } = require('node:stream/web')
const { fileURLToPath } = require('node:url')

const { invalidType, isUint8Array } = require('./args.js')

// Returns true when `binding`, the exports of the generated `binding.js`, is
// the WebAssembly build.
function isWasi(binding) {
  return binding !== undefined && binding.__napiBindingTarget === 'wasm32-wasi'
}

// Converts a path argument to a string. A `URL` must use the `file:` scheme.
//
// The WebAssembly build reads files through WASI. WASI resolves a relative
// path against the root directory and not against the working directory of
// the process. When `binding` is the WebAssembly build, a relative path
// becomes absolute.
function toPath(path, binding) {
  if (typeof path === 'string') {
    // An empty path stays empty, so that it gives ENOENT as in Node.js.
    return isWasi(binding) && path !== '' && !isAbsolute(path) ? resolve(path) : path
  }
  if (path instanceof URL) return fileURLToPath(path)
  throw invalidType('"path" argument', 'of type string or an instance of URL', path)
}

// Wraps the native function of a synchronous file function. `binding` is
// the exports of the generated `binding.js` that `fn` comes from.
function fileFunctionSync(fn, binding) {
  return function fileFunctionSync(path) {
    return fn(toPath(path, binding))
  }
}

// Wraps the native function of an asynchronous file function. The function
// always returns a promise. `binding` is the exports of the generated
// `binding.js` that `fn` comes from.
function fileFunction(fn, binding) {
  return async function fileFunction(path) {
    return fn(toPath(path, binding))
  }
}

// Returns an object that reads the chunks of a ReadableStream or of an async
// iterable, for example a Node.js Readable.
//
// `release` releases the lock of the reader of a ReadableStream, so that the
// caller can use the stream again, for example to cancel it. `cancel` also
// releases the lock. Call `release` only when no read is pending.
function chunkReader(stream) {
  if (stream !== null && typeof stream === 'object' && typeof stream.getReader === 'function') {
    const reader = stream.getReader()
    return {
      next: () => reader.read(),
      cancel: async (reason) => {
        try {
          await reader.cancel(reason)
        } finally {
          reader.releaseLock()
        }
      },
      release: () => reader.releaseLock(),
    }
  }
  if (stream !== null && typeof stream === 'object' && typeof stream[Symbol.asyncIterator] === 'function') {
    const iterator = stream[Symbol.asyncIterator]()
    return {
      next: () => iterator.next(),
      cancel: async (reason) => {
        if (typeof iterator.return === 'function') await iterator.return(reason)
      },
      release: () => {},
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
      // chunk. `Buffer#slice` does not copy, so do not use `chunk.slice()`.
      chunks.push(new Uint8Array(chunk))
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
      let next
      try {
        next = await reader.next()
      } catch (error) {
        reader.release()
        throw error
      }
      if (next.done) {
        reader.release()
        controller.close()
      } else {
        if (!isUint8Array(next.value)) {
          const error = invalidType('chunks of the stream', 'Uint8Array objects', next.value)
          await reader.cancel(error).catch(() => {})
          throw error
        }
        // The producer can reuse this storage on the next pull.
        controller.enqueue(new Uint8Array(next.value))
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
    const { prefix, done } = await readPrefix(reader, prefixLen).catch((error) => {
      reader.release()
      throw error
    })
    // The input ended: the returned stream does not read it again.
    if (done) reader.release()
    return { result: detect(prefix), stream: prepend(prefix, reader, done) }
  }
}

module.exports = { chunkReader, fileFunction, fileFunctionSync, streamFunction, toPath }
