'use strict'

// Palette enum tables, option schemas, color validation, and option encoders
// for @swc/anyfiles-image.

const { BOOLEAN, NUMBER, STRING, invalidType, normalizeOptions } = require('@swc/anyfiles-utils')
const {
  DECODE_OPTIONS,
  MAX_COLORS,
  MAX_U32,
  ORIENTATIONS,
  ORIENTATION_INDEX,
  OUTPUT,
  encodeDecodeOptions,
  encodeEncodeOptions,
  indexMap,
  invalidArgValue,
  oneOf,
  parseInteger,
  parseName,
  parseOptionalName,
} = require('./shared.js')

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
    const values =
      targets === undefined ? null : SWATCH_TARGET_KEYS.map((key) => (targets[key] === undefined ? null : targets[key]))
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

module.exports = {
  PNG_FILE_COLOR_TYPE_INDEX,
  COLOR_DISTANCES,
  COLOR_DISTANCE_INDEX,
  PALETTE_OPTIONS,
  SELECT_SWATCHES_OPTIONS,
  SWATCH_OPTIONS,
  APPLY_PALETTE_OPTIONS,
  QUANTIZE_OPTIONS,
  NEAREST_COLOR_OPTIONS,
  colorChannels,
  normalizeColors,
  normalizePaletteOptions,
  encodePaletteOptions,
  encodeGenerator,
  encodeApplyOptions,
  encodeQuantizeOptions,
}
