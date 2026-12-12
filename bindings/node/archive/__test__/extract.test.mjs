import assert from 'node:assert/strict'
import { mkdtempSync, readFileSync, readdirSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { ExtractionReport, createArchiveSync, extractArchive, extractArchiveSync, openArchive, openArchiveSync, scanArchive } from '../index.js'

function directory(t) {
  const dir = mkdtempSync(join(tmpdir(), 'archive-extract-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  return dir
}

test('indexed extraction resolves selectors before writing and retains its reader', async t => {
  const dir = directory(t)
  const input = createArchiveSync(['a', 'b'].map(name => ({ name, data: Buffer.from(name) })), { format: 'zip' })
  const reader = await openArchive({
    size: BigInt(input.length),
    async readAt(pos, len) { return input.subarray(Number(pos), Number(pos) + len) },
  })
  await reader.extract(dir, { entries: [] })
  await assert.rejects(reader.extract(dir, { entries: [0, 'missing'] }), { code: 'ENTRY_NOT_FOUND' })
  assert.deepEqual(readdirSync(dir), [])
  const seen = []
  await reader.extract(dir, {
    entries: ['b', 0, 1],
    stripComponents: 1,
    mapEntry(entry) {
      seen.push(entry.index)
      return { name: 'prefix/' + entry.name }
    },
    async *transform(entry, source) {
      await reader.close()
      for await (const chunk of source) yield Buffer.from(chunk.toString().toUpperCase())
    },
  })
  assert.deepEqual(seen, [0, 1])
  assert.equal(readFileSync(join(dir, 'b'), 'utf8'), 'B')
  await assert.rejects(reader.entries(), { code: 'CLOSED' })
})

test('direct extraction publishes each completed tar file before requesting the rest of the input', async t => {
  const dir = directory(t)
  const tar = createArchiveSync([{ name: 'first', data: Buffer.from('one') },
    { name: 'second', data: Buffer.from('two') }], { format: 'tar' })
  async function *chunks() {
    yield tar.subarray(0, 1024)
    assert.equal(readFileSync(join(dir, 'first'), 'utf8'), 'one')
    yield tar.subarray(1024)
  }
  await extractArchive(chunks(), dir)
  assert.equal(readFileSync(join(dir, 'second'), 'utf8'), 'two')
})

test('async scan streams and extraction preserve payload source errors', async t => {
  const dir = directory(t)
  const tar = createArchiveSync([{ name: 'file', data: Buffer.from('payload') }], { format: 'tar' })
  const error = Object.assign(new Error('payload read failed'), { code: 'ESOURCE' })
  async function *chunks() {
    yield tar.subarray(0, 512)
    throw error
  }
  const scan = await scanArchive(chunks())
  const { value: entry } = await scan.next()
  const reader = (await entry.stream()).getReader()
  await assert.rejects(reader.read(), caught => caught === error)
  assert.equal((await scan.next()).done, true)
  await assert.rejects(extractArchive(chunks(), dir), caught => caught === error)
  assert.deepEqual(readdirSync(dir), [])

  const complete = await scanArchive(tar)
  const { value: stale } = await complete.next()
  const staleReader = (await stale.stream()).getReader()
  await complete.return()
  await assert.rejects(staleReader.read(), { code: 'CLOSED' })
})

test('a failed transform, checksum or output limit preserves the existing file', t => {
  const dir = directory(t)
  const data = Buffer.alloc(130000, 0x61)
  const zip = createArchiveSync([{ name: 'a', data }], { format: 'zip', level: 0 })
  const path = join(dir, 'a')
  writeFileSync(path, 'old')
  const error = Object.assign(new Error('transform failed'), { code: 'EIO' })
  const options = { ifExists: 'replace', *transform() { yield Buffer.from('part'); throw error } }
  assert.throws(() => extractArchiveSync(zip, dir, options), e => e === error && !('path' in e))
  assert.throws(() => extractArchiveSync(zip, dir, { ifExists: 'replace', limits: { maxEntryBytes: 130000n },
    transform: () => [Buffer.alloc(130001)] }), { code: 'LIMIT_EXCEEDED' })
  zip[zip.indexOf(data) + data.length - 1] ^= 1
  const reader = openArchiveSync(zip)
  try {
    assert.throws(() => reader.extractSync(dir, {
      ifExists: 'replace', *transform(entry, source) { for (const chunk of source) { yield chunk; break } },
    }), { code: 'INTEGRITY' })
  } finally { reader.closeSync() }
  assert.deepEqual(readdirSync(dir), ['a'])
  assert.equal(readFileSync(path, 'utf8'), 'old')
})

test('existing files merge under the requested collision and permission policies', t => {
  const dir = directory(t)
  const tar = createArchiveSync([{ name: 'd/f', data: Buffer.from('new'), mode: 0o751 }], { format: 'tar.gz' })
  extractArchiveSync(tar, dir)
  const path = join(dir, 'd', 'f')
  if (process.platform !== 'win32') assert.equal(statSync(path).mode & 0o777, 0o751)
  writeFileSync(path, 'old')
  assert.throws(() => extractArchiveSync(tar, dir), { code: 'EEXIST' })
  for (const ifExists of ['skip', 'keep-newer']) {
    extractArchiveSync(tar, dir, { ifExists })
    assert.equal(readFileSync(path, 'utf8'), 'old')
  }
  extractArchiveSync(tar, dir, { ifExists: 'replace' })
  assert.equal(readFileSync(path, 'utf8'), 'new')
})

test('safe links resolve mapped regular files and implied directories after stripping', { skip: process.platform === 'win32' }, t => {
  const dir = directory(t)
  const tar = createArchiveSync([
    { name: 'pkg/d/parent', kind: 'symlink', target: '..' },
    { name: 'pkg/hard', kind: 'hardlink', target: 'pkg/d/f' },
    { name: 'pkg/d/f', data: Buffer.from('payload') },
  ], { format: 'tar' })
  extractArchiveSync(tar, dir, { links: 'safe', stripComponents: 1,
    mapEntry: e => ({ name: e.name.replace('/d/', '/subdir/') }) })
  const path = join(dir, 'subdir', 'f')
  assert.equal(readFileSync(join(dir, 'subdir', 'parent', 'hard'), 'utf8'), 'payload')
  assert.equal(statSync(path).ino, statSync(join(dir, 'hard')).ino)
})

test('rejects mapped traversal and existing directory links', t => {
  const dir = directory(t)
  const outside = directory(t)
  const tar = createArchiveSync([{ name: 'd/f', data: Buffer.from('inside') }], { format: 'tar' })
  assert.throws(() => extractArchiveSync(tar, dir, { stripComponents: 1, mapEntry: () => ({ name: '../f' }) }),
    { code: 'UNSAFE_PATH' })
  symlinkSync(outside, join(dir, 'd'), process.platform === 'win32' ? 'junction' : 'dir')
  assert.throws(() => extractArchiveSync(tar, dir), { code: 'UNSAFE_PATH' })
  assert.throws(() => extractArchiveSync(tar, join(dir, 'd')), { code: 'UNSAFE_PATH' })
  assert.deepEqual(readdirSync(outside), [])
})

test('reports publication, filters, collisions, and partial failure by index', async t => {
  const dir = directory(t)
  const input = createArchiveSync(['a', 'b', 'c', 'd'].map(name => ({ name, data: Buffer.from(name) })), { format: 'zip' })
  writeFileSync(join(dir, 'b'), 'prior')
  const report = new ExtractionReport()
  await assert.rejects(extractArchive(input, dir, {
    report, ifExists: 'skip',
    mapEntry(entry) {
      if (entry.name === 'd') throw new Error('stop')
      return entry.name === 'c' ? false : {}
    },
    transform() { return [Buffer.from('changed')] },
  }), /stop/)
  assert.deepEqual(report.written, [0])
  assert.equal(report.bytesWritten, 7n)
  assert.deepEqual(report.skipped, [1, 2])
  assert.deepEqual(report.failed, [3])
  const reader = openArchiveSync(input)
  const selected = new ExtractionReport()
  try { reader.extractSync(dir, { report: selected, entries: [3] }) } finally { reader.closeSync() }
  assert.deepEqual(selected.written, [3])
  assert.equal(selected.bytesWritten, 1n)
})
