import assert from 'node:assert/strict'
import test from 'node:test'
import { createArchiveSync, openArchive, openArchiveSync } from '../index.js'

test('metadata lookup preserves duplicate indices without reading member data', async () => {
  const bytes = createArchiveSync(['a', 'b', 'a'].map(name => ({ name, data: Buffer.from(name) })), { format: 'zip' })
  const local = openArchiveSync(bytes)
  assert.equal(local.entrySync('a').index, 2)
  assert.equal(local.entrySync(0).name, 'a')
  assert.equal(local.hasSync(3), false)
  assert.equal(local.hasSync('missing'), false)
  assert.throws(() => local.hasSync({}), TypeError)
  assert.deepEqual(local.findAllSync('a').map(e => e.index), [0, 2])
  const iter = local.iterEntriesSync()
  assert.equal(iter.next().value.index, 0)
  local.closeSync()
  assert.throws(() => iter.next(), { code: 'CLOSED' })
  assert.throws(() => local.hasSync(0), { code: 'CLOSED' })

  let reads = 0
  const reader = await openArchive({
    size: BigInt(bytes.length),
    async readAt(start, length) { reads++; return bytes.subarray(Number(start), Number(start) + length) },
  })
  const opened = reads
  assert.equal(reader.entrySync, undefined)
  assert.equal(await reader.has('b'), true)
  assert.equal((await reader.entry('a')).index, 2)
  assert.deepEqual(await reader.findAll('missing'), [])
  await assert.rejects(reader.entry(3), { code: 'ENTRY_NOT_FOUND' })
  const entries = []
  for await (const entry of reader.iterEntries()) entries.push(entry)
  assert.deepEqual(entries, await reader.entries())
  assert.equal(reads, opened)
  await reader.close()
})

test('sync chunks use indexed name and range semantics', () => {
  const bytes = createArchiveSync(['first', 'second'].map(data => ({ name: 'a', data: Buffer.from(data) })), { format: 'zip' })
  const reader = openArchiveSync(bytes)
  const range = { start: 1n, end: 4n }
  const read = key => Buffer.concat([...reader.chunksSync(key, range)]).toString()
  assert.equal(read('a'), 'eco')
  assert.equal(read(reader.findAllSync('a')[0].index), 'irs')
  assert.throws(() => reader.chunksSync(0, { start: -1n }).next(), { code: 'ERR_OUT_OF_RANGE' })
  assert.throws(() => read('missing'), { code: 'ENTRY_NOT_FOUND' })
  const iter = reader.chunksSync(0)
  assert.equal(iter.next().done, false)
  assert.equal(iter.return().done, true)
  reader.closeSync()
  assert.throws(() => read(0), { code: 'CLOSED' })
})
