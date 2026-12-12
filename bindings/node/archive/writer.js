'use strict'

const fs = require('node:fs')
const fsp = require('node:fs/promises')
const { dirname, join } = require('node:path')
const { tmpdir } = require('node:os')
const { PassThrough } = require('node:stream')
const { ReadableStream } = require('node:stream/web')
const { types } = require('node:util')
const { toPath } = require('@swc/anyfiles-utils')
const binding = require('./binding.js')
const { indexedChunks, configureScratch, metadata, options, normalize, failure, bytes, uint } = require('./reader.js')

function snapshot(entry) {
  return { ...entry, ...(entry.mtime instanceof Date ? { mtime: new Date(entry.mtime.getTime()) } : {}),
    ...(types.isUint8Array(entry.data) ? { data: Buffer.from(bytes(entry.data)) } : {}),
    ...(types.isUint8Array(entry.comment) ? { comment: Buffer.from(bytes(entry.comment)) } : {}) }
}

function capture(entries) {
  return Array.isArray(entries) ? entries.map(snapshot) : entries
}

function settings(opts) {
  const { format, level, comment, reproducible, zip64, zipDataDescriptors, zipEncoding, tarEncoding, limits } = opts
  if ((format === 'zip' && tarEncoding !== undefined) ||
      (format !== 'zip' && [zip64, zipDataDescriptors, zipEncoding].some(v => v !== undefined))) {
    throw failure('ERR_INVALID_ARG_VALUE', 'encoding or ZIP option does not apply to this format', TypeError)
  }
  return JSON.stringify({ format, level, comment: types.isUint8Array(comment) ? Array.from(bytes(comment)) : comment,
    reproducible, zip64, zip_data_descriptors: zipDataDescriptors, encoding: format === 'zip' ? zipEncoding : tarEncoding,
    limits: JSON.parse(options(limits === undefined ? {} : { limits })).limits })
}

function header(entry) {
  const { name, kind = 'file', target, size, data, mtime, mode, level, comment, compression, dosAttributes } = entry
  const length = size === undefined && types.isUint8Array(data) ? BigInt(data.length) : size
  if (mtime !== undefined && (!(mtime instanceof Date) || !Number.isFinite(mtime.getTime()))) throw new TypeError('mtime must be a valid Date')
  if (compression !== undefined && compression !== 'store' && compression !== 'deflate') throw new TypeError('invalid compression')
  return { name, kind, target, size: length === undefined ? undefined : String(uint('size', length)),
    mtime: mtime?.getTime(), mode, level, method: compression === undefined ? undefined : compression === 'store' ? 0 : 8,
    comment: types.isUint8Array(comment) ? Array.from(bytes(comment)) : comment, dos_attributes: dosAttributes }
}

function *walk(entry, path, state, parents) {
  const { sync, hardlinks } = state
  const statFn = entry.followLinks ? 'stat' : 'lstat'
  const info = yield sync ? fs[statFn + 'Sync'](path, { bigint: true }) : fsp[statFn](path, { bigint: true })
  if (state.excluded && info.isDirectory() && (info.ino !== 0n
    ? info.dev === state.excluded.dev && info.ino === state.excluded.ino
    : (yield sync ? fs.realpathSync(path) : fsp.realpath(path)) === state.excluded.path)) return
  const kind = info.isDirectory() ? 'directory' : info.isFile() ? 'file' : info.isSymbolicLink() ? 'symlink' : 'other'
  if (entry.filter && !entry.filter(entry.name, kind)) return
  const id = String(info.dev) + '/' + info.ino
  const common = { ...entry, path: undefined, mode: entry.mode ?? Number(info.mode & 0o7777n),
    mtime: entry.mtime ?? new Date(Number(info.mtimeMs)) }
  if (kind === 'directory') {
    if (parents.has(id)) throw failure('UNSAFE_PATH', 'directory cycle')
    if (entry.name !== '.') yield { entry: { ...common, kind } }
    if (entry.recursive !== false) {
      const children = yield sync ? fs.readdirSync(path) : fsp.readdir(path)
      const ancestors = new Set(parents).add(id)
      for (const child of children.sort()) {
        const name = entry.name === '.' ? child : entry.name.replace(/\/+$/, '') + '/' + child
        yield *walk({ name, filter: entry.filter, followLinks: entry.followLinks }, join(path, child), state, ancestors)
      }
    }
  } else if (kind === 'symlink') {
    const target = yield sync ? fs.readlinkSync(path) : fsp.readlink(path)
    yield { entry: { ...common, kind, target } }
  } else if (kind === 'file') {
    const track = hardlinks && !entry.followLinks && info.nlink > 1n && info.ino !== 0n
    if (track && hardlinks.has(id) && hardlinks.get(id) !== entry.name) {
      yield { entry: { ...common, kind: 'hardlink', target: hardlinks.get(id) } }
    } else {
      if (track) hardlinks.set(id, entry.name)
      yield { entry: { ...common, size: info.size, file: path, info } }
    }
  } else throw failure('UNSUPPORTED_FEATURE', 'unsupported filesystem entry')
}

function *expand(entries, opts, sync, excluded) {
  const hardlinks = opts.format === 'zip' ? null : new Map()
  const iterator = !sync && entries[Symbol.asyncIterator] ? entries[Symbol.asyncIterator]() : entries[Symbol.iterator]()
  try {
    for (;;) {
      const next = yield iterator.next()
      if (next.done) return
      const entry = snapshot(next.value)
      if (['data', 'kind', 'produce', 'from', 'path'].filter(k => entry[k] !== undefined).length !== 1) {
        throw new TypeError('supply exactly one archive entry source')
      }
      if (entry.path !== undefined) {
        yield *walk(entry, toPath(entry.path), { sync, hardlinks, excluded }, new Set())
      } else if (entry.from) {
        const list = yield sync ? entry.from.entriesSync() : entry.from.entries()
        const item = typeof entry.key === 'number' ? list[entry.key] : list.findLast(e => e.name === entry.key)
        if (!item) throw failure('ENTRY_NOT_FOUND', 'copy source member is missing')
        yield { entry: { name: item.name, mode: item.mode ?? undefined, mtime: item.mtime ?? undefined,
          ...(opts.format === 'zip' ? { comment: item.rawComment ?? undefined, dosAttributes: item.dosAttributes ?? undefined } : {}),
          ...entry, kind: item.kind, size: item.size, target: item.linkTarget ?? undefined } }
      } else yield { entry }
    }
  } finally { if (iterator.return) yield iterator.return() }
}

function *fileChunks(path, expected) {
  const fd = fs.openSync(path, 'r')
  try {
    checkStat(fs.fstatSync(fd, { bigint: true }), expected)
    const buf = Buffer.alloc(65536)
    for (;;) {
      const n = fs.readSync(fd, buf)
      if (!n) return
      yield buf.subarray(0, n)
    }
  } finally { fs.closeSync(fd) }
}

function checkStat(actual, expected) {
  if (expected && ['dev', 'ino', 'size', 'mtimeNs'].some(key => actual[key] !== expected[key])) {
    throw failure('ERR_INVALID_ARG_VALUE', 'file changed after its entry was prepared')
  }
}

async function *asyncFile(path, expected) {
  const handle = await fsp.open(path)
  try {
    checkStat(await handle.stat({ bigint: true }), expected)
    yield *handle.createReadStream({ autoClose: false })
  } finally { await handle.close() }
}

function *syncProducer(produce, limit) {
  const directory = fs.mkdtempSync(join(tmpdir(), 'anyfiles-member-'))
  try {
    const path = join(directory, 'data')
    const fd = fs.openSync(path, 'wx', 0o600)
    let size = 0n
    let active = true
    try {
      const result = produce({ write(chunk) {
        if (!active) throw failure('CLOSED', 'producer sink is closed')
        bytes(chunk)
        size += BigInt(chunk.length)
        if (size > limit) throw failure('LIMIT_EXCEEDED', 'producer exceeds its byte limit')
        let offset = 0
        while (offset < chunk.length) offset += fs.writeSync(fd, chunk, offset, chunk.length - offset)
      } })
      if (result?.then) throw new TypeError('a synchronous producer must finish synchronously')
    } finally { active = false; fs.closeSync(fd) }
    yield *fileChunks(path)
  } finally { fs.rmSync(directory, { recursive: true, force: true }) }
}

async function *asyncProducer(produce) {
  const sink = new PassThrough()
  const finished = Promise.resolve().then(() => produce(sink)).then(() => sink.end())
  // Wake a pending sink read on failure and retain the original rejection
  // even when the producer has already ended the stream.
  finished.catch(err => sink.destroy(err))
  try { yield *sink; await finished } finally { sink.destroy() }
}

function inputIterator(source, sync) {
  if (!sync && typeof source.getReader === 'function') {
    const reader = source.getReader()
    let done = false
    return {
      async next() {
        const result = await reader.read()
        done = result.done
        return result
      },
      return() {
        try { return done ? undefined : reader.cancel() }
        finally { reader.releaseLock() }
      },
    }
  }
  return !sync && source[Symbol.asyncIterator] ? source[Symbol.asyncIterator]() : source[Symbol.iterator]()
}

function sourceChunks(entry, sync, limit) {
  if (entry.kind && entry.kind !== 'file') return []
  if (entry.file) return sync ? fileChunks(entry.file, entry.info) : asyncFile(entry.file, entry.info)
  if (entry.from) return sync ? indexedChunks.get(entry.from)(entry.key) : entry.from.stream(entry.key)
  if (entry.produce) return sync ? syncProducer(entry.produce, limit) : asyncProducer(entry.produce)
  return types.isUint8Array(entry.data) ? [entry.data] : entry.data
}

// The two drivers execute the same member lifecycle. In async mode filesystem
// calls, native compression and user iterators can each suspend the generator.
function *encode(entries, opts, sync, expanded = expand(entries, opts, sync)) {
  configureScratch()
  const writer = binding.startWriterSync(settings(opts))
  let entry, chunks, known, consumed
  let index = 0
  let total = 0n
  try {
    for (;;) {
      const e = yield sync ? writer.eventSync() : writer.event()
      if (e.kind === 'entry') {
        let next = expanded.next()
        while (!next.done && !next.value?.entry) next = expanded.next(yield next.value)
        entry = next.value?.entry
        if (!entry) writer.entrySync(null)
        else {
          const meta = header(entry)
          known = meta.size === undefined ? null : BigInt(meta.size)
          consumed = 0n
          writer.entrySync(JSON.stringify(meta))
        }
      } else if (e.kind === 'data') {
        if (!chunks) {
          const remaining = (opts.limits?.maxTotalBytes ?? 32n << 30n) - total
          const max = opts.limits?.maxEntryBytes ?? 8n << 30n
          const source = yield sourceChunks(entry, sync, remaining < max ? remaining : max)
          chunks = inputIterator(source, sync)
        }
        const next = yield chunks.next()
        if (next.done) writer.dataSync(null)
        else {
          const data = bytes(next.value)
          consumed += BigInt(data.length)
          opts.onProgress?.(entry.name, consumed, known)
          writer.dataSync(data)
        }
      } else if (e.kind === 'output') {
        yield { output: e.bytes }
      } else if (e.kind === 'completed') {
        const final = metadata(JSON.parse(e.metadata), index++, null)
        opts.onProgress?.(entry.name, final.size, final.size)
        opts.onEntry?.(final)
        total += final.size
        if (chunks?.return) yield chunks.return()
        chunks = null
      } else return
    }
  } finally {
    writer.closeSync()
    try { if (chunks?.return) yield chunks.return() } finally {
      let step = expanded.return()
      while (!step.done) step = expanded.next(yield step.value)
    }
  }
}

function *driveSync(machine) {
  try {
    let step = machine.next()
    while (!step.done) {
      if (step.value?.output) yield step.value.output
      step = machine.next(step.value)
    }
  } catch (err) { throw normalize(err) } finally {
    let step = machine.return()
    while (!step.done) step = machine.next(step.value)
  }
}

// Only one yielded operation is pending at a time. Detach its listener
// when it settles so streaming large archives uses bounded memory.
function waitFor(value, signal) {
  if (!signal || !value?.then) return value
  if (signal.aborted) return Promise.reject(signal.reason)
  return new Promise((resolve, reject) => {
    const abort = () => reject(signal.reason)
    signal.addEventListener('abort', abort, { once: true })
    Promise.resolve(value).then(resolve, reject).finally(() => signal.removeEventListener('abort', abort))
  })
}

async function *drive(machine, signal) {
  try {
    let step = machine.next()
    while (!step.done) {
      if (step.value?.output) yield step.value.output
      const value = await waitFor(step.value, signal)
      step = machine.next(value)
    }
  } catch (err) { throw normalize(err) } finally {
    let step = machine.return()
    while (!step.done) {
      // An arbitrary iterator can queue return() behind a stalled next().
      // Request cleanup, but cancellation must not depend on its completion.
      if (signal?.aborted) {
        Promise.resolve(step.value).catch(() => {})
        step = machine.next()
      } else step = machine.next(await step.value)
    }
  }
}

function createArchiveStreamSync(entries, opts) {
  return driveSync(encode(capture(entries), opts, true))
}

async function createArchiveStream(entries, opts) {
  return webStream(encode(capture(entries), opts, false))
}

function webStream(machine) {
  const abort = new AbortController()
  const iterator = drive(machine, abort.signal)
  return new ReadableStream({
    async pull(controller) {
      const { done, value } = await iterator.next()
      if (abort.signal.aborted) return
      if (done) controller.close()
      else controller.enqueue(value)
    },
    async cancel(reason) { abort.abort(reason); await iterator.return() },
  })
}

function createArchiveSync(entries, opts) {
  return Buffer.concat([...createArchiveStreamSync(entries, opts)])
}

async function createArchive(entries, opts) {
  const parts = []
  for await (const chunk of drive(encode(capture(entries), opts, false))) parts.push(chunk)
  return Buffer.concat(parts)
}

function createArchiveFileSync(destination, entries, opts) {
  const dest = toPath(destination)
  const directory = fs.mkdtempSync(join(dirname(dest), '.anyfiles-'))
  try {
    const path = join(directory, 'output')
    const fd = fs.openSync(path, 'wx', 0o600)
    try {
      const excluded = fs.statSync(directory, { bigint: true })
      if (!excluded.ino) excluded.path = fs.realpathSync(directory)
      const expanded = expand(capture(entries), opts, true, excluded)
      for (const data of driveSync(encode(null, opts, true, expanded))) {
        let offset = 0
        while (offset < data.length) offset += fs.writeSync(fd, data, offset, data.length - offset)
      }
    } finally { fs.closeSync(fd) }
    if (opts.exclusive) fs.linkSync(path, dest)
    else fs.renameSync(path, dest)
  } finally { fs.rmSync(directory, { recursive: true, force: true }) }
}

async function createArchiveFile(destination, entries, opts) {
  const dest = toPath(destination)
  const captured = capture(entries)
  const directory = await fsp.mkdtemp(join(dirname(dest), '.anyfiles-'))
  try {
    const path = join(directory, 'output')
    const file = await fsp.open(path, 'wx', 0o600)
    try {
      const excluded = await fsp.stat(directory, { bigint: true })
      if (!excluded.ino) excluded.path = await fsp.realpath(directory)
      const expanded = expand(captured, opts, false, excluded)
      await file.writeFile(drive(encode(null, opts, false, expanded)))
    } finally { await file.close() }
    if (opts.exclusive) await fsp.link(path, dest)
    else await fsp.rename(path, dest)
  } finally { await fsp.rm(directory, { recursive: true, force: true }) }
}

async function prepareArchive(entries, options) {
  // Expansion can suspend, and the caller can reuse the options after planning.
  // Use the same layout and byte budgets for the plan and its one-shot stream.
  const opts = { ...options }
  if (types.isUint8Array(opts.comment)) opts.comment = Buffer.from(bytes(opts.comment))
  if (opts.limits != null) opts.limits = { ...opts.limits }
  const source = expand(capture(entries), opts, false)
  const prepared = []
  const encoded = settings(opts)
  let lastModified = null
  try {
    let step = source.next()
    while (!step.done) {
      if (step.value?.entry) {
        if (prepared.length >= (opts.limits?.maxEntries ?? 1000000)) throw failure('LIMIT_EXCEEDED', 'too many entries')
        const entry = step.value.entry
        prepared.push({ entry })
        const epoch = opts.format === 'zip' ? 315532800000 : 0
        const ms = opts.reproducible ? epoch : entry.mtime?.getTime() ?? epoch
        if (!lastModified || ms > lastModified.getTime()) lastModified = new Date(ms)
      }
      step = source.next(await step.value)
    }
  } finally {
    let step = source.return()
    while (!step.done) step = source.next(await step.value)
  }
  const contentLength = binding.plannedLengthSync(encoded, JSON.stringify(prepared.map(item => header(item.entry)))) ?? null
  let used = false
  return Object.freeze({ contentLength, lastModified, async stream() {
    if (used) throw failure('CLOSED', 'prepared archive was already consumed')
    used = true
    return webStream(encode(null, opts, false, (function *() { yield *prepared })()))
  } })
}

module.exports = { prepareArchive, createArchive, createArchiveSync, createArchiveFile, createArchiveFileSync, createArchiveStream, createArchiveStreamSync }
