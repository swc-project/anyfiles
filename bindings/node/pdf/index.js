'use strict'

// The public entry point of @swc/anyformat-pdf.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')
const { fileFunction, fileFunctionSync, streamFunction } = require('@swc/anyformat-utils')

const headerPrefixLen = () => binding.HEADER_PREFIX_LEN

// The native functions throw for an argument of a wrong type. An
// asynchronous function always returns a promise, so reject in that case.
module.exports.detectVersion = async function detectVersion(data) {
  return binding.detectVersion(data)
}
module.exports.detectVersionSync = binding.detectVersionSync
module.exports.detectVersionFile = fileFunction(binding.detectVersionFile, binding)
module.exports.detectVersionFileSync = fileFunctionSync(binding.detectVersionFileSync, binding)
module.exports.isPdf = async function isPdf(data) {
  return binding.isPdf(data)
}
module.exports.isPdfSync = binding.isPdfSync
module.exports.isPdfFile = fileFunction(binding.isPdfFile, binding)
module.exports.isPdfFileSync = fileFunctionSync(binding.isPdfFileSync, binding)
module.exports.isPdfStream = streamFunction(headerPrefixLen, binding.isPdfSync)
