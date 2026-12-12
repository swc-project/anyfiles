'use strict'

// The public entry point of @swc/anyfiles-audio.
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
} = require('@swc/anyfiles-utils')

const READ_INFO_OPTIONS = {
  formats: STRINGS,
  tags: BOOLEAN,
  pictures: STRING,
  pictureIndex: NUMBER,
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

// The native result has the fields of every format. Remove the fields of
// the other formats, so that the result has the keys of its type in
// index.d.ts, as the Python classes do.
const MP3_KEYS = ['mpegVersion', 'layer', 'channelMode', 'vbrHeader', 'encoder']
const shapeInfo = (info) => {
  if (info.format !== 'mp3') {
    for (const key of MP3_KEYS) delete info[key]
  }
  if (info.format !== 'flac') delete info.md5
  return info
}
const shaped = (fn) => (...args) => shapeInfo(fn(...args))
const shapedAsync = (fn) => (...args) => fn(...args).then(shapeInfo)

module.exports.readAudioInfo = wrap(shapedAsync(binding.readAudioInfo), true, checkData, 1, READ_INFO_OPTIONS)
module.exports.readAudioInfoSync = wrap(shaped(binding.readAudioInfoSync), false, checkData, 1, READ_INFO_OPTIONS)
module.exports.readAudioInfoFile = wrap(shapedAsync(binding.readAudioInfoFile), true, checkPath, 1, READ_INFO_OPTIONS)
module.exports.readAudioInfoFileSync = wrap(
  shaped(binding.readAudioInfoFileSync),
  false,
  checkPath,
  1,
  READ_INFO_OPTIONS,
)
