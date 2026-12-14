'use strict'

// The public entry point of @swc/anyfiles-pdf.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const { realpathSync } = require('node:fs')
const { resolve } = require('node:path')

const binding = require('./binding.js')
const {
  BOOLEAN,
  checkData,
  NUMBER,
  STRING,
  fileFunction,
  fileFunctionSync,
  invalidType,
  isUint8Array,
  normalizeOptions,
  streamFunction,
  toPath,
  wrap,
} = require('@swc/anyfiles-utils')

const headerPrefixLen = () => binding.HEADER_PREFIX_LEN

module.exports.detectVersion = wrap(binding.detectVersion, true, checkData)
module.exports.detectVersionSync = wrap(binding.detectVersionSync, false, checkData)
module.exports.detectVersionFile = fileFunction(binding.detectVersionFile, binding)
module.exports.detectVersionFileSync = fileFunctionSync(binding.detectVersionFileSync, binding)
module.exports.isPdf = wrap(binding.isPdf, true, checkData)
module.exports.isPdfSync = wrap(binding.isPdfSync, false, checkData)
module.exports.isPdfFile = fileFunction(binding.isPdfFile, binding)
module.exports.isPdfFileSync = fileFunctionSync(binding.isPdfFileSync, binding)
module.exports.isPdfStream = streamFunction(headerPrefixLen, binding.isPdfSync)

function detected(match) {
  return match ? { format: 'pdf', mimeType: 'application/pdf' } : null
}

module.exports.supportedFormats = () => ['pdf']
module.exports.detectPrefixLenSync = function detectPrefixLenSync(data) {
  if (!isUint8Array(data)) throw invalidType('"data" argument', 'a Uint8Array', data)
  return headerPrefixLen()
}
module.exports.detect = async data => detected(await module.exports.isPdf(data))
module.exports.detectSync = data => detected(module.exports.isPdfSync(data))
module.exports.detectFile = async path => detected(await module.exports.isPdfFile(path))
module.exports.detectFileSync = path => detected(module.exports.isPdfFileSync(path))
module.exports.detectStream = streamFunction(headerPrefixLen, data => detected(binding.isPdfSync(data)))
module.exports.detectVersionStream = streamFunction(headerPrefixLen, binding.detectVersionSync)

// ---------------------------------------------------------------------------
// Argument checks of the page functions
// ---------------------------------------------------------------------------

function invalidValue(message) {
  const error = new Error(message)
  error.code = 'ERR_INVALID_ARG_VALUE'
  return error
}

function isArrayBuffer(value) {
  return Object.prototype.toString.call(value) === '[object ArrayBuffer]'
}

// The label of a value in an error message: `"data" argument` or
// `"options.pages" property`.
function label(name) {
  return /[.[]/.test(name) ? `"${name}" property` : `"${name}" argument`
}

// The string prefixes that are not paths, with a hint for each one.
const NOT_A_PATH = [
  {
    test: (text) => text.startsWith('%PDF'),
    what: 'the content of a PDF file',
    hint: 'pass the bytes of the file, for example the Buffer that fs.readFile() gives without an encoding',
  },
  {
    test: (text) => text.startsWith('JVBER'),
    what: 'a PDF file in base64',
    hint: "pass Buffer.from(text, 'base64')",
  },
  {
    test: (text) => /^data:/i.test(text),
    what: 'a data URI',
    hint: "pass Buffer.from(text.slice(text.indexOf(',') + 1), 'base64')",
  },
  {
    test: (text) => /^https?:\/\//i.test(text),
    what: 'a URL',
    hint: 'pass new Uint8Array(await (await fetch(url)).arrayBuffer())',
  },
]

// Checks a source and returns it for the native code (a Uint8Array or a
// path string) with the key of its identity: the same Uint8Array or
// ArrayBuffer object, or the same file after `fs.realpathSync.native`, which
// resolves symbolic links as the operating system does (the JavaScript
// `fs.realpathSync` removes `..` segments before it follows a link). The
// WebAssembly runtime removes `..` segments before it follows a link, so
// its key resolves the path with `path.resolve` first. A path that does not
// exist is keyed by `path.resolve`.
function pathKey(path) {
  const wasi = binding.__napiBindingTarget === 'wasm32-wasi'
  try {
    return `path:${realpathSync.native(wasi ? resolve(path) : path)}`
  } catch {
    return `path:${resolve(path)}`
  }
}

function normalizeSource(value, name) {
  if (isUint8Array(value)) return { native: value, key: value }
  if (isArrayBuffer(value)) return { native: new Uint8Array(value), key: value }
  if (typeof value === 'string') {
    for (const { test, what, hint } of NOT_A_PATH) {
      if (test(value)) {
        throw invalidValue(
          `The ${label(name)} is a string that looks like ${what}, but a string is a file path. ` +
            `To pass the file, ${hint}. To pass a path that starts with this text, write ./ in front of ` +
            'it or pass pathToFileURL(path).',
        )
      }
    }
  } else if (!(value instanceof URL)) {
    throw invalidType(label(name), 'a Uint8Array, an ArrayBuffer, a path string, or a file URL', value)
  }
  // `toPath` converts a file URL, fails with ERR_INVALID_URL_SCHEME for
  // another URL, and makes a relative path absolute for the WebAssembly
  // build.
  const path = toPath(value, binding)
  return { native: path, key: pathKey(path) }
}

// The value types of the options. See the schemas of `wrap` in
// @swc/anyfiles-utils.
const PASSWORD = {
  name: 'a string or a Uint8Array',
  test: (value) => typeof value === 'string' || isUint8Array(value),
}

// A value that a function checks itself after `normalizeOptions` copied it.
const ANY = { name: 'a value', test: () => true }

const READ_INFO_OPTIONS = { password: PASSWORD }
const PARSE_PAGE_RANGES_OPTIONS = { pageCount: NUMBER }
const WRITE_OPTIONS = { objectStreams: BOOLEAN, version: STRING }
const COPY_OPTIONS = { ...WRITE_OPTIONS, outlines: BOOLEAN, pageLabels: BOOLEAN, formFields: STRING }
const MERGE_OPTIONS = { ...COPY_OPTIONS, base: NUMBER }
const SELECT_OPTIONS = { ...COPY_OPTIONS, password: PASSWORD }
const REMOVE_OPTIONS = { ...WRITE_OPTIONS, password: PASSWORD }
const SPLIT_OPTIONS = {
  ...COPY_OPTIONS,
  ranges: { name: 'an array of page selections', test: Array.isArray },
  every: NUMBER,
  password: PASSWORD,
  documentData: BOOLEAN,
}
const ROTATE_OPTIONS = { ...WRITE_OPTIONS, pages: ANY, mode: STRING, password: PASSWORD }
// The properties of a PdfPart other than `data` and `pages`.
const PART_OPTIONS = {
  rotate: NUMBER,
  rotateMode: STRING,
  password: PASSWORD,
  outline: STRING,
  outlines: BOOLEAN,
  separate: BOOLEAN,
}

// Checks that an angle is an integer. The native code checks that it is a
// multiple of 90.
function checkAngle(angle, name) {
  if (!Number.isInteger(angle)) {
    throw invalidValue(`The ${label(name)} must be a multiple of 90. Received ${angle}`)
  }
  return angle
}

// Returns true for an object that a selection reads as a PageRange. An
// iterable, for example a Set or a typed array, is not a PageRange.
function isPageRange(value) {
  return (
    value !== null &&
    typeof value === 'object' &&
    (Object.getPrototypeOf(value) === null || Object.getPrototypeOf(value) === Object.prototype) &&
    typeof value[Symbol.iterator] !== 'function'
  )
}

// Reads a bound of a PageRange: an integer or ±Infinity, or NaN for the
// default value.
function rangeBound(value, name) {
  if (value === undefined || value === null) return NaN
  if (typeof value !== 'number') throw invalidType(label(name), 'a number', value)
  if (Number.isInteger(value) || value === Infinity || value === -Infinity) return value
  throw invalidValue(`The ${label(name)} must be an integer, Infinity, or -Infinity. Received ${value}`)
}

function pushIndex(out, value, name) {
  if (!Number.isInteger(value)) {
    throw invalidValue(`The ${label(name)} must be an integer page index. Received ${value}`)
  }
  out.push(0, value, 0, 0)
}

function pushRange(out, value, name) {
  // A misspelled bound must not turn a partial selection into the whole file.
  for (const key of Reflect.ownKeys(value)) {
    if (key !== 'start' && key !== 'end' && key !== 'step') {
      throw invalidValue(`Unknown page range key "${String(key)}" in ${label(name)}. Use start, end, or step.`)
    }
  }
  const { start, end, step } = value
  const bounds = [rangeBound(start, `${name}.start`), rangeBound(end, `${name}.end`)]
  let stepValue = NaN
  if (step !== undefined && step !== null) {
    if (typeof step !== 'number') throw invalidType(label(`${name}.step`), 'a number', step)
    if (!Number.isInteger(step) || step === 0) {
      throw invalidValue(`The ${label(`${name}.step`)} must be a non-zero integer. Received ${step}`)
    }
    stepValue = step
  }
  out.push(1, bounds[0], bounds[1], stepValue)
}

// Checks a page selection and encodes it for the native code, as
// `decodeSelection` reads it.
function encodeSelection(value, name) {
  const out = []
  if (typeof value === 'number') {
    pushIndex(out, value, name)
  } else if (Array.isArray(value)) {
    for (let index = 0; index < value.length; index++) {
      const item = value[index]
      const itemName = `${name}[${index}]`
      if (typeof item === 'number') pushIndex(out, item, itemName)
      else if (isPageRange(item)) pushRange(out, item, itemName)
      else throw invalidType(label(itemName), 'a number or a PageRange object', item)
    }
  } else if (isPageRange(value)) {
    pushRange(out, value, name)
  } else {
    throw invalidType(label(name), 'a number, a PageRange object, or an array of them', value)
  }
  return new Float64Array(out)
}

// Checks the options of a function that writes a PDF file. `pages` and
// `ranges` become encoded selections.
function normalizeWriteOptions(options, schema) {
  const copy = normalizeOptions(options, schema, 'options')
  if (copy === undefined) return undefined
  if (copy.base !== undefined && !Number.isInteger(copy.base)) {
    throw invalidValue(`The "options.base" property must be an integer. Received ${copy.base}`)
  }
  if (copy.every !== undefined && !(Number.isInteger(copy.every) && copy.every > 0)) {
    throw invalidValue(`The "options.every" property must be a positive integer. Received ${copy.every}`)
  }
  if (copy.ranges !== undefined) {
    if (copy.every !== undefined) {
      throw invalidValue('The "options.ranges" and "options.every" properties must not be set together')
    }
    // Read the items by index into a plain array, so that a `map` method or
    // the species of an array subclass has no effect.
    const ranges = []
    for (let index = 0; index < copy.ranges.length; index++) {
      ranges.push(encodeSelection(copy.ranges[index], `options.ranges[${index}]`))
    }
    copy.ranges = ranges
  }
  return copy
}

// Checks an input of `mergePdfs` and returns its part for the native code.
// `sources` collects the distinct sources, and `indices` maps the key of
// each source to its index.
function normalizeInput(value, index, sources, indices) {
  const name = `inputs[${index}]`
  let data = value
  let part = { source: 0 }
  const isPart =
    value !== null &&
    typeof value === 'object' &&
    !isUint8Array(value) &&
    !isArrayBuffer(value) &&
    !(value instanceof URL) &&
    !ArrayBuffer.isView(value) &&
    !Array.isArray(value)
  if (isPart) {
    part = { ...normalizeOptions(value, PART_OPTIONS, name), source: 0 }
    data = value.data
    const pages = value.pages
    if (pages !== undefined && pages !== null) part.pages = encodeSelection(pages, `${name}.pages`)
    if (part.rotate !== undefined) checkAngle(part.rotate, `${name}.rotate`)
    if (data === undefined || data === null) {
      throw invalidType(label(`${name}.data`), 'a Uint8Array, an ArrayBuffer, a path string, or a file URL', data)
    }
  }
  const source = normalizeSource(data, isPart ? `${name}.data` : name)
  let sourceIndex = indices.get(source.key)
  if (sourceIndex === undefined) {
    sourceIndex = sources.length
    sources.push(source.native)
    indices.set(source.key, sourceIndex)
  }
  part.source = sourceIndex
  return part
}

// Checks the arguments of `mergePdfs`: `(inputs, options)` becomes
// `(sources, parts, options)`.
const prepareMerge = (args) => {
  const [inputs, options] = args
  if (!Array.isArray(inputs)) throw invalidType(label('inputs'), 'an array', inputs)
  const sources = []
  const indices = new Map()
  const parts = []
  for (let index = 0; index < inputs.length; index++) {
    try {
      parts.push(normalizeInput(inputs[index], index, sources, indices))
    } catch (error) {
      if (error !== null && typeof error === 'object' && error.input === undefined) error.input = index
      throw error
    }
  }
  args[0] = sources
  args[1] = parts
  args[2] = normalizeWriteOptions(options, MERGE_OPTIONS)
  args.length = 3
}

const prepareSelect = (schema) => (args) => {
  args[0] = normalizeSource(args[0], 'data').native
  args[1] = encodeSelection(args[1], 'pages')
  args[2] = normalizeWriteOptions(args[2], schema)
  args.length = 3
}

const prepareTextSelection = (args) => {
  args[0] = normalizeSource(args[0], 'data').native
  if (typeof args[1] !== 'string') throw invalidType(label('text'), 'of type string', args[1])
  args[2] = normalizeWriteOptions(args[2], SELECT_OPTIONS)
  args.length = 3
}

const prepareSplit = (args) => {
  args[0] = normalizeSource(args[0], 'data').native
  args[1] = normalizeWriteOptions(args[1], SPLIT_OPTIONS)
  args.length = 2
}

// A key of a Record of angles: an integer, also a negative one.
const INTEGER_KEY = /^-?(0|[1-9][0-9]*)$/

function mapAngle(angle, name) {
  if (typeof angle !== 'number') throw invalidType(label(name), 'a number', angle)
  return checkAngle(angle, name)
}

// Checks the angles of `rotatePages` and encodes them for the native code.
function normalizeAngles(angles, pages) {
  if (typeof angles === 'number') {
    const result = { kind: 'number', angle: checkAngle(angles, 'angles') }
    if (pages !== undefined) result.values = encodeSelection(pages, 'options.pages')
    return result
  }
  const isMap = angles instanceof Map
  const isArray = Array.isArray(angles)
  const isRecord =
    !isMap &&
    !isArray &&
    angles !== null &&
    typeof angles === 'object' &&
    !ArrayBuffer.isView(angles) &&
    !isArrayBuffer(angles)
  if (!isMap && !isArray && !isRecord) {
    throw invalidType(label('angles'), 'a number, an array, a Map, or an object', angles)
  }
  if (pages !== undefined) {
    throw invalidValue(
      'The "options.pages" property must not be set when "angles" is an array or a map: the map or the array gives the pages',
    )
  }
  const values = []
  if (isArray) {
    for (let index = 0; index < angles.length; index++) {
      const angle = angles[index]
      values.push(angle === undefined || angle === null ? NaN : mapAngle(angle, `angles[${index}]`))
    }
    return { kind: 'list', values: new Float64Array(values) }
  }
  if (isMap) {
    for (const [key, angle] of angles) {
      if (typeof key !== 'number') throw invalidType('keys of the "angles" map', 'numbers', key)
      if (!Number.isInteger(key)) {
        throw invalidValue(`The keys of the "angles" map must be integer page indices. Received ${key}`)
      }
      values.push(key, mapAngle(angle, `angles[${key}]`))
    }
    return { kind: 'map', values: new Float64Array(values) }
  }
  for (const key of Object.keys(angles)) {
    if (!INTEGER_KEY.test(key)) {
      const angle = angles.angle
      const hint =
        typeof angle === 'number' && 'type' in angles
          ? `; for a degrees() object of pdf-lib, pass its angle: rotatePages(data, ${angle})`
          : ''
      throw invalidValue(
        `The keys of the "angles" object must be integer page indices. Received "${key}"${hint}`,
      )
    }
    values.push(Number(key), mapAngle(angles[key], `angles[${key}]`))
  }
  return { kind: 'map', values: new Float64Array(values) }
}

const prepareRotate = (args) => {
  args[0] = normalizeSource(args[0], 'data').native
  const options = normalizeWriteOptions(args[2], ROTATE_OPTIONS)
  const pages = options === undefined ? undefined : options.pages
  if (options !== undefined) delete options.pages
  args[1] = normalizeAngles(args[1], pages)
  args[2] = options
  args.length = 3
}

// Makes the JavaScript selection of the encoded selection of the native
// code: four numbers for each item, `[0, index, 0, 0]` for a page index and
// `[1, start, end, step]` for a range, where NaN is a default value.
function decodeSelection(values) {
  const items = []
  for (let offset = 0; offset < values.length; offset += 4) {
    if (values[offset] === 0) {
      items.push(values[offset + 1])
      continue
    }
    const [start, end, step] = [values[offset + 1], values[offset + 2], values[offset + 3]]
    const range = {}
    if (!Number.isNaN(start)) range.start = start
    // With a negative step, a default end is before the first page. Show it,
    // so that the range does not look like it ends at the last page.
    if (!Number.isNaN(end)) range.end = end
    else if (step < 0) range.end = null
    if (!Number.isNaN(step)) range.step = step
    items.push(range)
  }
  return items
}

// ---------------------------------------------------------------------------
// Page functions
// ---------------------------------------------------------------------------

const prepareReadInfo = (args) => {
  args[0] = normalizeSource(args[0], 'data').native
  args[1] = normalizeOptions(args[1], READ_INFO_OPTIONS, 'options')
}

module.exports.readPdfSummary = wrap(binding.readPdfSummary, true, prepareReadInfo)
module.exports.readPdfSummarySync = wrap(binding.readPdfSummarySync, false, prepareReadInfo)
module.exports.readPdfInfo = wrap(binding.readPdfInfo, true, prepareReadInfo)
module.exports.readPdfInfoSync = wrap(binding.readPdfInfoSync, false, prepareReadInfo)

module.exports.parsePageRanges = wrap(
  function parsePageRanges(text, pageCount) {
    return decodeSelection(binding.parsePageRanges(text, pageCount))
  },
  false,
  (args) => {
    if (typeof args[0] !== 'string') throw invalidType(label('text'), 'of type string', args[0])
    const options = normalizeOptions(args[1], PARSE_PAGE_RANGES_OPTIONS, 'options')
    args[1] = options === undefined ? undefined : options.pageCount
    args.length = 2
  },
)

module.exports.mergePdfs = wrap(binding.mergePdfs, true, prepareMerge)
module.exports.mergePdfsSync = wrap(binding.mergePdfsSync, false, prepareMerge)
module.exports.selectPages = wrap(binding.selectPages, true, prepareSelect(SELECT_OPTIONS))
module.exports.selectPagesSync = wrap(binding.selectPagesSync, false, prepareSelect(SELECT_OPTIONS))
module.exports.selectPageRanges = wrap(binding.selectPageRanges, true, prepareTextSelection)
module.exports.selectPageRangesSync = wrap(binding.selectPageRangesSync, false, prepareTextSelection)
module.exports.removePages = wrap(binding.removePages, true, prepareSelect(REMOVE_OPTIONS))
module.exports.removePagesSync = wrap(binding.removePagesSync, false, prepareSelect(REMOVE_OPTIONS))
module.exports.splitPdf = wrap(binding.splitPdf, true, prepareSplit)
module.exports.splitPdfSync = wrap(binding.splitPdfSync, false, prepareSplit)
module.exports.rotatePages = wrap(binding.rotatePages, true, prepareRotate)
module.exports.rotatePagesSync = wrap(binding.rotatePagesSync, false, prepareRotate)
