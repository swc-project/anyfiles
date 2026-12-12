import assert from 'node:assert/strict'
import test from 'node:test'
import {
  XlsxWorkbook, inspectXlsx, readXlsx, scanXlsxRows, scanXlsxSheets,
  scanXlsxSharedStrings, writeXlsxSync,
} from '../index.js'

test('async workbook readers snapshot the exact byte view before returning', async () => {
  const book = new XlsxWorkbook()
  book.addSheet('Sheet').set('A1', 'original')
  const data = writeXlsxSync(book, { strings: 'shared' })
  for (const source of [new ArrayBuffer(data.length), new SharedArrayBuffer(data.length),
    new DataView(new ArrayBuffer(data.length + 9), 5, data.length), Buffer.alloc(data.length)]) {
    const bytes = ArrayBuffer.isView(source)
      ? new Uint8Array(source.buffer, source.byteOffset, source.byteLength)
      : new Uint8Array(source)
    bytes.set(data)
    const pending = Promise.all([readXlsx, inspectXlsx, scanXlsxRows, scanXlsxSheets, scanXlsxSharedStrings]
      .map(read => read(source)))
    bytes.fill(0)
    const [copy, info, rows, sheets, strings] = await pending
    assert.equal(copy.sheet(0).get('A1'), 'original')
    assert.equal(info.tabs[0].name, 'Sheet')
    assert.equal((await rows.next()).value.values[0], 'original')
    assert.equal((await sheets.next()).value.tab.name, 'Sheet')
    assert.equal((await strings.next()).value.text, 'original')
    await Promise.all([rows.return(), sheets.return(), strings.return()])
  }
})
