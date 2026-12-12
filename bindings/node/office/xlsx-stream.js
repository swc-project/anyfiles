'use strict'

const binding = require('./binding.js')
const {
  SCAN_BATCH_SIZE,
  typeError,
  toUint8ArrayFromSourceSync,
  openSource,
  bytesToReadableStream,
  bytesToChunkIterator,
} = require('./xlsx-source.js')
const {
  encodeScalar,
  encodeInputRow,
  decodeRow,
  decodeRecord,
  encodeWriteOptions,
  encodeReadOptions,
  encodeScanOptions,
  encodeStreamSheetSettings,
  encodeSheetEndResult,
} = require('./xlsx-codec.js')

// WASI descriptors belong to the instance that opened the file. Async tasks
// may run on different workers, so keep file scans on the calling instance.
function fileScanner(open, openSync) {
  if (binding.__napiBindingTarget !== 'wasm32-wasi') return open
  return (path, options) => {
    const scanner = openSync(path, options)
    const close = () => scanner.close()
    if (scanner.nextBatchSync) {
      return { close, nextBatch: size => scanner.nextBatchSync(size) }
    }
    return {
      close,
      nextSheet: () => scanner.nextSheetSync(),
      nextRowBatch: size => scanner.nextRowBatchSync(size),
      collectRecords: opts => scanner.collectRecordsSync(opts),
      takeMergeRanges: () => scanner.takeMergeRangesSync(),
    }
  }
}

const openSstFile = fileScanner(binding.xlsxScanSstFile, binding.xlsxScanSstFileSync)
const openRowsFile = fileScanner(binding.xlsxScanRowsFile, binding.xlsxScanRowsFileSync)
const openSheetsFile = fileScanner(binding.xlsxScanSheetsFile, binding.xlsxScanSheetsFileSync)

async function scanXlsxSharedStrings(source, options) {
  const optsJson = encodeReadOptions(options) || null
  const scanner = await openSource(source, options, optsJson, openSstFile, binding.xlsxScanSstBytes)
  return (async function* () {
    try {
      for (;;) {
        const raw = await scanner.nextBatch(SCAN_BATCH_SIZE)
        const batch = JSON.parse(raw)
        if (batch.length === 0) break
        for (const item of batch) yield item
      }
    } finally {
      scanner.close()
    }
  })()
}

function scanXlsxSharedStringsSync(source, options) {
  const resolved = toUint8ArrayFromSourceSync(source, 'source')
  const optsJson = encodeReadOptions(options) || null
  const scanner =
    resolved.kind === 'path'
      ? binding.xlsxScanSstFileSync(resolved.path, optsJson)
      : binding.xlsxScanSstBytesSync(resolved.bytes, optsJson)
  return (function* () {
    try {
      for (;;) {
        const raw = scanner.nextBatchSync(SCAN_BATCH_SIZE)
        const batch = JSON.parse(raw)
        if (batch.length === 0) break
        for (const item of batch) yield item
      }
    } finally {
      scanner.close()
    }
  })()
}

async function scanXlsxRows(source, options) {
  const optsJson = encodeScanOptions(options) || null
  const local = options?.projection?.dateFields === 'local'
  const scanner = await openSource(source, options, optsJson, openRowsFile, binding.xlsxScanRowsBytes)
  return (async function* () {
    try {
      for (;;) {
        const raw = await scanner.nextBatch(SCAN_BATCH_SIZE)
        const batch = JSON.parse(raw)
        if (batch.length === 0) break
        for (const r of batch) yield decodeRow(r, local)
      }
    } finally {
      scanner.close()
    }
  })()
}

function scanXlsxRowsSync(source, options) {
  const resolved = toUint8ArrayFromSourceSync(source, 'source')
  const optsJson = encodeScanOptions(options) || null
  const local = options?.projection?.dateFields === 'local'
  const scanner =
    resolved.kind === 'path'
      ? binding.xlsxScanRowsFileSync(resolved.path, optsJson)
      : binding.xlsxScanRowsBytesSync(resolved.bytes, optsJson)
  return (function* () {
    try {
      for (;;) {
        const raw = scanner.nextBatchSync(SCAN_BATCH_SIZE)
        const batch = JSON.parse(raw)
        if (batch.length === 0) break
        for (const r of batch) yield decodeRow(r, local)
      }
    } finally {
      scanner.close()
    }
  })()
}

// The native scanner owns one current sheet. Invalidate even prefetched
// values before advancing, and let an in-flight native read finish first.
function sheetView() {
  let mode
  let active = true
  let pending
  function check(expected) {
    if (expected && mode !== expected) {
      throw Object.assign(new Error(`Cannot resume ${expected} after ${mode}`), { code: 'ERR_XLSX_CURSOR' })
    }
    if (!active) throw Object.assign(new Error('The sheet cursor has expired'), { code: 'ERR_XLSX_CURSOR' })
  }
  return {
    check,
    start(next) {
      check()
      if (mode && (next !== 'merges' || mode === 'merges' || pending)) {
        throw Object.assign(new Error(`Cannot read ${next} after ${mode}`), { code: 'ERR_XLSX_CURSOR' })
      }
      mode = next
    },
    async read(operation) {
      check()
      try {
        pending = operation()
        const value = await pending
        check()
        return value
      } finally {
        pending = undefined
      }
    },
    expire() {
      active = false
      return pending
    },
  }
}

async function scanXlsxSheets(source, options) {
  const optsJson = encodeScanOptions(options) || null
  const local = options?.projection?.dateFields === 'local'
  const scanner = await openSource(source, options, optsJson, openSheetsFile, binding.xlsxScanSheetsBytes)
  return (async function* () {
    try {
      for (;;) {
        const metaRaw = await scanner.nextSheet()
        if (metaRaw === null || metaRaw === undefined) break
        const meta = JSON.parse(metaRaw)
        const view = sheetView()
        const sheetObj = {
          tab: meta.tab,
          dateSystem: meta.dateSystem,
          declaredRange: meta.declaredRange,
          rows: (async function* () {
            view.start('rows')
            for (;;) {
              view.check('rows')
              const raw = await view.read(() => scanner.nextRowBatch(SCAN_BATCH_SIZE))
              const batch = JSON.parse(raw)
              if (batch.length === 0) break
              for (const r of batch) {
                view.check('rows')
                yield decodeRow(r, local)
              }
            }
          })(),
          records(recOpts) {
            const rlocal =
              recOpts?.projection !== undefined
                ? recOpts.projection?.dateFields === 'local'
                : local
            let roJson = null
            if (recOpts) {
              const copy = Object.assign({}, recOpts)
              if (copy.fallback !== undefined) {
                copy.fallback = encodeScalar(copy.fallback, rlocal)
              }
              roJson = JSON.stringify(copy)
            }
            return (async function* () {
              view.start('records')
              for (;;) {
                view.check('records')
                const raw = await view.read(() => scanner.collectRecords(roJson))
                const list = JSON.parse(raw)
                if (list.length === 0) break
                for (const rec of list) {
                  view.check('records')
                  yield decodeRecord(rec, rlocal)
                }
              }
            })()
          },
          mergeRanges() {
            return (async function* () {
              view.start('merges')
              const list = await view.read(() => scanner.takeMergeRanges())
              for (const m of list) {
                view.check()
                yield m
              }
            })()
          },
        }
        try {
          yield sheetObj
        } finally {
          await view.expire()
        }
      }
    } finally {
      scanner.close()
    }
  })()
}

function scanXlsxSheetsSync(source, options) {
  const resolved = toUint8ArrayFromSourceSync(source, 'source')
  const optsJson = encodeScanOptions(options) || null
  const local = options?.projection?.dateFields === 'local'
  const scanner =
    resolved.kind === 'path'
      ? binding.xlsxScanSheetsFileSync(resolved.path, optsJson)
      : binding.xlsxScanSheetsBytesSync(resolved.bytes, optsJson)
  return (function* () {
    try {
      for (;;) {
        const metaRaw = scanner.nextSheetSync()
        if (metaRaw === null || metaRaw === undefined) break
        const meta = JSON.parse(metaRaw)
        const view = sheetView()
        const sheetObj = {
          tab: meta.tab,
          dateSystem: meta.dateSystem,
          declaredRange: meta.declaredRange,
          rows: (function* () {
            view.start('rows')
            for (;;) {
              view.check('rows')
              const raw = scanner.nextRowBatchSync(SCAN_BATCH_SIZE)
              const batch = JSON.parse(raw)
              if (batch.length === 0) break
              for (const r of batch) {
                view.check('rows')
                yield decodeRow(r, local)
              }
            }
          })(),
          records(recOpts) {
            const rlocal =
              recOpts?.projection !== undefined
                ? recOpts.projection?.dateFields === 'local'
                : local
            let roJson = null
            if (recOpts) {
              const copy = Object.assign({}, recOpts)
              if (copy.fallback !== undefined) {
                copy.fallback = encodeScalar(copy.fallback, rlocal)
              }
              roJson = JSON.stringify(copy)
            }
            return (function* () {
              view.start('records')
              for (;;) {
                view.check('records')
                const raw = scanner.collectRecordsSync(roJson)
                const list = JSON.parse(raw)
                if (list.length === 0) break
                for (const rec of list) {
                  view.check('records')
                  yield decodeRecord(rec, rlocal)
                }
              }
            })()
          },
          mergeRanges() {
            return (function* () {
              view.start('merges')
              const list = scanner.takeMergeRangesSync()
              for (const m of list) {
                view.check()
                yield m
              }
            })()
          },
        }
        try {
          yield sheetObj
        } finally {
          view.expire()
        }
      }
    } finally {
      scanner.close()
    }
  })()
}

function rowSettings(item) {
  const { name, settings } = item
  const sheet = { name, ...settings }
  if (sheet.name !== name) {
    const error = new TypeError('settings.name must match the sheet name')
    error.code = 'ERR_INVALID_ARG_VALUE'
    throw error
  }
  return sheet
}

async function streamXlsxRows(sheets, options) {
  const local = options?.coercion?.dateFields === 'local'
  const writer = new binding.NativeXlsxStreamWriter(encodeWriteOptions(options) || null)
  for (const item of sheets) {
    if (item && item.kind === 'chartSheet') {
      writer.declareChartSheet(JSON.stringify(item))
      continue
    }
    const settings = rowSettings(item)
    writer.declareSheet(encodeStreamSheetSettings(settings))
    const batch = []
    for await (const row of item.rows) {
      batch.push(encodeInputRow(row, local))
      if (batch.length >= SCAN_BATCH_SIZE) {
        writer.pushRows(settings.name, JSON.stringify(batch))
        batch.length = 0
      }
    }
    if (batch.length > 0) {
      writer.pushRows(settings.name, JSON.stringify(batch))
    }
    let endJson = null
    if (typeof settings.finish === 'function') {
      const lastRow = writer.lastRowOf(settings.name)
      const res = await settings.finish(lastRow)
      endJson = encodeSheetEndResult(res) || null
    }
    writer.finishSheet(settings.name, endJson)
  }
  const buf = await writer.finishBytes()
  return bytesToReadableStream(buf)
}

function streamXlsxRowsSync(sheets, options) {
  const local = options?.coercion?.dateFields === 'local'
  const writer = new binding.NativeXlsxStreamWriter(encodeWriteOptions(options) || null)
  for (const item of sheets) {
    if (item && item.kind === 'chartSheet') {
      writer.declareChartSheet(JSON.stringify(item))
      continue
    }
    const settings = rowSettings(item)
    writer.declareSheet(encodeStreamSheetSettings(settings))
    const batch = []
    for (const row of item.rows) {
      batch.push(encodeInputRow(row, local))
      if (batch.length >= SCAN_BATCH_SIZE) {
        writer.pushRows(settings.name, JSON.stringify(batch))
        batch.length = 0
      }
    }
    if (batch.length > 0) {
      writer.pushRows(settings.name, JSON.stringify(batch))
    }
    let endJson = null
    if (typeof settings.finish === 'function') {
      const lastRow = writer.lastRowOf(settings.name)
      const res = settings.finish(lastRow)
      if (typeof res?.then === 'function') throw typeError('finish result', 'synchronous')
      endJson = encodeSheetEndResult(res) || null
    }
    writer.finishSheet(settings.name, endJson)
  }
  const buf = writer.finishBytesSync()
  return bytesToChunkIterator(buf)
}

async function streamXlsxEvents(sheets, rows, options) {
  const local = options?.coercion?.dateFields === 'local'
  const writer = new binding.NativeXlsxStreamWriter(encodeWriteOptions(options) || null)
  const finishCallbacks = []

  const declareOne = (item) => {
    if (item && item.kind === 'chartSheet') {
      writer.declareChartSheet(JSON.stringify(item))
    } else {
      writer.declareSheet(encodeStreamSheetSettings(item))
      finishCallbacks.push({ name: item.name, finish: item.finish })
    }
  }

  for (const item of sheets) {
    declareOne(item)
  }

  for await (const ev of rows) {
    if (ev && Object.prototype.hasOwnProperty.call(ev, 'declare')) {
      declareOne(ev.declare)
    } else if (ev && typeof ev.sheet === 'string') {
      writer.pushRows(ev.sheet, JSON.stringify([encodeInputRow(ev.row, local)]))
    } else {
      throw typeError('event', 'an XlsxRowEvent or XlsxDeclareSheet')
    }
  }

  for (const entry of finishCallbacks) {
    let endJson = null
    if (typeof entry.finish === 'function') {
      const lastRow = writer.lastRowOf(entry.name)
      const res = await entry.finish(lastRow)
      endJson = encodeSheetEndResult(res) || null
    }
    writer.finishSheet(entry.name, endJson)
  }

  const buf = await writer.finishBytes()
  return bytesToReadableStream(buf)
}

function streamXlsxEventsSync(sheets, rows, options) {
  const local = options?.coercion?.dateFields === 'local'
  const writer = new binding.NativeXlsxStreamWriter(encodeWriteOptions(options) || null)
  const finishCallbacks = []

  const declareOne = (item) => {
    if (item && item.kind === 'chartSheet') {
      writer.declareChartSheet(JSON.stringify(item))
    } else {
      writer.declareSheet(encodeStreamSheetSettings(item))
      finishCallbacks.push({ name: item.name, finish: item.finish })
    }
  }

  for (const item of sheets) {
    declareOne(item)
  }

  for (const ev of rows) {
    if (ev && Object.prototype.hasOwnProperty.call(ev, 'declare')) {
      declareOne(ev.declare)
    } else if (ev && typeof ev.sheet === 'string') {
      writer.pushRows(ev.sheet, JSON.stringify([encodeInputRow(ev.row, local)]))
    } else {
      throw typeError('event', 'an XlsxRowEvent or XlsxDeclareSheet')
    }
  }

  for (const entry of finishCallbacks) {
    let endJson = null
    if (typeof entry.finish === 'function') {
      const lastRow = writer.lastRowOf(entry.name)
      const res = entry.finish(lastRow)
      if (typeof res?.then === 'function') throw typeError('finish result', 'synchronous')
      endJson = encodeSheetEndResult(res) || null
    }
    writer.finishSheet(entry.name, endJson)
  }

  const buf = writer.finishBytesSync()
  return bytesToChunkIterator(buf)
}

module.exports = {
  scanXlsxSharedStrings,
  scanXlsxSharedStringsSync,
  scanXlsxRows,
  scanXlsxRowsSync,
  scanXlsxSheets,
  scanXlsxSheetsSync,
  streamXlsxRows,
  streamXlsxRowsSync,
  streamXlsxEvents,
  streamXlsxEventsSync,
}
