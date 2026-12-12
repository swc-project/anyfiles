import assert from 'node:assert/strict'
import test from 'node:test'
import { XlsxWorkbook, readXlsxSync, writeXlsxSync } from '../index.js'

test('content edits warn of potentially stale cached results', () => {
  const original = new XlsxWorkbook()
  const sheet = original.addSheet('Data')
  sheet.set('A1', 5)
  sheet.set('C1', { formula: 'A1*2', cached: 10 })
  const book = readXlsxSync(writeXlsxSync(original))
  assert.equal(book.hasContentEdits, false)
  book.sheet(0).set([1, 1], 20)
  assert.equal(book.hasContentEdits, true)
  const saved = writeXlsxSync(book, { formulas: 'cachedValues' })
  assert.equal(readXlsxSync(saved).sheet(0).get('C1'), 10)
  assert.equal(book.hasContentEdits, true)
})

test('XML writes mark the reloaded workbook as edited, but reads do not', () => {
  const original = new XlsxWorkbook()
  original.addSheet('Data').set('A1', 5)
  const book = readXlsxSync(writeXlsxSync(original))
  const cell = book.sheet(0).xml('cell', 'A1')
  assert.equal(cell.read('s:v'), '5')
  assert.equal(book.hasContentEdits, false)
  cell.set('s:v', '20')
  assert.equal(book.sheet(0).get('A1'), 20)
  assert.equal(book.hasContentEdits, true)
})
