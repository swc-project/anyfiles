'use strict'

const fs = require('node:fs')
const { promisify } = require('node:util')
const open = promisify(fs.open)
const read = promisify(fs.read)
const binding = require('./binding.js')

function response(event, data) {
  if (!(data instanceof Uint8Array) || data.byteLength !== event.length) {
    throw new RangeError('readAt must return the exact bytes requested')
  }
  return Buffer.from(data)
}

function runSync(op, source) {
  try {
    for (;;) {
      const event = op.nextSync()
      if (event.offset === undefined) return event
      op.respondSync(response(event, source.readSync(event.offset, event.length)))
    }
  } finally { op.closeSync() }
}

async function run(op, source) {
  try {
    for (;;) {
      const event = await op.next()
      if (event.offset === undefined) return event
      op.respondSync(response(event, await source.readAt(event.offset, event.length)))
    }
  } finally { op.closeSync() }
}

function position(offset) {
  return offset <= BigInt(Number.MAX_SAFE_INTEGER) ? Number(offset) : offset
}

function fileSource(file, size) {
  return {
    size,
    readSync(offset, length) {
      const data = Buffer.alloc(length)
      let n = 0
      while (n < length) {
        const count = fs.readSync(file.fd, data, n, length - n, position(offset + BigInt(n)))
        if (!count) break
        n += count
      }
      return data.subarray(0, n)
    },
    async readAt(offset, length) {
      const data = Buffer.alloc(length)
      let n = 0
      while (n < length) {
        const { bytesRead } = await file.read(data, n, length - n, position(offset + BigInt(n)))
        if (!bytesRead) break
        n += bytesRead
      }
      return data.subarray(0, n)
    },
  }
}

// Local metadata is already indexed. Only operations that touch the backing
// store need to exchange range requests with the native worker.
function reader(native, source, release = () => {}) {
  let owners = 1
  const retain = () => { owners++ }
  const drop = () => { if (--owners === 0) release() }
  async function using(start) {
    retain()
    try { return await start() } finally { drop() }
  }
  function member(m) {
    retain()
    return {
      closeSync() { m.closeSync(); drop() },
      chunkSync: () => runSync(binding.positionedChunkSync(m), source).bytes,
      async chunk() { return using(async () => (await run(binding.positionedChunkSync(m), source)).bytes) },
    }
  }
  return {
    infoSync: () => native.infoSync(), findSync: key => native.findSync(key),
    entrySync: i => native.entrySync(i), matchingSync: name => native.matchingSync(name),
    entries: () => native.entries(), entriesSync: () => native.entriesSync(), closeSync() { native.closeSync(); drop() },
    async read(...args) { return using(async () => (await run(binding.positionedReadSync(native, ...args), source)).bytes) },
    readSync(...args) { return runSync(binding.positionedReadSync(native, ...args), source).bytes },
    async verify() { await using(() => run(binding.positionedVerifySync(native), source)) },
    verifySync() { runSync(binding.positionedVerifySync(native), source) },
    async member(...args) { return using(async () => member((await run(binding.positionedMemberSync(native, ...args), source)).member)) },
    memberSync(...args) { return member(runSync(binding.positionedMemberSync(native, ...args), source).member) },
  }
}

function ownedSource(fd) {
  const file = { fd, read: (...args) => read(fd, ...args) }
  return fileSource(file, fs.fstatSync(fd, { bigint: true }).size)
}

module.exports = {
  fileSource, ownedSource,
  isFile(source) { return typeof source?.fd === 'number' && typeof source.stat === 'function' && typeof source.read === 'function' },
  openPathSync(path, opts) {
    const fd = fs.openSync(path, 'r')
    try {
      const source = ownedSource(fd)
      const event = runSync(binding.openPositionedSync(source.size, opts), source)
      return reader(event.reader, source, () => fs.closeSync(fd))
    } catch (error) { fs.closeSync(fd); throw error }
  },
  async openPath(path, opts) {
    const fd = await open(path, 'r')
    try {
      const source = ownedSource(fd)
      const event = await run(binding.openPositionedSync(source.size, opts), source)
      return reader(event.reader, source, () => fs.closeSync(fd))
    } catch (error) { fs.closeSync(fd); throw error }
  },
  openSync(file, opts) {
    const source = fileSource(file, fs.fstatSync(file.fd, { bigint: true }).size)
    return reader(runSync(binding.openPositionedSync(source.size, opts), source).reader, source)
  },
  async open(input, opts) {
    const source = typeof input.readAt === 'function' ? input : fileSource(input, (await input.stat({ bigint: true })).size)
    if (typeof source.size !== 'bigint' || source.size < 0n || source.size > 0xffffffffffffffffn) {
      throw new RangeError('range size must be an unsigned 64-bit bigint')
    }
    return reader((await run(binding.openPositionedSync(source.size, opts), source)).reader, source)
  },
}
