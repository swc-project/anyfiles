'use strict'

// Shared constants, validation helpers, option encoders, and native dispatch
// for @swc/anyfiles-image.

const binding = require('./binding.js')
const { BOOLEAN, NUMBER, STRING, STRINGS, invalidType, isUint8Array } = require('@swc/anyfiles-utils')

const OP_DETECT = 0
const OP_DETECT_PREFIX_LEN = 1
const OP_DETECT_FILE = 2
const OP_FORMAT_SUPPORT = 3
const OP_READ_IMAGE_INFO = 4
const OP_READ_IMAGE_INFO_FILE = 5
const OP_DECODE = 6
const OP_DECODE_FILE = 7
const OP_ENCODE = 8
const OP_COMPARE_IMAGES = 9
const OP_SSIM = 10
const OP_RESIZE = 11
const OP_CROP = 12
const OP_ALPHA_BOUNDS = 13
const OP_HASH_IMAGE = 14
const OP_HASH_DISTANCE = 15
const OP_PALETTE_CONSTANTS = 16
const OP_EXTRACT_PALETTE = 17
const OP_EXTRACT_SWATCHES = 18
const OP_SELECT_SWATCHES = 19
const OP_APPLY_PALETTE = 20
const OP_QUANTIZE = 21
const OP_NEAREST_COLOR = 22
const OP_REMAP_PALETTE = 23
const OP_ENCODE_INDEXED = 24
const OP_RESIZE_DIMENSIONS = 25

const DEFAULT_MAX_PIXELS = 16384 * 16384
const MAX_DIMENSION = 0x7fffffff
const MAX_U32 = 0xffffffff
const MAX_HASH_SIZE = 256
const MAX_HASH_IMAGE_SIZE = 4096
const MAX_BIN_BITS = 16
const MAX_COLORS = 0x7fffffff

const PIXEL_FORMATS = ['rgba8']
const ORIENTATIONS = ['apply', 'ignore']
const PNG_COLOR_TYPES = ['rgba', 'rgb', 'gray', 'gray-alpha', 'auto', 'indexed']
const PNG_COMPRESSIONS = ['none', 'fastest', 'fast', 'balanced', 'high']
const PNG_FILTERS = ['adaptive', 'none', 'sub', 'up', 'average', 'paeth']
const JPEG_SUBSAMPLINGS = ['4:4:4', '4:2:2', '4:2:0']
const JPEG_COLOR_TYPES = ['rgb', 'gray']

function indexMap(names) {
  const map = new Map()
  for (let i = 0; i < names.length; i++) map.set(names[i], i)
  return map
}

const PIXEL_FORMAT_INDEX = indexMap(PIXEL_FORMATS)
const ORIENTATION_INDEX = indexMap(ORIENTATIONS)
const PNG_COLOR_TYPE_INDEX = indexMap(PNG_COLOR_TYPES)
const PNG_COMPRESSION_INDEX = indexMap(PNG_COMPRESSIONS)
const PNG_FILTER_INDEX = indexMap(PNG_FILTERS)
const JPEG_SUBSAMPLING_INDEX = indexMap(JPEG_SUBSAMPLINGS)
const JPEG_COLOR_TYPE_INDEX = indexMap(JPEG_COLOR_TYPES)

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
const FORMAT_INDEX = indexMap(formatSupport.map((entry) => entry.format))

// ---------------------------------------------------------------------------
// Error and validation helpers
// ---------------------------------------------------------------------------

function invalidArgValue(message) {
  const error = new Error(message)
  error.code = 'ERR_INVALID_ARG_VALUE'
  return error
}

function invalidImage(message) {
  const error = new Error(`invalid image: ${message}`)
  error.code = 'ERR_INVALID_IMAGE'
  return error
}

function unsupportedEncodeFormat(format) {
  const error = new Error(`cannot encode: the format ${format} is not supported or not allowed`)
  error.code = 'ERR_UNSUPPORTED_FORMAT'
  error.format = format
  return error
}

function oneOf(names) {
  const quoted = names.map((name) => `'${name}'`)
  if (quoted.length <= 1) return quoted.join('')
  if (quoted.length === 2) return `${quoted[0]} or ${quoted[1]}`
  return `${quoted.slice(0, -1).join(', ')}, or ${quoted[quoted.length - 1]}`
}

function parseName(option, value, names, map) {
  const code = map.get(value)
  if (code === undefined) {
    throw invalidArgValue(`${option} must be ${oneOf(names)}, not "${value}"`)
  }
  return code
}

// Parses an option that is not set (null) or a name of `names`.
function parseOptionalName(option, value, names, map) {
  return value === undefined ? null : parseName(option, value, names, map)
}

function parseInteger(option, value, min, max) {
  if (!Number.isInteger(value) || value < min || value > max) {
    throw invalidArgValue(`${option} must be an integer from ${min} to ${max}, not ${value}`)
  }
  return value
}

function parseDimension(name, value) {
  if (!Number.isInteger(value) || value < 1 || value > MAX_DIMENSION) {
    throw invalidImage(`${name} must be an integer from 1 to ${MAX_DIMENSION}, not ${value}`)
  }
  return value
}

function parseColor(option, value) {
  if (value === undefined) return null
  if (value.length !== 3) {
    throw invalidArgValue(`${option} must have three integers from 0 to 255`)
  }
  for (let i = 0; i < 3; i++) {
    const channel = value[i]
    if (!Number.isInteger(channel) || channel < 0 || channel > 255) {
      throw invalidArgValue(`${option} must have three integers from 0 to 255`)
    }
  }
  return [value[0], value[1], value[2]]
}

function parseFormat(name) {
  const code = FORMAT_INDEX.get(name)
  if (code === undefined) {
    throw invalidArgValue(`unknown image format "${name}"`)
  }
  return code
}

function parseFormats(names) {
  if (names === undefined) return null
  return names.map(parseFormat)
}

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

function checkFile(name, value) {
  if (!isUint8Array(value)) throw invalidType(`"${name}" argument`, 'a Uint8Array, for example a Buffer', value)
}

// Checks the types of the properties of a raw image and returns them, so
// that each property is read once.
function rawImageFields(name, value) {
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
  return { width, height, pixelFormat, data }
}

// Validates a raw image and returns the flat native tuple `[width, height, bytes]`.
function normalizeRawImage(name, value) {
  return rawImageTuple(rawImageFields(name, value))
}

// Checks the values of the properties of a raw image and returns the flat
// native tuple `[width, height, bytes]`.
function rawImageTuple({ width, height, pixelFormat, data }) {
  const w = parseDimension('width', width)
  const h = parseDimension('height', height)
  if (pixelFormat !== undefined && pixelFormat !== null) {
    parseName('pixelFormat', pixelFormat, PIXEL_FORMATS, PIXEL_FORMAT_INDEX)
  }
  const bytes = toUint8Array(data)
  const expected = w * h * 4
  if (bytes.byteLength !== expected) {
    throw invalidImage(`the data of a ${w}x${h} rgba8 image must have ${expected} bytes, not ${bytes.byteLength}`)
  }
  return [w, h, bytes]
}

function checkImageInputType(name, value) {
  if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer || value === null || typeof value !== 'object') {
    throw invalidType(`"${name}" argument`, 'a Uint8Array (an encoded file) or a raw image object', value)
  }
}

function normalizeImageInput(name, value) {
  if (isUint8Array(value)) return [value]
  checkImageInputType(name, value)
  return normalizeRawImage(name, value)
}

// Normalizes an input of `compareImages` or `ssim`, and names the input in an
// error, as the errors of the native code do.
function normalizeCompareInput(name, value) {
  try {
    return normalizeImageInput(name, value)
  } catch (error) {
    if (error.code === 'ERR_INVALID_ARG_TYPE') {
      error.input = name
    } else if (error.code === 'ERR_INVALID_IMAGE') {
      error.message = `input ${name}: ${error.message}`
      error.input = name
    } else if (error.code === 'ERR_INVALID_ARG_VALUE') {
      error.message = `input ${name}: ${error.message}`
    }
    throw error
  }
}

function normalizeRect(name, value) {
  if (value === null || typeof value !== 'object' || ArrayBuffer.isView(value)) {
    throw invalidType(`"${name}" argument`, 'an object with x, y, width, and height', value)
  }
  const { x, y, width, height } = value
  for (const [key, item] of [
    ['x', x],
    ['y', y],
    ['width', width],
    ['height', height],
  ]) {
    if (typeof item !== 'number') throw invalidType(`"${name}.${key}" property`, 'a number', item)
  }
  return [
    parseInteger('rect.x', x, 0, MAX_DIMENSION),
    parseInteger('rect.y', y, 0, MAX_DIMENSION),
    parseInteger('rect.width', width, 1, MAX_DIMENSION),
    parseInteger('rect.height', height, 1, MAX_DIMENSION),
  ]
}

// ---------------------------------------------------------------------------
// Shared option schemas and encoders
// ---------------------------------------------------------------------------

const COLOR = {
  name: 'an array of three numbers',
  test: (value) => Array.isArray(value) && Array.from(value).every((item) => typeof item === 'number'),
}
const PIXEL_MASK = { name: 'a Uint8Array or a Uint8ClampedArray', test: isPixelData }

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
const FORMAT_REQUIRED = { format: "a string, for example 'png'" }
const OUTPUT = { or: STRING, options: ENCODE_OPTIONS, required: FORMAT_REQUIRED }

function encodeDecodeOptions(copy) {
  if (!copy) return null
  const formats = parseFormats(copy.formats)
  let maxPixels = DEFAULT_MAX_PIXELS
  if (copy.maxPixels !== undefined) {
    if (!Number.isInteger(copy.maxPixels) || copy.maxPixels < 1) {
      throw invalidArgValue(`maxPixels must be a positive integer, not ${copy.maxPixels}`)
    }
    maxPixels = copy.maxPixels
  }
  const orientation =
    copy.orientation === undefined ? 0 : parseName('orientation', copy.orientation, ORIENTATIONS, ORIENTATION_INDEX)
  if (copy.pixelFormat !== undefined) {
    parseName('pixelFormat', copy.pixelFormat, PIXEL_FORMATS, PIXEL_FORMAT_INDEX)
  }
  const checkCrc = copy.png && copy.png.checkCrc !== undefined ? copy.png.checkCrc : true
  return [formats, maxPixels, orientation, checkCrc]
}

function rejectOptions(format, entries) {
  for (const [name, set] of entries) {
    if (set) throw invalidArgValue(`${name} is not an option of ${format}`)
  }
}

function encodeEncodeOptions(copy) {
  parseFormat(copy.format)
  if (copy.format === 'png') {
    rejectOptions('png', [
      ['quality', copy.quality !== undefined],
      ['progressive', copy.progressive !== undefined],
      ['chromaSubsampling', copy.chromaSubsampling !== undefined],
    ])
    const bg = parseColor('background', copy.background)
    // Not set: 'indexed' for an indexed image and for the output of the
    // palette functions, and 'rgba' otherwise.
    const colorType =
      copy.colorType === undefined
        ? null
        : parseName('colorType', copy.colorType, PNG_COLOR_TYPES, PNG_COLOR_TYPE_INDEX)
    const compression =
      copy.compression === undefined
        ? 3
        : parseName('compression', copy.compression, PNG_COMPRESSIONS, PNG_COMPRESSION_INDEX)
    const filter =
      copy.filter === undefined ? null : parseName('filter', copy.filter, PNG_FILTERS, PNG_FILTER_INDEX)
    return [0, colorType, compression, filter, bg]
  }
  if (copy.format === 'jpeg') {
    rejectOptions('jpeg', [
      ['compression', copy.compression !== undefined],
      ['filter', copy.filter !== undefined],
    ])
    const bg = parseColor('background', copy.background)
    const quality = copy.quality === undefined ? 80 : parseInteger('quality', copy.quality, 1, 100)
    const progressive = copy.progressive === undefined ? false : copy.progressive
    const subsampling =
      copy.chromaSubsampling === undefined
        ? 2
        : parseName('chromaSubsampling', copy.chromaSubsampling, JPEG_SUBSAMPLINGS, JPEG_SUBSAMPLING_INDEX)
    const colorType =
      copy.colorType === undefined
        ? 0
        : parseName('colorType', copy.colorType, JPEG_COLOR_TYPES, JPEG_COLOR_TYPE_INDEX)
    return [1, quality, progressive, subsampling, colorType, bg]
  }
  throw unsupportedEncodeFormat(copy.format)
}

function encodeOutputField(output) {
  if (output === undefined) return null
  if (typeof output === 'string') {
    if (output !== 'raw') {
      throw invalidArgValue(`output must be 'raw', encode options, or null, not "${output}"`)
    }
    return null
  }
  return encodeEncodeOptions(output)
}

// ---------------------------------------------------------------------------
// Shared result builders and native call helper
// ---------------------------------------------------------------------------

function makeDetected(raw) {
  if (raw === null) return null
  return { format: raw[0], mimeType: raw[1] }
}

function makeRawImage(raw) {
  return { width: raw[0], height: raw[1], pixelFormat: 'rgba8', data: raw[2] }
}

function makeRect(raw) {
  if (raw === null) return null
  return { x: raw[0], y: raw[1], width: raw[2], height: raw[3] }
}

function makeInfo(raw) {
  const info = {
    format: raw[0],
    mimeType: raw[1],
    width: raw[2],
    height: raw[3],
    hasAlpha: raw[4],
    frameCount: raw[5],
    orientation: raw[6],
    hasIccProfile: raw[7],
  }
  const details = raw[8]
  if (details !== null) {
    if (details[0] === 0) {
      info.bitDepth = details[1]
      info.colorType = details[2]
      info.interlaced = details[3]
      info.gamma = details[4]
    } else {
      info.progressive = details[1]
      info.colorSpace = details[2]
    }
  }
  return info
}

function makeDecoded(raw) {
  return {
    width: raw[0],
    height: raw[1],
    pixelFormat: 'rgba8',
    data: raw[2],
    info: makeInfo(raw[3]),
  }
}

function call(op, isAsync, convert) {
  if (!convert) {
    return (...args) => binding.invoke(op, isAsync, args)
  }
  if (isAsync) {
    return (...args) => binding.invoke(op, true, args).then(convert)
  }
  return (...args) => convert(binding.invoke(op, false, args))
}

module.exports = {
  DEFAULT_MAX_PIXELS,
  OP_RESIZE_DIMENSIONS,
  OP_DETECT,
  OP_DETECT_PREFIX_LEN,
  OP_DETECT_FILE,
  OP_FORMAT_SUPPORT,
  OP_READ_IMAGE_INFO,
  OP_READ_IMAGE_INFO_FILE,
  OP_DECODE,
  OP_DECODE_FILE,
  OP_ENCODE,
  OP_COMPARE_IMAGES,
  OP_SSIM,
  OP_RESIZE,
  OP_CROP,
  OP_ALPHA_BOUNDS,
  OP_HASH_IMAGE,
  OP_HASH_DISTANCE,
  OP_PALETTE_CONSTANTS,
  OP_EXTRACT_PALETTE,
  OP_EXTRACT_SWATCHES,
  OP_SELECT_SWATCHES,
  OP_APPLY_PALETTE,
  OP_QUANTIZE,
  OP_NEAREST_COLOR,
  OP_REMAP_PALETTE,
  OP_ENCODE_INDEXED,
  MAX_DIMENSION,
  MAX_U32,
  MAX_HASH_SIZE,
  MAX_HASH_IMAGE_SIZE,
  MAX_BIN_BITS,
  MAX_COLORS,
  ORIENTATIONS,
  ORIENTATION_INDEX,
  indexMap,
  formatSupport,
  invalidArgValue,
  oneOf,
  parseName,
  parseOptionalName,
  parseInteger,
  parseDimension,
  parseColor,
  parseFormats,
  isPixelData,
  toUint8Array,
  checkFile,
  rawImageFields,
  normalizeRawImage,
  rawImageTuple,
  checkImageInputType,
  normalizeImageInput,
  normalizeCompareInput,
  normalizeRect,
  COLOR,
  PIXEL_MASK,
  DECODE_OPTIONS,
  READ_INFO_OPTIONS,
  ENCODE_OPTIONS,
  FORMAT_REQUIRED,
  OUTPUT,
  encodeDecodeOptions,
  encodeEncodeOptions,
  encodeOutputField,
  makeDetected,
  makeRawImage,
  makeRect,
  makeInfo,
  makeDecoded,
  call,
}
