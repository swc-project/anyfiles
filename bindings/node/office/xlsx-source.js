'use strict'

const { Buffer } = require('node:buffer')
const { closeSync, mkdtempSync, openSync, writeFileSync } = require('node:fs')
const { mkdtemp, open, rm } = require('node:fs/promises')
const { tmpdir } = require('node:os')
const { join } = require('node:path')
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

// Checks one limit of `options.limits`. The native decoder ignores a value
// that is not a non-negative integer below 2^64, and JSON turns Infinity and
// NaN into null, so a limit that JavaScript compares must be valid before the
// native code sees it. Returns the value, or undefined when it is not set.
function checkLimit(name, value) {
  if (value === undefined || value === null) return undefined
  const path = `"options.limits.${name}" property`
  if (typeof value !== 'number') {
    const err = new TypeError(`The ${path} must be a non-negative integer. Received type ${typeof value}`)
    err.code = 'ERR_INVALID_ARG_TYPE'
    throw err
  }
  if (!Number.isInteger(value) || value < 0 || value >= 2 ** 64) {
    const err = new RangeError(`The ${path} must be a non-negative integer below 2 ** 64. Received ${value}`)
    err.code = 'ERR_OUT_OF_RANGE'
    throw err
  }
  return value
}

// Checks the limits of the options of the XLSX readers and scanners before
// any input is read.
function checkLimits(limits) {
  if (limits === undefined || limits === null || typeof limits !== 'object') return
  for (const name of ['maxInputBytes', 'maxExpandedBytes', 'maxCells']) checkLimit(name, limits[name])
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

// Pass byte views to the native snapshot before the first await. Only blobs
// and streams need asynchronous resolution.
function immediateSource(source, argName) {
  if (isBlob(source) || isReadableStream(source) || isAsyncIterable(source)) return null
  return toUint8ArrayFromSourceSync(source, argName)
}

// Open the native reader before unlinking its temporary input. Scanners keep
// the opened file handle, not a path that needs to be reopened on each batch.
async function openSource(source, options, optsJson, fromFile, fromBytes, argName = 'source') {
  const direct = immediateSource(source, argName)
  if (direct) return direct.kind === 'path' ? fromFile(direct.path, optsJson) : fromBytes(direct.bytes, optsJson)
  const limit = checkLimit('maxInputBytes', options?.limits?.maxInputBytes) ?? DEFAULT_MAX_INPUT_BYTES
  const mode = options?.spool ?? 'auto'
  const blob = isBlob(source)
  if (blob) {
    if (source.size > limit) throw limitExceededError(limit)
    if (typeof source.stream !== 'function') {
      const data = await source.arrayBuffer()
      if (data.byteLength > limit) throw limitExceededError(limit)
      return fromBytes(new Uint8Array(data), optsJson)
    }
    source = source.stream()
  }
  const reader = isReadableStream(source) ? source.getReader() : null
  // Forward the read promise directly. Yielding through an async generator
  // lets a producer overwrite a reused view before we can copy it.
  const input = reader ? {
    [Symbol.asyncIterator]() {
      return {
        next: () => reader.read(),
        async return() { await reader.cancel().catch(() => {}); return { done: true } },
      }
    },
  } : source
  const chunks = []
  let total = 0
  let directory, path, file, fd
  function closeWriter() {
    if (fd !== undefined) {
      const opened = fd
      fd = undefined
      closeSync(opened)
    } else if (file) {
      const opened = file
      file = undefined
      return opened.close()
    }
  }
  try {
    for await (const value of input) {
      if (!ArrayBuffer.isView(value)) throw typeError(argName, 'a stream of Uint8Array chunks')
      total += value.byteLength
      if (total > limit) throw limitExceededError(limit)
      if (!value.byteLength) continue
      const view = new Uint8Array(value.buffer, value.byteOffset, value.byteLength)
      const spill = mode === 'disk' || (mode === 'auto' && total > 4 * 1024 * 1024)
      if (!spill) {
        chunks.push(view.slice())
        continue
      }
      // A Web Stream can prefetch into the same backing buffer while we
      // await I/O. Keep the next read pending without buffering unbounded
      // writes. Blob streams and async iterators can use async backpressure.
      if (reader && !blob) {
        if (fd === undefined) {
          directory = mkdtempSync(join(tmpdir(), 'anyfiles-xlsx-'))
          path = join(directory, 'input')
          fd = openSync(path, 'wx', 0o600)
          for (const prefix of chunks) writeFileSync(fd, prefix)
          chunks.length = 0
        }
        writeFileSync(fd, view)
      } else {
        const chunk = view.slice()
        if (!file) {
          directory = await mkdtemp(join(tmpdir(), 'anyfiles-xlsx-'))
          path = join(directory, 'input')
          file = await open(path, 'wx', 0o600)
          for (const prefix of chunks) await file.writeFile(prefix)
          chunks.length = 0
        }
        await file.writeFile(chunk)
      }
    }
    if (!path) return fromBytes(Buffer.concat(chunks, total), optsJson)
    await closeWriter()
    return await fromFile(path, optsJson)
  } finally {
    reader?.releaseLock()
    try {
      await closeWriter()
    } finally {
      if (directory) await rm(directory, { recursive: true, force: true })
    }
  }
}

// Embedded images need bytes, not a seekable workbook reader.
function resolveAsyncSource(source, maxInputBytes, argName) {
  return openSource(source, { spool: 'memory', limits: { maxInputBytes } }, null,
    path => ({ kind: 'path', path }), bytes => ({ kind: 'bytes', bytes }), argName)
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
  checkLimits,
  resolvePath,
  isArrayBufferLike,
  toUint8ArrayFromSourceSync,
  immediateSource,
  resolveAsyncSource,
  openSource,
  bytesToBase64,
  base64ToUint8Array,
  bytesToReadableStream,
  bytesToChunkIterator,
}
