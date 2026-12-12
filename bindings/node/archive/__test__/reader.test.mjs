import assert from 'node:assert/strict'
import test from 'node:test'
import { openArchive, openArchiveSync } from '../index.js'

// A DEFLATE archive written with Python zipfile.
const fixture = Buffer.from('UEsDBBQAAAAIADgJiV13Efq0CgAAAAgAAAAFAAAAaGVsbG9Lzs8rSc0rKQYAUEsBAhQDFAAAAAgAOAmJXXcR+rQKAAAACAAAAAUAAAAAAAAAAAAAAIABAAAAAGhlbGxvUEsFBgAAAAABAAEAMwAAAC0AAAAAAA==', 'base64')

test('reads an indexed ZIP and keeps open member streams alive', async () => {
  const input = Buffer.from(fixture)
  const pending = openArchive(input)
  input.fill(0)
  const reader = await pending
  assert.equal(reader.format, 'zip')
  assert.equal((await reader.entries())[0].size, 8n)
  assert.equal(reader.readSync('hello').toString(), 'contents')
  await reader.verify()
  const stream = await reader.stream(0, { start: 1n, end: 4n })
  await reader.close()
  assert.equal(await new Response(stream).text(), 'ont')
  await assert.rejects(reader.read(0), { code: 'CLOSED' })
})

test('limits, unsupported data and source errors reach the caller', async () => {
  assert.throws(() => openArchiveSync(fixture, { limits: { maxEntries: 0 } }), { code: 'LIMIT_EXCEEDED' })
  const reason = new Error('interrupted')
  async function *source() { yield fixture; throw reason }
  await assert.rejects(openArchive(source()), error => error === reason)
})

test('streams archives to and from each writer, with accurate stored ZIP lengths', async () => {
  const { createArchive, createArchiveSync, prepareArchive } = await import('../index.js')
  for (const format of ['zip', 'tar', 'tar.gz']) {
    const entries = [{ name: 'a', data: Buffer.from('abc') }, { name: 'a', data: Buffer.from('last') }]
    const opts = { format, level: 0, reproducible: true }
    const encoded = createArchiveSync(entries, opts)
    assert.deepEqual(await createArchive(entries, opts), encoded)
    const prepared = await prepareArchive(entries, opts)
    assert.equal(prepared.contentLength, format === 'zip' ? BigInt(encoded.length) : null)
    assert.deepEqual(Buffer.from(await new Response(await prepared.stream()).arrayBuffer()), encoded)
    const r = openArchiveSync(encoded)
    try {
      assert.equal(r.readSync('a').toString(), 'last')
      assert.equal(r.readSync(0).toString(), 'abc')
    } finally { r.closeSync() }
  }
})

test('publishes directory inputs and preserves the destination on writer failure', async () => {
  const { mkdtemp, mkdir, readFile, rm, writeFile } = await import('node:fs/promises')
  const { tmpdir } = await import('node:os')
  const { join } = await import('node:path')
  const { createArchiveFile } = await import('../index.js')
  const root = await mkdtemp(join(tmpdir(), 'archive-writer-test-'))
  try {
    const dir = join(root, 'src')
    await mkdir(dir)
    await writeFile(join(dir, 'member'), 'payload')
    const dest = join(root, 'release.zip')
    const entries = [{ name: '.', path: dir }, { name: 'manifest', produce: async sink => { sink.end('ok') } }]
    await createArchiveFile(dest, entries, { format: 'zip' })
    const r = await openArchive(dest)
    try {
      assert.equal((await r.read('member')).toString(), 'payload')
      assert.equal((await r.read('manifest')).toString(), 'ok')
    } finally { await r.close() }
    const before = await readFile(dest)
    await assert.rejects(createArchiveFile(dest, [{ name: 'bad', size: 1n, data: Buffer.alloc(4) }], { format: 'tar' }))
    assert.deepEqual(await readFile(dest), before)
  } finally { await rm(root, { recursive: true, force: true }) }
})

test('reads positioned sources concurrently and preserves a borrowed file offset', async () => {
  const { open, mkdtemp, writeFile, rm } = await import('node:fs/promises')
  const { tmpdir } = await import('node:os')
  const { join } = await import('node:path')
  let reads = 0
  const r = await openArchive({ size: BigInt(fixture.length), async readAt(offset, length) {
    reads++
    assert.ok(length > 0 && length <= 65536)
    return fixture.subarray(Number(offset), Number(offset) + length)
  } })
  assert.equal(r.readSync, undefined)
  try {
    const result = await Promise.all(Array.from({ length: 6 }, () => r.read('hello')))
    for (const b of result) assert.equal(b.toString(), 'contents')
    assert.ok(reads > 0)
  } finally { await r.close() }

  const dir = await mkdtemp(join(tmpdir(), 'range-test-'))
  try {
    const path = join(dir, 'input.zip')
    await writeFile(path, fixture)
    const f = await open(path)
    try {
      await f.read(Buffer.alloc(1), 0, 1, null)
      for (const reader of [openArchiveSync(f), await openArchive(f)]) {
        assert.equal((await reader.read('hello')).toString(), 'contents')
        assert.equal(reader.readSync(0).toString(), 'contents')
        reader.closeSync()
      }
      assert.equal((await f.read(Buffer.alloc(1), 0, 1, null)).buffer[0], fixture[1])
    } finally { await f.close() }
  } finally { await rm(dir, { recursive: true, force: true }) }
})

test('preserves the error thrown by a range source', async () => {
  const reason = new Error('range unavailable')
  await assert.rejects(openArchive({ size: 4096n, async readAt() { throw reason } }), e => e === reason)
})

test('a forward tar scan reads the first member before transport EOF', async () => {
  const { createArchiveSync, scanArchive, scanArchiveSync } = await import('../index.js')
  const tar = createArchiveSync([{ name: 'a', data: Buffer.from('first') }, { name: 'b', data: Buffer.alloc(90000) }], { format: 'tar' })
  let pulledTail = false
  let cancelled = false
  async function *transport() {
    try { yield tar.subarray(0, 517); pulledTail = true; yield tar.subarray(517) } finally { cancelled = true }
  }
  const cursor = await scanArchive(transport())
  assert.equal(cursor.entryCount, null)
  const { value } = await cursor.next()
  assert.equal(value.name, 'a')
  assert.equal(await new Response(await value.stream()).text(), 'first')
  assert.equal(pulledTail, false)
  await cursor.return()
  assert.equal(cancelled, true)
  const zip = scanArchiveSync(fixture)
  assert.equal(zip.entryCount, 1)
  const member = zip.next().value
  assert.equal(Buffer.concat([...member.chunksSync()]).toString(), 'contents')
  assert.equal(zip.next().done, true)
})

test('keeps a path-backed member readable across asynchronous operations', async t => {
  const { mkdtemp, writeFile, rm } = await import('node:fs/promises')
  const { tmpdir } = await import('node:os')
  const { join } = await import('node:path')
  const dir = await mkdtemp(join(tmpdir(), 'archive-reader-test-'))
  t.after(() => rm(dir, { recursive: true, force: true }))
  const path = join(dir, 'release.zip')
  await writeFile(path, fixture)
  const reader = await openArchive(path)
  try {
    const member = await reader.stream('hello')
    await reader.close()
    assert.equal(await new Response(member).text(), 'contents')
  } finally { await reader.close() }
})


test('file writers omit their own staging directory during recursive traversal', async t => {
  const { createArchiveFile, createArchiveFileSync } = await import('../index.js')
  const { mkdtemp, rm, writeFile } = await import('node:fs/promises')
  const { tmpdir } = await import('node:os')
  const { join } = await import('node:path')
  for (const write of [createArchiveFile, createArchiveFileSync]) {
    const dir = await mkdtemp(join(tmpdir(), 'archive-tree-'))
    t.after(() => rm(dir, { recursive: true, force: true }))
    await writeFile(join(dir, 'doc'), 'hello')
    const path = join(dir, 'bundle.zip')
    await write(path, [{ name: '.', path: dir }], { format: 'zip' })
    const archive = await openArchive(path)
    try { assert.deepEqual((await archive.entries()).map(e => e.name), ['doc']) }
    finally { await archive.close() }
  }
})


test('propagates a producer failure after its sink has ended', async () => {
  const { createArchive } = await import('../index.js')
  const failure = new Error('producer failed after end')
  const produce = async sink => {
    sink.end('content')
    await new Promise(resolve => setImmediate(resolve))
    throw failure
  }
  await assert.rejects(createArchive([{ name: 'doc', produce }], { format: 'zip' }), err => err === failure)
})


test('cancelling output releases a stalled input iterator', async () => {
  const { createArchiveStream } = await import('../index.js')
  let started, cleaned = false
  const reading = new Promise(resolve => { started = resolve })
  const data = {
    [Symbol.asyncIterator]() { return this },
    next() { started(); return new Promise(() => {}) },
    return() { cleaned = true; return new Promise(() => {}) },
  }
  const stream = await createArchiveStream([{ name: 'doc', data }], { format: 'zip' })
  const reader = stream.getReader()
  await reader.read()
  await reading
  await reader.cancel()
  assert.equal(cleaned, true)
})


test('cancelling archive output cancels a pending Web stream read', { timeout: 5000 }, async () => {
  const { createArchiveStream } = await import('../index.js')
  let started, cancelled = false
  const reading = new Promise(resolve => { started = resolve })
  const data = new ReadableStream({
    pull() { started(); return new Promise(() => {}) },
    cancel() { cancelled = true },
  }, { highWaterMark: 0 })
  const output = await createArchiveStream([{ name: 'doc', data }], { format: 'zip' })
  const reader = output.getReader()
  await reader.read()
  await reading
  await reader.cancel()
  assert.equal(cancelled, true)
  assert.equal(data.locked, false)
})

test('prepared archives keep their planned layout after the caller reuses options', async () => {
  const { createArchiveSync, prepareArchive } = await import('../index.js')
  const mtime = new Date('2024-01-01T00:00:00Z')
  const entries = [{ name: 'a', compression: 'store', data: Buffer.from('x'), mtime }]
  const comment = Buffer.from('original')
  const opts = { format: 'zip', level: 0, comment, limits: { maxEntries: 1 } }
  const expected = createArchiveSync(entries, opts)
  const pending = prepareArchive(entries, opts)
  comment.fill(0)
  mtime.setUTCFullYear(2025)
  opts.limits.maxEntries = 0
  const plan = await pending
  opts.comment = 'new comment'
  opts.zip64 = 'always'
  const actual = Buffer.from(await new Response(await plan.stream()).arrayBuffer())
  assert.equal(plan.contentLength, BigInt(actual.length))
  assert.deepEqual(actual, expected)
})
