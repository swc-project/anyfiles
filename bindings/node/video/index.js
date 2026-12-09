'use strict'

// The public entry point of @swc/anyfiles-video.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')
const {
  BOOLEAN,
  NUMBER,
  STRINGS,
  chunkReader,
  fileFunction,
  fileFunctionSync,
  invalidType,
  isUint8Array,
  normalizeError,
  normalizeOptions,
  streamFunction,
  toPath,
  withStack,
  wrap,
} = require('@swc/anyfiles-utils')

// The native function throws for an argument of a wrong type. An
// asynchronous function always returns a promise, so reject in that case.
module.exports.detect = async function detect(data) {
  return binding.detect(data)
}
module.exports.detectSync = binding.detectSync
module.exports.detectFile = fileFunction(binding.detectFile, binding)
module.exports.detectFileSync = fileFunctionSync(binding.detectFileSync, binding)
module.exports.detectPrefixLenSync = binding.detectPrefixLenSync
module.exports.detectStream = streamFunction(binding.detectPrefixLenSync, binding.detectSync)
module.exports.supportedFormats = binding.supportedFormats
module.exports.formatSupport = Object.freeze(
  binding.listFormatSupport().map((support) => Object.freeze(support)),
)
module.exports.DEFAULT_MAX_HEADER_BYTES = binding.DEFAULT_MAX_HEADER_BYTES
module.exports.DEFAULT_PROBE_SIZE = binding.DEFAULT_PROBE_SIZE

// ---------------------------------------------------------------------------
// Arguments
// ---------------------------------------------------------------------------

const READ_INFO_OPTIONS = {
  formats: STRINGS,
  tags: BOOLEAN,
  chapters: BOOLEAN,
  attachmentData: BOOLEAN,
  firstPackets: BOOLEAN,
  probeSize: NUMBER,
  scan: BOOLEAN,
  maxHeaderBytes: NUMBER,
}

function isAbortSignal(value) {
  return (
    value !== null &&
    typeof value === 'object' &&
    typeof value.aborted === 'boolean' &&
    typeof value.addEventListener === 'function' &&
    typeof value.removeEventListener === 'function'
  )
}

// The options of the asynchronous functions also take `signal`.
const ASYNC_READ_INFO_OPTIONS = {
  ...READ_INFO_OPTIONS,
  signal: { name: 'an instance of AbortSignal', test: isAbortSignal },
}

function checkData(data) {
  if (!isUint8Array(data)) {
    throw invalidType('"data" argument', 'a Uint8Array, for example a Buffer', data)
  }
  return data
}

// A network URL, also as a string. Read it with `readVideoInfoSource`.
const NETWORK_URL = /^https?:\/\//i

function checkPath(path) {
  const href = path instanceof URL ? path.href : path
  if ((path instanceof URL && path.protocol !== 'file:') || (typeof path === 'string' && NETWORK_URL.test(path))) {
    const error = new TypeError(
      `The "path" argument must be a file path or a file: URL. Received ${href}. Read a network URL with readVideoInfoSource.`,
    )
    error.code = 'ERR_INVALID_ARG_VALUE'
    throw error
  }
  return toPath(path, binding)
}

function isBlob(value) {
  return typeof Blob === 'function' && value instanceof Blob
}

function checkSource(source) {
  if (isBlob(source)) return source
  if (source === null || typeof source !== 'object' || typeof source.read !== 'function') {
    throw invalidType('"source" argument', 'a Blob or an object with a read method', source)
  }
  return source
}

// Returns an optional number property of a source.
function sourceNumber(source, key) {
  const value = source[key]
  if (value === undefined || value === null) return undefined
  if (typeof value !== 'number') throw invalidType(`"source.${key}" property`, 'a number', value)
  return value
}

function isStream(value) {
  return (
    value !== null &&
    typeof value === 'object' &&
    (typeof value.getReader === 'function' || typeof value[Symbol.asyncIterator] === 'function')
  )
}

function checkStream(stream) {
  if (!isStream(stream)) {
    throw invalidType('"stream" argument', 'a ReadableStream or an async iterable', stream)
  }
  return stream
}

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

// Makes a plain object from a flat array of keys and values, in the order of
// the entries. A `__proto__` key becomes an own property.
function toTags(list) {
  const tags = {}
  for (let i = 0; i + 1 < list.length; i += 2) {
    const key = list[i]
    if (key === '__proto__') {
      Object.defineProperty(tags, key, { value: list[i + 1], writable: true, enumerable: true, configurable: true })
    } else {
      tags[key] = list[i + 1]
    }
  }
  return tags
}

// Converts milliseconds since the Unix epoch to an ISO 8601 string in UTC.
function toTime(ms) {
  if (ms === null) return null
  const date = new Date(ms)
  return Number.isNaN(date.getTime()) ? null : date.toISOString()
}

// The native stream has the fields of its kind in `fields`. Copy them into
// the stream, so that the stream has the keys of its type in index.d.ts.
function shapeStream(native) {
  const { fields, ...stream } = native
  stream.tags = toTags(stream.tags)
  const kindFields = fields.video || fields.audio
  return kindFields ? Object.assign(stream, kindFields) : stream
}

function shapeChapter(chapter) {
  chapter.tags = toTags(chapter.tags)
  return chapter
}

// The native result has the fields of the container in `mp4` or `matroska`,
// and the positions of the default streams in `video` and `audio`. `video`
// and `audio` become the stream objects of `streams`, not copies.
function shapeInfo(native) {
  const { mp4, matroska, ...info } = native
  info.streams = info.streams.map(shapeStream)
  info.video = info.video === null ? null : (info.streams[info.video] ?? null)
  info.audio = info.audio === null ? null : (info.streams[info.audio] ?? null)
  info.tags = toTags(info.tags)
  info.creationTime = toTime(info.creationTime)
  info.modificationTime = toTime(info.modificationTime)
  info.chapters = info.chapters.map(shapeChapter)
  return Object.assign(info, mp4 || matroska)
}

const shaped = (fn) => (...args) => shapeInfo(fn(...args))

// ---------------------------------------------------------------------------
// Synchronous functions
// ---------------------------------------------------------------------------

module.exports.readVideoInfoSync = wrap(
  shaped(binding.readVideoInfoSync),
  false,
  (args) => {
    checkData(args[0])
  },
  1,
  READ_INFO_OPTIONS,
)
module.exports.readVideoInfoFileSync = wrap(
  shaped(binding.readVideoInfoFileSync),
  false,
  (args) => {
    args[0] = checkPath(args[0])
  },
  1,
  READ_INFO_OPTIONS,
)

// ---------------------------------------------------------------------------
// Asynchronous functions
// ---------------------------------------------------------------------------

// The JavaScript side of the reads of a source. The native code calls
// `callback(request, offset, length)` for each read and waits for the
// reply. `read(offset, length)` returns the bytes or a promise of them.
//
// The first error of a read is kept in `error`: the call rejects with it,
// unchanged.
function sourceReads(read) {
  const pending = new Set()
  let aborted = false
  const reads = {
    failed: false,
    error: undefined,
    callback(request, offset, length) {
      // The native thread can send a read before it sees the interrupt.
      // Fail it here: a read after the abort could never end.
      if (aborted) {
        request.reject()
        return
      }
      pending.add(request)
      new Promise((resolve) => resolve(read(offset, length))).then(
        (data) => {
          if (!pending.delete(request)) return
          if (!isUint8Array(data)) {
            reads.fail(request, invalidType('result of "source.read"', 'a Uint8Array', data))
            return
          }
          // The native code uses only `length` bytes: do not copy the rest.
          request.resolve(data.length > length ? data.subarray(0, length) : data)
        },
        (error) => {
          if (pending.delete(request)) reads.fail(request, error)
        },
      )
    },
    fail(request, error) {
      if (!reads.failed) {
        reads.failed = true
        reads.error = error
      }
      request.reject()
    },
    // Fails the pending reads and the reads that come later, so that the
    // native thread ends.
    abort() {
      aborted = true
      for (const request of pending) request.reject()
      pending.clear()
    },
  }
  return reads
}

// Returns `read(offset, length)` for a forward-only stream. The native code
// reads forward: each `offset` is at or after the end of the previous read.
// The function skips the bytes before `offset`.
function forwardRead(reader) {
  let position = 0
  let chunk = new Uint8Array(0)
  let done = false
  return async (offset, length) => {
    if (offset < position) {
      throw new Error('cannot read backward in a forward-only stream')
    }
    const out = new Uint8Array(length)
    let filled = 0
    while (filled < length) {
      if (chunk.length === 0) {
        if (done) break
        const next = await reader.next()
        if (next.done) {
          done = true
          break
        }
        if (!isUint8Array(next.value)) {
          throw invalidType('chunks of the stream', 'Uint8Array objects', next.value)
        }
        chunk = next.value
        continue
      }
      if (position < offset) {
        const skip = Math.min(offset - position, chunk.length)
        chunk = chunk.subarray(skip)
        position += skip
        continue
      }
      const take = Math.min(length - filled, chunk.length)
      out.set(chunk.subarray(0, take), filled)
      chunk = chunk.subarray(take)
      position += take
      filled += take
    }
    return filled === length ? out : out.subarray(0, filled)
  }
}

// Runs a native read. `start(interrupt)` starts it and returns its promise.
// `reads` is the JavaScript side of the reads of a source, or undefined.
//
// An abort of `signal` rejects with `signal.reason`, and an error of a read
// rejects with that error. Both are not changed. Other errors get the stack
// frames of the call, `site.stack`.
function run(start, signal, site, reads) {
  if (signal !== undefined && signal.aborted) return Promise.reject(signal.reason)
  const interrupt = signal === undefined ? undefined : new binding.Interrupt()
  let promise
  try {
    promise = start(interrupt)
  } catch (error) {
    return Promise.reject(normalizeError(error))
  }
  const settled = promise.then(
    (info) => {
      if (reads !== undefined && reads.failed) throw reads.error
      return shapeInfo(info)
    },
    (error) => {
      if (signal !== undefined && signal.aborted) throw signal.reason
      if (reads !== undefined && reads.failed) throw reads.error
      throw withStack(normalizeError(error), site.stack)
    },
  )
  if (signal === undefined) return settled
  return new Promise((resolve, reject) => {
    const onAbort = () => {
      interrupt.abort()
      if (reads !== undefined) reads.abort()
      reject(signal.reason)
    }
    signal.addEventListener('abort', onAbort, { once: true })
    settled.then(resolve, reject).finally(() => signal.removeEventListener('abort', onAbort))
  })
}

// Makes the asynchronous read function `name`. `check` checks the first
// argument and returns the value that `start(input, options, signal, site)`
// gets. `options` has no `signal`.
function asyncFunction(name, check, start) {
  const fn = function readVideoInfoAsync(input, options) {
    // The native code rejects the promise from the event loop, so the error
    // has no stack frames. Record the frames of the call.
    const site = {}
    Error.captureStackTrace(site, readVideoInfoAsync)
    let signal
    try {
      input = check(input)
      options = normalizeOptions(options, ASYNC_READ_INFO_OPTIONS, 'options')
      if (options !== undefined) {
        signal = options.signal
        delete options.signal
      }
    } catch (error) {
      // An error of the checks, or an error that a getter of the caller
      // threw. Keep it as it is.
      return Promise.reject(error)
    }
    return start(input, options, signal, site)
  }
  Object.defineProperty(fn, 'name', { value: name })
  return fn
}

module.exports.readVideoInfo = asyncFunction('readVideoInfo', checkData, (data, options, signal, site) =>
  run((interrupt) => binding.readVideoInfo(data, options, interrupt), signal, site),
)

module.exports.readVideoInfoFile = asyncFunction('readVideoInfoFile', checkPath, (path, options, signal, site) =>
  run((interrupt) => binding.readVideoInfoFile(path, options, interrupt), signal, site),
)

module.exports.readVideoInfoSource = asyncFunction('readVideoInfoSource', checkSource, (source, options, signal, site) => {
  if (isBlob(source)) {
    const reads = sourceReads((offset, length) =>
      source
        .slice(offset, offset + length)
        .arrayBuffer()
        .then((buffer) => new Uint8Array(buffer)),
    )
    return run(
      (interrupt) => binding.readVideoInfoSource(reads.callback, 'local', source.size, null, options, interrupt),
      signal,
      site,
      reads,
    )
  }
  let size
  let blockSize
  try {
    size = sourceNumber(source, 'size')
    blockSize = sourceNumber(source, 'blockSize')
  } catch (error) {
    return Promise.reject(error)
  }
  const reads = sourceReads((offset, length) => source.read(offset, length))
  return run(
    (interrupt) => binding.readVideoInfoSource(reads.callback, 'remote', size, blockSize, options, interrupt),
    signal,
    site,
    reads,
  )
})

module.exports.readVideoInfoStream = asyncFunction('readVideoInfoStream', checkStream, (stream, options, signal, site) => {
  if (signal !== undefined && signal.aborted) return Promise.reject(signal.reason)
  let reader
  try {
    reader = chunkReader(stream)
  } catch (error) {
    return Promise.reject(error)
  }
  const reads = sourceReads(forwardRead(reader))
  const promise = run(
    (interrupt) => binding.readVideoInfoSource(reads.callback, 'forward', null, null, options, interrupt),
    signal,
    site,
    reads,
  )
  // When the call ends, the rest of the stream is not needed. Cancel a
  // ReadableStream, or call `return()` on the iterator.
  const cancel = () => {
    reader.cancel().catch(() => {})
  }
  promise.then(cancel, cancel)
  return promise
})
