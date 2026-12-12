'use strict'

// The public entry point of @swc/anyfiles-image.
//
// `napi build` generates `binding.js` and `binding.d.ts`. This file selects the
// exports of the generated binding that are the public API. Optional feature
// packages will connect to the public API here.

const binding = require('./binding.js')
const { invalidType, normalizeOptions, streamFunction, toPath, wrap } = require('@swc/anyfiles-utils')
const {
  DEFAULT_MAX_PIXELS,
  DECODE_OPTIONS,
  ENCODE_OPTIONS,
  FORMAT_REQUIRED,
  OP_DECODE,
  OP_DECODE_FILE,
  OP_DETECT,
  OP_DETECT_FILE,
  OP_DETECT_PREFIX_LEN,
  OP_ENCODE,
  OP_READ_IMAGE_INFO,
  OP_READ_IMAGE_INFO_FILE,
  READ_INFO_OPTIONS,
  call,
  checkFile,
  encodeDecodeOptions,
  encodeEncodeOptions,
  formatSupport,
  makeDecoded,
  makeDetected,
  makeInfo,
  normalizeRawImage,
  parseFormats,
} = require('./shared.js')
const compare = require('./compare.js')
const transform = require('./transform.js')
const hash = require('./hash.js')
const palette = require('./palette.js')

const checkData = (args) => {
  checkFile('data', args[0])
  args.length = 1
}
const checkPath = (args) => {
  args[0] = Buffer.from(toPath(args[0], binding))
  args.length = 1
}
const checkReadInfo = (args) => {
  checkFile('data', args[0])
  const copy = normalizeOptions(args[1], READ_INFO_OPTIONS, 'options')
  args[1] = copy ? parseFormats(copy.formats) : null
  args.length = 2
}
const checkReadInfoFile = (args) => {
  args[0] = Buffer.from(toPath(args[0], binding))
  const copy = normalizeOptions(args[1], READ_INFO_OPTIONS, 'options')
  args[1] = copy ? parseFormats(copy.formats) : null
  args.length = 2
}
const checkDecode = (args) => {
  checkFile('data', args[0])
  args[1] = encodeDecodeOptions(normalizeOptions(args[1], DECODE_OPTIONS, 'options'))
  args.length = 2
}
const checkDecodeFile = (args) => {
  args[0] = Buffer.from(toPath(args[0], binding))
  args[1] = encodeDecodeOptions(normalizeOptions(args[1], DECODE_OPTIONS, 'options'))
  args.length = 2
}
const checkEncode = (args) => {
  args[0] = normalizeRawImage('image', args[0])
  const options = args[1]
  if (options === undefined || options === null) {
    throw invalidType('"options" argument', 'an object', options)
  }
  const copy = normalizeOptions(options, ENCODE_OPTIONS, 'options')
  if (copy.format === undefined) {
    throw invalidType('"options.format" property', FORMAT_REQUIRED.format, undefined)
  }
  args[1] = encodeEncodeOptions(copy)
  args.length = 2
}

const rawDetectPrefixLen = (data) => binding.invoke(OP_DETECT_PREFIX_LEN, false, [data])
const rawDetectSync = (data) => makeDetected(binding.invoke(OP_DETECT, false, [data]))

module.exports.detect = wrap(call(OP_DETECT, true, makeDetected), true, checkData)
module.exports.detectSync = wrap(call(OP_DETECT, false, makeDetected), false, checkData)
module.exports.detectFile = wrap(call(OP_DETECT_FILE, true, makeDetected), true, checkPath)
module.exports.detectFileSync = wrap(call(OP_DETECT_FILE, false, makeDetected), false, checkPath)
module.exports.detectPrefixLenSync = wrap(rawDetectPrefixLen, false, checkData)
module.exports.detectStream = streamFunction(rawDetectPrefixLen, rawDetectSync)
module.exports.supportedFormats = wrap(() => formatSupport.map((entry) => entry.format), false)
module.exports.formatSupport = formatSupport

module.exports.readImageInfo = wrap(call(OP_READ_IMAGE_INFO, true, makeInfo), true, checkReadInfo)
module.exports.readImageInfoSync = wrap(call(OP_READ_IMAGE_INFO, false, makeInfo), false, checkReadInfo)
module.exports.readImageInfoFile = wrap(call(OP_READ_IMAGE_INFO_FILE, true, makeInfo), true, checkReadInfoFile)
module.exports.readImageInfoFileSync = wrap(call(OP_READ_IMAGE_INFO_FILE, false, makeInfo), false, checkReadInfoFile)
module.exports.decode = wrap(call(OP_DECODE, true, makeDecoded), true, checkDecode)
module.exports.decodeSync = wrap(call(OP_DECODE, false, makeDecoded), false, checkDecode)
module.exports.decodeFile = wrap(call(OP_DECODE_FILE, true, makeDecoded), true, checkDecodeFile)
module.exports.decodeFileSync = wrap(call(OP_DECODE_FILE, false, makeDecoded), false, checkDecodeFile)

const encodeRaw = wrap(call(OP_ENCODE, true), true, checkEncode)
const encodeRawSync = wrap(call(OP_ENCODE, false), false, checkEncode)
// `isIndexedImage` selects the indexed form.
module.exports.encode = function encode(image, options) {
  return palette.isIndexedImage(image) ? palette.encodeIndexed(image, options) : encodeRaw(image, options)
}
module.exports.encodeSync = function encodeSync(image, options) {
  return palette.isIndexedImage(image) ? palette.encodeIndexedSync(image, options) : encodeRawSync(image, options)
}

module.exports.compareImages = compare.compareImages
module.exports.compareImagesSync = compare.compareImagesSync
module.exports.ssim = compare.ssim
module.exports.ssimSync = compare.ssimSync

module.exports.DEFAULT_MAX_PIXELS = DEFAULT_MAX_PIXELS
module.exports.resizeDimensionsSync = transform.resizeDimensions
module.exports.resizeDimensions = async (...args) => transform.resizeDimensions(...args)
module.exports.resize = transform.resize
module.exports.resizeSync = transform.resizeSync
module.exports.crop = transform.crop
module.exports.cropSync = transform.cropSync
module.exports.alphaBounds = transform.alphaBounds
module.exports.alphaBoundsSync = transform.alphaBoundsSync

module.exports.hashImage = hash.hashImage
module.exports.hashImageSync = hash.hashImageSync
module.exports.hashDistanceSync = hash.hashDistanceSync

module.exports.webPalette = palette.webPalette
module.exports.swatchRoles = palette.swatchRoles
module.exports.extractPalette = palette.extractPalette
module.exports.extractPaletteSync = palette.extractPaletteSync
module.exports.extractSwatches = palette.extractSwatches
module.exports.extractSwatchesSync = palette.extractSwatchesSync
module.exports.selectSwatchesSync = palette.selectSwatchesSync
module.exports.applyPalette = palette.applyPalette
module.exports.applyPaletteSync = palette.applyPaletteSync
module.exports.quantize = palette.quantize
module.exports.quantizeSync = palette.quantizeSync
module.exports.nearestColorSync = palette.nearestColorSync
module.exports.remapPaletteSync = palette.remapPaletteSync
