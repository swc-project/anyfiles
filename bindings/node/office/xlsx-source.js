'use strict'

const { Buffer } = require('node:buffer')
const { ReadableStream } = require('node:stream/web')
const { fileURLToPath } = require('node:url')

const STREAM_CHUNK_SIZE = 64 * 1024
const SCAN_BATCH_SIZE = 256
const DEFAULT_MAX_INPUT_BYTES = 512 * 1024 * 1024

function typeError(name, expected) {
  const err = new TypeError(`The "${name}" argument must be ${expected}`)
  err.code = 'ERR_INVALID_ARG_TYPE'
  return err
}

function resolvePath(input, argName) {
  if (typeof input === 'string') return input
  if (input instanceof URL) {
    if (input.protocol !== 'file:') {
      const err = new TypeError(`The "${argName}" URL must be of scheme file`)
      err.code = 'ERR_INVALID_URL_SCHEME'
      throw err
    }
    return fileURLToPath(input)
  }
  throw typeError(argName, 'a string or file URL')
}

function isArrayBufferLike(v) {
  return (
    v instanceof ArrayBuffer ||
    (typeof SharedArrayBuffer !== 'undefined' && v instanceof SharedArrayBuffer)
  )
}

function toUint8ArrayFromSourceSync(source, argName) {
  if (typeof source === 'string' || source instanceof URL) {
    return { kind: 'path', path: resolvePath(source, argName) }
  }
  if (isArrayBufferLike(source)) {
    return { kind: 'bytes', bytes: new Uint8Array(source) }
  }
  if (ArrayBuffer.isView(source)) {
    return {
      kind: 'bytes',
      bytes: new Uint8Array(source.buffer, source.byteOffset, source.byteLength),
    }
  }
  throw typeError(argName, 'a path, URL, ArrayBuffer, or ArrayBufferView')
}

function isReadableStream(v) {
  return v != null && typeof v === 'object' && typeof v.getReader === 'function'
}

function isAsyncIterable(v) {
  return v != null && typeof v === 'object' && typeof v[Symbol.asyncIterator] === 'function'
}

function isBlob(v) {
  return (
    v != null &&
    typeof v === 'object' &&
    typeof v.arrayBuffer === 'function' &&
    typeof v.size === 'number'
  )
}

function limitExceededError(limit) {
  const err = new Error(`input size exceeds maxInputBytes limit of ${limit}`)
  err.code = 'ERR_XLSX_LIMIT'
  return err
}

async function resolveAsyncSource(source, maxInputBytes, argName) {
  const effectiveLimit = maxInputBytes ?? DEFAULT_MAX_INPUT_BYTES
  if (typeof source === 'string' || source instanceof URL) {
    return { kind: 'path', path: resolvePath(source, argName) }
  }
  if (isArrayBufferLike(source)) {
    return { kind: 'bytes', bytes: new Uint8Array(source) }
  }
  if (ArrayBuffer.isView(source)) {
    return {
      kind: 'bytes',
      bytes: new Uint8Array(source.buffer, source.byteOffset, source.byteLength),
    }
  }
  if (isBlob(source)) {
    if (source.size > effectiveLimit) {
      throw limitExceededError(effectiveLimit)
    }
    const ab = await source.arrayBuffer()
    if (ab.byteLength > effectiveLimit) {
      throw limitExceededError(effectiveLimit)
    }
    return { kind: 'bytes', bytes: new Uint8Array(ab) }
  }
  if (isReadableStream(source)) {
    const reader = source.getReader()
    const chunks = []
    let total = 0
    try {
      for (;;) {
        const { done, value } = await reader.read()
        if (done) break
        if (!ArrayBuffer.isView(value)) {
          throw typeError(argName, 'a stream of Uint8Array chunks')
        }
        total += value.byteLength
        if (total > effectiveLimit) {
          await reader.cancel().catch(() => {})
          throw limitExceededError(effectiveLimit)
        }
        chunks.push(new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice())
      }
    } finally {
      try {
        reader.releaseLock()
      } catch {}
    }
    return { kind: 'bytes', bytes: Buffer.concat(chunks, total) }
  }
  if (isAsyncIterable(source)) {
    const chunks = []
    let total = 0
    for await (const value of source) {
      if (!ArrayBuffer.isView(value)) {
        throw typeError(argName, 'an async iterable of Uint8Array chunks')
      }
      total += value.byteLength
      if (total > effectiveLimit) {
        throw limitExceededError(effectiveLimit)
      }
      chunks.push(new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice())
    }
    return { kind: 'bytes', bytes: Buffer.concat(chunks, total) }
  }
  throw typeError(argName, 'a path, URL, ArrayBuffer, ArrayBufferView, Blob, or stream')
}

function bytesToBase64(bytes) {
  if (bytes instanceof Buffer) return bytes.toString('base64')
  if (isArrayBufferLike(bytes)) return Buffer.from(bytes).toString('base64')
  if (ArrayBuffer.isView(bytes)) {
    return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString('base64')
  }
  throw typeError('data', 'a Uint8Array or Buffer')
}

function base64ToUint8Array(b64) {
  const buf = Buffer.from(b64, 'base64')
  return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength)
}

function bytesToReadableStream(buf) {
  let offset = 0
  return new ReadableStream({
    pull(controller) {
      if (offset >= buf.byteLength) {
        controller.close()
        return
      }
      const end = Math.min(offset + STREAM_CHUNK_SIZE, buf.byteLength)
      const slice = new Uint8Array(buf.buffer, buf.byteOffset + offset, end - offset)
      offset = end
      controller.enqueue(slice)
    },
    cancel() {
      offset = buf.byteLength
    },
  })
}

function* bytesToChunkIterator(buf) {
  let offset = 0
  while (offset < buf.byteLength) {
    const end = Math.min(offset + STREAM_CHUNK_SIZE, buf.byteLength)
    yield new Uint8Array(buf.buffer, buf.byteOffset + offset, end - offset)
    offset = end
  }
}

module.exports = {
  STREAM_CHUNK_SIZE,
  SCAN_BATCH_SIZE,
  DEFAULT_MAX_INPUT_BYTES,
  typeError,
  resolvePath,
  isArrayBufferLike,
  toUint8ArrayFromSourceSync,
  resolveAsyncSource,
  bytesToBase64,
  base64ToUint8Array,
  bytesToReadableStream,
  bytesToChunkIterator,
}
