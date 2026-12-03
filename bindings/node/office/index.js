'use strict'

// The public entry point of @swc/anyformat-office.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')

module.exports.detect = binding.detect
module.exports.supportedFormats = binding.supportedFormats
