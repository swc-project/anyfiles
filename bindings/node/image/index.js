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

const DEFAULT_MAX_PIXELS = 16384 * 16384
const MAX_DIMENSION = 0x7fffffff
const MAX_U32 = 0xffffffff
const MAX_HASH_SIZE = 256
const MAX_HASH_IMAGE_SIZE = 4096
const MAX_BIN_BITS = 16

const PIXEL_FORMATS = ['rgba8']
const ORIENTATIONS = ['apply', 'ignore']
const PNG_COLOR_TYPES = ['rgba', 'rgb', 'gray', 'gray-alpha', 'auto']
const PNG_COMPRESSIONS = ['none', 'fastest', 'fast', 'balanced', 'high']
const PNG_FILTERS = ['adaptive', 'none', 'sub', 'up', 'average', 'paeth']
const JPEG_SUBSAMPLINGS = ['4:4:4', '4:2:2', '4:2:0']
const JPEG_COLOR_TYPES = ['rgb', 'gray']
const COMPARE_ALGORITHMS = ['pixelmatch8', 'pixelmatch7', 'pixelmatch6']
const RESIZE_FITS = ['fill', 'inside', 'outside']
const RESIZE_FILTERS = ['box', 'nearest']
const HASH_ALGORITHMS = ['average_hash', 'phash', 'phash_simple', 'dhash', 'dhash_vertical', 'whash', 'colorhash']
const HASH_WAVELETS = ['haar', 'db4']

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
const COMPARE_ALGORITHM_INDEX = indexMap(COMPARE_ALGORITHMS)
const RESIZE_FIT_INDEX = indexMap(RESIZE_FITS)
const RESIZE_FILTER_INDEX = indexMap(RESIZE_FILTERS)
const HASH_ALGORITHM_INDEX = indexMap(HASH_ALGORITHMS)
const HASH_WAVELET_INDEX = indexMap(HASH_WAVELETS)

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

// Validates a raw image and returns the flat native tuple `[width, height, bytes]`.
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

function normalizeImageInput(name, value) {
  if (isUint8Array(value)) return [value]
  if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer || value === null || typeof value !== 'object') {
    throw invalidType(`"${name}" argument`, 'a Uint8Array (an encoded file) or a raw image object', value)
  }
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
// Option schemas and encoders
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
const HASH_IMAGE_OPTIONS = { ...HASH_SPEC, decode: DECODE_OPTIONS }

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
    const colorType =
      copy.colorType === undefined ? 0 : parseName('colorType', copy.colorType, PNG_COLOR_TYPES, PNG_COLOR_TYPE_INDEX)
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

function encodeHashSpec(spec) {
  if (spec.algorithm === undefined) {
    throw invalidType('"algorithm" property', 'a string', undefined)
  }
  const alg = parseName('algorithm', spec.algorithm, HASH_ALGORITHMS, HASH_ALGORITHM_INDEX)
  const hashSize = spec.hashSize === undefined ? null : parseInteger('hashSize', spec.hashSize, 2, MAX_HASH_SIZE)
  const highFreqFactor =
    spec.highFreqFactor === undefined
      ? null
      : parseInteger('highFreqFactor', spec.highFreqFactor, 1, MAX_HASH_IMAGE_SIZE)
  const imageScale =
    spec.imageScale === undefined ? null : parseInteger('imageScale', spec.imageScale, 1, MAX_HASH_IMAGE_SIZE)
  const wavelet =
    spec.wavelet === undefined ? null : parseName('wavelet', spec.wavelet, HASH_WAVELETS, HASH_WAVELET_INDEX)
  const removeMaxHaarLL = spec.removeMaxHaarLL === undefined ? null : spec.removeMaxHaarLL
  const binBits = spec.binBits === undefined ? null : parseInteger('binBits', spec.binBits, 1, MAX_BIN_BITS)
  return [alg, hashSize, highFreqFactor, imageScale, wavelet, removeMaxHaarLL, binBits]
}

// ---------------------------------------------------------------------------
// Argument preparers
// ---------------------------------------------------------------------------

const checkData = (args) => {
  checkFile('data', args[0])
  args.length = 1
}
const checkPath = (args) => {
  args[0] = toPath(args[0], binding)
  args.length = 1
}
const checkReadInfo = (args) => {
  checkFile('data', args[0])
  const copy = normalizeOptions(args[1], READ_INFO_OPTIONS, 'options')
  args[1] = copy ? parseFormats(copy.formats) : null
  args.length = 2
}
const checkReadInfoFile = (args) => {
  args[0] = toPath(args[0], binding)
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
  args[0] = toPath(args[0], binding)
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
const checkCompare = (args) => {
  const a = normalizeCompareInput('a', args[0])
  const b = normalizeCompareInput('b', args[1])
  const copy = normalizeOptions(args[2], COMPARE_OPTIONS, 'options') || {}
  const alg =
    copy.algorithm === undefined
      ? 0
      : parseName('algorithm', copy.algorithm, COMPARE_ALGORITHMS, COMPARE_ALGORITHM_INDEX)
  const threshold = copy.threshold === undefined ? 0.1 : copy.threshold
  const includeAA = copy.includeAA === undefined ? false : copy.includeAA
  const alpha = copy.alpha === undefined ? 0.1 : copy.alpha
  const aaColor = copy.aaColor === undefined ? [255, 255, 0] : parseColor('aaColor', copy.aaColor)
  const diffColor = copy.diffColor === undefined ? [255, 0, 0] : parseColor('diffColor', copy.diffColor)
  const diffColorAlt = parseColor('diffColorAlt', copy.diffColorAlt)
  const diffMask = copy.diffMask === undefined ? false : copy.diffMask
  const checkerboard = copy.checkerboard === undefined ? true : copy.checkerboard
  // pixelmatch treats a non-finite windowSize as no window, and uses
  // max(floor(windowSize), 1) otherwise.
  let windowSize = null
  if (copy.windowSize !== undefined && Number.isFinite(copy.windowSize)) {
    windowSize = Math.min(Math.max(Math.floor(copy.windowSize), 1), MAX_U32)
  }
  const ignoreMask = copy.ignoreMask === undefined ? null : toUint8Array(copy.ignoreMask)
  const decode = encodeDecodeOptions(copy.decode)
  let diffRaw = false
  let diffEncode = null
  if (typeof copy.diff === 'string') {
    if (copy.diff !== 'raw') {
      throw invalidArgValue(`diff must be 'raw', encode options, or null, not "${copy.diff}"`)
    }
    diffRaw = true
  } else if (copy.diff !== undefined) {
    diffEncode = encodeEncodeOptions(copy.diff)
  }
  const decoded = copy.decoded === undefined ? false : copy.decoded
  args.length = 0
  args.push(
    a,
    b,
    alg,
    threshold,
    includeAA,
    alpha,
    aaColor,
    diffColor,
    diffColorAlt,
    diffMask,
    checkerboard,
    windowSize,
    ignoreMask,
    decode,
    diffRaw,
    diffEncode,
    decoded,
  )
}
const checkSsim = (args) => {
  args[0] = normalizeCompareInput('a', args[0])
  args[1] = normalizeCompareInput('b', args[1])
  const copy = normalizeOptions(args[2], SSIM_OPTIONS, 'options')
  args[2] = copy && copy.map !== undefined ? copy.map : false
  args[3] = copy ? encodeDecodeOptions(copy.decode) : null
  args.length = 4
}
const checkResize = (args) => {
  const input = normalizeImageInput('image', args[0])
  const options = args[1]
  if (options === undefined || options === null) throw invalidType('"options" argument', 'an object', options)
  const copy = normalizeOptions(options, RESIZE_OPTIONS, 'options')
  const width = copy.width === undefined ? null : parseInteger('width', copy.width, 1, MAX_DIMENSION)
  const height = copy.height === undefined ? null : parseInteger('height', copy.height, 1, MAX_DIMENSION)
  const fit = copy.fit === undefined ? 0 : parseName('fit', copy.fit, RESIZE_FITS, RESIZE_FIT_INDEX)
  const filter =
    copy.filter === undefined ? 0 : parseName('filter', copy.filter, RESIZE_FILTERS, RESIZE_FILTER_INDEX)
  const decode = encodeDecodeOptions(copy.decode)
  const output = encodeOutputField(copy.output)
  args.length = 0
  args.push(input, width, height, fit, filter, decode, output)
}
const checkCrop = (args) => {
  const input = normalizeImageInput('image', args[0])
  const [x, y, width, height] = normalizeRect('rect', args[1])
  const copy = normalizeOptions(args[2], CROP_OPTIONS, 'options')
  const decode = copy ? encodeDecodeOptions(copy.decode) : null
  const output = copy ? encodeOutputField(copy.output) : null
  args.length = 0
  args.push(input, x, y, width, height, decode, output)
}
const checkAlphaBounds = (args) => {
  const input = normalizeImageInput('image', args[0])
  const copy = normalizeOptions(args[1], ALPHA_BOUNDS_OPTIONS, 'options')
  const minAlpha =
    copy && copy.minAlpha !== undefined ? parseInteger('minAlpha', copy.minAlpha, 0, 255) : 255
  const decode = copy ? encodeDecodeOptions(copy.decode) : null
  args.length = 0
  args.push(input, minAlpha, decode)
}

function normalizeHashSpecs(name, value) {
  if (!Array.isArray(value)) throw invalidType(`"${name}" property`, 'an array of objects', value)
  const items = []
  for (let index = 0; index < value.length; index++) {
    const item = value[index]
    const itemName = `${name}[${index}]`
    if (item === undefined || item === null) throw invalidType(`"${itemName}" property`, 'an object', item)
    for (const [key, hint] of [
      ['decode', 'give the decode options in options.decode'],
      ['hashes', 'each item of options.hashes is one hash'],
    ]) {
      if (item[key] !== undefined && item[key] !== null) {
        throw invalidArgValue(`${itemName}.${key} is not valid; ${hint}`)
      }
    }
    items.push(encodeHashSpec(normalizeOptions(item, HASH_SPEC, itemName)))
  }
  return items
}

const checkHashImage = (args) => {
  const input = normalizeImageInput('image', args[0])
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
  const decode = encodeDecodeOptions(copy.decode)
  const specs = hasHashes ? hashes : [encodeHashSpec(copy)]
  args.length = 0
  args.push(input, specs, decode, hasHashes)
}

function normalizeHash(name, value) {
  if (typeof value === 'string') return [value]
  if (value === null || typeof value !== 'object' || ArrayBuffer.isView(value)) {
    throw invalidType(`"${name}" argument`, 'a string or an object with hex, rows, and columns', value)
  }
  const { hex, rows, columns, algorithm } = value
  if (typeof hex !== 'string') throw invalidType(`"${name}.hex" property`, 'a string', hex)
  if (typeof rows !== 'number') throw invalidType(`"${name}.rows" property`, 'a number', rows)
  if (typeof columns !== 'number') throw invalidType(`"${name}.columns" property`, 'a number', columns)
  if (algorithm !== undefined && algorithm !== null && typeof algorithm !== 'string') {
    throw invalidType(`"${name}.algorithm" property`, 'a string', algorithm)
  }
  const r = parseInteger('rows', rows, 1, MAX_U32)
  const c = parseInteger('columns', columns, 1, MAX_U32)
  const alg =
    algorithm === undefined || algorithm === null
      ? null
      : parseName('algorithm', algorithm, HASH_ALGORITHMS, HASH_ALGORITHM_INDEX)
  return [hex, r, c, alg]
}

const checkHashes = (args) => {
  args[0] = normalizeHash('a', args[0])
  args[1] = normalizeHash('b', args[1])
  args.length = 2
}

// ---------------------------------------------------------------------------
// Result builders (from flat native arrays)
// ---------------------------------------------------------------------------

function makeDetected(index) {
  if (index === null) return null
  const entry = formatSupport[index]
  return { format: entry.format, mimeType: entry.mimeType }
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

function makeCompareResult(raw) {
  return {
    width: raw[0],
    height: raw[1],
    diffPixels: raw[2],
    antialiasedPixels: raw[3],
    windowDiffPixels: raw[4],
    diffBounds: makeRect(raw[5]),
    diffImage: raw[6] === null ? null : makeRawImage(raw[6]),
    diffEncoded: raw[7],
    decodedA: raw[8] === null ? null : makeRawImage(raw[8]),
    decodedB: raw[9] === null ? null : makeRawImage(raw[9]),
  }
}

function makeSsimResult(raw) {
  return {
    ssim: raw[0],
    map: raw[1] === null ? null : makeRawImage(raw[1]),
  }
}

function makeTransformResult(raw) {
  return Array.isArray(raw) ? makeRawImage(raw) : raw
}

function makeHash(raw) {
  return { algorithm: raw[0], rows: raw[1], columns: raw[2], hex: raw[3] }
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

function callHash(isAsync) {
  return (input, specs, decode, many) => {
    const convert = (items) => (many ? items.map(makeHash) : makeHash(items[0]))
    if (isAsync) {
      return binding.invoke(OP_HASH_IMAGE, true, [input, specs, decode]).then(convert)
    }
    return convert(binding.invoke(OP_HASH_IMAGE, false, [input, specs, decode]))
  }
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
module.exports.encode = wrap(call(OP_ENCODE, true), true, checkEncode)
module.exports.encodeSync = wrap(call(OP_ENCODE, false), false, checkEncode)
module.exports.compareImages = wrap(call(OP_COMPARE_IMAGES, true, makeCompareResult), true, checkCompare)
module.exports.compareImagesSync = wrap(call(OP_COMPARE_IMAGES, false, makeCompareResult), false, checkCompare)
module.exports.ssim = wrap(call(OP_SSIM, true, makeSsimResult), true, checkSsim)
module.exports.ssimSync = wrap(call(OP_SSIM, false, makeSsimResult), false, checkSsim)
module.exports.resize = wrap(call(OP_RESIZE, true, makeTransformResult), true, checkResize)
module.exports.resizeSync = wrap(call(OP_RESIZE, false, makeTransformResult), false, checkResize)
module.exports.crop = wrap(call(OP_CROP, true, makeTransformResult), true, checkCrop)
module.exports.cropSync = wrap(call(OP_CROP, false, makeTransformResult), false, checkCrop)
module.exports.alphaBounds = wrap(call(OP_ALPHA_BOUNDS, true, makeRect), true, checkAlphaBounds)
module.exports.alphaBoundsSync = wrap(call(OP_ALPHA_BOUNDS, false, makeRect), false, checkAlphaBounds)
module.exports.hashImage = wrap(callHash(true), true, checkHashImage)
module.exports.hashImageSync = wrap(callHash(false), false, checkHashImage)
module.exports.hashDistanceSync = wrap(call(OP_HASH_DISTANCE, false), false, checkHashes)
