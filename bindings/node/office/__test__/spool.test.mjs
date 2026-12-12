import assert from 'node:assert/strict'
import { mkdtempSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { ReadableStream } from 'node:stream/web'
import {
  XlsxWorkbook, inspectXlsx, readXlsx, scanXlsxRows, scanXlsxSheets,
  scanXlsxSharedStrings, writeXlsxSync,
} from '../index.js'

test('disk input spools between reads, unlinks on failure and keeps open scanners usable', async () => {
  const book = new XlsxWorkbook()
  book.addSheet('One').set('A1', 'original')
  const data = writeXlsxSync(book, { strings: 'shared' })
  const directory = mkdtempSync(join(tmpdir(), 'spool-test-'))
  const old = process.env.TMPDIR
  process.env.TMPDIR = directory
  try {
    async function* parts() {
      yield data.subarray(0, 8)
      if (tmpdir() === directory) assert.equal(readdirSync(directory).length, 1)
      yield data.subarray(8)
    }
    const options = { spool: 'disk' }
    assert.equal((await readXlsx(parts(), options)).sheet(0).get('A1'), 'original')
    assert.equal((await inspectXlsx(parts(), options)).tabs[0].name, 'One')
    for (const scan of [scanXlsxRows, scanXlsxSheets, scanXlsxSharedStrings]) {
      const cursor = await scan(parts(), options)
      assert.deepEqual(readdirSync(directory), [])
      assert.equal((await cursor.next()).done, false)
      await cursor.return()
    }
    for (const spool of ['auto', 'memory']) {
      async function* large() {
        yield new Uint8Array(4 * 1024 * 1024)
        yield Uint8Array.of(1)
        if (tmpdir() === directory) assert.equal(readdirSync(directory).length, spool === 'auto' ? 1 : 0)
        throw new Error('end of probe')
      }
      await assert.rejects(readXlsx(large(), { spool }), /end of probe/)
      assert.deepEqual(readdirSync(directory), [])
    }
    let cancelled = false
    const input = new ReadableStream({ pull(c) { c.enqueue(data.subarray(0, 8)) }, cancel() { cancelled = true } })
    await assert.rejects(readXlsx(input, { ...options, limits: { maxInputBytes: 10 } }), { code: 'ERR_XLSX_LIMIT' })
    assert.equal(cancelled, true)
    assert.equal(input.locked, false)
    await assert.rejects(readXlsx((async function* () { yield data; throw new Error('stopped') })(), options), /stopped/)
    assert.deepEqual(readdirSync(directory), [])
  } finally {
    if (old === undefined) delete process.env.TMPDIR
    else process.env.TMPDIR = old
    rmSync(directory, { recursive: true, force: true })
  }
})
