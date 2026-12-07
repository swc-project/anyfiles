'use strict'

// The public entry point of @swc/anyfiles-image.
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
} = require('@swc/anyfiles-utils')

function isPixelData(value) {
  const tag = Object.prototype.toString.call(value)
  return ArrayBuffer.isView(value) && (tag === '[object Uint8Array]' || tag === '[object Uint8ClampedArray]')
}

// Wraps a Uint8ClampedArray as a zero-copy Uint8Array so the native binding
// only needs one typed-array type.
function toUint8Array(value) {
  if (Object.prototype.toString.call(value) === '[object Uint8ClampedArray]') {
    return new Uint8Array(value.buffer, value.byteOffset, value.byteLength)
  }
  return value
}

function invalidArgValue(message) {
  const error = new Error(message)
  error.code = 'ERR_INVALID_ARG_VALUE'
  return error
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
  const bytes = toUint8Array(data)
  return pixelFormat === undefined || pixelFormat === null
    ? { width, height, data: bytes }
    : { width, height, pixelFormat, data: bytes }
}

function normalizeImageInput(name, value) {
  if (isUint8Array(value)) return { data: value }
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
// `wrap` in @swc/anyfiles-utils.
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

const checkReadInfo = (args) => {
  checkFile('data', args[0])
  const copy = normalizeOptions(args[1], READ_INFO_OPTIONS, 'options')
  args[1] = copy ? copy.formats : undefined
}
const checkReadInfoFile = (args) => {
  args[0] = toPath(args[0], binding)
  const copy = normalizeOptions(args[1], READ_INFO_OPTIONS, 'options')
  args[1] = copy ? copy.formats : undefined
}
function flattenDecodeOptions(copy) {
  if (copy && copy.png) {
    if (copy.png.checkCrc !== undefined) copy.pngCheckCrc = copy.png.checkCrc
    delete copy.png
  }
  return copy
}
const checkDecode = (args) => {
  checkFile('data', args[0])
  args[1] = flattenDecodeOptions(normalizeOptions(args[1], DECODE_OPTIONS, 'options'))
}
const checkDecodeFile = (args) => {
  args[0] = toPath(args[0], binding)
  args[1] = flattenDecodeOptions(normalizeOptions(args[1], DECODE_OPTIONS, 'options'))
}
const checkImage = (args) => {
  args[0] = normalizeRawImage('image', args[0])
}
const checkSsim = (args) => {
  args[0] = normalizeCompareInput('a', args[0])
  args[1] = normalizeCompareInput('b', args[1])
  const copy = normalizeOptions(args[2], SSIM_OPTIONS, 'options')
  args[2] = copy ? copy.map : undefined
  args[3] = copy ? flattenDecodeOptions(copy.decode) : undefined
}
const checkAlphaBounds = (args) => {
  args[0] = normalizeImageInput('image', args[0])
  const copy = normalizeOptions(args[1], ALPHA_BOUNDS_OPTIONS, 'options')
  args[1] = copy ? copy.minAlpha : undefined
  args[2] = copy ? flattenDecodeOptions(copy.decode) : undefined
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

const checkData = (args) => checkFile('data', args[0])
const checkPath = (args) => {
  args[0] = toPath(args[0], binding)
}
// Checks the arguments of `compareImages`.
const checkCompare = (args) => {
  args[0] = normalizeCompareInput('a', args[0])
  args[1] = normalizeCompareInput('b', args[1])
  const copy = normalizeOptions(args[2], COMPARE_OPTIONS, 'options')
  if (copy) {
    flattenDecodeOptions(copy.decode)
    if (copy.ignoreMask) copy.ignoreMask = toUint8Array(copy.ignoreMask)
    if (typeof copy.diff === 'string') {
      if (copy.diff !== 'raw') {
        throw invalidArgValue(`diff must be 'raw', encode options, or null, not "${copy.diff}"`)
      }
      delete copy.diff
      copy.diffRaw = true
    }
  }
  args[2] = copy
}

function normalizeOutputField(copy) {
  if (copy && typeof copy.output === 'string') {
    if (copy.output !== 'raw') {
      throw invalidArgValue(`output must be 'raw', encode options, or null, not "${copy.output}"`)
    }
    delete copy.output
  }
}

const checkResize = (args) => {
  args[0] = normalizeImageInput('image', args[0])
  const options = args[1]
  if (options === undefined || options === null) throw invalidType('"options" argument', 'an object', options)
  const copy = normalizeOptions(options, RESIZE_OPTIONS, 'options')
  flattenDecodeOptions(copy.decode)
  normalizeOutputField(copy)
  args[1] = copy
}

const checkCrop = (args) => {
  args[0] = normalizeImageInput('image', args[0])
  args[1] = normalizeRect('rect', args[1])
  const copy = normalizeOptions(args[2], CROP_OPTIONS, 'options')
  normalizeOutputField(copy)
  args[2] = copy ? flattenDecodeOptions(copy.decode) : undefined
  args[3] = copy ? copy.output : undefined
}

// Checks the arguments of `hashImage`. The options argument is required.
const checkHashImage = (args) => {
  args[0] = normalizeImageInput('image', args[0])
  const options = args[1]
  if (options === undefined || options === null) throw invalidType('"options" argument', 'an object', options)
  const copy = normalizeOptions(options, HASH_IMAGE_OPTIONS, 'options')
  const rawHashes = options.hashes
  const hasHashes = rawHashes !== undefined && rawHashes !== null
  const hashes = hasHashes ? normalizeHashSpecs('options.hashes', rawHashes) : undefined
  const singleOption =
    copy.hashSize !== undefined ||
    copy.highFreqFactor !== undefined ||
    copy.imageScale !== undefined ||
    copy.wavelet !== undefined ||
    copy.removeMaxHaarLL !== undefined ||
    copy.binBits !== undefined
  if (copy.algorithm !== undefined && hasHashes) {
    throw invalidArgValue('give algorithm or hashes, not both')
  }
  if (copy.algorithm === undefined && hasHashes && singleOption) {
    throw invalidArgValue('with hashes, give the options of each hash in its object in hashes')
  }
  if (copy.algorithm === undefined && !hasHashes) {
    throw invalidArgValue('give algorithm or hashes')
  }
  const decode = copy.decode !== undefined ? flattenDecodeOptions(copy.decode) : undefined
  if (copy.decode !== undefined) delete copy.decode
  args[1] = hasHashes ? hashes : [copy]
  args[2] = hasHashes
  args[3] = decode
}

// Returns a plain copy of a hash for `hashDistanceSync`: a string, or an
// object with `hex`, `rows`, `columns`, and an optional `algorithm`.
function normalizeHash(name, value) {
  if (typeof value === 'string') return { hex: value }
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

const OP_DETECT = 0
const OP_DETECT_FILE = 1
const OP_READ_IMAGE_INFO = 2
const OP_READ_IMAGE_INFO_FILE = 3
const OP_DECODE = 4
const OP_DECODE_FILE = 5
const OP_ENCODE = 6
const OP_COMPARE_IMAGES = 7
const OP_SSIM = 8
const OP_RESIZE = 9
const OP_CROP = 10
const OP_ALPHA_BOUNDS = 11
const OP_HASH_IMAGE = 12
const OP_HASH_DISTANCE = 13
const OP_FORMAT_SUPPORT = 14

const call = (op, isAsync) => (...args) => binding.invoke(op, isAsync, args)

const formatSupport = Object.freeze(
  binding
    .invoke(OP_FORMAT_SUPPORT, false, [])
    .split('\n')
    .map((line) => {
      const [format, mimeType, flags] = line.split('\t')
      const bits = Number(flags)
      return Object.freeze({
        format,
        mimeType,
        readInfo: (bits & 1) !== 0,
        decode: (bits & 2) !== 0,
        encode: (bits & 4) !== 0,
      })
    }),
)

module.exports.detect = wrap(call(OP_DETECT, true), true, checkData)
module.exports.detectSync = wrap(call(OP_DETECT, false), false, checkData)
module.exports.detectFile = wrap(call(OP_DETECT_FILE, true), true, checkPath)
module.exports.detectFileSync = wrap(call(OP_DETECT_FILE, false), false, checkPath)
module.exports.detectPrefixLenSync = wrap(binding.detectPrefixLenSync, false, checkData)
module.exports.detectStream = streamFunction(binding.detectPrefixLenSync, call(OP_DETECT, false))
module.exports.supportedFormats = wrap(() => formatSupport.map((entry) => entry.format), false)
module.exports.formatSupport = formatSupport

module.exports.readImageInfo = wrap(call(OP_READ_IMAGE_INFO, true), true, checkReadInfo)
module.exports.readImageInfoSync = wrap(call(OP_READ_IMAGE_INFO, false), false, checkReadInfo)
module.exports.readImageInfoFile = wrap(call(OP_READ_IMAGE_INFO_FILE, true), true, checkReadInfoFile)
module.exports.readImageInfoFileSync = wrap(call(OP_READ_IMAGE_INFO_FILE, false), false, checkReadInfoFile)
module.exports.decode = wrap(call(OP_DECODE, true), true, checkDecode)
module.exports.decodeSync = wrap(call(OP_DECODE, false), false, checkDecode)
module.exports.decodeFile = wrap(call(OP_DECODE_FILE, true), true, checkDecodeFile)
module.exports.decodeFileSync = wrap(call(OP_DECODE_FILE, false), false, checkDecodeFile)
module.exports.encode = wrap(call(OP_ENCODE, true), true, checkImage, 1, ENCODE_OPTIONS, FORMAT_REQUIRED)
module.exports.encodeSync = wrap(call(OP_ENCODE, false), false, checkImage, 1, ENCODE_OPTIONS, FORMAT_REQUIRED)
module.exports.compareImages = wrap(call(OP_COMPARE_IMAGES, true), true, checkCompare)
module.exports.compareImagesSync = wrap(call(OP_COMPARE_IMAGES, false), false, checkCompare)
module.exports.ssim = wrap(call(OP_SSIM, true), true, checkSsim)
module.exports.ssimSync = wrap(call(OP_SSIM, false), false, checkSsim)
module.exports.resize = wrap(call(OP_RESIZE, true), true, checkResize)
module.exports.resizeSync = wrap(call(OP_RESIZE, false), false, checkResize)
module.exports.crop = wrap(call(OP_CROP, true), true, checkCrop)
module.exports.cropSync = wrap(call(OP_CROP, false), false, checkCrop)
module.exports.alphaBounds = wrap(call(OP_ALPHA_BOUNDS, true), true, checkAlphaBounds)
module.exports.alphaBoundsSync = wrap(call(OP_ALPHA_BOUNDS, false), false, checkAlphaBounds)
module.exports.hashImage = wrap(call(OP_HASH_IMAGE, true), true, checkHashImage)
module.exports.hashImageSync = wrap(call(OP_HASH_IMAGE, false), false, checkHashImage)
module.exports.hashDistanceSync = wrap(call(OP_HASH_DISTANCE, false), false, checkHashes)
