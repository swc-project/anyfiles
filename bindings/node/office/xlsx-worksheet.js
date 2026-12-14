'use strict'

const {
  typeError,
  toUint8ArrayFromSourceSync,
  immediateSource,
  resolveAsyncSource,
} = require('./xlsx-source.js')
const {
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
  encodeLayout,
  decodeLayout,
  encodeObjectForBridge,
  decodeObjectFromBridge,
  encodeCoercion,
} = require('./xlsx-codec.js')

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
    this[NATIVE].xmlSet(
      this[XML_TARGET],
      path,
      value === null || value === undefined ? null : String(value),
    )
  }

  append(parent, xml) {
    this[NATIVE].xmlAppend(this[XML_TARGET], parent, xml)
  }

  replace(path, xml) {
    this[NATIVE].xmlReplace(
      this[XML_TARGET],
      path,
      xml === null || xml === undefined ? null : xml,
    )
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
          opts.columns.map((c) =>
            typeof c.cell === 'function' ? c.cell(rec, i) : (rec?.[c.key] ?? null),
          ),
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
          keys.map((k) =>
            rec && Object.prototype.hasOwnProperty.call(rec, k) ? rec[k] : undefined,
          ),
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
          const m = /^\$?([A-Za-z]+)\$?\d+$/.exec(opts.start.trim())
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
    const src = immediateSource(image.data, 'image.data') ??
      await resolveAsyncSource(image.data, undefined, 'image.data')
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

module.exports = {
  NATIVE,
  SHEET_ID,
  BOOK,
  XML_TARGET,
  XlsxXml,
  XlsxChartSheet,
  XlsxSheet,
}
