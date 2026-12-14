import assert from 'node:assert/strict'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ReadableStream } from 'node:stream/web'
import test from 'node:test'
import { pathToFileURL } from 'node:url'

import {
  XlsxWorkbook,
  inspectXlsx,
  inspectXlsxSync,
  readXlsx,
  readXlsxSync,
  scanXlsxRows,
  scanXlsxRowsSync,
  scanXlsxSharedStrings,
  scanXlsxSharedStringsSync,
  scanXlsxSheets,
  scanXlsxSheetsSync,
  streamXlsxEvents,
  streamXlsxEventsSync,
  streamXlsxRows,
  streamXlsxRowsSync,
  writeXlsx,
  writeXlsxFile,
  writeXlsxFileSync,
  writeXlsxStream,
  writeXlsxSync,
} from '../index.js'

async function drainReadableStream(rs) {
  const chunks = []
  for await (const chunk of rs) {
    chunks.push(Buffer.from(chunk))
  }
  return Buffer.concat(chunks)
}

test('XlsxWorkbook roundtrip across Buffer, ArrayBuffer, bounded view, URL, Blob, and streams', async () => {
  const wb = new XlsxWorkbook()
  wb.applyTheme('office2023')
  wb.properties = { title: 'Sales', creator: 'Tester' }
  wb.customProperties = { Revision: { type: 'i4', value: 7 }, Tag: 'v1' }
  const s1 = wb.addSheet('Summary')
  const s2 = wb.addSheet('Data')
  wb.activeTab = 'Data'
  wb.selectedTabs = ['Summary', 'Data']

  s1.set('A1', 'Hello')
  s2.writeRows('A1', [
    ['Item', 'Price', 'Qty', 'Total'],
    [
      { richText: [{ text: 'Alpha ', font: { bold: true } }, { text: 'One' }] },
      { value: 12.5, style: { numberFormat: '$#,##0.00' } },
      4,
      { formula: 'B2*C2', cached: 50 },
    ],
  ])
  s2.setLink('A2', { target: 'https://example.com', tooltip: 'Link' })
  s2.setNote('D2', { author: 'Tester', text: 'Checked' })

  const buf = await writeXlsx(wb, { strings: 'shared' })
  const bufSync = writeXlsxSync(wb)
  assert.ok(buf.byteLength > 0)
  assert.ok(bufSync.byteLength > 0)

  // Inspect sync & async
  const info = await inspectXlsx(buf)
  assert.equal(info.activeTab, 'Data')
  assert.equal(info.tabs.length, 2)
  assert.equal(info.properties.title, 'Sales')
  assert.equal(info.customProperties.Revision, 7)

  // Bounded view with non-zero byteOffset
  const padded = Buffer.concat([Buffer.from('XXXX'), buf, Buffer.from('YYYY')])
  const view = new Uint8Array(padded.buffer, padded.byteOffset + 4, buf.byteLength)
  const infoView = inspectXlsxSync(view)
  assert.equal(infoView.activeTab, 'Data')

  // ArrayBuffer (plus SharedArrayBuffer, matching WASI linear-memory buffers)
  const ab = new ArrayBuffer(buf.byteLength)
  new Uint8Array(ab).set(buf)
  const wbAb = readXlsxSync(ab)
  assert.equal(wbAb.sheet('Data').get('B2', { displayFormat: 'excel' }), '$12.50')
  assert.deepEqual(wbAb.sheet('Data').get('D2'), { formula: 'B2*C2', cached: 50 })
  assert.equal(wbAb.sheet('Data').get('D2', { formulas: 'cached' }), 50)
  assert.equal(wbAb.sheet('Data').getLink('A2')?.target, 'https://example.com')
  assert.equal(wbAb.sheet('Data').getNote('D2')?.text, 'Checked')

  if (typeof SharedArrayBuffer !== 'undefined') {
    const sab = new SharedArrayBuffer(buf.byteLength)
    new Uint8Array(sab).set(buf)
    const wbSab = readXlsxSync(sab)
    assert.equal(wbSab.sheet('Summary').get('A1'), 'Hello')
    const wbSabAsync = await readXlsx(sab)
    assert.equal(wbSabAsync.sheet('Summary').get('A1'), 'Hello')
  }

  // Blob
  const blob = new Blob([buf])
  const wbBlob = await readXlsx(blob)
  assert.equal(wbBlob.sheet('Summary').get('A1'), 'Hello')

  // writeXlsxStream -> readXlsx from Web ReadableStream
  const rs = await writeXlsxStream(wb)
  const wbStream = await readXlsx(rs)
  assert.equal(wbStream.sheet('Data').get('C2'), 4)

  // File + URL roundtrip
  const tmpDir = mkdtempSync(join(tmpdir(), 'anyfiles-office-xlsx-'))
  try {
    const filePath = join(tmpDir, 'out.xlsx')
    await writeXlsxFile(filePath, wb)
    const wbFromUrl = await readXlsx(pathToFileURL(filePath))
    assert.equal(wbFromUrl.sheet('Summary').get('A1'), 'Hello')

    const filePath2 = join(tmpDir, 'out2.xlsx')
    writeXlsxFileSync(pathToFileURL(filePath2), wb)
    const wbFromSync = readXlsxSync(filePath2)
    assert.equal(wbFromSync.sheet('Data').get('C2'), 4)
  } finally {
    rmSync(tmpDir, { recursive: true, force: true })
  }
})

test('records, writeRecords, scalarMatrix, coercions, and dates', async () => {
  const wb = new XlsxWorkbook()
  const sh = wb.addSheet('People')

  const writtenKeys = sh.writeRecords(
    [
      { name: 'Alice', age: 30, joined: new Date(Date.UTC(2024, 0, 15)) },
      { name: 'Bob', age: 25, joined: new Date(Date.UTC(2024, 5, 1)) },
    ],
    {
      columns: [
        { key: 'name', header: 'Name', width: 20 },
        { key: 'age', header: 'Age' },
        {
          key: 'joined',
          header: 'Joined',
          cell: (r) => ({ value: r.joined, style: { numberFormat: 'yyyy-mm-dd' } }),
        },
      ],
    },
  )
  assert.deepEqual(writtenKeys, ['name', 'age', 'joined'])

  const recs = Array.from(sh.records({ aliases: { Age: 'years' } }))
  assert.equal(recs.length, 2)
  assert.equal(recs[0].values.Name, 'Alice')
  assert.equal(recs[0].values.years, 30)

  const mat = sh.scalarMatrix({ range: 'A2:C3' })
  assert.equal(mat[0][0], 'Alice')
  assert.equal(mat[0][1], 30)
  assert.ok(mat[0][2] instanceof Date)
  assert.equal(mat[0][2].toISOString().slice(0, 10), '2024-01-15')

  // Coercions
  const sh2 = wb.addSheet('Coerce')
  sh2.writeRows(
    'A1',
    [['42.5', '=XLOOKUP(A1,B1:B2,C1:C2)', '{=SUM(A1:A2*B1:B2)}', Number.NaN]],
    {
      stringsToNumbers: true,
      stringsToFormulas: true,
      legacyArrayFormulas: true,
      futureFunctions: 'expand',
      nonFinite: 'nativeError',
    },
  )
  assert.equal(sh2.get('A1'), 42.5)
  assert.ok(sh2.get('B1').formula.includes('_xlfn.XLOOKUP'))
  assert.equal(sh2.get('C1').kind, 'array')
  assert.deepEqual(sh2.get('D1'), { error: '#VALUE!' })
  assert.deepEqual(
    sh2.formulaReferences('C1'),
    ['A1:A2', 'B1:B2'],
  )
})

test('objects, XlsxXml escape hatch, structural edits, and cachedValues save', async () => {
  const wb = new XlsxWorkbook()
  const sh = wb.addSheet('Report')
  sh.writeRows('A1', [
    ['Region', 'Sales'],
    ['North', 100],
    ['South', { formula: 'B2*2', cached: 200 }],
  ])

  sh.putObject({
    kind: 'table',
    name: 'SalesTbl',
    range: 'A1:B3',
    columns: [{ name: 'Region' }, { name: 'Sales', totalFunction: 'sum' }],
    header: true,
  })
  sh.putObject({
    kind: 'chart',
    name: 'SalesChart',
    type: 'column',
    anchor: 'D1:J14',
    series: [{ name: 'Sales', values: 'Report!$B$2:$B$3', categories: 'Report!$A$2:$A$3' }],
    styleIndex: 10,
  })
  await sh.putImage({
    name: 'Badge',
    anchor: 'D15',
    mediaType: 'image/svg+xml',
    data: new Blob(['<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"/>']),
  })

  // XlsxXml mutation on chart
  const chartXml = sh.xml('chart', 'SalesChart')
  assert.equal(chartXml.read('c:style/@val'), '10')
  chartXml.set('c:style/@val', '18')
  assert.equal(chartXml.read('c:style/@val'), '18')

  // Save with formulas: 'cachedValues'
  const cachedBuf = await writeXlsx(wb, { formulas: 'cachedValues' })
  const wb2 = await readXlsx(cachedBuf)
  assert.equal(wb2.sheet('Report').get('B3'), 200)
  const chartObj = wb2.sheet('Report').objects.find((o) => o.kind === 'chart')
  assert.equal(chartObj?.styleIndex, 18)
  const imgObj = wb2.sheet('Report').objects.find((o) => o.kind === 'image')
  assert.equal(imgObj?.mediaType, 'image/svg+xml')
  assert.ok(imgObj?.data instanceof Uint8Array)
})

test('streaming writers (streamXlsxRows, streamXlsxEvents) and streaming scanners', async () => {
  // streamXlsxRows with finish(lastRow) callback and chart sheet
  const stream = await streamXlsxRows(
    [
      {
        name: 'Items',
        settings: {
          finish(lastRow) {
            return {
              autoFilter: `A1:B${lastRow}`,
              layout: { freezeRows: 1 },
            }
          },
        },
        rows: (async function* () {
          yield [
            {
              value: 'Title',
              columnSpan: 2,
              spanBorders: 'copy',
              style: { borders: { top: { style: 'thin' }, bottom: { style: 'thin' } } },
            },
          ]
          yield ['A', 10]
          yield ['B', 20]
        })(),
      },
      {
        kind: 'chartSheet',
        name: 'Overview',
        chart: {
          kind: 'chart',
          name: 'C1',
          type: 'bar',
          anchor: 'A1:H10',
          series: [{ values: 'Items!$B$2:$B$3', categories: 'Items!$A$2:$A$3' }],
        },
      },
    ],
    { strings: 'shared' },
  )
  const buf = await drainReadableStream(stream)

  // scanXlsxSharedStrings async + sync
  const ssts = []
  for await (const e of await scanXlsxSharedStrings(buf)) ssts.push(e)
  assert.ok(ssts.some((e) => e.text === 'Title'))
  const sstsSync = Array.from(scanXlsxSharedStringsSync(buf))
  assert.equal(sstsSync.length, ssts.length)

  // scanXlsxRows async + sync
  const rows = []
  for await (const r of await scanXlsxRows(buf, { metadata: true })) rows.push(r)
  assert.equal(rows.length, 3)
  assert.equal(rows[2].values[1], 20)
  const rowsSync = Array.from(scanXlsxRowsSync(buf))
  assert.equal(rowsSync.length, 3)

  // scanXlsxSheets + mergeRanges()
  const sheets = []
  for await (const sh of await scanXlsxSheets(buf)) {
    const merges = []
    for await (const m of sh.mergeRanges()) merges.push(m)
    sheets.push({ name: sh.tab.name, merges })
  }
  assert.deepEqual(sheets, [{ name: 'Items', merges: ['A1:B1'] }])

  const sheetsSync = []
  for (const sh of scanXlsxSheetsSync(buf)) {
    sheetsSync.push({ name: sh.tab.name, merges: Array.from(sh.mergeRanges()) })
  }
  assert.deepEqual(sheetsSync, [{ name: 'Items', merges: ['A1:B1'] }])

  // streamXlsxRowsSync
  const syncChunks = Array.from(
    streamXlsxRowsSync([{ name: 'S', rows: [['k', 'v'], ['x', 1]] }]),
  )
  const syncBuf = Buffer.concat(syncChunks.map((c) => Buffer.from(c)))
  assert.equal(readXlsxSync(syncBuf).sheet('S').get('B2'), 1)

  // streamXlsxEvents with dynamic declare
  const evStream = await streamXlsxEvents(
    [{ name: 'First' }],
    [
      { sheet: 'First', row: ['a', 1] },
      { declare: { name: 'Second' } },
      { sheet: 'Second', row: ['b', 2] },
    ],
  )
  const evBuf = await drainReadableStream(evStream)
  const wbEv = await readXlsx(evBuf)
  assert.equal(wbEv.sheet('First').get('B1'), 1)
  assert.equal(wbEv.sheet('Second').get('B1'), 2)

  // streamXlsxEventsSync
  const evSyncBuf = Buffer.concat(
    Array.from(
      streamXlsxEventsSync(
        [{ name: 'Only' }],
        [{ sheet: 'Only', row: ['hello', 99] }],
      ),
    ).map((c) => Buffer.from(c)),
  )
  assert.equal(readXlsxSync(evSyncBuf).sheet('Only').get('B1'), 99)
})

test('structured errors (emptyInput, unsupportedFormat, lookup, ENOENT, invalid arg)', async () => {
  await assert.rejects(
    () => readXlsx(new Uint8Array(0)),
    (e) => e.code === 'ERR_XLSX_INVALID' && e.reason === 'emptyInput',
  )
  assert.throws(
    () => readXlsxSync(Buffer.from('not a zip')),
    (e) => e.code === 'ERR_XLSX_UNSUPPORTED' && e.reason === 'unsupportedFormat',
  )
  const wb = new XlsxWorkbook()
  wb.addSheet('Alpha')
  assert.throws(
    () => wb.sheet('Missing'),
    (e) =>
      e.code === 'ERR_XLSX_LOOKUP' &&
      e.requested === 'Missing' &&
      Array.isArray(e.available) &&
      e.available.includes('Alpha'),
  )
  await assert.rejects(
    () => readXlsx('/nonexistent/path/does-not-exist.xlsx'),
    (e) => e.code === 'ENOENT',
  )
  await assert.rejects(
    () => readXlsx(12345),
    (e) => e.code === 'ERR_INVALID_ARG_TYPE',
  )
})

test('non-finite formula caches are rejected and finite caches round-trip', () => {
  const wb = new XlsxWorkbook()
  const sheet = wb.addSheet('Cache')
  for (const cached of [Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
    assert.throws(() => sheet.set('A1', { formula: '1+1', cached }), /must be finite/)
    assert.throws(() => sheet.writeRows('A1', [[{ formula: '1+1', cached }]]), /must be finite/)
  }
  assert.throws(() => sheet.set('A1', Number.NaN), /must be finite/)
  sheet.set('A1', { formula: '1+1', cached: 2 })
  const reread = readXlsxSync(writeXlsxSync(wb))
  assert.deepEqual(reread.sheet('Cache').get('A1'), { formula: '1+1', cached: 2 })
})

test('readXlsx copies streamed chunks when producer reuses a mutable buffer', async () => {
  const wb = new XlsxWorkbook()
  wb.addSheet('S').set('A1', 'reused-chunk-ok')
  const bytes = await writeXlsx(wb)

  async function* reusedAsyncIter() {
    const scratch = new Uint8Array(64)
    for (let off = 0; off < bytes.byteLength; off += scratch.byteLength) {
      const len = Math.min(scratch.byteLength, bytes.byteLength - off)
      scratch.set(bytes.subarray(off, off + len), 0)
      yield scratch.subarray(0, len)
    }
  }
  const fromIter = await readXlsx(reusedAsyncIter())
  assert.equal(fromIter.sheet('S').get('A1'), 'reused-chunk-ok')

  const scratch2 = new Uint8Array(64)
  let off2 = 0
  const reusedStream = new ReadableStream({
    pull(controller) {
      if (off2 >= bytes.byteLength) {
        controller.close()
        return
      }
      const len = Math.min(scratch2.byteLength, bytes.byteLength - off2)
      scratch2.set(bytes.subarray(off2, off2 + len), 0)
      off2 += len
      controller.enqueue(scratch2.subarray(0, len))
    },
  })
  const fromStream = await readXlsx(reusedStream)
  assert.equal(fromStream.sheet('S').get('A1'), 'reused-chunk-ok')
})

test('readXlsx enforces default 512 MiB input limit before buffering oversized sources', async () => {
  const oversizedBlob = {
    size: 512 * 1024 * 1024 + 1,
    async arrayBuffer() {
      throw new Error('arrayBuffer() must not be called when size exceeds default limit')
    },
  }
  await assert.rejects(
    () => readXlsx(oversizedBlob),
    (e) => e.code === 'ERR_XLSX_LIMIT',
  )

  let chunksYielded = 0
  async function* oversizedIter() {
    const chunk = new Uint8Array(64)
    for (let i = 0; i < 10; i++) {
      chunksYielded += 1
      yield chunk
    }
  }
  await assert.rejects(
    () => readXlsx(oversizedIter(), { limits: { maxInputBytes: 128 } }),
    (e) => e.code === 'ERR_XLSX_LIMIT',
  )
  assert.equal(chunksYielded, 3)
})

test('decodeRecord preserves special header names such as __proto__', async () => {
  const wb = new XlsxWorkbook()
  const s = wb.addSheet('Headers')
  s.writeRows('A1', [
    ['__proto__', 'normal'],
    [42, 3],
  ])

  const wsRecs = Array.from(s.records())
  assert.equal(wsRecs.length, 1)
  assert.equal(Object.prototype.hasOwnProperty.call(wsRecs[0].values, '__proto__'), true)
  assert.equal(wsRecs[0].values['__proto__'], 42)
  assert.equal(wsRecs[0].values.normal, 3)
  assert.equal(Object.getPrototypeOf(wsRecs[0].values), Object.prototype)

  const bytes = await writeXlsx(wb)
  for await (const sheet of await scanXlsxSheets(bytes)) {
    const scannedRecs = []
    for await (const rec of sheet.records()) scannedRecs.push(rec)
    assert.equal(scannedRecs.length, 1)
    assert.equal(Object.prototype.hasOwnProperty.call(scannedRecs[0].values, '__proto__'), true)
    assert.equal(scannedRecs[0].values['__proto__'], 42)
    assert.equal(scannedRecs[0].values.normal, 3)
  }
})

test('local dateFields preserve years below 100 on write and read', async () => {
  const wb = new XlsxWorkbook()
  const s = wb.addSheet('Historical')
  const year50 = new Date(0)
  year50.setFullYear(50, 0, 1)
  year50.setHours(6, 30, 0, 0)
  s.writeRows('A1', [[year50]], { dateFields: 'local' })

  const gotLocal = s.get('A1', { dates: 'native', dateFields: 'local' })
  assert.ok(gotLocal instanceof Date)
  assert.equal(gotLocal.getFullYear(), 50)
  assert.equal(gotLocal.getMonth(), 0)
  assert.equal(gotLocal.getDate(), 1)
  assert.equal(gotLocal.getHours(), 6)
  assert.equal(gotLocal.getMinutes(), 30)

  const gotUtc = s.get('A1', { dates: 'native', dateFields: 'utc' })
  assert.ok(gotUtc instanceof Date)
  assert.equal(gotUtc.getUTCFullYear(), 50)
  assert.equal(gotUtc.getUTCMonth(), 0)
  assert.equal(gotUtc.getUTCDate(), 1)
})

test('scanXlsxSheets records honors explicit utc dateFields override', async () => {
  const wb = new XlsxWorkbook()
  const s = wb.addSheet('Dates')
  s.writeRows('A1', [['When'], [new Date(Date.UTC(2024, 0, 1))]])
  const bytes = await writeXlsx(wb)

  for await (const sheet of await scanXlsxSheets(bytes, {
    projection: { dates: 'native', dateFields: 'local' },
  })) {
    const recs = []
    for await (const rec of sheet.records({
      projection: { dates: 'native', dateFields: 'utc' },
    })) {
      recs.push(rec)
    }
    assert.equal(recs.length, 1)
    assert.ok(recs[0].values.When instanceof Date)
    assert.equal(recs[0].values.When.toISOString(), '2024-01-01T00:00:00.000Z')
  }

  for (const sheet of scanXlsxSheetsSync(bytes, {
    projection: { dates: 'native', dateFields: 'local' },
  })) {
    const recs = [...sheet.records({
      projection: { dates: 'native', dateFields: 'utc' },
    })]
    assert.equal(recs.length, 1)
    assert.ok(recs[0].values.When instanceof Date)
    assert.equal(recs[0].values.When.toISOString(), '2024-01-01T00:00:00.000Z')
  }
})

test('a sheet view cannot read another sheet, even from a prefetched batch', async () => {
  const book = new XlsxWorkbook()
  for (const name of ['First', 'Second']) {
    const sheet = book.addSheet(name)
    sheet.writeRows('A1', [['name'], [name], ['end']])
    sheet.merge('B1:C1')
  }
  const bytes = writeXlsxSync(book)
  const invalid = { code: 'ERR_XLSX_CURSOR' }
  for (const scan of [scanXlsxSheets, scanXlsxSheetsSync]) {
    for (const getView of [s => s.rows, s => s.records(), s => s.mergeRanges()]) {
      const cursor = await scan(bytes)
      const first = (await cursor.next()).value
      const old = getView(first)
      const second = (await cursor.next()).value
      await assert.rejects(async () => old.next(), invalid)
      assert.equal((await second.rows.next()).value.values[0], 'name')
      await assert.rejects(async () => second.records().next(), invalid)
      assert.equal((await second.rows.next()).value.values[0], 'Second')
      await cursor.return()
      await assert.rejects(async () => second.rows.next(), invalid)
    }
    const cursor = await scan(bytes)
    const sheet = (await cursor.next()).value
    assert.equal((await sheet.mergeRanges().next()).value, 'B1:C1')
    await assert.rejects(async () => sheet.rows.next(), invalid)
    await cursor.return()
  }
})

test('record batches retain headers and defer failures in later rows', async () => {
  const book = new XlsxWorkbook()
  book.addSheet('First').writeRows('A1', [['id'], ...Array.from({ length: 300 }, (_, i) => [i]), [300, 'tail']])
  book.addSheet('Second').writeRows('A1', [['new'], [7]])
  const data = writeXlsxSync(book)
  const sheets = scanXlsxSheetsSync(data, { limits: { maxCells: 160 } })
  const records = sheets.next().value.records()
  assert.equal(records.next().value.values.id, 0)
  assert.throws(() => Array.from(records), { code: 'ERR_XLSX_LIMIT' })
  sheets.return()
  for await (const sheet of await scanXlsxSheets(data)) {
    const rows = []
    for await (const record of sheet.records({ aliases: { id: 'key' } })) rows.push(record.values)
    if (sheet.tab.name === 'First') {
      assert.equal(rows.length, 301)
      assert.equal(rows[128].key, 128)
      assert.equal(rows[300].key, 300)
    } else {
      assert.deepEqual(rows, [{ new: 7 }])
    }
  }
  for (const sheet of scanXlsxSheetsSync(data)) {
    const rows = [...sheet.records({ headerMode: 'letters', missing: 'null' })]
    assert.deepEqual(rows[0].values, { A: 'id', B: null })
    assert.equal(rows.at(-1).values.B, 'tail')
    break
  }
})

test('custom properties keep names that are special on plain objects', () => {
  const names = ['__proto__', 'constructor', 'toString', 'hasOwnProperty', 'Ordinary']
  const input = JSON.parse(
    `{${names.map((n, i) => `${JSON.stringify(n)}: ${JSON.stringify(`value-${i}`)}`).join(',')}}`,
  )
  assert.ok(Object.prototype.hasOwnProperty.call(input, '__proto__'))

  const wb = new XlsxWorkbook()
  wb.addSheet('Props')
  wb.customProperties = input
  const direct = wb.customProperties
  assert.deepEqual(Object.keys(direct).sort(), [...names].sort())
  assert.equal(Object.getPrototypeOf(direct), Object.prototype)

  const saved = readXlsxSync(writeXlsxSync(wb)).customProperties
  assert.deepEqual(Object.keys(saved).sort(), [...names].sort())
  for (const [i, name] of names.entries()) {
    assert.equal(Object.getOwnPropertyDescriptor(saved, name).value, `value-${i}`, name)
  }
})

test('writeRecords places column widths at the start column of every address form', () => {
  const starts = ['$C$5', 'C5', '$C5', 'C$5', 'c5', [5, 3]]
  for (const start of starts) {
    const wb = new XlsxWorkbook()
    const sh = wb.addSheet('Data')
    sh.writeRecords([{ name: 'Ada', age: 36 }], {
      start,
      header: false,
      columns: [
        { key: 'name', width: 24 },
        { key: 'age', width: 12 },
      ],
    })
    const label = JSON.stringify(start)
    assert.equal(sh.get('C5'), 'Ada', label)
    assert.equal(sh.axis('column', 1).size, undefined, label)
    assert.equal(sh.axis('column', 3).size, 24, label)
    assert.equal(sh.axis('column', 4).size, 12, label)
  }
})
