'use strict'

// The public entry point of @swc/anyfiles-audio.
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
const OP_READ_AUDIO_INFO = 4
const OP_READ_AUDIO_INFO_FILE = 5

const DEFAULT_MAX_TAG_BYTES = 64 * 1024 * 1024
const PICTURE_MODES = ['none', 'info', 'data']
const DURATION_MODES = ['fast', 'exact']

function indexMap(names) {
  const map = new Map()
  for (let i = 0; i < names.length; i++) map.set(names[i], i)
  return map
}

const PICTURE_MODE_INDEX = indexMap(PICTURE_MODES)
const DURATION_MODE_INDEX = indexMap(DURATION_MODES)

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
        writeTags: (bits & 2) !== 0,
      })
    }),
)
const FORMAT_INDEX = indexMap(formatSupport.map((entry) => entry.format))

function invalidArgValue(message) {
  const error = new Error(message)
  error.code = 'ERR_INVALID_ARG_VALUE'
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

const READ_INFO_OPTIONS = {
  formats: STRINGS,
  tags: BOOLEAN,
  pictures: STRING,
  duration: STRING,
  maxTagBytes: NUMBER,
}

function encodeReadInfoOptions(copy) {
  if (!copy) return null
  let formats = null
  if (copy.formats !== undefined) {
    formats = copy.formats.map((name) => {
      const code = FORMAT_INDEX.get(name)
      if (code === undefined) throw invalidArgValue(`unknown audio format "${name}"`)
      return code
    })
  }
  const tags = copy.tags === undefined ? true : copy.tags
  const pictures =
    copy.pictures === undefined
      ? 1
      : parseName('options.pictures', copy.pictures, PICTURE_MODES, PICTURE_MODE_INDEX)
  const duration =
    copy.duration === undefined
      ? 0
      : parseName('options.duration', copy.duration, DURATION_MODES, DURATION_MODE_INDEX)
  let maxTagBytes = DEFAULT_MAX_TAG_BYTES
  if (copy.maxTagBytes !== undefined) {
    if (!Number.isInteger(copy.maxTagBytes) || copy.maxTagBytes < 0 || copy.maxTagBytes > Number.MAX_SAFE_INTEGER) {
      throw invalidArgValue(`options.maxTagBytes must be a non-negative integer, not ${copy.maxTagBytes}`)
    }
    maxTagBytes = copy.maxTagBytes
  }
  return [formats, tags, pictures, duration, maxTagBytes]
}

const checkData = (args) => {
  if (!isUint8Array(args[0])) {
    throw invalidType('"data" argument', 'a Uint8Array, for example a Buffer', args[0])
  }
  args.length = 1
}
const checkPath = (args) => {
  args[0] = toPath(args[0], binding)
  args.length = 1
}
const checkReadInfo = (args) => {
  if (!isUint8Array(args[0])) {
    throw invalidType('"data" argument', 'a Uint8Array, for example a Buffer', args[0])
  }
  args[1] = encodeReadInfoOptions(normalizeOptions(args[1], READ_INFO_OPTIONS, 'options'))
  args.length = 2
}
const checkReadInfoFile = (args) => {
  args[0] = toPath(args[0], binding)
  args[1] = encodeReadInfoOptions(normalizeOptions(args[1], READ_INFO_OPTIONS, 'options'))
  args.length = 2
}

function makeDetected(index) {
  if (index === null) return null
  const entry = formatSupport[index]
  return { format: entry.format, mimeType: entry.mimeType }
}

function makeAudioInfo(raw) {
  const entry = formatSupport[raw[0]]
  const c = raw[9]
  const common = {
    title: c[0],
    artist: c[1],
    album: c[2],
    albumArtist: c[3],
    trackNumber: c[4],
    trackTotal: c[5],
    discNumber: c[6],
    discTotal: c[7],
    date: c[8],
    year: c[9],
    genre: c[10],
    composer: c[11],
    comment: c[12],
    lyrics: c[13],
    compilation: c[14],
    bpm: c[15],
    isrc: c[16],
    copyright: c[17],
    publisher: c[18],
    encoder: c[19],
  }
  const tags = {}
  for (const [key, values] of raw[10]) {
    tags[key] = values
  }
  const pictures = raw[11].map((p) => ({
    pictureType: p[0],
    mimeType: p[1],
    description: p[2],
    size: p[3],
    data: p[4],
  }))
  const tagBlocks = raw[12].map((b) => ({
    kind: b[0],
    version: b[1],
    entries: b[2].map((e) => ({ key: e[0], values: e[1] })),
  }))
  const info = {
    format: entry.format,
    mimeType: entry.mimeType,
    codec: raw[1],
    duration: raw[2],
    durationExact: raw[3],
    sampleFrames: raw[4],
    sampleRate: raw[5],
    channels: raw[6],
    bitsPerSample: raw[7],
    bitrate: raw[8],
    common,
    tags,
    pictures,
    tagBlocks,
  }
  const details = raw[13]
  if (details !== null) {
    if (details[0] === 0) {
      info.mpegVersion = details[1]
      info.layer = details[2]
      info.channelMode = details[3]
      info.vbrHeader = details[4]
      info.encoder = details[5]
    } else {
      info.md5 = details[1]
    }
  }
  return info
}

function call(op, isAsync, convert) {
  if (isAsync) {
    return (...args) => binding.invoke(op, true, args).then(convert)
  }
  return (...args) => convert(binding.invoke(op, false, args))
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
module.exports.DEFAULT_MAX_TAG_BYTES = DEFAULT_MAX_TAG_BYTES

module.exports.readAudioInfo = wrap(call(OP_READ_AUDIO_INFO, true, makeAudioInfo), true, checkReadInfo)
module.exports.readAudioInfoSync = wrap(call(OP_READ_AUDIO_INFO, false, makeAudioInfo), false, checkReadInfo)
module.exports.readAudioInfoFile = wrap(call(OP_READ_AUDIO_INFO_FILE, true, makeAudioInfo), true, checkReadInfoFile)
module.exports.readAudioInfoFileSync = wrap(
  call(OP_READ_AUDIO_INFO_FILE, false, makeAudioInfo),
  false,
  checkReadInfoFile,
)
