'use strict'

const { mkdtempSync, rmSync } = require('node:fs')
const { open, mkdtemp, rm } = require('node:fs/promises')
const { tmpdir } = require('node:os')
const { join } = require('node:path')
const { ReadableStream } = require('node:stream/web')
const { types } = require('node:util')
const { toPath, invalidType } = require('@swc/anyfiles-utils')
const binding = require('./binding.js')
const positioned = require('./positioned.js')

let scratch
function configureScratch() {
  if (binding.__napiBindingTarget === 'wasm32-wasi' && !scratch) {
    const directory = mkdtempSync(join(tmpdir(), 'anyfiles-wasi-'))
    binding.configureScratchSync(toPath(directory, binding))
    scratch = directory
    process.once('exit', () => rmSync(directory, { recursive: true, force: true }))
  }
}

function failure(code, message, Type = Error) {
  return Object.assign(new Type(message), { code })
}

function uint(name, value) {
  if (typeof value !== 'bigint') throw invalidType(name, 'of type bigint', value)
  if (value < 0n || value > 0xffffffffffffffffn) {
    throw failure('ERR_OUT_OF_RANGE', name + ' is outside the unsigned 64-bit range', RangeError)
  }
  return value
}

function bytes(data) {
  if (!types.isUint8Array(data) || types.isSharedArrayBuffer(data.buffer)) {
    throw invalidType('archive data', 'a Uint8Array with non-shared storage', data)
  }
  return data
}

// A WASI payload may point into shared WebAssembly memory. Return an owned
// chunk so callers can also pass it to APIs that require non-shared input.
function payloadChunk(chunk) {
  return types.isSharedArrayBuffer(chunk.buffer) ? Buffer.from(chunk) : chunk
}

function options(input) {
  const { limits, ...rest } = input
  const result = {}
  const names = {
    format: 'format', tarEncoding: 'tar_encoding', zipEncoding: 'zip_encoding',
    zipCommentEncoding: 'zip_comment_encoding', zipTimestamp: 'zip_timestamp',
    dosTimezone: 'dos_timezone', zipSeparators: 'zip_separators',
  }
  for (const [key, value] of Object.entries(rest)) {
    if (!Object.hasOwn(names, key) || typeof value !== 'string') {
      throw failure('ERR_INVALID_ARG_VALUE', 'invalid archive option ' + key, TypeError)
    }
    result[names[key]] = value
  }
  if (limits !== undefined) {
    result.limits = {}
    for (const [key, value] of Object.entries(limits)) {
      if (key === 'maxEntries') {
        if (!Number.isSafeInteger(value) || value < 0) {
          throw failure('ERR_OUT_OF_RANGE', 'maxEntries must be a nonnegative safe integer', RangeError)
        }
        result.limits.max_entries = value
      } else {
        const name = { maxInputBytes: 'max_input_bytes', maxTotalBytes: 'max_total_bytes', maxEntryBytes: 'max_entry_bytes' }[key]
        if (!name) throw failure('ERR_INVALID_ARG_VALUE', 'unknown limit ' + key, TypeError)
        result.limits[name] = String(uint(key, value))
      }
    }
  }
  return JSON.stringify(result)
}

function metadata(raw, index, entryCount) {
  const z = raw.zip
  return Object.freeze({
    index, entryCount, name: raw.name, kind: raw.kind, size: BigInt(raw.size),
    mtime: raw.mtime === null ? null : new Date(raw.mtime), mode: raw.mode, linkTarget: raw.link_target,
    rawComment: z ? Buffer.from(z.raw_comment) : null, dosAttributes: z?.dos_attributes ?? null,
    compressedSize: z ? BigInt(z.compressed_size) : null, crc32: z?.crc32 ?? null,
    comment: z?.comment ?? null, compression: z ? ({ 0: 'store', 8: 'deflate' }[z.method] ?? String(z.method)) : null,
  })
}

function normalize(error, path) {
  if (error.code === 'ERR_INVALID_ARG_VALUE') return failure(error.code, error.message, TypeError)
  if (error.code === 'ERR_OUT_OF_RANGE') return failure(error.code, error.message, RangeError)
  if (path !== undefined && /^E[A-Z]+$/.test(error.code)) error.path = path
  return error
}

const indexedChunks = new WeakMap()

function openResult(native, limits, release) {
  const root = native
  release ??= () => root.closeSync()
  let references = 1
  function drop() { if (--references === 0) release() }
  function borrow() {
    const r = handle()
    references++
    return openResult(r, limits, drop)
  }
  const [format, entryCount, comment, raw] = JSON.parse(native.infoSync())
  const rawComment = raw === null ? null : Buffer.from(raw)
  let entries
  function handle() {
    if (!native) throw failure('CLOSED', 'archive reader is closed')
    return native
  }
  function index(key) {
    if (typeof key === 'string') return handle().findSync(key)
    return checkedIndex(key)
  }
  function checkedIndex(key) {
    if (!Number.isSafeInteger(key)) throw invalidType('key', 'a member name or integer index', key)
    if (key < 0 || key >= entryCount) throw failure('ENTRY_NOT_FOUND', 'invalid member index')
    return key
  }
  function list(json) {
    return Object.freeze(JSON.parse(json).map((entry, i) => metadata(entry, i, entryCount)))
  }
  function close() {
    if (native) drop()
    native = null
    entries = null
  }
  const reader = {
    format, entryCount, comment, rawComment,
    entrySync(key) {
      const r = handle()
      const i = index(key)
      return entries?.[i] ?? metadata(JSON.parse(r.entrySync(i)), i, entryCount)
    },
    async entry(key) { return reader.entrySync(key) },
    hasSync(key) {
      handle()
      try { index(key); return true } catch (error) {
        if (error.code === 'ENTRY_NOT_FOUND') return false
        throw error
      }
    },
    async has(key) { return reader.hasSync(key) },
    findAllSync(name) {
      if (typeof name !== 'string') throw invalidType('name', 'a string', name)
      return Object.freeze(handle().matchingSync(name).map(i => reader.entrySync(i)))
    },
    async findAll(name) { return reader.findAllSync(name) },
    *iterEntriesSync() {
      handle()
      for (let i = 0; i < entryCount; i++) yield reader.entrySync(i)
    },
    async *iterEntries() { yield* reader.iterEntriesSync() },
    entriesSync() { const r = handle(); return entries ??= list(r.entriesSync()) },
    async entries() {
      const r = handle()
      if (entries) return entries
      const result = list(await r.entries())
      if (native) entries = result
      return result
    },
    readSync(key, { followLinks = false } = {}) { return handle().readSync(index(key), followLinks) },
    async read(key, { followLinks = false } = {}) { return handle().read(index(key), followLinks) },
    verifySync() {
      try { handle().verifySync() } catch (err) {
        if (err.index !== undefined) err.entryName = reader.entriesSync()[err.index].name
        throw err
      }
    },
    async verify() {
      const r = handle()
      try { await r.verify() } catch (err) {
        if (native && err.index !== undefined) err.entryName = (await reader.entries())[err.index].name
        throw err
      }
    },
    chunksSync(key, opts) { return indexedChunks.get(reader)(key, opts) },
    async stream(key, { start = 0n, end, followLinks = false } = {}) {
      let member = await handle().member(index(key), uint('start', start),
        end === undefined ? undefined : uint('end', end), followLinks).catch(err => { throw normalize(err) })
      return new ReadableStream({
        async pull(controller) {
          let chunk
          try { chunk = await member.chunk() } catch (err) { member?.closeSync(); member = null; throw err }
          if (!member) return
          if (chunk.length) controller.enqueue(payloadChunk(chunk))
          else { member.closeSync(); member = null; controller.close() }
        },
        cancel() { member?.closeSync(); member = null },
      })
    },
    async extract(path, opts = {}) {
      const r = borrow()
      const resolve = key => typeof key === 'string' ? root.findSync(key) : checkedIndex(key)
      try { await require('./extract.js').extractIndexed(r, resolve, path, opts, limits) } finally { r.closeSync() }
    },
    extractSync(path, opts = {}) {
      const r = borrow()
      const resolve = key => typeof key === 'string' ? root.findSync(key) : checkedIndex(key)
      try { require('./extract.js').extractIndexedSync(r, resolve, path, opts, limits) } finally { r.closeSync() }
    },
    closeSync: close,
    async close() { close() },
  }
  indexedChunks.set(reader, function *(key, { start = 0n, end, followLinks = false } = {}) {
    const member = handle().memberSync(index(key), uint('start', start),
      end === undefined ? undefined : uint('end', end), followLinks)
    try {
      for (;;) {
        const chunk = member.chunkSync()
        if (!chunk.length) return
        yield payloadChunk(chunk)
      }
    } finally { member.closeSync() }
  })
  return Object.freeze(reader)
}

function openArchiveSync(source, opts = {}) {
  configureScratch()
  const encoded = options(opts)
  const result = native => openResult(native, JSON.parse(encoded).limits)
  let path
  try {
    if (positioned.isFile(source)) return result(positioned.openSync(source, encoded))
    const data = types.isUint8Array(source) ? bytes(source) : undefined
    path = data ? undefined : toPath(source, binding)
    if (path !== undefined && binding.__napiBindingTarget === 'wasm32-wasi') return result(positioned.openPathSync(path, encoded))
    return result(binding.openReaderSync(data, path, encoded))
  } catch (error) { throw normalize(error, path) }
}

async function openArchive(source, opts = {}) {
  configureScratch()
  let path
  const encoded = options(opts)
  const result = native => openResult(native, JSON.parse(encoded).limits)
  try {
    if (types.isUint8Array(source)) return result(await binding.openReader(bytes(source), undefined, encoded))
    if (typeof source === 'string' || source instanceof URL) {
      path = toPath(source, binding)
      if (binding.__napiBindingTarget === 'wasm32-wasi') return result(await positioned.openPath(path, encoded))
      return result(await binding.openReader(undefined, path, encoded))
    }
    if (positioned.isFile(source)) return result(await positioned.open(source, encoded))
    if (typeof source?.readAt === 'function') {
      const reader = result(await positioned.open(source, encoded))
      const asyncOnly = {}
      for (const [key, value] of Object.entries(reader)) if (!key.endsWith('Sync')) asyncOnly[key] = value
      return Object.freeze(asyncOnly)
    }
    if (typeof source?.[Symbol.asyncIterator] !== 'function') {
      throw invalidType('source', 'a path, Uint8Array, or async byte iterable', source)
    }
    const directory = await mkdtemp(join(tmpdir(), 'anyfiles-archive-'))
    try {
      const spool = join(directory, 'input')
      const file = await open(spool, 'wx', 0o600)
      try {
        let size = 0n
        for await (const chunk of source) {
          const data = Buffer.from(bytes(chunk))
          size += BigInt(data.length)
          if (size > (opts.limits?.maxInputBytes ?? 8n << 30n)) throw failure('LIMIT_EXCEEDED', 'archive exceeds the input byte limit')
          let offset = 0
          while (offset < data.length) offset += (await file.write(data, offset, data.length - offset)).bytesWritten
        }
      } finally { await file.close() }
      if (binding.__napiBindingTarget === 'wasm32-wasi') return result(await positioned.openPath(spool, encoded))
      return result(await binding.openReader(undefined, toPath(spool, binding), encoded))
    } finally { await rm(directory, { recursive: true, force: true }) }
  } catch (error) { throw normalize(error, path) }
}

module.exports = { openArchive, openArchiveSync, indexedChunks, configureScratch, metadata, options, normalize, failure, bytes, payloadChunk, uint }
