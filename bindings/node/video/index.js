'use strict'

// The public entry point of @swc/anyfiles-video.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')
const { checkData, fileFunction, fileFunctionSync, streamFunction, wrap } = require('@swc/anyfiles-utils')

module.exports.detect = wrap(binding.detect, true, checkData)
module.exports.detectSync = wrap(binding.detectSync, false, checkData)
module.exports.detectFile = fileFunction(binding.detectFile, binding)
module.exports.detectFileSync = fileFunctionSync(binding.detectFileSync, binding)
module.exports.detectPrefixLenSync = wrap(binding.detectPrefixLenSync, false, checkData)
module.exports.detectStream = streamFunction(binding.detectPrefixLenSync, binding.detectSync)
module.exports.supportedFormats = binding.supportedFormats

const movieFile = fileFunction(binding.movieFile, binding)
const movieFileSync = fileFunctionSync(binding.movieFileSync, binding)
module.exports.readVideoInfo = async function readVideoInfo(data) {
  return JSON.parse(await binding.movie(data))
}
module.exports.readVideoInfoSync = function readVideoInfoSync(data) {
  return JSON.parse(binding.movieSync(data))
}
module.exports.readVideoInfoFile = async function readVideoInfoFile(path) {
  return JSON.parse(await movieFile(path))
}
module.exports.readVideoInfoFileSync = function readVideoInfoFileSync(path) {
  return JSON.parse(movieFileSync(path))
}
