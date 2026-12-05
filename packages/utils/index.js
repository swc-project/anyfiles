'use strict'

// Helpers that every anyformat Node.js package shares.

const { describe, invalidType, isUint8Array } = require('./args.js')
const { fileFunction, fileFunctionSync, streamFunction, toPath } = require('./input.js')

module.exports = {
  describe,
  fileFunction,
  fileFunctionSync,
  invalidType,
  isUint8Array,
  streamFunction,
  toPath,
}
