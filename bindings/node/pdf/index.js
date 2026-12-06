'use strict'

// The public entry point of @swc/anyformat-pdf.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const { resolve } = require('node:path')

const binding = require('./binding.js')
const {
  NUMBER,
  fileFunction,
  fileFunctionSync,
  invalidType,
  isUint8Array,
  normalizeOptions,
  streamFunction,
  toPath,
  wrap,
} = require('@swc/anyformat-utils')

const headerPrefixLen = () => binding.HEADER_PREFIX_LEN

// The native functions throw for an argument of a wrong type. An
// asynchronous function always returns a promise, so reject in that case.
module.exports.detectVersion = async function detectVersion(data) {
  return binding.detectVersion(data)
}
module.exports.detectVersionSync = binding.detectVersionSync
module.exports.detectVersionFile = fileFunction(binding.detectVersionFile, binding)
module.exports.detectVersionFileSync = fileFunctionSync(binding.detectVersionFileSync, binding)
module.exports.isPdf = async function isPdf(data) {
  return binding.isPdf(data)
}
module.exports.isPdfSync = binding.isPdfSync
module.exports.isPdfFile = fileFunction(binding.isPdfFile, binding)
module.exports.isPdfFileSync = fileFunctionSync(binding.isPdfFileSync, binding)
module.exports.isPdfStream = streamFunction(headerPrefixLen, binding.isPdfSync)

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
// ArrayBuffer object, or the same path after `path.resolve`. Symbolic links
// are not resolved.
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
  return { native: path, key: `path:${resolve(path)}` }
}

// The value types of the options. See the schemas of `wrap` in
// @swc/anyformat-utils.
const PASSWORD = {
  name: 'a string or a Uint8Array',
  test: (value) => typeof value === 'string' || isUint8Array(value),
}

const READ_INFO_OPTIONS = { password: PASSWORD }
const PARSE_PAGE_RANGES_OPTIONS = { pageCount: NUMBER }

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
