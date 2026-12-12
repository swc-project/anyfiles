'use strict'

// The public entry point of @swc/anyfiles-office.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')
const xlsx = require('./xlsx.js')
const { fileFunction, fileFunctionSync, streamFunction } = require('@swc/anyfiles-utils')

// The native function throws for an argument of a wrong type. An
// asynchronous function always returns a promise, so reject in that case.
module.exports.detect = async function detect(data) {
  return binding.detect(data)
}
module.exports.detectSync = binding.detectSync
module.exports.detectFile = fileFunction(binding.detectFile, binding)
module.exports.detectFileSync = fileFunctionSync(binding.detectFileSync, binding)
module.exports.detectPrefixLenSync = binding.detectPrefixLenSync
module.exports.detectStream = streamFunction(binding.detectPrefixLenSync, binding.detectSync)
module.exports.supportedFormats = binding.supportedFormats

module.exports.XlsxWorkbook = xlsx.XlsxWorkbook
module.exports.readXlsx = xlsx.readXlsx
module.exports.readXlsxSync = xlsx.readXlsxSync
module.exports.writeXlsx = xlsx.writeXlsx
module.exports.writeXlsxSync = xlsx.writeXlsxSync
module.exports.writeXlsxFile = xlsx.writeXlsxFile
module.exports.writeXlsxFileSync = xlsx.writeXlsxFileSync
module.exports.writeXlsxStream = xlsx.writeXlsxStream
module.exports.inspectXlsx = xlsx.inspectXlsx
module.exports.inspectXlsxSync = xlsx.inspectXlsxSync
module.exports.scanXlsxSharedStrings = xlsx.scanXlsxSharedStrings
module.exports.scanXlsxSharedStringsSync = xlsx.scanXlsxSharedStringsSync
module.exports.scanXlsxRows = xlsx.scanXlsxRows
module.exports.scanXlsxRowsSync = xlsx.scanXlsxRowsSync
module.exports.scanXlsxSheets = xlsx.scanXlsxSheets
module.exports.scanXlsxSheetsSync = xlsx.scanXlsxSheetsSync
module.exports.streamXlsxRows = xlsx.streamXlsxRows
module.exports.streamXlsxRowsSync = xlsx.streamXlsxRowsSync
module.exports.streamXlsxEvents = xlsx.streamXlsxEvents
module.exports.streamXlsxEventsSync = xlsx.streamXlsxEventsSync
