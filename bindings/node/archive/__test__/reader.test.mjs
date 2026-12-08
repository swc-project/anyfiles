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
