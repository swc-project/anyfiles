'use strict'

const binding = require('./binding.js')
const {
  BOOLEAN, STRING, STRINGS, isUint8Array, invalidType, normalizeOptions, toPath,
} = require('@swc/anyfiles-utils')

const integer = { name: 'an integer', test: Number.isInteger }
const integers = { name: 'an array of integers', test: v => Array.isArray(v) && v.every(Number.isInteger) }
const face = { name: 'an index or PostScript name', test: v => typeof v === 'string' || Number.isInteger(v) }
const ranges = {
  name: 'an array of Unicode range pairs',
  test: v => Array.isArray(v) && v.every(pair => Array.isArray(pair) && pair.length === 2 && pair.every(integer.test)),
}
const unpairedSurrogate = /\p{Surrogate}/u
const schemas = {
  open: {},
  faces: { language: STRING },
  coverage: { face, cmap: STRING },
  planCoverage: { face, cmap: STRING, text: STRING },
  glyphs: { face, cmap: STRING, text: STRING, resolveVariations: BOOLEAN },
  info: { face, language: STRING, featureLanguage: STRING, featureScript: STRING, includePalettes: BOOLEAN },
  convert: { face, format: STRING, collection: BOOLEAN, woff2Quality: integer },
  subset: {
    woff2Quality: integer,
    face, cmap: STRING, text: STRING, format: STRING, ranges, glyphIds: integers, glyphNames: STRINGS,
    features: STRINGS, scripts: STRINGS, dropTables: STRINGS, nameIds: integers, nameLanguageIds: integers,
    allGlyphs: BOOLEAN, legacyNames: BOOLEAN, hinting: BOOLEAN, layoutClosure: BOOLEAN,
    bidiClosure: BOOLEAN, retainGlyphIds: BOOLEAN, retainGlyphNames: BOOLEAN, notdefOutline: BOOLEAN,
    downgradeCff2: BOOLEAN, updateInstanceNames: BOOLEAN, allVariationSequences: BOOLEAN,
    missingGlyph: STRING, missingUnicode: STRING,
    axes: { name: 'an object', test: v => v !== null && typeof v === 'object' && !Array.isArray(v) },
  },
}

function invalidValue(message) {
  const error = new RangeError(message)
  error.code = 'ERR_INVALID_ARG_VALUE'
  return error
}

function prepare(source, operation, options) {
  if (typeof source === 'string' || source instanceof URL) source = toPath(source, binding)
  else if (source instanceof ArrayBuffer) source = new Uint8Array(source)
  if (isUint8Array(source)) {
    if (source.byteLength > 256 * 1024 * 1024) {
      const error = new RangeError('font exceeds the size limit')
      error.code = 'ERR_FONT_LIMIT'
      throw error
    }
  } else if (typeof source !== 'string' && !(source instanceof binding.FontFile && operation !== 'open')) {
    throw invalidType('"source" argument', 'a font input', source)
  }
  const copy = normalizeOptions(options, schemas[operation], 'options') ?? {}
  if (operation === 'convert' && copy.format === undefined) throw invalidType('"options.format" property', 'a string', undefined)
  if (copy.woff2Quality !== undefined && (copy.woff2Quality < 0 || copy.woff2Quality > 11)) {
    throw invalidValue('woff2Quality must be from 0 to 11')
  }
  if (copy.collection !== undefined) {
    if (copy.face !== undefined) throw invalidValue('choose collection or face, not both')
    if (!copy.collection) copy.face = 0
    delete copy.collection
  }
  if (copy.text !== undefined && unpairedSurrogate.test(copy.text)) throw invalidValue('text contains an unpaired surrogate')
  if (typeof copy.face === 'number' && (!Number.isSafeInteger(copy.face) || copy.face < 0)) throw invalidValue('invalid face index')
  if (operation === 'planCoverage' && copy.text === undefined) throw invalidType('"options.text" property', 'a string', undefined)
  if (copy.axes) {
    const axes = Object.create(null)
    for (const [tag, axis] of Object.entries(copy.axes)) {
      if (typeof axis === 'number') {
        if (!Number.isFinite(axis)) throw invalidValue('axis coordinates must be finite')
        axes[tag] = axis
      } else {
        if (axis === null || typeof axis !== 'object' || Array.isArray(axis)) {
          throw invalidType('axis setting', 'a number or an axis range', axis)
        }
        const range = {}
        for (const key of Object.keys(axis)) {
          if (!['min', 'max', 'default'].includes(key)) throw invalidValue('unknown axis range property')
          const n = axis[key]
          if (typeof n !== 'number') throw invalidType('axis coordinate', 'a number', n)
          if (!Number.isFinite(n)) throw invalidValue('axis coordinates must be finite')
          range[key] = n
        }
        axes[tag] = range
      }
    }
    copy.axes = axes
  }
  return [source, JSON.stringify({ operation, options: copy })]
}

function decode(result, operation) {
  if (typeof result !== 'string') return result
  if (operation !== 'info') return JSON.parse(result)
  // Keep the decimal digits until BigInt reads them. Quotes inside JSON
  // string values are escaped, so they cannot match this key pattern.
  const quoted = result.replace(/"(created|modified)":(-?\d+)/g, '"$1":"$2"')
  return JSON.parse(quoted, (key, value) => {
    if ((key === 'created' || key === 'modified') && typeof value === 'string') return BigInt(value)
    return value
  })
}

function operation(name, sync) {
  if (sync) return (source, options) => decode(binding.processFontSync(...prepare(source, name, options)), name)
  return async (source, options) => decode(await binding.processFont(...prepare(source, name, options)), name)
}

module.exports = { operation }
