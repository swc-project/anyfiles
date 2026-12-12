'use strict'

// Palette extraction, swatch selection, quantization, and indexed image
// wrappers for @swc/anyfiles-image.

const binding = require('./binding.js')
const { invalidType, isUint8Array, normalizeOptions, wrap } = require('@swc/anyfiles-utils')
const {
  ENCODE_OPTIONS,
  FORMAT_REQUIRED,
  MAX_U32,
  OP_APPLY_PALETTE,
  OP_ENCODE_INDEXED,
  OP_EXTRACT_PALETTE,
  OP_EXTRACT_SWATCHES,
  OP_NEAREST_COLOR,
  OP_PALETTE_CONSTANTS,
  OP_QUANTIZE,
  OP_REMAP_PALETTE,
  OP_SELECT_SWATCHES,
  call,
  checkImageInputType,
  encodeEncodeOptions,
  invalidArgValue,
  isPixelData,
  makeRawImage,
  parseDimension,
  parseInteger,
  parseName,
  rawImageFields,
  rawImageTuple,
  toUint8Array,
} = require('./shared.js')
const {
  APPLY_PALETTE_OPTIONS,
  COLOR_DISTANCES,
  COLOR_DISTANCE_INDEX,
  NEAREST_COLOR_OPTIONS,
  PALETTE_OPTIONS,
  PNG_FILE_COLOR_TYPE_INDEX,
  QUANTIZE_OPTIONS,
  SELECT_SWATCHES_OPTIONS,
  SWATCH_OPTIONS,
  colorChannels,
  encodeApplyOptions,
  encodeGenerator,
  encodePaletteOptions,
  encodeQuantizeOptions,
  normalizeColors,
  normalizePaletteOptions,
} = require('./palette-options.js')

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

// An object with a `palette` is an indexed image, but not when the `palette`
// is a boolean or the `data` has `width * height * 4` bytes. The result of
// pngjs `PNG.sync.read` is a raw image: its `palette` is `false`, or the
// colors of an indexed file, and its `data` holds RGBA pixels.
function isIndexedImage(value) {
  if (value === null || typeof value !== 'object' || ArrayBuffer.isView(value)) return false
  const { width, height, palette, data } = value
  if (palette === undefined || palette === null || typeof palette === 'boolean') return false
  const rgba =
    typeof width === 'number' && typeof height === 'number' && isPixelData(data) && data.length === width * height * 4
  return !rgba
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

// Makes the `PaletteColor` objects from the compact result of the native
// code: r, g, b, and a in `rgba`, and h, s, l, population, and proportion
// as little-endian float64 values in `values`.
function paletteColors(rgba, values) {
  const view = new DataView(values.buffer, values.byteOffset, values.byteLength)
  const colors = new Array(rgba.length / 4)
  for (let i = 0; i < colors.length; i++) {
    const v = i * 40
    const c = i * 4
    colors[i] = color(
      rgba[c],
      rgba[c + 1],
      rgba[c + 2],
      rgba[c + 3],
      [view.getFloat64(v, true), view.getFloat64(v + 8, true), view.getFloat64(v + 16, true)],
      view.getFloat64(v + 24, true),
      view.getFloat64(v + 32, true),
    )
  }
  return colors
}

function makePalette(raw) {
  return paletteColors(raw[0], raw[1])
}

const [webPaletteData, swatchRoleNames] = binding.invoke(OP_PALETTE_CONSTANTS, false, [])
const webPalette = new Array(webPaletteData.length / 3)
for (let i = 0; i < webPalette.length; i++) {
  webPalette[i] = Object.freeze([webPaletteData[i * 3], webPaletteData[i * 3 + 1], webPaletteData[i * 3 + 2]])
}
const swatchRoles = Object.freeze(swatchRoleNames.split('\n'))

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

const remapPalette = wrap(call(OP_REMAP_PALETTE, false, makeIndexedImage), false, checkRemapPalette)

module.exports.isIndexedImage = isIndexedImage
module.exports.encodeIndexed = wrap(call(OP_ENCODE_INDEXED, true), true, checkEncodeIndexed)
module.exports.encodeIndexedSync = wrap(call(OP_ENCODE_INDEXED, false), false, checkEncodeIndexed)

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
module.exports.remapPaletteSync = function remapPaletteSync(image, order) {
  // The quality of a returned image stays with its pixels.
  const quality = image !== null && typeof image === 'object' ? image.quality : undefined
  const result = remapPalette(image, order)
  if (typeof quality === 'number') result.quality = quality
  return result
}
