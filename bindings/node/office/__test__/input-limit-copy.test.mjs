import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { test } from 'node:test'
import { fileURLToPath } from 'node:url'
import {
  XlsxWorkbook, inspectXlsx, inspectXlsxSync, readXlsx, readXlsxSync, scanXlsxRows, scanXlsxRowsSync,
  scanXlsxSharedStrings, scanXlsxSharedStringsSync, scanXlsxSheets, scanXlsxSheetsSync, writeXlsxSync,
} from '../index.js'

const APIS = {
  readXlsx, readXlsxSync, inspectXlsx, inspectXlsxSync, scanXlsxRows, scanXlsxRowsSync,
  scanXlsxSharedStrings, scanXlsxSharedStringsSync, scanXlsxSheets, scanXlsxSheetsSync,
}

async function call(read, ...args) {
  const result = await read(...args)
  if (result && typeof result.next === 'function') await result.return?.()
  return result
}

test('every byte API rejects an over-limit Uint8Array with ERR_XLSX_LIMIT', async () => {
  for (const [name, read] of Object.entries(APIS)) {
    await assert.rejects(
      async () => call(read, new Uint8Array(5), { limits: { maxInputBytes: 4 } }),
      { code: 'ERR_XLSX_LIMIT' },
      name,
    )
  }
})

// The WebAssembly build receives a byte input through its linear memory, so
// the call glue copies the whole input before the Rust code runs. Only the
// native build can avoid this copy.
const WASM_SKIP = ['true', 'error'].includes(process.env.NAPI_RS_FORCE_WASI) || process.env.NAPI_RS_WASI_FLAVOR
  ? 'the WebAssembly call glue copies the input into linear memory'
  : false

test('an over-limit input does not need a copy of the whole input', { skip: WASM_SKIP }, () => {
  // The child process reads the peak resident set size, which does not
  // shrink when the copy is freed.
  const script = `
    import { inspectXlsx, inspectXlsxSync, readXlsx, readXlsxSync, scanXlsxRowsSync, scanXlsxSheetsSync } from ${JSON.stringify(new URL('../index.js', import.meta.url).href)}
    const size = 192 * 1024 * 1024
    const data = new Uint8Array(size).fill(1)
    const options = { limits: { maxInputBytes: 64 * 1024 * 1024 } }
    const peak = () => process.resourceUsage().maxRSS * 1024
    const before = peak()
    for (const run of [
      () => readXlsxSync(data, options),
      () => inspectXlsxSync(data, options),
      () => scanXlsxRowsSync(data, options),
      () => scanXlsxSheetsSync(data, options),
      () => readXlsx(data, options),
      () => inspectXlsx(data, options),
    ]) {
      try { await run() } catch (error) { if (error.code !== 'ERR_XLSX_LIMIT') throw error; continue }
      throw new Error('no limit error')
    }
    console.log(JSON.stringify({ grown: peak() - before, size }))
  `
  const result = spawnSync(process.execPath, ['--input-type=module', '-e', script], { encoding: 'utf8' })
  assert.equal(result.status, 0, result.stderr)
  const { grown, size } = JSON.parse(result.stdout)
  assert.ok(grown < size / 2, `the peak memory grew by ${grown} bytes for an input of ${size} bytes`)
})

test('inputs within the limit keep their results', async () => {
  const book = new XlsxWorkbook()
  book.addSheet('One').set('A1', 'original')
  const data = writeXlsxSync(book, { strings: 'shared' })
  const options = { limits: { maxInputBytes: data.length } }
  assert.equal((await readXlsx(data, options)).sheet(0).get('A1'), 'original')
  assert.equal(readXlsxSync(data, options).sheet(0).get('A1'), 'original')
  assert.equal((await inspectXlsx(data, options)).tabs[0].name, 'One')
  assert.equal(inspectXlsxSync(data, options).tabs[0].name, 'One')
  assert.equal((await (await scanXlsxSharedStrings(data, options)).next()).value.text, 'original')
  assert.equal(scanXlsxSharedStringsSync(data, options).next().value.text, 'original')
  assert.equal((await (await scanXlsxRows(data, options)).next()).value.values[0], 'original')
  assert.equal(scanXlsxRowsSync(data, options).next().value.values[0], 'original')
  assert.equal((await (await scanXlsxSheets(data, options)).next()).value.tab.name, 'One')
  assert.equal(scanXlsxSheetsSync(data, options).next().value.tab.name, 'One')
  await assert.rejects(readXlsx(data, { limits: { maxInputBytes: data.length - 1 } }), { code: 'ERR_XLSX_LIMIT' })
})

test('option errors come before the input size error', async () => {
  await assert.rejects(readXlsx(new Uint8Array(5), { limits: { maxCells: 0, maxInputBytes: 4 } }), { code: 'ERR_XLSX_VALUE' })
})
