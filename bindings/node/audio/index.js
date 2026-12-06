'use strict'

// The public entry point of @swc/anyformat-audio.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')
const {
  BOOLEAN,
  NUMBER,
  STRING,
  STRINGS,
  fileFunction,
  fileFunctionSync,
  invalidType,
  isUint8Array,
  streamFunction,
  toPath,
  wrap,
} = require('@swc/anyformat-utils')

const READ_INFO_OPTIONS = {
  formats: STRINGS,
  tags: BOOLEAN,
  pictures: STRING,
  duration: STRING,
  maxTagBytes: NUMBER,
}

const checkData = (args) => {
  if (!isUint8Array(args[0])) {
    throw invalidType('"data" argument', 'a Uint8Array, for example a Buffer', args[0])
  }
}
const checkPath = (args) => {
  args[0] = toPath(args[0], binding)
}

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
module.exports.formatSupport = Object.freeze(
  binding.listFormatSupport().map((support) => Object.freeze(support)),
)
module.exports.DEFAULT_MAX_TAG_BYTES = binding.DEFAULT_MAX_TAG_BYTES

module.exports.readAudioInfo = wrap(binding.readAudioInfo, true, checkData, 1, READ_INFO_OPTIONS)
module.exports.readAudioInfoSync = wrap(binding.readAudioInfoSync, false, checkData, 1, READ_INFO_OPTIONS)
module.exports.readAudioInfoFile = wrap(binding.readAudioInfoFile, true, checkPath, 1, READ_INFO_OPTIONS)
module.exports.readAudioInfoFileSync = wrap(binding.readAudioInfoFileSync, false, checkPath, 1, READ_INFO_OPTIONS)
