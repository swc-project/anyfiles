'use strict'

// Helpers that every anyformat Node.js package shares.

const { describe, invalidType, isUint8Array } = require('./args.js')
const { BOOLEAN, NUMBER, STRING, STRINGS, normalizeError, normalizeOptions, wrap } = require('./call.js')
const { fileFunction, fileFunctionSync, streamFunction, toPath } = require('./input.js')

module.exports = {
  BOOLEAN,
  NUMBER,
  STRING,
  STRINGS,
  describe,
  fileFunction,
  fileFunctionSync,
  invalidType,
  isUint8Array,
  normalizeError,
  normalizeOptions,
  streamFunction,
  toPath,
  wrap,
}
