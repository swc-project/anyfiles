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
const OP_EXTRACT_PALETTE = 17
const OP_EXTRACT_SWATCHES = 18
const OP_SELECT_SWATCHES = 19
const OP_APPLY_PALETTE = 20
const OP_QUANTIZE = 21
const OP_NEAREST_COLOR = 22
const OP_REMAP_PALETTE = 23
const OP_ENCODE_INDEXED = 24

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
const COMPARE_ALGORITHMS = ['pixelmatch8', 'pixelmatch7', 'pixelmatch6']
const RESIZE_FITS = ['fill', 'inside', 'outside']
const RESIZE_FILTERS = ['box', 'nearest', 'jimp']
const HASH_ALGORITHMS = ['average_hash', 'phash', 'phash_simple', 'dhash', 'dhash_vertical', 'whash', 'colorhash']
const HASH_WAVELETS = ['haar', 'db4']
// The color types of a PNG file (`PngInfo.colorType`).
const PNG_FILE_COLOR_TYPES = ['gray', 'gray-alpha', 'rgb', 'rgba', 'indexed']
const PRESETS = [
  'colorthief3',
  'colorthief2',
  'colorthief-py',
  'node-vibrant',
  'image-q',
  'gifenc',
  'pillow',
  'colorgram',
  'extcolors',
]
const PALETTE_ALGORITHMS = [
  'wu',
  'mmcq',
  'neuquant',
  'neuquant-float',
  'rgbquant',
  'pnn',
  'median-cut',
  'max-coverage',
  'octree',
  'exact',
  'colorgram',
  'extcolors',
]
const MMCQ_VARIANTS = ['colorthief', 'colorthief-legacy', 'colorthief-py', 'node-vibrant']
const MMCQ_COLOR_SPACES = ['rgb', 'oklch']
const RGBQUANT_HISTOGRAMS = ['min-pop', 'top-pop']
const PNN_BINS = ['rgb565', 'rgb444']
const COLOR_DISTANCES = [
  'euclidean',
  'euclidean-bt709',
  'euclidean-bt709-noalpha',
  'manhattan',
  'manhattan-bt709',
  'manhattan-nommyde',
  'cie94-textiles',
  'cie94-graphic-arts',
  'ciede2000',
  'color-metric',
  'pngquant',
]
const PALETTE_SORTS = ['population', 'none']
const FALLBACKS = ['none', 'colorthief']
const QUANTIZE_SORTS = ['none', 'population', 'transparent-first']
const MAPPINGS = ['nearest', 'algorithm']
const SWATCH_GENERATORS = ['node-vibrant', 'colorthief3']
const DITHER_KERNELS = [
  'none',
  'floyd-steinberg',
  'false-floyd-steinberg',
  'stucki',
  'atkinson',
  'jarvis',
  'burkes',
  'sierra',
  'two-sierra',
  'sierra-lite',
  'riemersma',
]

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
const PNG_FILE_COLOR_TYPE_INDEX = indexMap(PNG_FILE_COLOR_TYPES)
const PRESET_INDEX = indexMap(PRESETS)
const PALETTE_ALGORITHM_INDEX = indexMap(PALETTE_ALGORITHMS)
const MMCQ_VARIANT_INDEX = indexMap(MMCQ_VARIANTS)
const MMCQ_COLOR_SPACE_INDEX = indexMap(MMCQ_COLOR_SPACES)
const RGBQUANT_HISTOGRAM_INDEX = indexMap(RGBQUANT_HISTOGRAMS)
const PNN_BINS_INDEX = indexMap(PNN_BINS)
const COLOR_DISTANCE_INDEX = indexMap(COLOR_DISTANCES)
const PALETTE_SORT_INDEX = indexMap(PALETTE_SORTS)
const FALLBACK_INDEX = indexMap(FALLBACKS)
const QUANTIZE_SORT_INDEX = indexMap(QUANTIZE_SORTS)
const MAPPING_INDEX = indexMap(MAPPINGS)
const SWATCH_GENERATOR_INDEX = indexMap(SWATCH_GENERATORS)
const DITHER_KERNEL_INDEX = indexMap(DITHER_KERNELS)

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

// ---------------------------------------------------------------------------
// Palettes
// ---------------------------------------------------------------------------

const BOOLEAN_OR_NUMBER = {
  name: 'a boolean or a number',
  test: (value) => typeof value === 'boolean' || typeof value === 'number',
}
const ARRAY = { name: 'an array', test: (value) => Array.isArray(value) }
const RECT = { x: NUMBER, y: NUMBER, width: NUMBER, height: NUMBER }
const POSTERIZE_OPTIONS = { rgb: NUMBER, alpha: NUMBER, oneBitAlpha: BOOLEAN_OR_NUMBER }
const ALGORITHM_OPTIONS = {
  name: STRING,
  bits: NUMBER,
  variant: STRING,
  colorSpace: STRING,
  histogram: STRING,
  bins: STRING,
  sqrt: BOOLEAN,
  oneBitAlpha: BOOLEAN_OR_NUMBER,
  clearAlphaThreshold: NUMBER,
  clearAlphaColor: NUMBER,
  tolerance: NUMBER,
}
const DITHER_OPTIONS = {
  kernel: STRING,
  strength: NUMBER,
  serpentine: BOOLEAN,
  minDistance: NUMBER,
  gimpError: BOOLEAN,
  queueSize: NUMBER,
  propagation: NUMBER,
}
const SAMPLE_OPTIONS = {
  region: RECT,
  regionFraction: RECT,
  downscale: NUMBER,
  maxDimension: NUMBER,
  posterize: POSTERIZE_OPTIONS,
  clearTransparent: BOOLEAN,
  step: NUMBER,
  minAlpha: NUMBER,
  whiteThreshold: NUMBER,
  blackThreshold: NUMBER,
  minSaturation: NUMBER,
}
const PALETTE_OPTIONS = {
  ...SAMPLE_OPTIONS,
  preset: STRING,
  colors: NUMBER,
  algorithm: { or: STRING, options: ALGORITHM_OPTIONS, required: { name: "a string, for example 'wu'" } },
  alpha: BOOLEAN,
  distance: STRING,
  fixedColors: ARRAY,
  kmeans: NUMBER,
  sort: STRING,
  fallback: STRING,
  decode: DECODE_OPTIONS,
}
const SWATCH_TARGETS = {
  targetDarkLuma: NUMBER,
  maxDarkLuma: NUMBER,
  minLightLuma: NUMBER,
  targetLightLuma: NUMBER,
  minNormalLuma: NUMBER,
  targetNormalLuma: NUMBER,
  maxNormalLuma: NUMBER,
  targetMutesSaturation: NUMBER,
  maxMutesSaturation: NUMBER,
  targetVibrantSaturation: NUMBER,
  minVibrantSaturation: NUMBER,
  weightSaturation: NUMBER,
  weightLuma: NUMBER,
  weightPopulation: NUMBER,
}
// The native code takes the targets in this order.
const SWATCH_TARGET_KEYS = Object.keys(SWATCH_TARGETS)
const SWATCH_TARGET_DEFAULTS = [0.26, 0.45, 0.55, 0.74, 0.3, 0.5, 0.7, 0.3, 0.4, 1.0, 0.35, 3.0, 6.5, 0.5]
const SELECT_SWATCHES_OPTIONS = { generator: STRING, targets: SWATCH_TARGETS }
const SWATCH_OPTIONS = { ...PALETTE_OPTIONS, ...SELECT_SWATCHES_OPTIONS }
const APPLY_PALETTE_OPTIONS = {
  preset: STRING,
  dither: { or: STRING, options: DITHER_OPTIONS, required: { kernel: "a string, for example 'floyd-steinberg'" } },
  distance: STRING,
  clearTransparent: BOOLEAN,
  posterize: POSTERIZE_OPTIONS,
  decode: DECODE_OPTIONS,
  output: OUTPUT,
}
const QUANTIZE_OPTIONS = {
  ...PALETTE_OPTIONS,
  ...APPLY_PALETTE_OPTIONS,
  mapping: STRING,
  quality: { min: NUMBER, target: NUMBER },
}
// `quantize` has no `fallback`.
delete QUANTIZE_OPTIONS.fallback
const NEAREST_COLOR_OPTIONS = { distance: STRING }

// The defaults of the dithering options. An option that does not apply to
// the kernel fails, unless it has its default value.
const DITHER_DEFAULTS = {
  strength: 1,
  serpentine: true,
  minDistance: 0,
  gimpError: false,
  queueSize: 16,
  propagation: 1,
}

// The options of each algorithm. An option of another algorithm fails.
const ALGORITHM_OPTION_OWNERS = [
  ['bits', 'wu'],
  ['variant', 'mmcq'],
  ['colorSpace', 'mmcq'],
  ['histogram', 'rgbquant'],
  ['bins', 'pnn'],
  ['sqrt', 'pnn'],
  ['oneBitAlpha', 'pnn'],
  ['clearAlphaThreshold', 'pnn'],
  ['clearAlphaColor', 'pnn'],
  ['tolerance', 'extcolors'],
]

// Parses an option that is not set (null) or a name of `names`.
function parseOptionalName(option, value, names, map) {
  return value === undefined ? null : parseName(option, value, names, map)
}

// Parses an integer option from `min`, for example `step`. A value above
// 2^32 - 1 acts as 2^32 - 1.
function parseCount(option, value, min) {
  if (!Number.isInteger(value) || value < min) {
    throw invalidArgValue(`${option} must be an integer of ${min} or more, not ${value}`)
  }
  return Math.min(value, MAX_U32)
}

// Parses an option that is `true` (127), `false` or not set (null), or a
// threshold from 0 to 255.
function parseOneBitAlpha(option, value) {
  if (value === undefined || value === false) return null
  if (value === true) return 127
  return parseInteger(option, value, 0, 255)
}

// Returns a plain copy of the options of a palette function. Also checks the
// rectangles and converts the fixed colors for the native code.
function normalizePaletteOptions(options, schema) {
  const copy = normalizeOptions(options, schema, 'options')
  if (copy === undefined) return {}
  for (const key of ['region', 'regionFraction']) {
    const rect = copy[key]
    if (rect === undefined) continue
    for (const field of ['x', 'y', 'width', 'height']) {
      if (rect[field] === undefined) throw invalidType(`"options.${key}.${field}" property`, 'a number', undefined)
    }
  }
  if (copy.fixedColors !== undefined) copy.fixedColors = normalizeColors('options.fixedColors', copy.fixedColors)
  return copy
}

// Returns `[kind, x, y, width, height]` of the region: kind 0 is a
// rectangle in pixels and kind 1 is a rectangle as fractions.
function encodeRegion(copy) {
  const { region, regionFraction } = copy
  if (region !== undefined && regionFraction !== undefined) {
    throw invalidArgValue('give region or regionFraction, not both')
  }
  if (region !== undefined) {
    const pixels = (name, value) => {
      if (!Number.isInteger(value) || value < 0 || value > MAX_U32) {
        throw invalidArgValue(
          `region.${name} must be an integer of 0 or more in pixels, not ${value}; ` +
            'for fractions of the image size, use regionFraction',
        )
      }
      return value
    }
    return [
      0,
      pixels('x', region.x),
      pixels('y', region.y),
      pixels('width', region.width),
      pixels('height', region.height),
    ]
  }
  if (regionFraction !== undefined) {
    return [1, regionFraction.x, regionFraction.y, regionFraction.width, regionFraction.height]
  }
  return null
}

// Returns `[rgb, alpha, oneBitAlpha]` of the posterize step.
function encodePosterize(value) {
  if (value === undefined) return null
  return [
    value.rgb === undefined ? 1 : parseInteger('posterize.rgb', value.rgb, 1, 255),
    value.alpha === undefined ? 1 : parseInteger('posterize.alpha', value.alpha, 1, 255),
    parseOneBitAlpha('posterize.oneBitAlpha', value.oneBitAlpha),
  ]
}

// Returns `[code, ...options]` of the algorithm.
function encodeAlgorithm(value) {
  if (value === undefined) return null
  const input = typeof value === 'string' ? { name: value } : value
  const name = input.name
  for (const [option, owner] of ALGORITHM_OPTION_OWNERS) {
    // `oneBitAlpha: false` is not set.
    const set = input[option] !== undefined && !(option === 'oneBitAlpha' && input[option] === false)
    if (set && owner !== name) {
      throw invalidArgValue(`algorithm.${option} is an option of '${owner}', not of '${name}'`)
    }
  }
  const code = parseName('algorithm', name, PALETTE_ALGORITHMS, PALETTE_ALGORITHM_INDEX)
  const byte = (option, item) => (item === undefined ? 0 : parseInteger(option, item, 0, 255))
  switch (name) {
    case 'wu':
      return [code, input.bits === undefined ? 5 : parseInteger('algorithm.bits', input.bits, 1, 8)]
    case 'mmcq':
      return [
        code,
        input.variant === undefined
          ? 0
          : parseName('algorithm.variant', input.variant, MMCQ_VARIANTS, MMCQ_VARIANT_INDEX),
        input.colorSpace === undefined
          ? 0
          : parseName('algorithm.colorSpace', input.colorSpace, MMCQ_COLOR_SPACES, MMCQ_COLOR_SPACE_INDEX),
      ]
    case 'rgbquant':
      return [
        code,
        input.histogram === undefined
          ? 0
          : parseName('algorithm.histogram', input.histogram, RGBQUANT_HISTOGRAMS, RGBQUANT_HISTOGRAM_INDEX),
      ]
    case 'pnn':
      return [
        code,
        parseOptionalName('algorithm.bins', input.bins, PNN_BINS, PNN_BINS_INDEX),
        input.sqrt === undefined ? null : input.sqrt,
        parseOneBitAlpha('algorithm.oneBitAlpha', input.oneBitAlpha),
        byte('algorithm.clearAlphaThreshold', input.clearAlphaThreshold),
        byte('algorithm.clearAlphaColor', input.clearAlphaColor),
      ]
    case 'extcolors':
      return [code, input.tolerance === undefined ? 32 : input.tolerance]
    default:
      return [code]
  }
}

// Returns `[kernel, strength, serpentine, minDistance, gimpError,
// queueSize, propagation]` of the dithering. A null option has its default
// value.
function encodeDither(value) {
  if (value === undefined) return null
  const input = typeof value === 'string' ? { kernel: value } : value
  const kernel = parseName('dither', input.kernel, DITHER_KERNELS, DITHER_KERNEL_INDEX)
  const none = input.kernel === 'none'
  const riemersma = input.kernel === 'riemersma'
  const queueSize = input.queueSize === undefined ? null : parseInteger('dither.queueSize', input.queueSize, 2, MAX_U32)
  const differs = (option, item) => item !== undefined && item !== null && item !== DITHER_DEFAULTS[option]
  const notApplying = [
    ['strength', none && differs('strength', input.strength)],
    ['serpentine', (none || riemersma) && differs('serpentine', input.serpentine)],
    ['minDistance', (none || riemersma) && differs('minDistance', input.minDistance)],
    ['gimpError', (none || riemersma) && differs('gimpError', input.gimpError)],
    ['queueSize', !riemersma && differs('queueSize', queueSize)],
    ['propagation', !riemersma && differs('propagation', input.propagation)],
  ]
  for (const [option, fails] of notApplying) {
    if (fails) throw invalidArgValue(`dither.${option} does not apply to the kernel '${input.kernel}'`)
  }
  const optional = (item) => (item === undefined ? null : item)
  return [
    kernel,
    optional(input.strength),
    optional(input.serpentine),
    optional(input.minDistance),
    optional(input.gimpError),
    queueSize,
    optional(input.propagation),
  ]
}

// Returns the decode options and the orientation, which is null when the
// caller did not set it.
function encodePaletteDecode(decode) {
  const orientation =
    decode === undefined
      ? null
      : parseOptionalName('orientation', decode.orientation, ORIENTATIONS, ORIENTATION_INDEX)
  return [encodeDecodeOptions(decode), orientation]
}

// Returns the output kind (0: indexed, 1: raw, 2: encoded) and the encode
// options of `applyPalette` and `quantize`.
function encodePaletteOutput(output) {
  if (output === undefined || output === 'indexed') return [0, null]
  if (output === 'raw') return [1, null]
  if (typeof output === 'string') {
    throw invalidArgValue(`output must be 'indexed', 'raw', encode options, or null, not "${output}"`)
  }
  return [2, encodeEncodeOptions(output)]
}

// Returns the options of `extractPalette`, which are also the palette
// options of `extractSwatches` and `quantize`, as the native code takes
// them. `quantize` has other values of `sort` and no `fallback`, so
// `withSort` is false for it.
function encodePaletteOptions(copy, withSort) {
  const optional = (item) => (item === undefined ? null : item)
  const byte = (option, item) => (item === undefined ? null : parseInteger(option, item, 0, 255))
  // The sample options.
  const region = encodeRegion(copy)
  const downscale = optional(copy.downscale)
  const maxDimension =
    copy.maxDimension === undefined ? null : parseInteger('maxDimension', copy.maxDimension, 0, MAX_U32)
  const posterize = encodePosterize(copy.posterize)
  const clearTransparent = optional(copy.clearTransparent)
  const step = copy.step === undefined ? null : parseCount('step', copy.step, 1)
  const minAlpha = copy.minAlpha === undefined ? null : parseInteger('minAlpha', copy.minAlpha, 0, 256)
  const whiteThreshold = byte('whiteThreshold', copy.whiteThreshold)
  const blackThreshold = byte('blackThreshold', copy.blackThreshold)
  const minSaturation = optional(copy.minSaturation)
  // The palette options.
  const preset = parseOptionalName('preset', copy.preset, PRESETS, PRESET_INDEX)
  const colors = copy.colors === undefined ? null : Math.min(parseCount('colors', copy.colors, 1), MAX_COLORS)
  const algorithm = encodeAlgorithm(copy.algorithm)
  const alpha = optional(copy.alpha)
  const distance = parseOptionalName('distance', copy.distance, COLOR_DISTANCES, COLOR_DISTANCE_INDEX)
  const fixedColors = optional(copy.fixedColors)
  const kmeans = copy.kmeans === undefined ? null : parseCount('kmeans', copy.kmeans, 0)
  const sort = withSort ? parseOptionalName('sort', copy.sort, PALETTE_SORTS, PALETTE_SORT_INDEX) : null
  const fallback = withSort ? parseOptionalName('fallback', copy.fallback, FALLBACKS, FALLBACK_INDEX) : null
  const [decode, orientation] = encodePaletteDecode(copy.decode)
  return [
    preset,
    colors,
    algorithm,
    alpha,
    distance,
    fixedColors,
    kmeans,
    sort,
    fallback,
    decode,
    orientation,
    region,
    downscale,
    maxDimension,
    posterize,
    clearTransparent,
    step,
    minAlpha,
    whiteThreshold,
    blackThreshold,
    minSaturation,
  ]
}

// Returns `[generator, targets]` of `extractSwatches` and
// `selectSwatchesSync`.
function encodeGenerator(copy) {
  const { generator, targets } = copy
  if (generator === undefined || generator === 'node-vibrant') {
    let values = null
    if (targets !== undefined) {
      const floats = new Float64Array(SWATCH_TARGET_DEFAULTS)
      for (let i = 0; i < SWATCH_TARGET_KEYS.length; i++) {
        const value = targets[SWATCH_TARGET_KEYS[i]]
        if (value !== undefined) floats[i] = value
      }
      values = new Uint8Array(floats.buffer)
    }
    return [SWATCH_GENERATOR_INDEX.get('node-vibrant'), values]
  }
  if (generator === 'colorthief3') {
    if (targets !== undefined && SWATCH_TARGET_KEYS.some((key) => targets[key] !== undefined)) {
      throw invalidArgValue("targets is an option of the generator 'node-vibrant', not of 'colorthief3'")
    }
    return [SWATCH_GENERATOR_INDEX.get('colorthief3'), null]
  }
  throw invalidArgValue(`generator must be ${oneOf(SWATCH_GENERATORS)}, not "${generator}"`)
}

// Returns the options of `applyPalette` as the native code takes them.
function encodeApplyOptions(copy) {
  const preset = parseOptionalName('preset', copy.preset, PRESETS, PRESET_INDEX)
  const dither = encodeDither(copy.dither)
  const distance = parseOptionalName('distance', copy.distance, COLOR_DISTANCES, COLOR_DISTANCE_INDEX)
  const clearTransparent = copy.clearTransparent === undefined ? null : copy.clearTransparent
  const posterize = encodePosterize(copy.posterize)
  const [decode, orientation] = encodePaletteDecode(copy.decode)
  const [outputKind, outputEncode] = encodePaletteOutput(copy.output)
  return [preset, dither, distance, clearTransparent, posterize, decode, orientation, outputKind, outputEncode]
}

// Returns the palette options and the other options of `quantize` as the
// native code takes them.
function encodeQuantizeOptions(copy) {
  const sort = parseOptionalName('sort', copy.sort, QUANTIZE_SORTS, QUANTIZE_SORT_INDEX)
  const palette = encodePaletteOptions(copy, false)
  const dither = encodeDither(copy.dither)
  const mapping = parseOptionalName('mapping', copy.mapping, MAPPINGS, MAPPING_INDEX)
  const quality =
    copy.quality === undefined
      ? null
      : [
          copy.quality.min === undefined ? 0 : copy.quality.min,
          copy.quality.target === undefined ? 100 : copy.quality.target,
        ]
  const [outputKind, outputEncode] = encodePaletteOutput(copy.output)
  return [palette, [sort, dither, mapping, quality, outputKind, outputEncode]]
}

// Returns `[r, g, b, a]` of a `ColorInput`: an object with `r`, `g`, `b`,
// and an optional `a`, or an array of 3 or 4 integers.
function colorChannels(name, value) {
  let channels
  if (Array.isArray(value)) {
    if (value.length !== 3 && value.length !== 4) {
      throw invalidArgValue(`The "${name}" property must have 3 or 4 channels. Received ${value.length} channels`)
    }
    channels = [value[0], value[1], value[2], value.length === 4 ? value[3] : 255]
  } else if (value !== null && typeof value === 'object' && !ArrayBuffer.isView(value)) {
    const a = value.a
    channels = [value.r, value.g, value.b, a === undefined || a === null ? 255 : a]
  } else {
    throw invalidType(`"${name}" property`, 'an object with r, g, and b, or an array of 3 or 4 integers', value)
  }
  for (let i = 0; i < 4; i++) {
    const channel = channels[i]
    const channelName = Array.isArray(value) ? `${name}[${i}]` : `${name}.${'rgba'[i]}`
    if (typeof channel !== 'number') throw invalidType(`"${channelName}" property`, 'a number', channel)
    if (!Number.isInteger(channel) || channel < 0 || channel > 255) {
      throw invalidArgValue(`The "${channelName}" property must be an integer from 0 to 255. Received ${channel}`)
    }
  }
  return channels
}

// Returns the r, g, b, and a of each color of an array of `ColorInput`
// values, for the native code.
function normalizeColors(name, value) {
  if (!Array.isArray(value)) throw invalidType(`"${name}" argument`, 'an array of colors', value)
  const data = new Uint8Array(value.length * 4)
  for (let index = 0; index < value.length; index++) {
    data.set(colorChannels(`${name}[${index}]`, value[index]), index * 4)
  }
  return data
}

// Checks a palette of `selectSwatchesSync` and returns r, g, b, and the
// population of each color as native-endian float64 bytes.
function normalizeSwatchSources(name, value) {
  if (!Array.isArray(value)) throw invalidType(`"${name}" argument`, 'an array of colors', value)
  const values = new Float64Array(value.length * 4)
  for (let index = 0; index < value.length; index++) {
    const item = value[index]
    const itemName = `${name}[${index}]`
    if (item === null || typeof item !== 'object' || ArrayBuffer.isView(item)) {
      throw invalidType(`"${itemName}" property`, 'an object with r, g, b, and population', item)
    }
    const fields = [item.r, item.g, item.b, item.population]
    for (let i = 0; i < 4; i++) {
      const field = ['r', 'g', 'b', 'population'][i]
      const channel = fields[i]
      if (typeof channel !== 'number') throw invalidType(`"${itemName}.${field}" property`, 'a number', channel)
      const valid = Number.isFinite(channel) && channel >= 0 && (i === 3 || channel <= 255)
      if (!valid) {
        const range = i === 3 ? 'a finite number of 0 or more' : 'a finite number from 0 to 255'
        throw invalidArgValue(`The "${itemName}.${field}" property must be ${range}. Received ${channel}`)
      }
      values[index * 4 + i] = channel
    }
  }
  return new Uint8Array(values.buffer)
}

// Checks the types of an indexed image and returns a plain copy with the
// palette for the native code.
function normalizeIndexedImage(name, value) {
  if (value === null || typeof value !== 'object' || ArrayBuffer.isView(value)) {
    throw invalidType(`"${name}" argument`, 'an indexed image object', value)
  }
  const { width, height, palette, data } = value
  if (typeof width !== 'number') throw invalidType(`"${name}.width" property`, 'a number', width)
  if (typeof height !== 'number') throw invalidType(`"${name}.height" property`, 'a number', height)
  if (!isPixelData(data)) throw invalidType(`"${name}.data" property`, 'a Uint8Array', data)
  return { width, height, palette: normalizeColors(`${name}.palette`, palette), data }
}

// Checks the dimensions of an indexed image and returns the native tuple
// `[width, height, palette, data]`.
function indexedImageTuple(image) {
  return [
    parseDimension('width', image.width),
    parseDimension('height', image.height),
    image.palette,
    toUint8Array(image.data),
  ]
}

function isIndexedImage(value) {
  return (
    value !== null &&
    typeof value === 'object' &&
    !ArrayBuffer.isView(value) &&
    value.palette !== undefined &&
    value.palette !== null
  )
}

// Checks the types of an input of the palette functions. A `DecodedImage`
// of a PNG file also gives the color type of its file, which the preset
// 'pillow' reads.
function paletteInputFields(name, value) {
  if (isUint8Array(value)) return value
  checkImageInputType(name, value)
  const fields = rawImageFields(name, value)
  const info = value.info
  fields.pngColorType = null
  if (info !== null && typeof info === 'object' && info.format === 'png' && typeof info.colorType === 'string') {
    const code = PNG_FILE_COLOR_TYPE_INDEX.get(info.colorType)
    if (code !== undefined) fields.pngColorType = code
  }
  return fields
}

// Checks the values of an input of the palette functions and returns the
// native tuple: `[data]` or `[width, height, data, pngColorType]`.
function paletteInputTuple(fields) {
  if (isUint8Array(fields)) return [fields]
  const tuple = rawImageTuple(fields)
  tuple.push(fields.pngColorType)
  return tuple
}

// Checks the types of `images`: one input or an array of inputs. Returns
// the inputs as a plain array, and whether the caller passed an array. An
// error of an item has its index in `index`.
function paletteInputsFields(value) {
  if (!Array.isArray(value)) return [[paletteInputFields('images', value)], false]
  const inputs = []
  for (let index = 0; index < value.length; index++) {
    try {
      inputs.push(paletteInputFields(`images[${index}]`, value[index]))
    } catch (error) {
      if (error.code === 'ERR_INVALID_ARG_TYPE') error.index = index
      throw error
    }
  }
  return [inputs, true]
}

// Checks the values of the inputs of `paletteInputsFields`. An error of an
// item of an array names the item and has its index in `index`.
function paletteInputsTuples(inputs, list) {
  const tuples = new Array(inputs.length)
  for (let index = 0; index < inputs.length; index++) {
    try {
      tuples[index] = paletteInputTuple(inputs[index])
    } catch (error) {
      if (list) {
        error.message = `image ${index}: ${error.message}`
        error.index = index
      }
      throw error
    }
  }
  return tuples
}

// The checks of `extractPalette` and `extractSwatches`. The native code
// takes `[inputs, list, paletteOptions, generator]`.
const checkExtract = (schema, withGenerator) => (args) => {
  const [inputs, list] = paletteInputsFields(args[0])
  const copy = normalizePaletteOptions(args[1], schema)
  const palette = encodePaletteOptions(copy, true)
  const generator = withGenerator ? encodeGenerator(copy) : null
  const tuples = paletteInputsTuples(inputs, list)
  args.length = 0
  args.push(tuples, list, palette, generator)
}
const checkApplyPalette = (args) => {
  const input = paletteInputFields('image', args[0])
  const palette = normalizeColors('palette', args[1])
  const options = encodeApplyOptions(normalizePaletteOptions(args[2], APPLY_PALETTE_OPTIONS))
  args.length = 0
  args.push(paletteInputTuple(input), palette, options)
}
const checkQuantize = (args) => {
  const input = paletteInputFields('image', args[0])
  const [palette, options] = encodeQuantizeOptions(normalizePaletteOptions(args[1], QUANTIZE_OPTIONS))
  args.length = 0
  args.push(paletteInputTuple(input), palette, options)
}
const checkSelectSwatches = (args) => {
  const sources = normalizeSwatchSources('palette', args[0])
  const generator = encodeGenerator(normalizeOptions(args[1], SELECT_SWATCHES_OPTIONS, 'options') || {})
  args.length = 0
  args.push(sources, generator)
}
const checkNearestColor = (args) => {
  const palette = normalizeColors('palette', args[0])
  const color = args[1]
  if (!Array.isArray(color) && (color === null || typeof color !== 'object')) {
    throw invalidType('"color" argument', 'an object with r, g, and b, or an array of 3 or 4 integers', color)
  }
  const channels = new Uint8Array(colorChannels('color', color))
  const copy = normalizeOptions(args[2], NEAREST_COLOR_OPTIONS, 'options')
  const distance =
    copy && copy.distance !== undefined
      ? parseName('distance', copy.distance, COLOR_DISTANCES, COLOR_DISTANCE_INDEX)
      : 0
  if (palette.length === 0) throw invalidArgValue('palette must have at least one color')
  args.length = 0
  args.push(palette, channels, distance)
}
const checkRemapPalette = (args) => {
  const order = args[1]
  if (!Array.isArray(order)) throw invalidType('"order" argument', 'an array of integers', order)
  const copy = new Array(order.length)
  for (let index = 0; index < order.length; index++) {
    if (typeof order[index] !== 'number') throw invalidType(`"order[${index}]" property`, 'a number', order[index])
    copy[index] = order[index]
  }
  const image = indexedImageTuple(normalizeIndexedImage('image', args[0]))
  const values = new Uint32Array(copy.length)
  for (let index = 0; index < copy.length; index++) {
    values[index] = parseInteger(`order[${index}]`, copy[index], 0, MAX_U32)
  }
  args.length = 0
  args.push(image, new Uint8Array(values.buffer))
}
const checkEncodeIndexed = (args) => {
  const image = normalizeIndexedImage('image', args[0])
  const options = args[1]
  if (options === undefined || options === null) {
    throw invalidType('"options" argument', 'an object', options)
  }
  const copy = normalizeOptions(options, ENCODE_OPTIONS, 'options')
  if (copy.format === undefined) {
    throw invalidType('"options.format" property', FORMAT_REQUIRED.format, undefined)
  }
  args[0] = indexedImageTuple(image)
  args[1] = encodeEncodeOptions(copy)
  args.length = 2
}

// The hexadecimal form of each byte.
const HEX = Array.from({ length: 256 }, (_, value) => value.toString(16).padStart(2, '0'))

function color(r, g, b, a, hsl, population, proportion) {
  return {
    r,
    g,
    b,
    a,
    rgb: [r, g, b],
    rgba: [r, g, b, a],
    hex: `#${HEX[r]}${HEX[g]}${HEX[b]}`,
    hsl,
    population,
    proportion,
  }
}

function rgbToHsl(r, g, b) {
  r /= 255
  g /= 255
  b /= 255
  const max = Math.max(r, g, b)
  const min = Math.min(r, g, b)
  const l = (max + min) / 2
  if (max === min) return [0, 0, l]
  const d = max - min
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min)
  let h
  if (max === r) h = (g - b) / d + (g < b ? 6 : 0)
  else if (max === g) h = (b - r) / d + 2
  else h = (r - g) / d + 4
  return [(h / 6) * 360, s, l]
}

// Makes the `PaletteColor` objects from the compact result of the native
// code: r, g, b, and a in `rgba`, and populations as little-endian float64
// values in `populations`.
function paletteColors(rgba, populations) {
  const view = new DataView(populations.buffer, populations.byteOffset, populations.byteLength)
  const count = rgba.length / 4
  let total = 0
  for (let i = 0; i < count; i++) {
    total += view.getFloat64(i * 8, true)
  }
  const colors = new Array(count)
  for (let i = 0; i < count; i++) {
    const c = i * 4
    const r = rgba[c]
    const g = rgba[c + 1]
    const b = rgba[c + 2]
    const a = rgba[c + 3]
    const population = view.getFloat64(i * 8, true)
    colors[i] = color(r, g, b, a, rgbToHsl(r, g, b), population, total === 0 ? 0 : population / total)
  }
  return colors
}

function makePalette(raw) {
  return paletteColors(raw[0], raw[1])
}

const webPalette = new Array(226)
for (let i = 0; i < 10; i++) {
  webPalette[i] = Object.freeze([0, 0, 0])
}
for (let i = 0; i < 216; i++) {
  webPalette[10 + i] = Object.freeze([(i % 6) * 51, (Math.floor(i / 6) % 6) * 51, Math.floor(i / 36) * 51])
}
const swatchRoles = Object.freeze(['Vibrant', 'DarkVibrant', 'LightVibrant', 'Muted', 'DarkMuted', 'LightMuted'])

// Makes the `Swatches` object, with the keys in the order of `swatchRoles`.
function makeSwatches(raw) {
  const result = {}
  for (let i = 0; i < swatchRoles.length; i++) {
    const swatch = raw[i]
    if (swatch === null) {
      result[swatchRoles[i]] = null
      continue
    }
    const object = color(swatch[0], swatch[1], swatch[2], 255, [swatch[3], swatch[4], swatch[5]], swatch[6], swatch[7])
    object.titleTextColor = swatch[8]
    object.bodyTextColor = swatch[9]
    object.derived = swatch[10]
    result[swatchRoles[i]] = object
  }
  return result
}

function makeIndexedImage(raw) {
  return {
    width: raw[0],
    height: raw[1],
    palette: paletteColors(raw[3], raw[4]),
    data: raw[2],
    paletteData: raw[3],
    quality: raw[5],
  }
}

// Converts the result of `applyPalette` or `quantize`: an indexed image, a
// raw image, or an encoded file.
function makePaletteImage(raw) {
  if (!Array.isArray(raw)) return raw
  return raw.length === 3 ? makeRawImage(raw) : makeIndexedImage(raw)
}

function makeNearestColor(raw) {
  return { index: raw[0], distance: raw[1] }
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
const encodeRaw = wrap(call(OP_ENCODE, true), true, checkEncode)
const encodeRawSync = wrap(call(OP_ENCODE, false), false, checkEncode)
const encodeIndexed = wrap(call(OP_ENCODE_INDEXED, true), true, checkEncodeIndexed)
const encodeIndexedSync = wrap(call(OP_ENCODE_INDEXED, false), false, checkEncodeIndexed)
// An image with a `palette` is an indexed image.
module.exports.encode = function encode(image, options) {
  return isIndexedImage(image) ? encodeIndexed(image, options) : encodeRaw(image, options)
}
module.exports.encodeSync = function encodeSync(image, options) {
  return isIndexedImage(image) ? encodeIndexedSync(image, options) : encodeRawSync(image, options)
}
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

module.exports.webPalette = Object.freeze(webPalette)
module.exports.swatchRoles = swatchRoles
module.exports.extractPalette = wrap(
  call(OP_EXTRACT_PALETTE, true, makePalette),
  true,
  checkExtract(PALETTE_OPTIONS, false),
)
module.exports.extractPaletteSync = wrap(
  call(OP_EXTRACT_PALETTE, false, makePalette),
  false,
  checkExtract(PALETTE_OPTIONS, false),
)
module.exports.extractSwatches = wrap(
  call(OP_EXTRACT_SWATCHES, true, makeSwatches),
  true,
  checkExtract(SWATCH_OPTIONS, true),
)
module.exports.extractSwatchesSync = wrap(
  call(OP_EXTRACT_SWATCHES, false, makeSwatches),
  false,
  checkExtract(SWATCH_OPTIONS, true),
)
module.exports.selectSwatchesSync = wrap(call(OP_SELECT_SWATCHES, false, makeSwatches), false, checkSelectSwatches)
module.exports.applyPalette = wrap(call(OP_APPLY_PALETTE, true, makePaletteImage), true, checkApplyPalette)
module.exports.applyPaletteSync = wrap(call(OP_APPLY_PALETTE, false, makePaletteImage), false, checkApplyPalette)
module.exports.quantize = wrap(call(OP_QUANTIZE, true, makePaletteImage), true, checkQuantize)
module.exports.quantizeSync = wrap(call(OP_QUANTIZE, false, makePaletteImage), false, checkQuantize)
module.exports.nearestColorSync = wrap(call(OP_NEAREST_COLOR, false, makeNearestColor), false, checkNearestColor)
const remapPalette = wrap(call(OP_REMAP_PALETTE, false, makeIndexedImage), false, checkRemapPalette)
module.exports.remapPaletteSync = function remapPaletteSync(image, order) {
  // The quality of a returned image stays with its pixels.
  const quality = image !== null && typeof image === 'object' ? image.quality : undefined
  const result = remapPalette(image, order)
  if (typeof quality === 'number') result.quality = quality
  return result
}
