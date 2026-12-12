import assert from 'node:assert/strict'
import { test } from 'node:test'
import { readPdfSummary, readPdfSummarySync } from '../index.js'
import { makeEncryptedPdf, makePdf } from './build-pdf.mjs'

test('read the count and properties without returning page objects', async () => {
  const data = makePdf(4, { title: 'Summary' })
  const sync = readPdfSummarySync(data)
  const task = readPdfSummary(data)
  data.fill(0)
  assert.deepEqual(await task, sync)
  assert.equal(sync.pageCount, 4)
  assert.equal(sync.title, 'Summary')
  assert.equal(sync.author, null)
  assert.ok(!('pages' in sync))
  const locked = makeEncryptedPdf(2, { user: 'secret' })
  await assert.rejects(readPdfSummary(locked), { code: 'ERR_PDF_PASSWORD' })
  assert.equal(readPdfSummarySync(locked, { password: 'secret' }).pageCount, 2)
})
