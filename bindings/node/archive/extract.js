'use strict'

const fs = require('node:fs')
const { ReadableStream } = require('node:stream/web')
const { toPath } = require('@swc/anyfiles-utils')
const binding = require('./binding.js')
const { bytes, failure, indexedChunks, normalize, options } = require('./reader.js')
const { scanArchive, scanArchiveSync } = require('./scan.js')

class ExtractionReport {
  constructor() {
    this.written = []
    this.skipped = []
    this.failed = []
    this.deferred = []
    this.bytesWritten = 0n
  }
}

function split(opts) {
  const { entries, stripComponents = 0, ifExists = 'error', links = 'reject', permissions = 'archive',
    preserveMtime = true, mapEntry, transform, report, ...open } = opts
  if (report !== undefined && !(report instanceof ExtractionReport)) throw new TypeError('expected an ExtractionReport')
  if (!Number.isSafeInteger(stripComponents) || stripComponents < 0) {
    throw failure('ERR_OUT_OF_RANGE', 'stripComponents must be a nonnegative safe integer', RangeError)
  }
  return { open, entries, mapEntry, transform, report, native: JSON.stringify({
    strip: stripComponents, collision: ifExists, links, permissions, preserve_mtime: preserveMtime,
  }) }
}

function runSync(machine) {
  let step = machine.next()
  while (!step.done) step = machine.next(step.value)
}

async function run(machine) {
  let step = machine.next()
  while (!step.done) {
    let value
    try { value = await step.value } catch (err) { step = machine.throw(err); continue }
    step = machine.next(value)
  }
}

// The transform borrows a view. Extraction retains the underlying iterator so
// it can verify the original to EOF even if the transform consumes only a prefix.
function borrowed(iterator, sync) {
  let failure, pending
  function next() {
    try { return iterator.next() } catch (err) { failure = err; throw err }
  }
  const input = sync ? { [Symbol.iterator]() { return { next } } } : new ReadableStream({
    async pull(c) {
      try {
        pending = next()
        const part = await pending
        if (part.done) c.close()
        else c.enqueue(part.value)
      } catch (err) {
        failure = err
        throw err
      }
    },
  }, { highWaterMark: 0 })
  return { input, *verify() {
    yield pending
    if (failure !== undefined) throw failure
    while (!(yield iterator.next()).done) { /* Read and verify the rest of the original. */ }
  } }
}

function iterator(source, sync) {
  return !sync && source[Symbol.asyncIterator] ? source[Symbol.asyncIterator]() : source[Symbol.iterator]()
}

function *nextEvent(session, path, entry, sync) {
  for (;;) {
    let event
    try { event = yield sync ? session.eventSync() : session.event() } catch (error) {
      if (entry && error.index === entry.index) error.entryName = entry.name
      throw normalize(error, path)
    }
    if (event.kind !== 'host') return event
    const action = JSON.parse(event.metadata)
    if (action.action === 'chmod') {
      const mode = action.mask ? action.mode & ~process.umask() : action.mode
      yield sync ? fs.chmodSync(action.path, mode) : fs.promises.chmod(action.path, mode)
    } else if (action.action === 'symlink') {
      yield sync ? fs.symlinkSync(action.target, action.path) : fs.promises.symlink(action.target, action.path)
    } else throw new Error('unknown WASI extraction operation')
    session.dataSync(null)
  }
}

function *transfer(session, event, source, entry, transform, sync) {
  let size = 0n
  const original = iterator(source, sync)
  let output = original
  const view = transform && borrowed(original, sync)
  try {
    if (transform) output = iterator(yield transform(entry, view.input), sync)
    for (;;) {
      const step = yield output.next()
      if (step.done) break
      const chunk = bytes(step.value)
      size += BigInt(chunk.length)
      for (let i = 0; i < chunk.length; i += 65536) {
        session.dataSync(chunk.subarray(i, i + 65536))
        yield *event()
      }
    }
    if (view) yield *view.verify()
  } finally {
    try { if (output !== original) yield output.return?.() } finally { yield original.return?.() }
  }
  session.dataSync(null)
  return { status: (yield *event()).kind, size }
}

function *extract(members, open, destination, opts, limits, sync) {
  let session, current
  try {
    const path = toPath(destination, binding)
    if (binding.__napiBindingTarget === 'wasm32-wasi' && process.platform === 'win32') {
      throw failure('UNSUPPORTED_FEATURE', 'Windows extraction requires the native binding to inspect reparse points')
    }
    try { session = binding.startExtractionSync(path, opts.native, JSON.stringify(limits || {})) }
    catch (err) { throw normalize(err, path) }
    const event = () => nextEvent(session, path, current, sync)
    yield *event()
    for (;;) {
      current = undefined
      const step = yield members.next()
      if (step.done) break
      current = step.value
      const mapped = opts.mapEntry ? opts.mapEntry(current) : {}
      if (mapped === false) {
        opts.report?.skipped.push(current.index)
        continue
      }
      if (!mapped || typeof mapped !== 'object' || Array.isArray(mapped) ||
          Object.keys(mapped).some(key => key !== 'name' && key !== 'mode')) {
        throw new TypeError('mapEntry must return false or a name/mode object')
      }
      session.extractEntrySync(JSON.stringify({ index: current.index, name: current.name, kind: current.kind,
        mapped_name: mapped.name, mapped_mode: mapped.mode, mode: current.mode, mtime: current.mtime?.getTime(),
        link_target: current.linkTarget }))
      const { kind } = yield *event()
      const result = kind === 'data'
        ? yield *transfer(session, event, yield open(current), current, opts.transform, sync)
        : { status: kind, size: 0n }
      if (opts.report) {
        opts.report[result.status].push(current.index)
        if (result.status === 'written') opts.report.bytesWritten += result.size
      }
    }
    session.extractEntrySync(null)
    yield *event()
  } catch (error) {
    if (current) opts.report?.failed.push(current.index)
    throw error
  } finally {
    try { session?.endExtractionSync() } finally { yield members.return?.() }
  }
}

function *indexed(reader, index, path, input, limits, sync) {
  const opts = split(input)
  if (Object.keys(opts.open).length) throw new TypeError('unknown indexed extraction option')
  let list = yield sync ? reader.entriesSync() : reader.entries()
  if (opts.entries !== undefined) {
    const selected = new Set(opts.entries.map(index))
    list = list.filter(entry => selected.has(entry.index))
  }
  const open = sync ? e => indexedChunks.get(reader)(e.index) : e => reader.stream(e.index)
  yield *extract(list.values(), open, path, opts, limits, sync)
}

function *direct(source, path, input, sync) {
  const opts = split(input)
  if (opts.entries !== undefined) throw new TypeError('use mapEntry to select entries during a scan')
  const limits = JSON.parse(options(opts.open)).limits
  const cursor = yield sync ? scanArchiveSync(source, opts.open) : scanArchive(source, opts.open)
  yield *extract(cursor, e => sync ? e.chunksSync() : e.stream(), path, opts, limits, sync)
}

module.exports = {
  ExtractionReport,
  extractArchive(source, path, opts = {}) { return run(direct(source, path, opts, false)) },
  extractArchiveSync(source, path, opts = {}) { runSync(direct(source, path, opts, true)) },
  extractIndexed(reader, index, path, opts, limits) { return run(indexed(reader, index, path, opts, limits, false)) },
  extractIndexedSync(reader, index, path, opts, limits) { runSync(indexed(reader, index, path, opts, limits, true)) },
}
