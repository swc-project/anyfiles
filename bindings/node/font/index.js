'use strict'

// The public entry point of @swc/anyfiles-font.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API.

const binding = require('./binding.js')
const { checkData, fileFunction, fileFunctionSync, streamFunction, wrap } = require('@swc/anyfiles-utils')

module.exports.detect = wrap(binding.detect, true, checkData)
module.exports.detectSync = wrap(binding.detectSync, false, checkData)
module.exports.detectFile = fileFunction(binding.detectFile, binding)
module.exports.detectFileSync = fileFunctionSync(binding.detectFileSync, binding)
module.exports.detectPrefixLenSync = wrap(binding.detectPrefixLenSync, false, checkData)
module.exports.detectStream = streamFunction(binding.detectPrefixLenSync, binding.detectSync)
module.exports.supportedFormats = binding.supportedFormats

const { operation } = require('./web.js')
module.exports.FontFile = binding.FontFile
module.exports.openFont = operation('open', false)
module.exports.openFontSync = operation('open', true)
module.exports.listFontFaces = operation('faces', false)
module.exports.listFontFacesSync = operation('faces', true)
module.exports.planFontCoverage = operation('planCoverage', false)
module.exports.planFontCoverageSync = operation('planCoverage', true)
module.exports.readFontGlyphs = operation('glyphs', false)
module.exports.readFontGlyphsSync = operation('glyphs', true)
module.exports.readFontCoverage = operation('coverage', false)
module.exports.readFontCoverageSync = operation('coverage', true)
module.exports.readFontInfo = operation('info', false)
module.exports.readFontInfoSync = operation('info', true)
module.exports.convertFont = operation('convert', false)
module.exports.convertFontSync = operation('convert', true)
module.exports.subsetFont = operation('subset', false)
module.exports.subsetFontSync = operation('subset', true)
