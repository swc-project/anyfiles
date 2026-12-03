'use strict'

// The public entry point of @swc/anyformat-image.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')

// napi-rs reports an argument of a wrong type with the code 'InvalidArg'.
// Report it as Node.js does: a TypeError with the code ERR_INVALID_ARG_TYPE.
function normalizeError(error) {
  if (error instanceof Error && error.code === 'InvalidArg') {
    const typeError = new TypeError(error.message)
    typeError.code = 'ERR_INVALID_ARG_TYPE'
    return typeError
  }
  return error
}

function syncFunction(fn) {
  return function (...args) {
    try {
      return fn(...args)
    } catch (error) {
      throw normalizeError(error)
    }
  }
}

// Returns a function that reports a synchronous error as a rejected promise,
// so that an asynchronous function always returns a promise. The native
// functions check their arguments before they start the work.
function asyncFunction(fn) {
  return function (...args) {
    try {
      return fn(...args)
    } catch (error) {
      return Promise.reject(normalizeError(error))
    }
  }
}

module.exports.detect = binding.detect
module.exports.supportedFormats = binding.supportedFormats
module.exports.formatSupport = Object.freeze(
  binding.listFormatSupport().map((support) => Object.freeze(support)),
)

module.exports.readImageInfo = asyncFunction(binding.readImageInfo)
module.exports.readImageInfoSync = syncFunction(binding.readImageInfoSync)
module.exports.decode = asyncFunction(binding.decode)
module.exports.decodeSync = syncFunction(binding.decodeSync)
module.exports.encode = asyncFunction(binding.encode)
module.exports.encodeSync = syncFunction(binding.encodeSync)
module.exports.compareImages = asyncFunction(binding.compareImages)
module.exports.compareImagesSync = syncFunction(binding.compareImagesSync)
