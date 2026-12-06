'use strict'

// The public entry point of @swc/anyformat-image.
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
  invalidType,
  isUint8Array,
  normalizeOptions,
  streamFunction,
  toPath,
  wrap,
} = require('@swc/anyformat-utils')

function isPixelData(value) {
  const tag = Object.prototype.toString.call(value)
  return ArrayBuffer.isView(value) && (tag === '[object Uint8Array]' || tag === '[object Uint8ClampedArray]')
}

// Checks the arguments that napi-rs reports with unclear messages.
function checkFile(name, value) {
  if (!isUint8Array(value)) throw invalidType(`"${name}" argument`, 'a Uint8Array, for example a Buffer', value)
}

// Returns a plain copy of a raw image, so that the native code reads each
// property once. Throws for a property of a wrong type.
function normalizeRawImage(name, value) {
  if (value === null || typeof value !== 'object' || ArrayBuffer.isView(value)) {
    throw invalidType(`"${name}" argument`, 'a raw image object', value)
  }
  const { width, height, pixelFormat, data } = value
  if (typeof width !== 'number') throw invalidType(`"${name}.width" property`, 'a number', width)
  if (typeof height !== 'number') throw invalidType(`"${name}.height" property`, 'a number', height)
  if (pixelFormat !== undefined && pixelFormat !== null && typeof pixelFormat !== 'string') {
    throw invalidType(`"${name}.pixelFormat" property`, 'a string', pixelFormat)
  }
  if (!isPixelData(data)) {
    throw invalidType(`"${name}.data" property`, 'a Uint8Array or a Uint8ClampedArray', data)
  }
  return pixelFormat === undefined || pixelFormat === null ? { width, height, data } : { width, height, pixelFormat, data }
}

function normalizeImageInput(name, value) {
  if (isUint8Array(value)) return value
  if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer || value === null || typeof value !== 'object') {
    throw invalidType(`"${name}" argument`, 'a Uint8Array (an encoded file) or a raw image object', value)
  }
  return normalizeRawImage(name, value)
}

// Normalizes an input of `compareImages` or `ssim`, and names the input in an error, as
// the errors of the native code do.
function normalizeCompareInput(name, value) {
  try {
    return normalizeImageInput(name, value)
  } catch (error) {
    if (error.code === 'ERR_INVALID_ARG_TYPE') error.input = name
    throw error
  }
}

// Returns a plain copy of a rectangle. Throws for a property of a wrong type.
function normalizeRect(name, value) {
  if (value === null || typeof value !== 'object' || ArrayBuffer.isView(value)) {
    throw invalidType(`"${name}" argument`, 'an object with x, y, width, and height', value)
  }
  const { x, y, width, height } = value
  for (const [key, item] of [['x', x], ['y', y], ['width', width], ['height', height]]) {
    if (typeof item !== 'number') throw invalidType(`"${name}.${key}" property`, 'a number', item)
  }
  return { x, y, width, height }
}

// The types of the options that only this package has. See the schemas of
// `wrap` in @swc/anyformat-utils.
const COLOR = {
  name: 'an array of three numbers',
  test: (value) => Array.isArray(value) && Array.from(value).every((item) => typeof item === 'number'),
}
const PIXEL_MASK = { name: 'a Uint8Array or a Uint8ClampedArray', test: isPixelData }

// The options of each options object. Reading the known names, and not the
// own keys, also reads values from a prototype and from getters, as
// pixelmatch does.
const PNG_DECODE_OPTIONS = { checkCrc: BOOLEAN }
const DECODE_OPTIONS = {
  formats: STRINGS,
  maxPixels: NUMBER,
  orientation: STRING,
  pixelFormat: STRING,
  png: PNG_DECODE_OPTIONS,
}
const READ_INFO_OPTIONS = { formats: STRINGS }
const ENCODE_OPTIONS = {
  format: STRING,
  colorType: STRING,
  compression: STRING,
  filter: STRING,
  quality: NUMBER,
  progressive: BOOLEAN,
  chromaSubsampling: STRING,
  background: COLOR,
}
// An encoded output must name its format.
const FORMAT_REQUIRED = { format: "a string, for example 'png'" }
const COMPARE_OPTIONS = {
  algorithm: STRING,
  threshold: NUMBER,
  includeAA: BOOLEAN,
  alpha: NUMBER,
  aaColor: COLOR,
  diffColor: COLOR,
  diffColorAlt: COLOR,
  diffMask: BOOLEAN,
  checkerboard: BOOLEAN,
  windowSize: NUMBER,
  ignoreMask: PIXEL_MASK,
  decode: DECODE_OPTIONS,
  diff: { or: STRING, options: ENCODE_OPTIONS, required: FORMAT_REQUIRED },
  decoded: BOOLEAN,
}
const SSIM_OPTIONS = { map: BOOLEAN, decode: DECODE_OPTIONS }
const OUTPUT = { or: STRING, options: ENCODE_OPTIONS, required: FORMAT_REQUIRED }
const RESIZE_OPTIONS = {
  width: NUMBER,
  height: NUMBER,
  fit: STRING,
  filter: STRING,
  decode: DECODE_OPTIONS,
  output: OUTPUT,
}
const CROP_OPTIONS = { decode: DECODE_OPTIONS, output: OUTPUT }
const ALPHA_BOUNDS_OPTIONS = { minAlpha: NUMBER, decode: DECODE_OPTIONS }
const HASH_SPEC = {
  algorithm: STRING,
  hashSize: NUMBER,
  highFreqFactor: NUMBER,
  imageScale: NUMBER,
  wavelet: STRING,
  removeMaxHaarLL: BOOLEAN,
  binBits: NUMBER,
}
// `hashImage` reads `hashes`, an array of `HASH_SPEC` objects, in
// `checkHashImage`. The schemas of `wrap` have no type for arrays.
const HASH_IMAGE_OPTIONS = { ...HASH_SPEC, decode: DECODE_OPTIONS }

const checkData = (args) => checkFile('data', args[0])
const checkPath = (args) => {
  args[0] = toPath(args[0], binding)
}
const checkImage = (args) => {
  args[0] = normalizeRawImage('image', args[0])
}
const checkInputs = (args) => {
  args[0] = normalizeCompareInput('a', args[0])
  args[1] = normalizeCompareInput('b', args[1])
}
const checkInput = (args) => {
  args[0] = normalizeImageInput('image', args[0])
}
// Returns plain copies of the items of `options.hashes`. Reads the items by
// index into a plain array, so that a `map` method or the species of an array
// subclass has no effect.
function normalizeHashSpecs(name, value) {
  if (!Array.isArray(value)) throw invalidType(`"${name}" property`, 'an array of objects', value)
  const items = []
  for (let index = 0; index < value.length; index++) {
    const item = value[index]
    const itemName = `${name}[${index}]`
    if (item === undefined || item === null) throw invalidType(`"${itemName}" property`, 'an object', item)
    // The decode options apply to the input, so they are at the top level,
    // and each item is one hash.
    for (const [key, hint] of [
      ['decode', 'give the decode options in options.decode'],
      ['hashes', 'each item of options.hashes is one hash'],
    ]) {
      if (item[key] !== undefined && item[key] !== null) {
        const error = new Error(`${itemName}.${key} is not valid; ${hint}`)
        error.code = 'ERR_INVALID_ARG_VALUE'
        throw error
      }
    }
    items.push(normalizeOptions(item, HASH_SPEC, itemName))
  }
  return items
}

// Checks the arguments of `hashImage`. The options argument is required.
const checkHashImage = (args) => {
  args[0] = normalizeImageInput('image', args[0])
  const options = args[1]
  if (options === undefined || options === null) throw invalidType('"options" argument', 'an object', options)
  const copy = normalizeOptions(options, HASH_IMAGE_OPTIONS, 'options')
  const hashes = options.hashes
  if (hashes !== undefined && hashes !== null) copy.hashes = normalizeHashSpecs('options.hashes', hashes)
  args[1] = copy
}

// Returns a plain copy of a hash for `hashDistanceSync`: a string, or an
// object with `hex`, `rows`, `columns`, and an optional `algorithm`.
function normalizeHash(name, value) {
  if (typeof value === 'string') return value
  if (value === null || typeof value !== 'object' || ArrayBuffer.isView(value)) {
    throw invalidType(`"${name}" argument`, 'a string or an object with hex, rows, and columns', value)
  }
  const { hex, rows, columns, algorithm } = value
  if (typeof hex !== 'string') throw invalidType(`"${name}.hex" property`, 'a string', hex)
  if (typeof rows !== 'number') throw invalidType(`"${name}.rows" property`, 'a number', rows)
  if (typeof columns !== 'number') throw invalidType(`"${name}.columns" property`, 'a number', columns)
  if (algorithm === undefined || algorithm === null) return { hex, rows, columns }
  if (typeof algorithm !== 'string') throw invalidType(`"${name}.algorithm" property`, 'a string', algorithm)
  return { hex, rows, columns, algorithm }
}

const checkHashes = (args) => {
  args[0] = normalizeHash('a', args[0])
  args[1] = normalizeHash('b', args[1])
}
const checkInputAndRect = (args) => {
  args[0] = normalizeImageInput('image', args[0])
  args[1] = normalizeRect('rect', args[1])
}

module.exports.detect = wrap(binding.detect, true, checkData)
module.exports.detectSync = wrap(binding.detectSync, false, checkData)
module.exports.detectFile = wrap(binding.detectFile, true, checkPath)
module.exports.detectFileSync = wrap(binding.detectFileSync, false, checkPath)
module.exports.detectPrefixLenSync = wrap(binding.detectPrefixLenSync, false, checkData)
module.exports.detectStream = streamFunction(binding.detectPrefixLenSync, binding.detectSync)
module.exports.supportedFormats = wrap(binding.supportedFormats, false)
module.exports.formatSupport = Object.freeze(
  binding.listFormatSupport().map((support) => Object.freeze(support)),
)

module.exports.readImageInfo = wrap(binding.readImageInfo, true, checkData, 1, READ_INFO_OPTIONS)
module.exports.readImageInfoSync = wrap(binding.readImageInfoSync, false, checkData, 1, READ_INFO_OPTIONS)
module.exports.readImageInfoFile = wrap(binding.readImageInfoFile, true, checkPath, 1, READ_INFO_OPTIONS)
module.exports.readImageInfoFileSync = wrap(binding.readImageInfoFileSync, false, checkPath, 1, READ_INFO_OPTIONS)
module.exports.decode = wrap(binding.decode, true, checkData, 1, DECODE_OPTIONS)
module.exports.decodeSync = wrap(binding.decodeSync, false, checkData, 1, DECODE_OPTIONS)
module.exports.decodeFile = wrap(binding.decodeFile, true, checkPath, 1, DECODE_OPTIONS)
module.exports.decodeFileSync = wrap(binding.decodeFileSync, false, checkPath, 1, DECODE_OPTIONS)
module.exports.encode = wrap(binding.encode, true, checkImage, 1, ENCODE_OPTIONS, FORMAT_REQUIRED)
module.exports.encodeSync = wrap(binding.encodeSync, false, checkImage, 1, ENCODE_OPTIONS, FORMAT_REQUIRED)
module.exports.compareImages = wrap(binding.compareImages, true, checkInputs, 2, COMPARE_OPTIONS)
module.exports.compareImagesSync = wrap(binding.compareImagesSync, false, checkInputs, 2, COMPARE_OPTIONS)
module.exports.ssim = wrap(binding.ssim, true, checkInputs, 2, SSIM_OPTIONS)
module.exports.ssimSync = wrap(binding.ssimSync, false, checkInputs, 2, SSIM_OPTIONS)
module.exports.resize = wrap(binding.resize, true, checkInput, 1, RESIZE_OPTIONS, true)
module.exports.resizeSync = wrap(binding.resizeSync, false, checkInput, 1, RESIZE_OPTIONS, true)
module.exports.crop = wrap(binding.crop, true, checkInputAndRect, 2, CROP_OPTIONS)
module.exports.cropSync = wrap(binding.cropSync, false, checkInputAndRect, 2, CROP_OPTIONS)
module.exports.alphaBounds = wrap(binding.alphaBounds, true, checkInput, 1, ALPHA_BOUNDS_OPTIONS)
module.exports.alphaBoundsSync = wrap(binding.alphaBoundsSync, false, checkInput, 1, ALPHA_BOUNDS_OPTIONS)
module.exports.hashImage = wrap(binding.hashImage, true, checkHashImage)
module.exports.hashImageSync = wrap(binding.hashImageSync, false, checkHashImage)
module.exports.hashDistanceSync = wrap(binding.hashDistanceSync, false, checkHashes)
