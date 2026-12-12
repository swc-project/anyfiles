'use strict'

const binding = require('./binding.js')
const {
  typeError,
  resolvePath,
  toUint8ArrayFromSourceSync,
  immediateSource,
  resolveAsyncSource,
  bytesToReadableStream,
} = require('./xlsx-source.js')
const {
  encodeCoreProps,
  decodeCoreProps,
  encodeCustomPropsMap,
  decodeCustomPropsMap,
  encodeWriteOptions,
  encodeReadOptions,
  decodeInfo,
} = require('./xlsx-codec.js')
const {
  NATIVE,
  SHEET_ID,
  BOOK,
  XlsxXml,
  XlsxChartSheet,
  XlsxSheet,
} = require('./xlsx-worksheet.js')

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

  get hasContentEdits() {
    return this._meta().hasContentEdits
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

function assertWorkbook(book) {
  if (!(book instanceof XlsxWorkbook)) {
    throw typeError('book', 'an XlsxWorkbook instance')
  }
}

async function readXlsx(source, options) {
  const resolved = immediateSource(source, 'source') ??
    await resolveAsyncSource(source, options?.limits?.maxInputBytes, 'source')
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
  const resolved = immediateSource(source, 'source') ??
    await resolveAsyncSource(source, options?.limits?.maxInputBytes, 'source')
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
}
