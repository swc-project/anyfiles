'use strict'

// Perceptual hash wrappers for @swc/anyfiles-image.

const binding = require('./binding.js')
const { BOOLEAN, NUMBER, STRING, invalidType, normalizeOptions, wrap } = require('@swc/anyfiles-utils')
const {
  DECODE_OPTIONS,
  MAX_BIN_BITS,
  MAX_HASH_IMAGE_SIZE,
  MAX_HASH_SIZE,
  MAX_U32,
  OP_HASH_DISTANCE,
  OP_HASH_IMAGE,
  call,
  encodeDecodeOptions,
  indexMap,
  invalidArgValue,
  normalizeImageInput,
  parseInteger,
  parseName,
} = require('./shared.js')

const HASH_ALGORITHMS = ['average_hash', 'phash', 'phash_simple', 'dhash', 'dhash_vertical', 'whash', 'colorhash']
const HASH_WAVELETS = ['haar', 'db4']
const HASH_ALGORITHM_INDEX = indexMap(HASH_ALGORITHMS)
const HASH_WAVELET_INDEX = indexMap(HASH_WAVELETS)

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
  if (typeof value === 'string') return [Buffer.from(value)]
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
  return [Buffer.from(hex), r, c, alg]
}

const checkHashes = (args) => {
  args[0] = normalizeHash('a', args[0])
  args[1] = normalizeHash('b', args[1])
  args.length = 2
}

function makeHash(raw) {
  return { algorithm: raw[0], rows: raw[1], columns: raw[2], hex: raw[3] }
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

module.exports.hashImage = wrap(callHash(true), true, checkHashImage)
module.exports.hashImageSync = wrap(callHash(false), false, checkHashImage)
module.exports.hashDistanceSync = wrap(call(OP_HASH_DISTANCE, false), false, checkHashes)
