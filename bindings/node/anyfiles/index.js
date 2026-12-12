'use strict'

// The public entry point of @swc/anyfiles.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API, and checks the
// arguments of its functions.

const { Blob } = require('node:buffer')
const binding = require('./binding.js')
const { streamFunction, toPath } = require('@swc/anyfiles-utils')

const supportedFormats = Object.freeze(
  binding.listSupportedFormats().map((format) =>
    Object.freeze({ ...format, extensions: Object.freeze(format.extensions) }),
  ),
)

// The names of the families, in the order that `detect` tries them.
const FAMILIES = [...new Set(supportedFormats.map((format) => format.family))]

// Describes a value for an error message, as Node.js does.
function describe(value) {
  if (value === null) return 'null'
  if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer) {
    return `an instance of ${Object.prototype.toString.call(value).slice(8, -1)}`
  }
  if (Array.isArray(value)) return 'an array'
  if (typeof value === 'object') return 'an object'
  if (typeof value === 'string') return `type string ('${value}')`
  return `type ${typeof value}`
}

function invalidType(name, expected, value) {
  const error = new TypeError(`The ${name} must be ${expected}. Received ${describe(value)}`)
  error.code = 'ERR_INVALID_ARG_TYPE'
  return error
}

function invalidValue(name, expected, value) {
  const error = new TypeError(`The ${name} must be ${expected}. Received '${value}'`)
  error.code = 'ERR_INVALID_ARG_VALUE'
  return error
}

function isUint8Array(value) {
  return ArrayBuffer.isView(value) && Object.prototype.toString.call(value) === '[object Uint8Array]'
}

// Returns a copy of `options.families`, or null for every family.
function familiesOf(options) {
  if (options === undefined || options === null) return null
  if (typeof options !== 'object' || Array.isArray(options) || ArrayBuffer.isView(options)) {
    throw invalidType('"options" argument', 'an object', options)
  }
  const families = options.families
  if (families === undefined || families === null) return null
  if (!Array.isArray(families) || !families.every((family) => typeof family === 'string')) {
    throw invalidType('"options.families" property', 'an array of strings', families)
  }
  for (const family of families) {
    if (!FAMILIES.includes(family)) {
      const names = FAMILIES.map((name) => `'${name}'`).join(', ')
      throw invalidValue('"options.families" property', `an array of ${names}`, family)
    }
  }
  return [...families]
}

// Checks the arguments of `detect` and `detectSync`, and returns the
// arguments of the native function.
function detectArgs(data, options) {
  if (!isUint8Array(data)) {
    throw invalidType('"data" argument', 'a Uint8Array, for example a Buffer', data)
  }
  return [data, familiesOf(options)]
}

// An asynchronous function always returns a promise, so an argument of a
// wrong type rejects the promise.
async function detect(data, options) {
  if (data instanceof Blob) {
    const families = familiesOf(options)
    if (families?.length === 0) return null
    // Preserve the byte API's central-directory fallback for ZIP descriptors.
    return binding.detect(new Uint8Array(await data.arrayBuffer()), families)
  }
  return binding.detect(...detectArgs(data, options))
}

function detectSync(data, options) {
  return binding.detectSync(...detectArgs(data, options))
}

function detectPrefixLenSync(data, options) {
  return binding.detectPrefixLenSync(...detectArgs(data, options))
}

async function detectFile(path, options) {
  return binding.detectFile(toPath(path, binding), familiesOf(options))
}

function detectFileSync(path, options) {
  return binding.detectFileSync(toPath(path, binding), familiesOf(options))
}

async function detectStream(stream, options) {
  const families = familiesOf(options)
  const fn = streamFunction(
    (prefix) => binding.detectPrefixLenSync(prefix, families),
    (prefix) => binding.detectSync(prefix, families),
  )
  return fn(stream, options)
}

module.exports.detect = detect
module.exports.detectSync = detectSync
module.exports.detectPrefixLenSync = detectPrefixLenSync
module.exports.detectFile = detectFile
module.exports.detectFileSync = detectFileSync
module.exports.detectStream = detectStream
module.exports.supportedFormats = supportedFormats

// Read the caller's installed processor. The detector does not install or
// load any of the family packages, which can have independent versions.
module.exports.formatCapabilitiesSync = function formatCapabilitiesSync(processor, format) {
  if (typeof format !== 'string') throw invalidType('"format" argument', 'a string', format)
  if (!processor || typeof processor !== 'object') throw invalidType('"processor" argument', 'a family module', processor)
  const has = (key) => typeof processor[key] === 'function'
  const tarGz = format === 'tar.gz' && has('openArchive')
  const family = tarGz ? 'archive' : supportedFormats.find(entry => entry.format === format)?.family
  if (!family) return null
  if (!tarGz && !(family === 'pdf' && has('isPdf'))) {
    if (!has('supportedFormats') || !processor.supportedFormats().includes(format)) return null
  }

  const flags = processor.formatSupport?.find(entry => entry.format === format)
  const image = family === 'image'
  const font = family === 'font' && format !== 'eot' && has('readFontInfo')
  const movie = family === 'video' && ['mp4', 'mov', '3gp'].includes(format) && has('readVideoInfo')
  const pdf = family === 'pdf' && has('readPdfInfo')
  const workbook = family === 'office' && format === 'xlsx' && has('readXlsx')
  const archive = family === 'archive' && ['zip', 'tar', 'tar.gz'].includes(format) && has('openArchive')
  const readInfo = Boolean(flags?.readInfo || font || movie || pdf || workbook || archive)
  const sources = readInfo ? ['bytes', 'path'] : []
  if (workbook || archive) sources.push('stream')
  if (archive) sources.push('range')
  return Object.freeze({
    family, format, detect: !tarGz, readInfo,
    decode: image && Boolean(flags?.decode), encode: image && Boolean(flags?.encode),
    edit: pdf || workbook || font || Boolean(flags?.writeTags),
    create: archive || workbook,
    sources: Object.freeze(sources),
    streamOutput: archive ? 'incremental' : workbook ? 'buffered' : null,
  })
}
