'use strict'

// The public entry point of @swc/anyformat-image.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')

// The codes that napi-rs gives to an argument of a wrong type.
const TYPE_ERROR_CODES = new Set([
  'InvalidArg',
  'ObjectExpected',
  'StringExpected',
  'NameExpected',
  'FunctionExpected',
  'NumberExpected',
  'BooleanExpected',
  'ArrayExpected',
  'BigintExpected',
  'DateExpected',
  'ArrayBufferExpected',
])

// Reports an argument of a wrong type as Node.js does: a TypeError with the
// code ERR_INVALID_ARG_TYPE.
function normalizeError(error) {
  if (error instanceof TypeError && error.code === undefined) {
    error.code = 'ERR_INVALID_ARG_TYPE'
    return error
  }
  if (error instanceof Error && TYPE_ERROR_CODES.has(error.code)) {
    const typeError = new TypeError(error.message)
    typeError.code = 'ERR_INVALID_ARG_TYPE'
    return typeError
  }
  return error
}

function invalidOptions(name, value) {
  const error = new TypeError(`The ${name} must be an object, not ${value === null ? 'null' : typeof value}`)
  error.code = 'ERR_INVALID_ARG_TYPE'
  return error
}

// The option names of each options object, and the nested options objects.
// Reading the known names, and not the own keys, also reads values from a
// prototype and from getters, as pixelmatch does.
const PNG_DECODE_OPTIONS = { keys: ['checkCrc'] }
const DECODE_OPTIONS = {
  keys: ['formats', 'maxPixels', 'orientation', 'pixelFormat', 'png'],
  nested: { png: PNG_DECODE_OPTIONS },
}
const READ_INFO_OPTIONS = { keys: ['formats'] }
const ENCODE_OPTIONS = { keys: ['format', 'colorType', 'compression', 'filter', 'background'] }
const COMPARE_OPTIONS = {
  keys: [
    'algorithm',
    'threshold',
    'includeAA',
    'alpha',
    'aaColor',
    'diffColor',
    'diffColorAlt',
    'diffMask',
    'checkerboard',
    'windowSize',
    'ignoreMask',
    'decode',
    'diff',
  ],
  nested: { decode: DECODE_OPTIONS, diff: ENCODE_OPTIONS },
}

// Returns a plain copy of an options object for the native function. A
// property that is null or undefined is left out, so that it has its default
// value. A string `diff` ('raw') stays a string.
function normalizeOptions(options, schema, name) {
  if (options === undefined || options === null) return undefined
  if (typeof options !== 'object' || Array.isArray(options) || ArrayBuffer.isView(options)) {
    throw invalidOptions(name, options)
  }
  const copy = {}
  for (const key of schema.keys) {
    let value = options[key]
    if (value === undefined || value === null) continue
    const nested = schema.nested && schema.nested[key]
    if (nested && typeof value !== 'string') value = normalizeOptions(value, nested, `${key} option`)
    copy[key] = value
  }
  return copy
}

// Wraps a native function. `optionsIndex` is the position of the options
// argument, and `schema` describes it. The options of `encode` are required.
function wrap(fn, isAsync, optionsIndex = -1, schema = null, required = false) {
  return function (...args) {
    try {
      if (optionsIndex >= 0) {
        const options = args[optionsIndex]
        if (required && (options === undefined || options === null)) throw invalidOptions('options', options)
        args[optionsIndex] = normalizeOptions(options, schema, 'options')
      }
      return fn(...args)
    } catch (error) {
      // An asynchronous function always returns a promise. The native
      // functions check their arguments before they start the work.
      if (isAsync) return Promise.reject(normalizeError(error))
      throw normalizeError(error)
    }
  }
}

module.exports.detect = wrap(binding.detect, false)
module.exports.supportedFormats = wrap(binding.supportedFormats, false)
module.exports.formatSupport = Object.freeze(
  binding.listFormatSupport().map((support) => Object.freeze(support)),
)

module.exports.readImageInfo = wrap(binding.readImageInfo, true, 1, READ_INFO_OPTIONS)
module.exports.readImageInfoSync = wrap(binding.readImageInfoSync, false, 1, READ_INFO_OPTIONS)
module.exports.decode = wrap(binding.decode, true, 1, DECODE_OPTIONS)
module.exports.decodeSync = wrap(binding.decodeSync, false, 1, DECODE_OPTIONS)
module.exports.encode = wrap(binding.encode, true, 1, ENCODE_OPTIONS, true)
module.exports.encodeSync = wrap(binding.encodeSync, false, 1, ENCODE_OPTIONS, true)
module.exports.compareImages = wrap(binding.compareImages, true, 2, COMPARE_OPTIONS)
module.exports.compareImagesSync = wrap(binding.compareImagesSync, false, 2, COMPARE_OPTIONS)
