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

// Replaces the stack frames of an error with the frames of the call.
function withStack(error, stack) {
  if (error instanceof Error && typeof stack === 'string') {
    const frames = stack.slice(stack.indexOf('\n'))
    error.stack = `${error.name}: ${error.message}${frames}`
  }
  return error
}

// Describes a value for an error message, as Node.js does.
function describe(value) {
  if (value === null) return 'null'
  if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer) {
    return `an instance of ${Object.prototype.toString.call(value).slice(8, -1)}`
  }
  if (Array.isArray(value)) return 'an array'
  if (typeof value === 'object') return 'an object'
  return `type ${typeof value}`
}

function invalidType(name, expected, value) {
  const error = new TypeError(`The ${name} must be ${expected}. Received ${describe(value)}`)
  error.code = 'ERR_INVALID_ARG_TYPE'
  return error
}

function invalidOptions(name, value) {
  return invalidType(name, 'an object', value)
}

function isUint8Array(value) {
  return ArrayBuffer.isView(value) && Object.prototype.toString.call(value) === '[object Uint8Array]'
}

function isPixelData(value) {
  const tag = Object.prototype.toString.call(value)
  return ArrayBuffer.isView(value) && (tag === '[object Uint8Array]' || tag === '[object Uint8ClampedArray]')
}

// Checks the arguments that napi-rs reports with unclear messages.
function checkFile(name, value) {
  if (!isUint8Array(value)) throw invalidType(`"${name}" argument`, 'a Uint8Array, for example a Buffer', value)
}

function checkRawImage(name, value) {
  if (value === null || typeof value !== 'object' || ArrayBuffer.isView(value)) {
    throw invalidType(`"${name}" argument`, 'a raw image object', value)
  }
  if (!isPixelData(value.data)) {
    throw invalidType(`"${name}.data" property`, 'a Uint8Array or a Uint8ClampedArray', value.data)
  }
}

function checkImageInput(name, value) {
  if (isUint8Array(value)) return
  if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer || value === null || typeof value !== 'object') {
    throw invalidType(`"${name}" argument`, 'a Uint8Array (an encoded file) or a raw image object', value)
  }
  checkRawImage(name, value)
}

// The type of each option. The native code checks the values, and these
// checks give clear messages for values of a wrong type.
const STRING = { name: 'a string', test: (value) => typeof value === 'string' }
const NUMBER = { name: 'a number', test: (value) => typeof value === 'number' }
const BOOLEAN = { name: 'a boolean', test: (value) => typeof value === 'boolean' }
const STRINGS = {
  name: 'an array of strings',
  test: (value) => Array.isArray(value) && value.every((item) => typeof item === 'string'),
}
const COLOR = {
  name: 'an array of three numbers',
  test: (value) => Array.isArray(value) && value.every((item) => typeof item === 'number'),
}
const PIXEL_MASK = { name: 'a Uint8Array or a Uint8ClampedArray', test: isPixelData }

// The options of each options object. Reading the known names, and not the
// own keys, also reads values from a prototype and from getters, as
// pixelmatch does.
const PNG_DECODE_OPTIONS = { checkCrc: BOOLEAN }
const DECODE_OPTIONS = {
  formats: STRINGS,
  maxPixels: NUMBER,
  orientation: STRING,
  pixelFormat: STRING,
  png: PNG_DECODE_OPTIONS,
}
const READ_INFO_OPTIONS = { formats: STRINGS }
const ENCODE_OPTIONS = {
  format: STRING,
  colorType: STRING,
  compression: STRING,
  filter: STRING,
  background: COLOR,
}
const COMPARE_OPTIONS = {
  algorithm: STRING,
  threshold: NUMBER,
  includeAA: BOOLEAN,
  alpha: NUMBER,
  aaColor: COLOR,
  diffColor: COLOR,
  diffColorAlt: COLOR,
  diffMask: BOOLEAN,
  checkerboard: BOOLEAN,
  windowSize: NUMBER,
  ignoreMask: PIXEL_MASK,
  decode: DECODE_OPTIONS,
  diff: { or: STRING, options: ENCODE_OPTIONS },
}

// Returns a plain copy of an options object for the native function. A
// property that is null or undefined is left out, so that it has its default
// value. `name` names the object in error messages, for example
// "options.decode".
function normalizeOptions(options, schema, name) {
  if (options === undefined || options === null) return undefined
  if (typeof options !== 'object' || Array.isArray(options) || ArrayBuffer.isView(options)) {
    throw invalidOptions(name.includes('.') ? `"${name}" property` : `"${name}" argument`, options)
  }
  const copy = {}
  for (const key of Object.keys(schema)) {
    const value = options[key]
    if (value === undefined || value === null) continue
    copy[key] = normalizeOption(value, schema[key], `${name}.${key}`)
  }
  return copy
}

function normalizeOption(value, type, name) {
  if (type.or) {
    // `diff`: a string ('raw') or encode options.
    if (type.or.test(value)) return value
    if (typeof value !== 'object') throw invalidType(`"${name}" property`, `${type.or.name} or an object`, value)
    const options = normalizeOptions(value, type.options, name)
    if (options.format === undefined) {
      throw invalidType(`"${name}.format" property`, "a string, for example 'png'", undefined)
    }
    return options
  }
  if (!type.test) return normalizeOptions(value, type, name)
  if (!type.test(value)) throw invalidType(`"${name}" property`, type.name, value)
  return value
}

// Wraps a native function. `check` checks the arguments before the options.
// `optionsIndex` is the position of the options argument, and `schema`
// describes it. The options of `encode` are required.
function wrap(fn, isAsync, check, optionsIndex = -1, schema = null, required = false) {
  return function wrapped(...args) {
    // The native code rejects the promise from the event loop, so the error
    // has no stack frames. Record the frames of the call.
    const site = {}
    if (isAsync) Error.captureStackTrace(site, wrapped)
    try {
      if (check) check(args)
      if (optionsIndex >= 0) {
        const options = args[optionsIndex]
        if (required && (options === undefined || options === null)) {
          throw invalidOptions('"options" argument', options)
        }
        args[optionsIndex] = normalizeOptions(options, schema, 'options')
        if (required && args[optionsIndex].format === undefined) {
          throw invalidType('"options.format" property', "a string, for example 'png'", undefined)
        }
      }
      const result = fn(...args)
      if (!isAsync) return result
      return result.catch((error) => {
        throw withStack(normalizeError(error), site.stack)
      })
    } catch (error) {
      // An asynchronous function always returns a promise. The native
      // functions check their arguments before they start the work.
      if (isAsync) return Promise.reject(normalizeError(error))
      throw normalizeError(error)
    }
  }
}

const checkData = (args) => checkFile('data', args[0])
const checkImage = (args) => checkRawImage('image', args[0])
const checkInputs = (args) => {
  checkImageInput('a', args[0])
  checkImageInput('b', args[1])
}

module.exports.detect = wrap(binding.detect, false, checkData)
module.exports.supportedFormats = wrap(binding.supportedFormats, false)
module.exports.formatSupport = Object.freeze(
  binding.listFormatSupport().map((support) => Object.freeze(support)),
)

module.exports.readImageInfo = wrap(binding.readImageInfo, true, checkData, 1, READ_INFO_OPTIONS)
module.exports.readImageInfoSync = wrap(binding.readImageInfoSync, false, checkData, 1, READ_INFO_OPTIONS)
module.exports.decode = wrap(binding.decode, true, checkData, 1, DECODE_OPTIONS)
module.exports.decodeSync = wrap(binding.decodeSync, false, checkData, 1, DECODE_OPTIONS)
module.exports.encode = wrap(binding.encode, true, checkImage, 1, ENCODE_OPTIONS, true)
module.exports.encodeSync = wrap(binding.encodeSync, false, checkImage, 1, ENCODE_OPTIONS, true)
module.exports.compareImages = wrap(binding.compareImages, true, checkInputs, 2, COMPARE_OPTIONS)
module.exports.compareImagesSync = wrap(binding.compareImagesSync, false, checkInputs, 2, COMPARE_OPTIONS)
