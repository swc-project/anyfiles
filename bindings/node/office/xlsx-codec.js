'use strict'

const {
  typeError,
  checkLimits,
  resolvePath,
  isArrayBufferLike,
  bytesToBase64,
  base64ToUint8Array,
} = require('./xlsx-source.js')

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

// A plain assignment of `__proto__` sets the prototype of the map instead of an own
// property, so a property with that name would disappear. Define own data properties.
function mapCustomProps(map, convert) {
  if (!map || typeof map !== 'object') return {}
  const out = {}
  for (const [k, v] of Object.entries(map)) {
    Object.defineProperty(out, k, {
      value: convert(v),
      writable: true,
      enumerable: true,
      configurable: true,
    })
  }
  return out
}

function encodeCustomPropsMap(map) {
  return mapCustomProps(map, encodeCustomProp)
}

function decodeCustomPropsMap(map) {
  return mapCustomProps(map, decodeCustomProp)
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
  checkLimits(options.limits)
  return JSON.stringify(options)
}

function encodeScanOptions(options) {
  if (!options) return undefined
  checkLimits(options.limits)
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

module.exports = {
  encodeScalar,
  encodeValue,
  encodeCellWrite,
  encodeInputCell,
  encodeInputRow,
  decodeValue,
  decodeStoredCell,
  decodeRow,
  decodeSparseRow,
  decodeRecord,
  encodeCoreProps,
  decodeCoreProps,
  encodeCustomPropsMap,
  decodeCustomPropsMap,
  encodeLayout,
  decodeLayout,
  encodeObjectForBridge,
  decodeObjectFromBridge,
  encodeWriteOptions,
  encodeReadOptions,
  encodeScanOptions,
  encodeCoercion,
  encodeStreamSheetSettings,
  encodeSheetEndResult,
  decodeInfo,
}
