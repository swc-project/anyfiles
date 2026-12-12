'use strict'

// Helpers that every anyfiles Node.js package shares.

const { checkData, describe, invalidType, isUint8Array } = require('./args.js')
const { BOOLEAN, NUMBER, STRING, STRINGS, normalizeError, normalizeOptions, withStack, wrap } = require('./call.js')
const { chunkReader, fileFunction, fileFunctionSync, streamFunction, toPath } = require('./input.js')

module.exports = {
  BOOLEAN,
  NUMBER,
  STRING,
  STRINGS,
  checkData,
  chunkReader,
  describe,
  fileFunction,
  fileFunctionSync,
  invalidType,
  isUint8Array,
  normalizeError,
  normalizeOptions,
  streamFunction,
  toPath,
  withStack,
  wrap,
}
