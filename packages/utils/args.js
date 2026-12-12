'use strict'

// Helpers for the checks of arguments.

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

function isUint8Array(value) {
  return ArrayBuffer.isView(value) && Object.prototype.toString.call(value) === '[object Uint8Array]'
}

// Argument check for byte detectors wrapped with `wrap`.
function checkData(args) {
  if (!isUint8Array(args[0])) {
    throw invalidType('"data" argument', 'a Uint8Array, for example a Buffer', args[0])
  }
}

module.exports = { checkData, describe, invalidType, isUint8Array }
