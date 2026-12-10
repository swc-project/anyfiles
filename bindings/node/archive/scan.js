'use strict'

const fs = require('node:fs')
const fsp = require('node:fs/promises')
const { ReadableStream } = require('node:stream/web')
const { types } = require('node:util')
const { toPath } = require('@swc/anyfiles-utils')
const binding = require('./binding.js')
const { bytes, configureScratch, failure, metadata, options, payloadChunk, uint } = require('./reader.js')
const { fileSource, isFile, ownedSource } = require('./positioned.js')

function *input(source, sync) {
  if (types.isUint8Array(source)) {
    const data = Buffer.from(bytes(source))
    return { size: BigInt(data.length), read: (offset, length) => data.subarray(Number(offset), Number(offset) + length) }
  }
  if (typeof source === 'string' || source instanceof URL) {
    const path = toPath(source)
    if (sync) {
      const fd = fs.openSync(path, 'r')
      try {
        const ref = ownedSource(fd)
        return { size: ref.size, read: ref.readSync, close: () => fs.closeSync(fd) }
      } catch (err) { fs.closeSync(fd); throw err }
    }
    const file = yield fsp.open(path)
    try {
      const ref = fileSource(file, (yield file.stat({ bigint: true })).size)
      return { size: ref.size, read: ref.readAt, close: () => file.close() }
    } catch (err) { yield file.close(); throw err }
  }
  if (isFile(source)) {
    const stat = sync ? fs.fstatSync(source.fd, { bigint: true }) : yield source.stat({ bigint: true })
    const ref = fileSource(source, stat.size)
    return { size: ref.size, read: sync ? ref.readSync : ref.readAt }
  }
  if (!sync && typeof source?.readAt === 'function') {
    return { size: uint('size', source.size), read: (pos, len) => source.readAt(pos, len) }
  }
  const iterator = !sync && source?.[Symbol.asyncIterator] ? source[Symbol.asyncIterator]() : source[Symbol.iterator]()
  let pending = Buffer.alloc(0)
  return {
    *pull(length) {
      while (!pending.length) {
        const step = yield iterator.next()
        if (step.done) return Buffer.alloc(0)
        pending = Buffer.from(bytes(step.value))
      }
      const result = pending.subarray(0, length)
      pending = pending.subarray(length)
      return result
    },
    close: () => iterator.return?.(),
  }
}

function runSync(machine) {
  let step = machine.next()
  while (!step.done) step = machine.next(step.value)
  return step.value
}

async function run(machine) {
  let step = machine.next()
  while (!step.done) {
    let value
    try { value = await step.value } catch (err) { step = machine.throw(err); continue }
    step = machine.next(value)
  }
  return step.value
}

function *start(source, opts, sync) {
  configureScratch()
  const encoded = options(opts)
  const ref = yield *input(source, sync)
  let native, controller
  let index = -1
  let count, opened
  let sequence = Promise.resolve()

  function *close(...reason) {
    if (!native) return
    native.closeSync()
    native = null
    expire(...reason)
    yield ref.close?.()
  }
  function expire(...reason) {
    controller?.error(reason.length ? reason[0] : failure('CLOSED', 'member stream is no longer current'))
    controller = undefined
  }
  function *event() {
    for (;;) {
      const e = yield sync ? native.eventSync() : native.event()
      if (e.kind !== 'input') return e
      const data = e.offset === undefined ? yield *ref.pull(e.length) : yield ref.read(e.offset, e.length)
      bytes(data)
      if (data.length > e.length || (e.offset !== undefined && data.length !== e.length)) {
        throw new RangeError('source returned an invalid number of bytes')
      }
      native.dataSync(data)
    }
  }
  function *next() {
    if (!native) return { done: true }
    try {
      expire()
      native.requestSync(false)
      const e = yield *event()
      if (e.kind === 'end') {
        yield *close()
        return { done: true }
      }
      const current = ++index
      opened = false
      const entry = metadata(JSON.parse(e.metadata), current, count)
      function check() {
        if (!native || current !== index) throw failure('CLOSED', 'member is no longer current')
      }
      function acquire() {
        check()
        if (entry.kind !== 'file') throw failure('WRONG_ENTRY_KIND', 'only regular files have payloads')
        if (opened) throw failure('CLOSED', 'member stream was already opened')
        opened = true
      }
      function *chunk() {
        check()
        try { native.requestSync(true); return payloadChunk((yield *event()).bytes) } catch (err) {
          yield *close(err)
          throw err
        }
      }
      const payload = sync ? {
        chunksSync() {
          acquire()
          return (function *() {
            for (;;) {
              const data = runSync(chunk())
              if (!data.length) return
              yield data
            }
          })()
        },
      } : {
        async stream() {
          acquire()
          return new ReadableStream({
            start(c) { controller = c },
            pull(c) { return schedule(async () => {
              const data = await run(chunk())
              if (data.length) c.enqueue(data)
              else { controller = undefined; c.close() }
            }) },
            cancel() { if (index === current) controller = undefined },
          }, { highWaterMark: 0 })
        },
      }
      return { done: false, value: Object.freeze({ ...entry, ...payload }) }
    } catch (err) { yield *close(); throw err }
  }
  function schedule(fn) {
    const result = sequence.then(fn)
    sequence = result.catch(() => {})
    return result
  }
  try {
    native = binding.startScanSync(ref.size, encoded)
    count = JSON.parse((yield *event()).metadata)[1]
  } catch (err) {
    native?.closeSync()
    yield ref.close?.()
    throw err
  }
  return sync ? {
    entryCount: count, [Symbol.iterator]() { return this },
    next: () => runSync(next()),
    return() { runSync(close()); return { done: true } },
  } : {
    entryCount: count, [Symbol.asyncIterator]() { return this },
    next: () => schedule(() => run(next())),
    return: () => schedule(async () => { await run(close()); return { done: true } }),
  }
}

module.exports = {
  scanArchive(source, opts = {}) { return run(start(source, opts, false)) },
  scanArchiveSync(source, opts = {}) { return runSync(start(source, opts, true)) },
}
