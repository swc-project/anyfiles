'use strict'

// The public entry point of @swc/anyformat-office.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')
const { fileFunction, fileFunctionSync, streamFunction } = require('./input.js')

module.exports.detect = binding.detect
module.exports.detectFile = fileFunction(binding.detectFile)
module.exports.detectFileSync = fileFunctionSync(binding.detectFileSync)
module.exports.detectPrefixLenSync = binding.detectPrefixLenSync
module.exports.detectStream = streamFunction(binding.detectPrefixLenSync, binding.detect)
module.exports.supportedFormats = binding.supportedFormats
