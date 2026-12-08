// Checks that the results are identical to the npm packages that the API
// replaces: pngjs 7.0.0, and pixelmatch 8.0.0, 7.2.0, 6.0.0, and 5.3.0.

import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { test } from 'node:test'

import pixelmatch8 from 'pixelmatch'
import pixelmatch5 from 'pixelmatch-5'
import pixelmatch6 from 'pixelmatch-6'
import pixelmatch7 from 'pixelmatch-7'

import { compareImagesSync, decodeSync, encodeSync } from '../index.js'

const require = createRequire(import.meta.url)
const { PNG } = require('pngjs')

const pngsuite = new URL('../../../../crates/anyfiles_image/tests/fixtures/pngsuite/', import.meta.url)
const pixelmatchFixtures = new URL('./fixtures/pixelmatch/', import.meta.url)

// pngjs returns zero pixels for this file, which has no IDAT chunk. The
// decoder of this package reports an error.
const PNGJS_ACCEPTS_INVALID = new Set(['xdtn0g01.png'])

test('decodes PngSuite to the same pixels as pngjs', () => {
  let compared = 0
  for (const name of readdirSync(pngsuite).filter((file) => file.endsWith('.png'))) {
    const file = readFileSync(new URL(name, pngsuite))
    let expected
    try {
      expected = PNG.sync.read(file)
    } catch {
      assert.throws(() => decodeSync(file), name)
      continue
    }
    if (PNGJS_ACCEPTS_INVALID.has(name)) {
      assert.throws(() => decodeSync(file), { code: 'ERR_IMAGE_DECODE' }, name)
      continue
    }
    const actual = decodeSync(file)
    assert.equal(actual.width, expected.width, name)
    assert.equal(actual.height, expected.height, name)
    assert.ok(actual.data.equals(expected.data), name)
    assert.equal(actual.info.interlaced, expected.interlace, name)
    compared++
  }
  assert.equal(compared, 162)
})

// A deterministic pseudo-random number generator.
function random(seed) {
  let state = seed >>> 0
  return () => {
    state = (Math.imul(state, 1103515245) + 12345) >>> 0
    return state / 4294967296
  }
}

// Draws circles with anti-aliased edges. `alphaMode` 1 makes the circles
// semi-transparent, and 2 also makes the background semi-transparent.
function synthetic(rnd, width, height, shift, alphaMode, scene) {
  const data = new Uint8Array(width * height * 4)
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const pixel = [...scene.background, alphaMode === 2 ? Math.floor(rnd() * 256) : 255]
      for (const circle of scene.circles) {
        const distance = Math.hypot(x + shift - circle.x, y - circle.y) - circle.r
        const coverage = Math.max(0, Math.min(1, 0.5 - distance))
        if (coverage === 0) continue
        for (let k = 0; k < 3; k++) {
          pixel[k] = Math.round(pixel[k] * (1 - coverage) + circle.color[k] * coverage)
        }
        if (alphaMode) pixel[3] = Math.round(pixel[3] * (1 - coverage) + circle.alpha * coverage)
      }
      data.set(pixel, (y * width + x) * 4)
    }
  }
  return data
}

function syntheticPairs() {
  const rnd = random(7)
  const pairs = []
  for (let i = 0; i < 24; i++) {
    const width = 1 + Math.floor(rnd() * 64)
    const height = 1 + Math.floor(rnd() * 48)
    const byte = () => Math.floor(rnd() * 256)
    const scene = {
      background: [byte(), byte(), byte()],
      circles: Array.from({ length: 5 }, () => ({
        x: rnd() * width,
        y: rnd() * height,
        r: 2 + (rnd() * width) / 4,
        color: [byte(), byte(), byte()],
        alpha: byte(),
      })),
    }
    const alphaMode = i % 3
    const a = synthetic(rnd, width, height, 0, alphaMode, scene)
    const b = synthetic(rnd, width, height, i % 2 ? 0.6 : 0, alphaMode, scene)
    for (let k = 0; k < 10; k++) b[Math.floor(rnd() * b.length)] ^= 1 << Math.floor(rnd() * 8)
    pairs.push({ name: `synthetic ${i}`, width, height, a, b })
  }
  return pairs
}

function fixturePairs() {
  return [1, 3, 7].map((n) => {
    const a = PNG.sync.read(readFileSync(new URL(`${n}a.png`, pixelmatchFixtures)))
    const b = PNG.sync.read(readFileSync(new URL(`${n}b.png`, pixelmatchFixtures)))
    return { name: `fixture ${n}`, width: a.width, height: a.height, a: a.data, b: b.data }
  })
}

const VERSIONS = [
  ['pixelmatch8', pixelmatch8],
  ['pixelmatch7', pixelmatch7],
  ['pixelmatch6', pixelmatch6],
  // pixelmatch 5.3.0 has the same results as 6.0.0.
  ['pixelmatch6', pixelmatch5],
]

const OPTION_SETS = [
  {},
  { threshold: 0.05, includeAA: true, checkerboard: false, alpha: 0.5 },
  { threshold: 0, diffMask: true, alpha: 1, diffColorAlt: [0, 128, 255] },
  { threshold: 0.3, alpha: 0, aaColor: [1, 2, 3], diffColor: [4, 5, 6] },
]

test('compares images with the same results as pixelmatch', () => {
  const pairs = [...fixturePairs(), ...syntheticPairs()]
  let compared = 0
  for (const pair of pairs) {
    const a = { width: pair.width, height: pair.height, data: pair.a }
    const b = { width: pair.width, height: pair.height, data: pair.b }
    for (const [algorithm, pixelmatch] of VERSIONS) {
      for (const options of OPTION_SETS) {
        const expected = new Uint8Array(pair.a.length)
        const count = pixelmatch(pair.a, pair.b, expected, pair.width, pair.height, options)
        const result = compareImagesSync(a, b, { ...options, algorithm, diff: 'raw' })
        const label = `${pair.name} ${algorithm} ${JSON.stringify(options)}`
        assert.equal(result.diffPixels, count, label)
        assert.ok(result.diffImage.data.equals(expected), label)
        compared++
      }
    }
  }
  assert.equal(compared, 27 * VERSIONS.length * 4)
})

// The comparison skips identical rows and draws the gray background one
// row at a time. These large images have many rows with differences and
// anti-aliased edges, and many identical rows.
test('compares large images with the same results as pixelmatch', () => {
  const rnd = random(5)
  const width = 640
  const height = 360
  const byte = () => Math.floor(rnd() * 256)
  const scene = {
    background: [byte(), byte(), byte()],
    circles: Array.from({ length: 12 }, () => ({
      x: rnd() * width,
      y: rnd() * height,
      r: 10 + rnd() * 120,
      color: [byte(), byte(), byte()],
      alpha: byte(),
    })),
  }
  const pairs = [0, 1, 2].map((alphaMode) => {
    const a = synthetic(rnd, width, height, 0, alphaMode, scene)
    const b = synthetic(rnd, width, height, 0.4, alphaMode, scene)
    for (let k = 0; k < 2000; k++) b[Math.floor(rnd() * b.length)] ^= 1 << Math.floor(rnd() * 8)
    return { a, b }
  })
  const ignoreMask = new Uint8Array(width * height).map(() => (rnd() < 0.1 ? 1 : 0))
  for (const [index, { a, b }] of pairs.entries()) {
    for (const [algorithm, pixelmatch] of VERSIONS) {
      for (const options of [{}, { includeAA: true, diffMask: true, diffColorAlt: [0, 128, 255] }]) {
        const expected = new Uint8Array(a.length)
        const count = pixelmatch(a, b, expected, width, height, options)
        const result = compareImagesSync(
          { width, height, data: a },
          { width, height, data: b },
          { ...options, algorithm, diff: 'raw' },
        )
        const label = `pair ${index} ${algorithm} ${JSON.stringify(options)}`
        assert.equal(result.diffPixels, count, label)
        assert.ok(result.diffImage.data.equals(expected), label)
      }
    }
    const options = { windowSize: 9, ignoreMask }
    const expected = new Uint8Array(a.length)
    const windowed = pixelmatch8(a, b, expected, width, height, options)
    const result = compareImagesSync(
      { width, height, data: a },
      { width, height, data: b },
      { ...options, diff: 'raw' },
    )
    assert.equal(result.windowDiffPixels, windowed, `pair ${index} window`)
    assert.ok(result.diffImage.data.equals(expected), `pair ${index} window`)
  }
})

test('matches the windowed count and the ignore mask of pixelmatch 8', () => {
  const rnd = random(11)
  for (const pair of [...fixturePairs(), ...syntheticPairs()]) {
    const ignoreMask = new Uint8Array(pair.width * pair.height).map(() => (rnd() < 0.2 ? 1 : 0))
    for (const windowSize of [1, 3, 16, 1000]) {
      const options = { windowSize, ignoreMask }
      const expected = new Uint8Array(pair.a.length)
      const windowed = pixelmatch8(pair.a, pair.b, expected, pair.width, pair.height, options)
      const total = pixelmatch8(pair.a, pair.b, null, pair.width, pair.height, { ignoreMask })
      const result = compareImagesSync(
        { width: pair.width, height: pair.height, data: pair.a },
        { width: pair.width, height: pair.height, data: pair.b },
        { ...options, diff: 'raw' },
      )
      const label = `${pair.name} windowSize ${windowSize}`
      assert.equal(result.windowDiffPixels, windowed, label)
      assert.equal(result.diffPixels, total, label)
      assert.ok(result.diffImage.data.equals(expected), label)
    }
  }
})

test('encodes the result of pngjs PNG.sync.read', () => {
  const rnd = random(5)
  const png = new PNG({ width: 5, height: 3 })
  for (let i = 0; i < png.data.length; i++) png.data[i] = Math.floor(rnd() * 256)
  const read = PNG.sync.read(PNG.sync.write(png))
  assert.equal(read.palette, false)
  assert.ok(decodeSync(encodeSync(read, { format: 'png' })).data.equals(read.data))
  // For an indexed file, `palette` holds the colors and `data` holds RGBA.
  const indexed = PNG.sync.read(readFileSync(new URL('basn3p08.png', pngsuite)))
  assert.ok(Array.isArray(indexed.palette))
  assert.ok(decodeSync(encodeSync(indexed, { format: 'png' })).data.equals(indexed.data))
})

test('encodes png that decodes to the same pixels as pngjs output', () => {
  const rnd = random(3)
  const width = 23
  const height = 17
  const data = Buffer.alloc(width * height * 4)
  for (let i = 0; i < data.length; i++) data[i] = Math.floor(rnd() * 256)
  const image = { width, height, data }
  const pngjsColorTypes = { rgba: 6, rgb: 2, gray: 0, 'gray-alpha': 4 }
  for (const [colorType, pngjsColorType] of Object.entries(pngjsColorTypes)) {
    for (const background of [undefined, [10, 200, 30]]) {
      const ours = encodeSync(image, { format: 'png', colorType, background })
      const png = new PNG({ width, height })
      data.copy(png.data)
      const bgColor = background && { red: background[0], green: background[1], blue: background[2] }
      const theirs = PNG.sync.write(png, { colorType: pngjsColorType, bgColor })
      const label = `${colorType} ${background}`
      assert.ok(decodeSync(ours).data.equals(decodeSync(theirs).data), label)
      assert.ok(PNG.sync.read(ours).data.equals(PNG.sync.read(theirs).data), label)
    }
  }
})
