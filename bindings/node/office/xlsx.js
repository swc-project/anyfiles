'use strict'

const { Buffer } = require('node:buffer')
const { ReadableStream } = require('node:stream/web')
const { fileURLToPath } = require('node:url')
const binding = require('./binding.js')

const STREAM_CHUNK_SIZE = 64 * 1024
const SCAN_BATCH_SIZE = 256
const DEFAULT_MAX_INPUT_BYTES = 512 * 1024 * 1024

function typeError(name, expected) {
  const err = new TypeError(`The "${name}" argument must be ${expected}`)
  err.code = 'ERR_INVALID_ARG_TYPE'
  return err
}

function resolvePath(input, argName) {
  if (typeof input === 'string') return input
  if (input instanceof URL) {
    if (input.protocol !== 'file:') {
      const err = new TypeError(`The "${argName}" URL must be of scheme file`)
      err.code = 'ERR_INVALID_URL_SCHEME'
      throw err
    }
    return fileURLToPath(input)
  }
  throw typeError(argName, 'a string or file URL')
}

function isArrayBufferLike(v) {
  return (
    v instanceof ArrayBuffer ||
    (typeof SharedArrayBuffer !== 'undefined' && v instanceof SharedArrayBuffer)
  )
}

function toUint8ArrayFromSourceSync(source, argName) {
  if (typeof source === 'string' || source instanceof URL) {
    return { kind: 'path', path: resolvePath(source, argName) }
  }
  if (isArrayBufferLike(source)) {
    return { kind: 'bytes', bytes: new Uint8Array(source) }
  }
  if (ArrayBuffer.isView(source)) {
    return {
      kind: 'bytes',
      bytes: new Uint8Array(source.buffer, source.byteOffset, source.byteLength),
    }
  }
  throw typeError(argName, 'a path, URL, ArrayBuffer, or ArrayBufferView')
}

function isReadableStream(v) {
  return v != null && typeof v === 'object' && typeof v.getReader === 'function'
}

function isAsyncIterable(v) {
  return v != null && typeof v === 'object' && typeof v[Symbol.asyncIterator] === 'function'
}

function isBlob(v) {
  return (
    v != null &&
    typeof v === 'object' &&
    typeof v.arrayBuffer === 'function' &&
    typeof v.size === 'number'
  )
}

function limitExceededError(limit) {
  const err = new Error(`input size exceeds maxInputBytes limit of ${limit}`)
  err.code = 'ERR_XLSX_LIMIT'
  return err
}

async function resolveAsyncSource(source, maxInputBytes, argName) {
  const effectiveLimit = maxInputBytes ?? DEFAULT_MAX_INPUT_BYTES
  if (typeof source === 'string' || source instanceof URL) {
    return { kind: 'path', path: resolvePath(source, argName) }
  }
  if (isArrayBufferLike(source)) {
    return { kind: 'bytes', bytes: new Uint8Array(source) }
  }
  if (ArrayBuffer.isView(source)) {
    return {
      kind: 'bytes',
      bytes: new Uint8Array(source.buffer, source.byteOffset, source.byteLength),
    }
  }
  if (isBlob(source)) {
    if (source.size > effectiveLimit) {
      throw limitExceededError(effectiveLimit)
    }
    const ab = await source.arrayBuffer()
    if (ab.byteLength > effectiveLimit) {
      throw limitExceededError(effectiveLimit)
    }
    return { kind: 'bytes', bytes: new Uint8Array(ab) }
  }
  if (isReadableStream(source)) {
    const reader = source.getReader()
    const chunks = []
    let total = 0
    try {
      for (;;) {
        const { done, value } = await reader.read()
        if (done) break
        if (!ArrayBuffer.isView(value)) {
          throw typeError(argName, 'a stream of Uint8Array chunks')
        }
        total += value.byteLength
        if (total > effectiveLimit) {
          await reader.cancel().catch(() => {})
          throw limitExceededError(effectiveLimit)
        }
        chunks.push(new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice())
      }
    } finally {
      try {
        reader.releaseLock()
      } catch {}
    }
    return { kind: 'bytes', bytes: Buffer.concat(chunks, total) }
  }
  if (isAsyncIterable(source)) {
    const chunks = []
    let total = 0
    for await (const value of source) {
      if (!ArrayBuffer.isView(value)) {
        throw typeError(argName, 'an async iterable of Uint8Array chunks')
      }
      total += value.byteLength
      if (total > effectiveLimit) {
        throw limitExceededError(effectiveLimit)
      }
      chunks.push(new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice())
    }
    return { kind: 'bytes', bytes: Buffer.concat(chunks, total) }
  }
  throw typeError(argName, 'a path, URL, ArrayBuffer, ArrayBufferView, Blob, or stream')
}

function bytesToBase64(bytes) {
  if (bytes instanceof Buffer) return bytes.toString('base64')
  if (isArrayBufferLike(bytes)) return Buffer.from(bytes).toString('base64')
  if (ArrayBuffer.isView(bytes)) {
    return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString('base64')
  }
  throw typeError('data', 'a Uint8Array or Buffer')
}

function base64ToUint8Array(b64) {
  const buf = Buffer.from(b64, 'base64')
  return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength)
}

function makeLocalDate(year, monthIndex, day, hours, minutes, seconds, ms) {
  const d = new Date(0)
  d.setFullYear(year, monthIndex, day)
  d.setHours(hours, minutes, seconds, ms)
  return d
}

function makeUtcMs(year, monthIndex, day, hours, minutes, seconds, ms) {
  const d = new Date(0)
  d.setUTCFullYear(year, monthIndex, day)
  d.setUTCHours(hours, minutes, seconds, ms)
  return d.getTime()
}

function encodeScalar(v, localDateFields) {
  if (v === null) return null
  const t = typeof v
  if (t === 'string' || t === 'boolean') return v
  if (t === 'number') {
    if (Number.isNaN(v)) return { $t: 'nan' }
    if (!Number.isFinite(v)) return { $t: v > 0 ? 'inf' : '-inf' }
    return v
  }
  if (v instanceof Date) {
    const ms = v.getTime()
    if (Number.isNaN(ms)) return { $t: 'invalidDate' }
    if (localDateFields) {
      return {
        $t: 'date',
        ms: makeUtcMs(
          v.getFullYear(),
          v.getMonth(),
          v.getDate(),
          v.getHours(),
          v.getMinutes(),
          v.getSeconds(),
          v.getMilliseconds(),
        ),
      }
    }
    return { $t: 'date', ms }
  }
  if (t === 'object') {
    if (typeof v.error === 'string' && Object.keys(v).length === 1) {
      return { $t: 'error', error: v.error }
    }
    if (typeof v.serial === 'number' && typeof v.kind === 'string') {
      return { $t: 'temporal', kind: v.kind, serial: v.serial }
    }
    if (typeof v.numberText === 'string') {
      return { $t: 'numtok', numberText: v.numberText }
    }
  }
  throw typeError('value', 'a valid XlsxScalar')
}

function encodeValue(v, localDateFields) {
  if (v === null || typeof v !== 'object' || v instanceof Date) {
    return encodeScalar(v, localDateFields)
  }
  if (typeof v.formula === 'string') {
    const out = { $t: 'formula', formula: v.formula }
    if (v.cached !== undefined) out.cached = encodeScalar(v.cached, localDateFields)
    if (v.range !== undefined) out.range = v.range
    if (v.kind !== undefined) out.kind = v.kind
    return out
  }
  if (Array.isArray(v.richText)) {
    return { $t: 'rich', runs: v.richText }
  }
  return encodeScalar(v, localDateFields)
}

function isPlainValueObject(v) {
  if (v === null || typeof v !== 'object' || v instanceof Date) return true
  if (typeof v.formula === 'string') return true
  if (Array.isArray(v.richText)) return true
  if (typeof v.error === 'string' && Object.keys(v).length === 1) return true
  if (typeof v.serial === 'number' && typeof v.kind === 'string') return true
  if (typeof v.numberText === 'string') return true
  return false
}

function encodeCellWrite(cw, localDateFields) {
  const out = { $t: 'cell' }
  if (Object.prototype.hasOwnProperty.call(cw, 'value') && cw.value !== undefined) {
    out.value = encodeValue(cw.value, localDateFields)
  }
  if (cw.style !== undefined) out.style = cw.style
  if (cw.styleName !== undefined) out.styleName = cw.styleName
  if (cw.link !== undefined) out.link = cw.link
  if (cw.note !== undefined) out.note = cw.note
  if (cw.skip !== undefined) out.skip = cw.skip
  if (cw.rowSpan !== undefined) out.rowSpan = cw.rowSpan
  if (cw.columnSpan !== undefined) out.columnSpan = cw.columnSpan
  if (cw.spanBorders !== undefined) out.spanBorders = cw.spanBorders
  if (cw.height !== undefined) out.height = cw.height
  return out
}

function encodeInputCell(v, localDateFields) {
  if (v === undefined) return { $t: 'skip' }
  if (!isPlainValueObject(v)) return encodeCellWrite(v, localDateFields)
  return encodeValue(v, localDateFields)
}

function encodeInputRow(row, localDateFields) {
  if (Array.isArray(row)) {
    const out = new Array(row.length)
    for (let i = 0; i < row.length; i += 1) {
      out[i] = i in row ? encodeInputCell(row[i], localDateFields) : { $t: 'skip' }
    }
    return out
  }
  if (row && typeof row === 'object' && Array.isArray(row.values)) {
    const vals = new Array(row.values.length)
    for (let i = 0; i < row.values.length; i += 1) {
      vals[i] =
        i in row.values ? encodeInputCell(row.values[i], localDateFields) : { $t: 'skip' }
    }
    const out = { values: vals }
    if (row.index !== undefined) out.index = row.index
    if (row.layout !== undefined) out.layout = row.layout
    return out
  }
  throw typeError('row', 'an array of cells or an XlsxRowWrite object')
}

function decodeValue(v, localDateFields) {
  if (v === null || typeof v !== 'object') return v
  switch (v.$t) {
    case 'nan':
      return Number.NaN
    case 'inf':
      return Number.POSITIVE_INFINITY
    case '-inf':
      return Number.NEGATIVE_INFINITY
    case 'temporal':
      return { kind: v.kind, serial: v.serial }
    case 'error':
      return { error: v.error }
    case 'numtok':
      return { numberText: v.numberText }
    case 'invalidDate':
      return new Date(Number.NaN)
    case 'date': {
      if (localDateFields) {
        const d = new Date(v.ms)
        return makeLocalDate(
          d.getUTCFullYear(),
          d.getUTCMonth(),
          d.getUTCDate(),
          d.getUTCHours(),
          d.getUTCMinutes(),
          d.getUTCSeconds(),
          d.getUTCMilliseconds(),
        )
      }
      return new Date(v.ms)
    }
    case 'dt': {
      if (localDateFields) {
        return makeLocalDate(v.y, v.m - 1, v.d, v.H, v.M, v.S, Math.round(v.us / 1000))
      }
      return new Date(makeUtcMs(v.y, v.m - 1, v.d, v.H, v.M, v.S, Math.round(v.us / 1000)))
    }
    case 'formula': {
      const out = { formula: v.formula }
      if (v.cached !== undefined) out.cached = decodeValue(v.cached, localDateFields)
      if (v.range !== undefined) out.range = v.range
      if (v.kind !== undefined) out.kind = v.kind
      return out
    }
    case 'rich':
      return { richText: v.runs }
    default:
      return v
  }
}

function decodeStoredCell(c, localDateFields) {
  if (!c) return null
  const out = Object.assign({}, c)
  out.value = decodeValue(c.value, localDateFields)
  return out
}

function decodeRow(r, localDateFields) {
  const out = {
    index: r.index,
    dateSystem: r.dateSystem,
    values: r.values.map((v) => decodeValue(v, localDateFields)),
  }
  if (r.cells !== undefined) {
    out.cells = r.cells.map((c) => decodeStoredCell(c, localDateFields))
  }
  if (r.layout !== undefined) {
    out.layout = r.layout
  }
  return out
}

function decodeSparseRow(sr, localDateFields) {
  const values = []
  for (const [k, val] of Object.entries(sr.sparse)) {
    values[Number(k)] = decodeValue(val, localDateFields)
  }
  return {
    index: sr.index,
    dateSystem: sr.dateSystem,
    values,
  }
}

function decodeRecord(rec, localDateFields) {
  const values = {}
  for (const [k, v] of Object.entries(rec.values)) {
    Object.defineProperty(values, k, {
      value: decodeValue(v, localDateFields),
      enumerable: true,
      writable: true,
      configurable: true,
    })
  }
  return { index: rec.index, values }
}

function encodeCoreProps(props) {
  if (!props || typeof props !== 'object') return props
  const out = Object.assign({}, props)
  for (const k of ['created', 'modified', 'lastPrinted']) {
    if (out[k] instanceof Date) out[k] = out[k].toISOString()
  }
  return out
}

function decodeCoreProps(props) {
  if (!props || typeof props !== 'object') return {}
  const out = Object.assign({}, props)
  for (const k of ['created', 'modified', 'lastPrinted']) {
    if (typeof out[k] === 'string') out[k] = new Date(out[k])
  }
  return out
}

function encodeCustomProp(v) {
  if (v instanceof Date) {
    return { $t: 'propDate', iso: v.toISOString() }
  }
  if (v && typeof v === 'object') {
    if (typeof v.linkTarget === 'string') {
      const out = { $t: 'linkedProp', linkTarget: v.linkTarget }
      if (v.cached !== undefined) out.cached = encodeCustomProp(v.cached)
      return out
    }
    if ((v.type === 'i4' || v.type === 'r8') && typeof v.value === 'number') {
      return { $t: 'propNum', type: v.type, value: v.value }
    }
  }
  return v
}

function decodeCustomProp(v) {
  if (!v || typeof v !== 'object') return v
  if (v.$t === 'propNum') {
    return v.type === 'i4' ? v.value : v.value
  }
  if (v.$t === 'propDate') {
    return new Date(v.iso)
  }
  if (v.$t === 'linkedProp') {
    const out = { linkTarget: v.linkTarget }
    if (v.cached !== undefined) out.cached = decodeCustomProp(v.cached)
    return out
  }
  return v
}

function encodeCustomPropsMap(map) {
  if (!map || typeof map !== 'object') return {}
  const out = {}
  for (const [k, v] of Object.entries(map)) {
    out[k] = encodeCustomProp(v)
  }
  return out
}

function decodeCustomPropsMap(map) {
  if (!map || typeof map !== 'object') return {}
  const out = {}
  for (const [k, v] of Object.entries(map)) {
    out[k] = decodeCustomProp(v)
  }
  return out
}

function encodeLayout(layout) {
  if (!layout || typeof layout !== 'object') return layout
  const out = Object.assign({}, layout)
  if (Array.isArray(out.headersImages)) {
    out.headersImages = out.headersImages.map((hi) => {
      const copy = Object.assign({}, hi)
      if (copy.data) {
        copy.dataBase64 = bytesToBase64(copy.data)
        delete copy.data
      }
      return copy
    })
  }
  return out
}

function decodeLayout(layout) {
  if (!layout || typeof layout !== 'object') return {}
  const out = Object.assign({}, layout)
  if (Array.isArray(out.headersImages)) {
    out.headersImages = out.headersImages.map((hi) => {
      const copy = Object.assign({}, hi)
      if (typeof copy.dataBase64 === 'string') {
        copy.data = base64ToUint8Array(copy.dataBase64)
        delete copy.dataBase64
      }
      return copy
    })
  }
  return out
}

function encodeObjectForBridge(obj) {
  if (!obj || typeof obj !== 'object') return { json: obj, binary: undefined }
  if (obj.kind === 'image') {
    const copy = Object.assign({}, obj)
    let binary
    if (copy.data) {
      if (isArrayBufferLike(copy.data)) {
        binary = new Uint8Array(copy.data)
      } else if (ArrayBuffer.isView(copy.data)) {
        binary = new Uint8Array(copy.data.buffer, copy.data.byteOffset, copy.data.byteLength)
      } else {
        throw typeError('image.data', 'a Uint8Array or ArrayBuffer')
      }
      delete copy.data
    }
    if (copy.fallbackPng) {
      copy.fallbackPngBase64 = bytesToBase64(copy.fallbackPng)
      delete copy.fallbackPng
    }
    return { json: copy, binary }
  }
  if (obj.kind === 'table' && Array.isArray(obj.columns)) {
    const copy = Object.assign({}, obj, {
      columns: obj.columns.map((c) => {
        const cc = Object.assign({}, c)
        if (cc.totalCached !== undefined) cc.totalCached = encodeScalar(cc.totalCached, false)
        return cc
      }),
    })
    return { json: copy, binary: undefined }
  }
  return { json: obj, binary: undefined }
}

function decodeObjectFromBridge(obj) {
  if (!obj || typeof obj !== 'object') return obj
  if (obj.kind === 'image') {
    const copy = Object.assign({}, obj)
    if (typeof copy.dataBase64 === 'string') {
      copy.data = base64ToUint8Array(copy.dataBase64)
      delete copy.dataBase64
    }
    if (typeof copy.fallbackPngBase64 === 'string') {
      copy.fallbackPng = base64ToUint8Array(copy.fallbackPngBase64)
      delete copy.fallbackPngBase64
    }
    return copy
  }
  if (obj.kind === 'table' && Array.isArray(obj.columns)) {
    return Object.assign({}, obj, {
      columns: obj.columns.map((c) => {
        const cc = Object.assign({}, c)
        if (cc.totalCached !== undefined) cc.totalCached = decodeValue(cc.totalCached, false)
        return cc
      }),
    })
  }
  return obj
}

function encodeObjectInline(obj) {
  const { json, binary } = encodeObjectForBridge(obj)
  if (binary) {
    return Object.assign({}, json, { dataBase64: bytesToBase64(binary) })
  }
  return json
}

function encodeWriteOptions(options) {
  if (!options) return undefined
  const out = Object.assign({}, options)
  if (out.spoolDirectory !== undefined) {
    out.spoolDirectory = resolvePath(out.spoolDirectory, 'options.spoolDirectory')
  }
  if (out.properties) out.properties = encodeCoreProps(out.properties)
  if (out.customProperties) out.customProperties = encodeCustomPropsMap(out.customProperties)
  if (out.theme) {
    out.themeBase64 = bytesToBase64(out.theme)
    delete out.theme
  }
  if (out.coercion && out.coercion.formulaCache !== undefined) {
    out.coercion = Object.assign({}, out.coercion, {
      formulaCache: encodeScalar(out.coercion.formulaCache, out.coercion.dateFields === 'local'),
    })
  }
  return JSON.stringify(out)
}

function encodeReadOptions(options) {
  if (!options) return undefined
  return JSON.stringify(options)
}

function encodeScanOptions(options) {
  if (!options) return undefined
  return JSON.stringify(options)
}

function encodeCoercion(coercion) {
  if (!coercion) return undefined
  const out = Object.assign({}, coercion)
  if (out.formulaCache !== undefined) {
    out.formulaCache = encodeScalar(out.formulaCache, out.dateFields === 'local')
  }
  return JSON.stringify(out)
}

function encodeStreamSheetSettings(settings) {
  const out = Object.assign({}, settings)
  delete out.finish
  if (out.layout) out.layout = encodeLayout(out.layout)
  if (Array.isArray(out.objects)) {
    out.objects = out.objects.map(encodeObjectInline)
  }
  return JSON.stringify(out)
}

function encodeSheetEndResult(endVal) {
  if (endVal === undefined || endVal === null) return undefined
  if (Array.isArray(endVal)) {
    return JSON.stringify({ rules: endVal })
  }
  const out = Object.assign({}, endVal)
  if (out.layout) out.layout = encodeLayout(out.layout)
  if (Array.isArray(out.objects)) {
    out.objects = out.objects.map(encodeObjectInline)
  }
  return JSON.stringify(out)
}

function decodeInfo(infoJson) {
  const raw = JSON.parse(infoJson)
  return {
    tabs: raw.tabs,
    activeTab: raw.activeTab,
    dateSystem: raw.dateSystem,
    properties: decodeCoreProps(raw.properties),
    extendedProperties: raw.extendedProperties || {},
    customProperties: decodeCustomPropsMap(raw.customProperties),
  }
}

function bytesToReadableStream(buf) {
  let offset = 0
  return new ReadableStream({
    pull(controller) {
      if (offset >= buf.byteLength) {
        controller.close()
        return
      }
      const end = Math.min(offset + STREAM_CHUNK_SIZE, buf.byteLength)
      const slice = new Uint8Array(buf.buffer, buf.byteOffset + offset, end - offset)
      offset = end
      controller.enqueue(slice)
    },
    cancel() {
      offset = buf.byteLength
    },
  })
}

function* bytesToChunkIterator(buf) {
  let offset = 0
  while (offset < buf.byteLength) {
    const end = Math.min(offset + STREAM_CHUNK_SIZE, buf.byteLength)
    yield new Uint8Array(buf.buffer, buf.byteOffset + offset, end - offset)
    offset = end
  }
}

// ---------------------------------------------------------------------------
// XlsxXml, XlsxChartSheet, XlsxSheet, XlsxWorkbook

const NATIVE = Symbol('native')
const SHEET_ID = Symbol('sheetId')
const BOOK = Symbol('book')
const XML_TARGET = Symbol('xmlTarget')

class XlsxXml {
  constructor(native, targetJson) {
    this[NATIVE] = native
    this[XML_TARGET] = targetJson
  }

  read(path) {
    return this[NATIVE].xmlRead(this[XML_TARGET], path)
  }

  nodes(path) {
    return this[NATIVE].xmlNodes(this[XML_TARGET], path)
  }

  set(path, value) {
    this[NATIVE].xmlSet(this[XML_TARGET], path, value === null || value === undefined ? null : String(value))
  }

  append(parent, xml) {
    this[NATIVE].xmlAppend(this[XML_TARGET], parent, xml)
  }

  replace(path, xml) {
    this[NATIVE].xmlReplace(this[XML_TARGET], path, xml === null || xml === undefined ? null : xml)
  }

  related(id) {
    const next = this[NATIVE].xmlRelated(this[XML_TARGET], id)
    return new XlsxXml(this[NATIVE], next)
  }

  attach(type, mediaType, data) {
    const src = toUint8ArrayFromSourceSync(data, 'data')
    if (src.kind !== 'bytes') throw typeError('data', 'a Uint8Array or ArrayBuffer')
    return this[NATIVE].xmlAttach(this[XML_TARGET], type, mediaType, src.bytes)
  }
}

class XlsxChartSheet {
  constructor(book, id, name) {
    this[BOOK] = book
    this[SHEET_ID] = id
    this._name = name
  }

  _snap() {
    const meta = JSON.parse(this[BOOK][NATIVE].getMetaJson())
    const tab = meta.tabs.find((t) => t.id === this[SHEET_ID] && t.kind === 'chartsheet')
    if (!tab) {
      const err = new Error(`chart sheet id ${this[SHEET_ID]} was removed`)
      err.code = 'ERR_XLSX_LOOKUP'
      throw err
    }
    this._name = tab.name
    return JSON.parse(this[BOOK][NATIVE].getChartSheet(tab.name))
  }

  get id() {
    return this[SHEET_ID]
  }

  get name() {
    return this._snap().name
  }

  set name(v) {
    this[BOOK][NATIVE].setChartSheetName(this[SHEET_ID], v)
    this._name = v
  }

  get chart() {
    return this._snap().chart
  }

  set chart(v) {
    this[BOOK][NATIVE].setChartSheetChart(this[SHEET_ID], JSON.stringify(v))
  }

  get cache() {
    const snap = this._snap()
    return snap.cache.map((cc) => {
      const out = { name: cc.name }
      if (cc.categories) out.categories = cc.categories.map((x) => decodeValue(x, false))
      if (cc.values) out.values = cc.values.map((x) => decodeValue(x, false))
      if (cc.xValues) out.xValues = cc.xValues.map((x) => decodeValue(x, false))
      return out
    })
  }
}

class XlsxSheet {
  constructor(book, sheetId) {
    this[BOOK] = book
    this[SHEET_ID] = sheetId
  }

  _meta() {
    return JSON.parse(this[BOOK][NATIVE].sheetMeta(this[SHEET_ID]))
  }

  xml(kind, key) {
    const targetJson = this[BOOK][NATIVE].xmlResolveSheet(
      this[SHEET_ID],
      kind === undefined ? null : kind,
      key === undefined ? null : key,
    )
    return new XlsxXml(this[BOOK][NATIVE], targetJson)
  }

  get id() {
    return this[SHEET_ID]
  }

  get name() {
    return this._meta().name
  }

  set name(v) {
    this[BOOK][NATIVE].sheetSetName(this[SHEET_ID], v)
  }

  get visibility() {
    return this._meta().visibility
  }

  set visibility(v) {
    this[BOOK][NATIVE].sheetSetVisibility(this[SHEET_ID], v)
  }

  get usedRange() {
    return this._meta().usedRange
  }

  get declaredRange() {
    return this._meta().declaredRange
  }

  set declaredRange(v) {
    this[BOOK][NATIVE].sheetSetDeclaredRange(this[SHEET_ID], v === null ? null : v)
  }

  master(address) {
    return this[BOOK][NATIVE].sheetMaster(this[SHEET_ID], JSON.stringify(address))
  }

  get(address, projection) {
    const local = projection?.dateFields === 'local'
    const raw = this[BOOK][NATIVE].sheetGet(
      this[SHEET_ID],
      JSON.stringify(address),
      projection ? JSON.stringify(projection) : null,
    )
    return decodeValue(JSON.parse(raw), local)
  }

  set(address, value) {
    this[BOOK][NATIVE].sheetSet(
      this[SHEET_ID],
      JSON.stringify(address),
      JSON.stringify(encodeValue(value, false)),
    )
  }

  storedCell(address) {
    const raw = this[BOOK][NATIVE].sheetStoredCell(this[SHEET_ID], JSON.stringify(address))
    if (raw === null || raw === undefined) return null
    return decodeStoredCell(JSON.parse(raw), false)
  }

  setStoredCell(address, cell) {
    const payload = cell === null ? null : JSON.stringify(encodeCellWrite(cell, false))
    this[BOOK][NATIVE].sheetSetStoredCell(this[SHEET_ID], JSON.stringify(address), payload)
  }

  *cells(range) {
    const raw = this[BOOK][NATIVE].sheetCells(
      this[SHEET_ID],
      range === undefined ? null : range,
    )
    const list = JSON.parse(raw)
    for (const item of list) {
      yield decodeStoredCell(item, false)
    }
  }

  formulaReferences(address) {
    return this[BOOK][NATIVE].sheetFormulaReferences(this[SHEET_ID], JSON.stringify(address))
  }

  setFormulaGroup(group) {
    this[BOOK][NATIVE].sheetSetFormulaGroup(this[SHEET_ID], JSON.stringify(group))
  }

  *rows(options) {
    const local = options?.projection?.dateFields === 'local'
    const raw = this[BOOK][NATIVE].sheetRows(
      this[SHEET_ID],
      options ? JSON.stringify(options) : null,
    )
    const list = JSON.parse(raw)
    for (const r of list) {
      yield decodeRow(r, local)
    }
  }

  *sparseRows(options) {
    const local = options?.projection?.dateFields === 'local'
    const raw = this[BOOK][NATIVE].sheetSparseRows(
      this[SHEET_ID],
      options ? JSON.stringify(options) : null,
    )
    const list = JSON.parse(raw)
    for (const sr of list) {
      yield decodeSparseRow(sr, local)
    }
  }

  matrix(options) {
    const local = options?.dateFields === 'local'
    const raw = this[BOOK][NATIVE].sheetMatrix(
      this[SHEET_ID],
      options ? JSON.stringify(options) : null,
    )
    const mat = JSON.parse(raw)
    return mat.map((row) => row.map((v) => decodeValue(v, local)))
  }

  scalarMatrix(options) {
    if (options && options.displayFormat !== undefined) {
      const err = new Error('scalarMatrix does not accept displayFormat')
      err.code = 'ERR_XLSX_VALUE'
      throw err
    }
    const proj = Object.assign({}, options, {
      numbers: 'native',
      dates: 'native',
      richText: 'text',
      errors: 'null',
      formulas: 'cached',
      durations: 'nativeDate',
    })
    return this.matrix(proj)
  }

  *records(options) {
    const local = options?.projection?.dateFields === 'local'
    let optsJson = null
    if (options) {
      const copy = Object.assign({}, options)
      if (copy.fallback !== undefined) {
        copy.fallback = encodeScalar(copy.fallback, local)
      }
      optsJson = JSON.stringify(copy)
    }
    const raw = this[BOOK][NATIVE].sheetRecords(this[SHEET_ID], optsJson)
    const list = JSON.parse(raw)
    for (const rec of list) {
      yield decodeRecord(rec, local)
    }
  }

  formulaList(range, options) {
    const constants = Boolean(options?.constants)
    const temporalsDisplay = options?.temporals === 'display'
    return this[BOOK][NATIVE].sheetFormulaList(
      this[SHEET_ID],
      range === undefined ? null : range,
      constants,
      temporalsDisplay,
    )
  }

  writeRows(start, rows, options) {
    const local = options?.dateFields === 'local'
    const encoded = []
    for (const r of rows) {
      encoded.push(encodeInputRow(r, local))
    }
    this[BOOK][NATIVE].sheetWriteRows(
      this[SHEET_ID],
      JSON.stringify(start),
      JSON.stringify(encoded),
      encodeCoercion(options) || null,
    )
  }

  appendRows(rows, options) {
    const local = options?.dateFields === 'local'
    const encoded = []
    for (const r of rows) {
      encoded.push(encodeInputRow(r, local))
    }
    this[BOOK][NATIVE].sheetAppendRows(
      this[SHEET_ID],
      JSON.stringify(encoded),
      encodeCoercion(options) || null,
    )
  }

  replaceRows(rows) {
    const encoded = []
    for (const r of rows) {
      encoded.push(encodeInputRow(r, false))
    }
    this[BOOK][NATIVE].sheetReplaceRows(this[SHEET_ID], JSON.stringify(encoded))
  }

  writeRecords(records, options) {
    const opts = options || {}
    const writeHeader = opts.header !== false
    const list = Array.from(records)
    const rowsToWrite = []
    let keys = []

    if (Array.isArray(opts.columns)) {
      keys = opts.columns.map((c) => c.key)
      if (writeHeader) {
        rowsToWrite.push(
          opts.columns.map((c) => (c.header !== undefined ? c.header : c.key)),
        )
      }
      for (let i = 0; i < list.length; i += 1) {
        const rec = list[i]
        rowsToWrite.push(
          opts.columns.map((c) => (typeof c.cell === 'function' ? c.cell(rec, i) : rec?.[c.key] ?? null)),
        )
      }
    } else {
      const keySet = new Set()
      if (Array.isArray(opts.keys)) {
        for (const k of opts.keys) {
          if (!keySet.has(k)) {
            keySet.add(k)
            keys.push(k)
          }
        }
      } else {
        for (const rec of list) {
          if (rec && typeof rec === 'object') {
            for (const k of Object.keys(rec)) {
              if (!keySet.has(k)) {
                keySet.add(k)
                keys.push(k)
              }
            }
          }
        }
      }
      if (writeHeader && keys.length > 0) {
        rowsToWrite.push(keys.slice())
      }
      for (const rec of list) {
        rowsToWrite.push(
          keys.map((k) => (rec && Object.prototype.hasOwnProperty.call(rec, k) ? rec[k] : undefined)),
        )
      }
    }

    if (rowsToWrite.length > 0) {
      if (opts.start !== undefined) {
        this.writeRows(opts.start, rowsToWrite, opts.coercion)
      } else {
        this.appendRows(rowsToWrite, opts.coercion)
      }
    }

    if (Array.isArray(opts.columns)) {
      let startCol = 1
      if (opts.start !== undefined) {
        if (Array.isArray(opts.start)) {
          startCol = opts.start[1]
        } else if (typeof opts.start === 'string') {
          const m = /^([A-Za-z]+)\d+$/.exec(opts.start.trim())
          if (m) {
            let col = 0
            for (const ch of m[1].toUpperCase()) {
              col = col * 26 + (ch.charCodeAt(0) - 64)
            }
            startCol = col
          }
        }
      }
      for (let i = 0; i < opts.columns.length; i += 1) {
        const w = opts.columns[i].width
        if (typeof w === 'number') {
          this.setAxis('column', startCol + i, startCol + i, { size: w })
        }
      }
    }

    return keys
  }

  getStyle(address) {
    return JSON.parse(
      this[BOOK][NATIVE].sheetGetStyle(this[SHEET_ID], JSON.stringify(address)),
    )
  }

  setStyle(range, patch) {
    this[BOOK][NATIVE].sheetSetStyle(this[SHEET_ID], range, JSON.stringify(patch))
  }

  setStyleName(range, name) {
    this[BOOK][NATIVE].sheetSetStyleName(this[SHEET_ID], range, name)
  }

  get merges() {
    return this._meta().merges
  }

  merge(range, options) {
    this[BOOK][NATIVE].sheetMerge(
      this[SHEET_ID],
      range,
      options?.covered === undefined ? null : options.covered,
    )
  }

  unmerge(range) {
    this[BOOK][NATIVE].sheetUnmerge(this[SHEET_ID], range)
  }

  axis(axis, index) {
    return JSON.parse(this[BOOK][NATIVE].sheetAxis(this[SHEET_ID], axis, index))
  }

  setAxis(axis, first, last, patch) {
    this[BOOK][NATIVE].sheetSetAxis(this[SHEET_ID], axis, first, last, JSON.stringify(patch))
  }

  get layout() {
    return decodeLayout(this._meta().layout)
  }

  setLayout(patch) {
    this[BOOK][NATIVE].sheetSetLayout(this[SHEET_ID], JSON.stringify(encodeLayout(patch)))
  }

  autofit(first, last, maxPixels) {
    this[BOOK][NATIVE].sheetAutofit(
      this[SHEET_ID],
      first,
      last,
      maxPixels === undefined ? null : maxPixels,
    )
  }

  getLink(address) {
    const raw = this[BOOK][NATIVE].sheetGetLink(this[SHEET_ID], JSON.stringify(address))
    return raw === null || raw === undefined ? null : JSON.parse(raw)
  }

  setLink(address, link) {
    this[BOOK][NATIVE].sheetSetLink(
      this[SHEET_ID],
      JSON.stringify(address),
      link === null ? null : JSON.stringify(link),
    )
  }

  getNote(address) {
    const raw = this[BOOK][NATIVE].sheetGetNote(this[SHEET_ID], JSON.stringify(address))
    return raw === null || raw === undefined ? null : JSON.parse(raw)
  }

  setNote(address, note) {
    this[BOOK][NATIVE].sheetSetNote(
      this[SHEET_ID],
      JSON.stringify(address),
      note === null ? null : JSON.stringify(note),
    )
  }

  get objects() {
    return this._meta().objects.map(decodeObjectFromBridge)
  }

  putObject(object) {
    const { json, binary } = encodeObjectForBridge(object)
    this[BOOK][NATIVE].sheetPutObject(
      this[SHEET_ID],
      JSON.stringify(json),
      binary === undefined ? null : binary,
    )
  }

  async putImage(image) {
    const src = await resolveAsyncSource(image.data, undefined, 'image.data')
    let bytes
    if (src.kind === 'path') {
      const fs = require('node:fs/promises')
      bytes = await fs.readFile(src.path)
    } else {
      bytes = src.bytes
    }
    this.putObject(Object.assign({}, image, { kind: 'image', data: bytes }))
  }

  removeObject(kind, name) {
    this[BOOK][NATIVE].sheetRemoveObject(this[SHEET_ID], kind, name)
  }

  editTable(name, axis, edit) {
    const copy = Object.assign({}, edit)
    if (Array.isArray(copy.rows)) {
      copy.rows = copy.rows.map((r) => encodeInputRow(r, false))
    }
    if (Array.isArray(copy.columns)) {
      copy.columns = copy.columns.map((c) => {
        const cc = Object.assign({}, c)
        if (cc.totalCached !== undefined) cc.totalCached = encodeScalar(cc.totalCached, false)
        return cc
      })
    }
    this[BOOK][NATIVE].sheetEditTable(this[SHEET_ID], name, axis, JSON.stringify(copy))
  }

  splice(axis, first, deleteCount, insertCount, options) {
    this[BOOK][NATIVE].sheetSplice(
      this[SHEET_ID],
      axis,
      first,
      deleteCount,
      insertCount,
      options?.inherit === undefined ? null : options.inherit,
      options?.references === undefined ? null : options.references,
    )
  }

  spliceCells(start, deleteCount, values, options) {
    const encoded = values.map((c) => encodeInputCell(c, false))
    this[BOOK][NATIVE].sheetSpliceCells(
      this[SHEET_ID],
      JSON.stringify(start),
      deleteCount,
      JSON.stringify(encoded),
      options?.references === undefined ? null : options.references,
    )
  }

  copyRange(source, target, options) {
    this[BOOK][NATIVE].sheetCopyRange(
      this[SHEET_ID],
      source,
      JSON.stringify(target),
      options?.formulas === undefined ? null : options.formulas,
    )
  }

  moveRange(source, target, options) {
    this[BOOK][NATIVE].sheetMoveRange(
      this[SHEET_ID],
      source,
      JSON.stringify(target),
      options?.formulas === undefined ? null : options.formulas,
      options?.externalReferences === undefined ? null : options.externalReferences,
    )
  }
}

class XlsxWorkbook {
  constructor(nativeHandle) {
    this[NATIVE] =
      nativeHandle instanceof binding.NativeXlsxWorkbook
        ? nativeHandle
        : new binding.NativeXlsxWorkbook()
  }

  _meta() {
    return JSON.parse(this[NATIVE].getMetaJson())
  }

  xml(part) {
    const targetJson = this[NATIVE].xmlResolveBook(part === undefined ? null : part)
    return new XlsxXml(this[NATIVE], targetJson)
  }

  get indexedColors() {
    return this._meta().indexedColors
  }

  get customNumberFormats() {
    return new Map(this._meta().customNumberFormats)
  }

  get calculationChain() {
    return this._meta().calculationChain
  }

  get tabs() {
    return this._meta().tabs
  }

  get sheets() {
    return this._meta()
      .tabs.filter((t) => t.kind === 'worksheet')
      .map((t) => new XlsxSheet(this, t.id))
  }

  get dateSystem() {
    return this._meta().dateSystem
  }

  set dateSystem(v) {
    this[NATIVE].setDateSystem(v)
  }

  get activeTab() {
    return this._meta().activeTab
  }

  set activeTab(v) {
    this[NATIVE].setActiveTab(v)
  }

  get selectedTabs() {
    return this._meta().selectedTabs
  }

  set selectedTabs(v) {
    this[NATIVE].setSelectedTabs(JSON.stringify(Array.from(v)))
  }

  get view() {
    return this._meta().view
  }

  set view(v) {
    this[NATIVE].setView(JSON.stringify(v))
  }

  get properties() {
    return decodeCoreProps(this._meta().properties)
  }

  set properties(v) {
    this[NATIVE].setProperties(JSON.stringify(encodeCoreProps(v)))
  }

  get extendedProperties() {
    return this._meta().extendedProperties
  }

  set extendedProperties(v) {
    this[NATIVE].setExtendedProperties(JSON.stringify(v))
  }

  get customProperties() {
    return decodeCustomPropsMap(this._meta().customProperties)
  }

  set customProperties(v) {
    this[NATIVE].setCustomProperties(JSON.stringify(encodeCustomPropsMap(v)))
  }

  get protection() {
    return this._meta().protection
  }

  set protection(v) {
    this[NATIVE].setProtection(v === null ? null : JSON.stringify(v))
  }

  get privacy() {
    return this._meta().privacy
  }

  set privacy(v) {
    this[NATIVE].setPrivacy(Boolean(v))
  }

  get calculation() {
    return this._meta().calculation
  }

  set calculation(v) {
    this[NATIVE].setCalculation(JSON.stringify(v))
  }

  get theme() {
    return this[NATIVE].getTheme()
  }

  set theme(v) {
    if (v === null) {
      this[NATIVE].setTheme(null)
    } else {
      const src = toUint8ArrayFromSourceSync(v, 'theme')
      if (src.kind !== 'bytes') throw typeError('theme', 'a Uint8Array or null')
      this[NATIVE].setTheme(src.bytes)
    }
  }

  applyTheme(preset) {
    this[NATIVE].applyTheme(preset)
  }

  get defaultStyle() {
    return this._meta().defaultStyle
  }

  set defaultStyle(v) {
    this[NATIVE].setDefaultStyle(JSON.stringify(v))
  }

  get namedStyles() {
    return this._meta().namedStyles
  }

  set namedStyles(v) {
    this[NATIVE].setNamedStyles(JSON.stringify(v))
  }

  sheet(key, options) {
    const id = this[NATIVE].resolveSheet(JSON.stringify(key), Boolean(options?.exactName))
    return new XlsxSheet(this, id)
  }

  sheetById(id) {
    const resolved = this[NATIVE].sheetById(id)
    return new XlsxSheet(this, resolved)
  }

  addSheet(name, options) {
    const id = this[NATIVE].addSheet(
      name,
      options?.collision === undefined ? null : options.collision,
    )
    return new XlsxSheet(this, id)
  }

  removeSheet(name) {
    this[NATIVE].removeSheet(name)
  }

  moveSheet(name, index) {
    this[NATIVE].moveSheet(name, index)
  }

  copySheet(source, newName) {
    if (!(source instanceof XlsxSheet)) {
      throw typeError('source', 'an XlsxSheet instance')
    }
    const id = this[NATIVE].copySheetFrom(source[BOOK][NATIVE], source[SHEET_ID], newName)
    return new XlsxSheet(this, id)
  }

  addChartSheet(name, chart) {
    const id = this[NATIVE].addChartSheet(name, JSON.stringify(chart))
    return new XlsxChartSheet(this, id, name)
  }

  chartSheet(name) {
    const snap = JSON.parse(this[NATIVE].getChartSheet(name))
    return new XlsxChartSheet(this, snap.id, snap.name)
  }

  get definedNames() {
    return this._meta().definedNames
  }

  get names() {
    return this._meta().names
  }

  putName(definition) {
    this[NATIVE].putName(JSON.stringify(definition))
  }

  deleteName(name, sheet) {
    this[NATIVE].deleteName(name, sheet === undefined ? null : sheet)
  }

  defineName(name, formula) {
    this[NATIVE].defineName(name, formula === null ? null : formula)
  }

  namesAt(sheet, address) {
    return JSON.parse(this[NATIVE].namesAt(sheet, JSON.stringify(address)))
  }
}

// ---------------------------------------------------------------------------
// Top-level Functions

function assertWorkbook(book) {
  if (!(book instanceof XlsxWorkbook)) {
    throw typeError('book', 'an XlsxWorkbook instance')
  }
}

async function readXlsx(source, options) {
  const resolved = await resolveAsyncSource(source, options?.limits?.maxInputBytes, 'source')
  const optsJson = encodeReadOptions(options) || null
  const native =
    resolved.kind === 'path'
      ? await binding.xlsxOpenFile(resolved.path, optsJson)
      : await binding.xlsxOpenBytes(resolved.bytes, optsJson)
  return new XlsxWorkbook(native)
}

function readXlsxSync(source, options) {
  const resolved = toUint8ArrayFromSourceSync(source, 'source')
  const optsJson = encodeReadOptions(options) || null
  const native =
    resolved.kind === 'path'
      ? binding.xlsxOpenFileSync(resolved.path, optsJson)
      : binding.xlsxOpenBytesSync(resolved.bytes, optsJson)
  return new XlsxWorkbook(native)
}

async function writeXlsx(book, options) {
  assertWorkbook(book)
  return book[NATIVE].saveBytes(encodeWriteOptions(options) || null)
}

function writeXlsxSync(book, options) {
  assertWorkbook(book)
  return book[NATIVE].saveBytesSync(encodeWriteOptions(options) || null)
}

async function writeXlsxFile(path, book, options) {
  const resolvedPath = resolvePath(path, 'path')
  assertWorkbook(book)
  return book[NATIVE].saveFile(resolvedPath, encodeWriteOptions(options) || null)
}

function writeXlsxFileSync(path, book, options) {
  const resolvedPath = resolvePath(path, 'path')
  assertWorkbook(book)
  book[NATIVE].saveFileSync(resolvedPath, encodeWriteOptions(options) || null)
}

async function writeXlsxStream(book, options) {
  assertWorkbook(book)
  const buf = await book[NATIVE].saveBytes(encodeWriteOptions(options) || null)
  return bytesToReadableStream(buf)
}

async function inspectXlsx(source, options) {
  const resolved = await resolveAsyncSource(source, options?.limits?.maxInputBytes, 'source')
  const optsJson = encodeReadOptions(options) || null
  const json =
    resolved.kind === 'path'
      ? await binding.xlsxInspectFile(resolved.path, optsJson)
      : await binding.xlsxInspectBytes(resolved.bytes, optsJson)
  return decodeInfo(json)
}

function inspectXlsxSync(source, options) {
  const resolved = toUint8ArrayFromSourceSync(source, 'source')
  const optsJson = encodeReadOptions(options) || null
  const json =
    resolved.kind === 'path'
      ? binding.xlsxInspectFileSync(resolved.path, optsJson)
      : binding.xlsxInspectBytesSync(resolved.bytes, optsJson)
  return decodeInfo(json)
}

async function scanXlsxSharedStrings(source, options) {
  const resolved = await resolveAsyncSource(source, options?.limits?.maxInputBytes, 'source')
  const optsJson = encodeReadOptions(options) || null
  const scanner =
    resolved.kind === 'path'
      ? await binding.xlsxScanSstFile(resolved.path, optsJson)
      : await binding.xlsxScanSstBytes(resolved.bytes, optsJson)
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
  const resolved = await resolveAsyncSource(source, options?.limits?.maxInputBytes, 'source')
  const optsJson = encodeScanOptions(options) || null
  const local = options?.projection?.dateFields === 'local'
  const scanner =
    resolved.kind === 'path'
      ? await binding.xlsxScanRowsFile(resolved.path, optsJson)
      : await binding.xlsxScanRowsBytes(resolved.bytes, optsJson)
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

async function scanXlsxSheets(source, options) {
  const resolved = await resolveAsyncSource(source, options?.limits?.maxInputBytes, 'source')
  const optsJson = encodeScanOptions(options) || null
  const local = options?.projection?.dateFields === 'local'
  const scanner =
    resolved.kind === 'path'
      ? await binding.xlsxScanSheetsFile(resolved.path, optsJson)
      : await binding.xlsxScanSheetsBytes(resolved.bytes, optsJson)
  return (async function* () {
    try {
      for (;;) {
        const metaRaw = await scanner.nextSheet()
        if (metaRaw === null || metaRaw === undefined) break
        const meta = JSON.parse(metaRaw)
        const sheetObj = {
          tab: meta.tab,
          dateSystem: meta.dateSystem,
          declaredRange: meta.declaredRange,
          rows: (async function* () {
            for (;;) {
              const raw = await scanner.nextRowBatch(SCAN_BATCH_SIZE)
              const batch = JSON.parse(raw)
              if (batch.length === 0) break
              for (const r of batch) yield decodeRow(r, local)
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
              const raw = await scanner.collectRecords(roJson)
              const list = JSON.parse(raw)
              for (const rec of list) yield decodeRecord(rec, rlocal)
            })()
          },
          mergeRanges() {
            return (async function* () {
              const list = await scanner.takeMergeRanges()
              for (const m of list) yield m
            })()
          },
        }
        yield sheetObj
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
        const sheetObj = {
          tab: meta.tab,
          dateSystem: meta.dateSystem,
          declaredRange: meta.declaredRange,
          rows: (function* () {
            for (;;) {
              const raw = scanner.nextRowBatchSync(SCAN_BATCH_SIZE)
              const batch = JSON.parse(raw)
              if (batch.length === 0) break
              for (const r of batch) yield decodeRow(r, local)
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
              const raw = scanner.collectRecordsSync(roJson)
              const list = JSON.parse(raw)
              for (const rec of list) yield decodeRecord(rec, rlocal)
            })()
          },
          mergeRanges() {
            return (function* () {
              const list = scanner.takeMergeRangesSync()
              for (const m of list) yield m
            })()
          },
        }
        yield sheetObj
      }
    } finally {
      scanner.close()
    }
  })()
}

async function streamXlsxRows(sheets, options) {
  const local = options?.coercion?.dateFields === 'local'
  const writer = new binding.NativeXlsxStreamWriter(encodeWriteOptions(options) || null)
  for (const item of sheets) {
    if (item && item.kind === 'chartSheet') {
      writer.declareChartSheet(JSON.stringify(item))
      continue
    }
    const settings = Object.assign({ name: item.name }, item.settings || {})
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
    const settings = Object.assign({ name: item.name }, item.settings || {})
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
      endJson = encodeSheetEndResult(res) || null
    }
    writer.finishSheet(entry.name, endJson)
  }

  const buf = writer.finishBytesSync()
  return bytesToChunkIterator(buf)
}

module.exports = {
  XlsxWorkbook,
  readXlsx,
  readXlsxSync,
  writeXlsx,
  writeXlsxSync,
  writeXlsxFile,
  writeXlsxFileSync,
  writeXlsxStream,
  inspectXlsx,
  inspectXlsxSync,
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
