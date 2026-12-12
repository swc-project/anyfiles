'use strict'

// Image comparison (pixelmatch) and SSIM wrappers for @swc/anyfiles-image.

const { BOOLEAN, NUMBER, STRING, normalizeOptions, wrap } = require('@swc/anyfiles-utils')
const {
  COLOR,
  DECODE_OPTIONS,
  ENCODE_OPTIONS,
  FORMAT_REQUIRED,
  MAX_U32,
  OP_COMPARE_IMAGES,
  OP_SSIM,
  PIXEL_MASK,
  call,
  encodeDecodeOptions,
  encodeEncodeOptions,
  indexMap,
  invalidArgValue,
  makeRawImage,
  makeRect,
  normalizeCompareInput,
  parseColor,
  parseName,
  toUint8Array,
} = require('./shared.js')

const COMPARE_ALGORITHMS = ['pixelmatch8', 'pixelmatch7', 'pixelmatch6']
const COMPARE_ALGORITHM_INDEX = indexMap(COMPARE_ALGORITHMS)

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

module.exports.compareImages = wrap(call(OP_COMPARE_IMAGES, true, makeCompareResult), true, checkCompare)
module.exports.compareImagesSync = wrap(call(OP_COMPARE_IMAGES, false, makeCompareResult), false, checkCompare)
module.exports.ssim = wrap(call(OP_SSIM, true, makeSsimResult), true, checkSsim)
module.exports.ssimSync = wrap(call(OP_SSIM, false, makeSsimResult), false, checkSsim)
