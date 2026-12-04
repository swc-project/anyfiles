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

// Returns a copy of an options object without the properties that are null,
// also in nested options objects. null means the default, as undefined does.
function withoutNulls(options) {
  if (options === null || typeof options !== 'object' || Array.isArray(options) || ArrayBuffer.isView(options)) {
    return options
  }
  const copy = {}
  for (const key of Object.keys(options)) {
    const value = options[key]
    if (value !== null) copy[key] = withoutNulls(value)
  }
  return copy
}

// Wraps a native function. `optionsIndex` is the position of the options
// argument, or -1 when the function has none.
function wrap(fn, optionsIndex, isAsync) {
  return function (...args) {
    try {
      if (optionsIndex >= 0 && args.length > optionsIndex) {
        const options = args[optionsIndex]
        args[optionsIndex] = options === null ? undefined : withoutNulls(options)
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

module.exports.detect = wrap(binding.detect, -1, false)
module.exports.supportedFormats = wrap(binding.supportedFormats, -1, false)
module.exports.formatSupport = Object.freeze(
  binding.listFormatSupport().map((support) => Object.freeze(support)),
)

module.exports.readImageInfo = wrap(binding.readImageInfo, 1, true)
module.exports.readImageInfoSync = wrap(binding.readImageInfoSync, 1, false)
module.exports.decode = wrap(binding.decode, 1, true)
module.exports.decodeSync = wrap(binding.decodeSync, 1, false)
module.exports.encode = wrap(binding.encode, 1, true)
module.exports.encodeSync = wrap(binding.encodeSync, 1, false)
module.exports.compareImages = wrap(binding.compareImages, 2, true)
module.exports.compareImagesSync = wrap(binding.compareImagesSync, 2, false)
