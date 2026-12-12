'use strict'

// Resize, crop, and alpha bounds wrappers for @swc/anyfiles-image.

const { NUMBER, STRING, invalidType, normalizeOptions, wrap } = require('@swc/anyfiles-utils')
const {
  DECODE_OPTIONS,
  MAX_DIMENSION,
  OP_ALPHA_BOUNDS,
  OP_CROP,
  OP_RESIZE,
  OP_RESIZE_DIMENSIONS,
  OUTPUT,
  call,
  encodeDecodeOptions,
  encodeOutputField,
  indexMap,
  makeRawImage,
  makeRect,
  normalizeImageInput,
  normalizeRect,
  parseInteger,
  parseName,
} = require('./shared.js')

const RESIZE_FITS = ['fill', 'inside', 'outside']
const RESIZE_FILTERS = ['box', 'nearest', 'jimp']
const RESIZE_FIT_INDEX = indexMap(RESIZE_FITS)
const RESIZE_FILTER_INDEX = indexMap(RESIZE_FILTERS)

const SIZE_OPTIONS = { width: NUMBER, height: NUMBER, fit: STRING }
const RESIZE_OPTIONS = {
  ...SIZE_OPTIONS,
  filter: STRING,
  decode: DECODE_OPTIONS,
  output: OUTPUT,
}
const CROP_OPTIONS = { decode: DECODE_OPTIONS, output: OUTPUT }
const ALPHA_BOUNDS_OPTIONS = { minAlpha: NUMBER, decode: DECODE_OPTIONS }

function targetSize(copy) {
  const width = copy.width === undefined ? null : parseInteger('width', copy.width, 1, MAX_DIMENSION)
  const height = copy.height === undefined ? null : parseInteger('height', copy.height, 1, MAX_DIMENSION)
  const fit = copy.fit === undefined ? 0 : parseName('fit', copy.fit, RESIZE_FITS, RESIZE_FIT_INDEX)
  return [width, height, fit]
}

const plan = call(OP_RESIZE_DIMENSIONS, false)
module.exports.resizeDimensions = function resizeDimensions(sourceWidth, sourceHeight, options) {
  const w = parseInteger('sourceWidth', sourceWidth, 1, MAX_DIMENSION)
  const h = parseInteger('sourceHeight', sourceHeight, 1, MAX_DIMENSION)
  const copy = normalizeOptions(options, SIZE_OPTIONS, 'options') ?? {}
  return plan(w, h, ...targetSize(copy))
}

const checkResize = (args) => {
  const input = normalizeImageInput('image', args[0])
  const options = args[1]
  if (options === undefined || options === null) throw invalidType('"options" argument', 'an object', options)
  const copy = normalizeOptions(options, RESIZE_OPTIONS, 'options')
  const [width, height, fit] = targetSize(copy)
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

function makeTransformResult(raw) {
  return Array.isArray(raw) ? makeRawImage(raw) : raw
}

module.exports.resize = wrap(call(OP_RESIZE, true, makeTransformResult), true, checkResize)
module.exports.resizeSync = wrap(call(OP_RESIZE, false, makeTransformResult), false, checkResize)
module.exports.crop = wrap(call(OP_CROP, true, makeTransformResult), true, checkCrop)
module.exports.cropSync = wrap(call(OP_CROP, false, makeTransformResult), false, checkCrop)
module.exports.alphaBounds = wrap(call(OP_ALPHA_BOUNDS, true, makeRect), true, checkAlphaBounds)
module.exports.alphaBoundsSync = wrap(call(OP_ALPHA_BOUNDS, false, makeRect), false, checkAlphaBounds)
