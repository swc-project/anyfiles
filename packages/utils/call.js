'use strict'

// Wrappers of the native functions: argument checks, options objects, and
// errors in the style of Node.js.

const { invalidType } = require('./args.js')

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
    // The stack has no frames when `Error.stackTraceLimit` is 0, so it has
    // no line break.
    const newline = stack.indexOf('\n')
    const frames = newline < 0 ? '' : stack.slice(newline)
    error.stack = `${error.name}: ${error.message}${frames}`
  }
  return error
}

function invalidOptions(name, value) {
  return invalidType(name, 'an object', value)
}

// The value types of options. The native code checks the values, and these
// checks give clear messages for values of a wrong type.
const STRING = { name: 'a string', test: (value) => typeof value === 'string' }
const NUMBER = { name: 'a number', test: (value) => typeof value === 'number' }
const BOOLEAN = { name: 'a boolean', test: (value) => typeof value === 'boolean' }
const STRINGS = {
  name: 'an array of strings',
  test: (value) => Array.isArray(value) && value.every((item) => typeof item === 'string'),
}

// Throws when an option of `required` is missing. `required` maps the names
// of the options to descriptions of their types.
function checkRequired(options, required, name) {
  for (const key of Object.keys(required)) {
    if (options[key] === undefined) {
      throw invalidType(`"${name}.${key}" property`, required[key], undefined)
    }
  }
}

// Returns a plain copy of an options object for the native function. A
// property that is null or undefined is left out, so that it has its default
// value. `name` names the object in error messages, for example
// "options.decode".
//
// `schema` maps the names of the options to their types. A type is a value
// type, for example STRING, a nested schema, or `{ or, options, required }`:
// a value of the value type `or`, or an options object of the schema
// `options` with the options in `required`. Reading the known names, and not
// the own keys, also reads values from a prototype and from getters.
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
    if (type.or.test(value)) return value
    if (typeof value !== 'object') throw invalidType(`"${name}" property`, `${type.or.name} or an object`, value)
    const options = normalizeOptions(value, type.options, name)
    checkRequired(options, type.required || {}, name)
    return options
  }
  if (!type.test) return normalizeOptions(value, type, name)
  if (!type.test(value)) throw invalidType(`"${name}" property`, type.name, value)
  return value
}

// Wraps a native function. `prepare` checks and copies the arguments before
// the options. `optionsIndex` is the position of the options argument, and
// `schema` describes it. A truthy `required` makes the options argument
// required. When `required` is an object, it also lists the options that
// must be present, as `checkRequired` takes them.
function wrap(fn, isAsync, prepare, optionsIndex = -1, schema = null, required = false) {
  return function wrapped(...args) {
    // The native code rejects the promise from the event loop, so the error
    // has no stack frames. Record the frames of the call.
    const site = {}
    if (isAsync) Error.captureStackTrace(site, wrapped)
    let result
    try {
      if (prepare) prepare(args)
      if (optionsIndex >= 0) {
        const options = args[optionsIndex]
        if (required && (options === undefined || options === null)) {
          throw invalidOptions('"options" argument', options)
        }
        args[optionsIndex] = normalizeOptions(options, schema, 'options')
        if (required && typeof required === 'object') checkRequired(args[optionsIndex], required, 'options')
      }
    } catch (error) {
      // An error of the checks, or an error that a getter of the caller
      // threw. Keep it as it is.
      if (isAsync) return Promise.reject(error)
      throw error
    }
    try {
      result = fn(...args)
    } catch (error) {
      // An asynchronous function always returns a promise. The native
      // functions check their arguments before they start the work.
      if (isAsync) return Promise.reject(normalizeError(error))
      throw normalizeError(error)
    }
    if (!isAsync) return result
    // A function that returns a plain value also gives a promise.
    return Promise.resolve(result).catch((error) => {
      throw withStack(normalizeError(error), site.stack)
    })
  }
}

module.exports = { BOOLEAN, NUMBER, STRING, STRINGS, normalizeError, normalizeOptions, withStack, wrap }
