'use strict'

// The public entry point of @swc/anyformat-pdf.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')
const { fileFunction, fileFunctionSync, streamFunction } = require('./input.js')

const headerPrefixLen = () => binding.HEADER_PREFIX_LEN

module.exports.detectVersion = binding.detectVersion
module.exports.detectVersionFile = fileFunction(binding.detectVersionFile)
module.exports.detectVersionFileSync = fileFunctionSync(binding.detectVersionFileSync)
module.exports.isPdf = binding.isPdf
module.exports.isPdfFile = fileFunction(binding.isPdfFile)
module.exports.isPdfFileSync = fileFunctionSync(binding.isPdfFileSync)
module.exports.isPdfStream = streamFunction(headerPrefixLen, binding.isPdf)
