import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  XlsxWorkbook, inspectXlsx, inspectXlsxSync, readXlsx, readXlsxSync, scanXlsxRows, scanXlsxRowsSync,
  scanXlsxSharedStrings, scanXlsxSharedStringsSync, scanXlsxSheets, scanXlsxSheetsSync, writeXlsxSync,
} from '../index.js'

const ASYNC = { readXlsx, inspectXlsx, scanXlsxRows, scanXlsxSharedStrings, scanXlsxSheets }
const SYNC = { readXlsxSync, inspectXlsxSync, scanXlsxRowsSync, scanXlsxSharedStringsSync, scanXlsxSheetsSync }
const INVALID = [Infinity, -Infinity, NaN, -1, 2.5, 2 ** 64, '10', true]

function workbook() {
  const book = new XlsxWorkbook()
  book.addSheet('One').set('A1', 'original')
  // `writeXlsxSync` returns a view of the linear memory of the WebAssembly
  // module. The module copies the whole memory each time that it gets such a
  // view back, until it runs out of memory, so the tests use their own copy.
  return new Uint8Array(writeXlsxSync(book, { strings: 'shared' }))
}

// Sources that count how much the reader consumes.
function sources(data) {
  const state = { reads: 0 }
  const make = {
    blob: () => ({
      size: data.length,
      async arrayBuffer() { state.reads++; return data.buffer.slice(data.byteOffset, data.byteOffset + data.length) },
    }),
    stream: () => new ReadableStream({
      pull(controller) { state.reads++; controller.enqueue(data); controller.close() },
    }, { highWaterMark: 0 }),
    iterable: () => (async function* () { state.reads++; yield data })(),
  }
  return { state, make }
}

for (const [name, read] of Object.entries(ASYNC)) {
  test(`${name} rejects an invalid input limit before it reads the source`, async () => {
    const data = workbook()
    for (const value of INVALID) {
      const { state, make } = sources(data)
      for (const create of Object.values(make)) {
        await assert.rejects(
          read(create(), { limits: { maxInputBytes: value } }),
          { code: typeof value === 'number' ? 'ERR_OUT_OF_RANGE' : 'ERR_INVALID_ARG_TYPE' },
          `${String(value)}`,
        )
      }
      assert.equal(state.reads, 0, `${String(value)}`)
    }
  })

  test(`${name} keeps a small finite limit and the results below it`, async () => {
    const data = workbook()
    for (const create of Object.values(sources(data).make)) {
      await assert.rejects(read(create(), { limits: { maxInputBytes: 100 } }), { code: 'ERR_XLSX_LIMIT' })
      await read(create(), { limits: { maxInputBytes: data.length } })
    }
    await read(data, { limits: { maxInputBytes: data.length } })
  })
}

for (const [name, read] of Object.entries(SYNC)) {
  test(`${name} throws for an invalid limit`, () => {
    const data = workbook()
    for (const value of INVALID) {
      assert.throws(() => read(data, { limits: { maxInputBytes: value } }), { code: /^ERR_(OUT_OF_RANGE|INVALID_ARG_TYPE)$/ })
    }
  })
}

test('the other limits are checked too', async () => {
  const data = workbook()
  for (const key of ['maxExpandedBytes', 'maxCells']) {
    await assert.rejects(readXlsx(data, { limits: { [key]: Infinity } }), { code: 'ERR_OUT_OF_RANGE' })
    assert.throws(() => readXlsxSync(data, { limits: { [key]: -1 } }), { code: 'ERR_OUT_OF_RANGE' })
  }
  assert.equal((await readXlsx(data, { limits: { maxInputBytes: null, maxCells: undefined } })).sheet(0).get('A1'), 'original')
})
