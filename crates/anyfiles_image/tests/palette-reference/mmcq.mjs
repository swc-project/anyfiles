// Expected values of the MMCQ tests in `src/palette/algorithm/mmcq.rs` and
// of the colorthief swatch tests in `src/palette/swatch/colorthief.rs`.
//
// The script needs these packages. Install them with
// `npm install --ignore-scripts` in a temporary directory, and run the script
// with `NODE_PATH` set to its `node_modules`:
//
// - colorthief@3.5.0
// - @lokesh.dhakar/quantize@1.4.0
// - quantize-1.3.0@npm:@lokesh.dhakar/quantize@1.3.0
// - quantize-1.2.0@github:lokesh/quantize#f572abd (a package whose main file
//   is the built `index.js` of that commit)
// - @vibrant/quantizer-mmcq@4.0.4
// - vibrant-mmcq-3@npm:@vibrant/quantizer-mmcq@3.2.1-alpha.1
//
// `node mmcq.mjs` prints the Rust constants of `mmcq.rs`, and
// `node mmcq.mjs swatches` prints those of `swatch/colorthief.rs`. The
// script also checks that the packages of a variant agree, and prints a
// `MISMATCH` line when they do not. The Python variant is in `mmcq.py`.

import { createRequire } from 'node:module'
import { testImage } from './test_image.mjs'

const require = createRequire(import.meta.url)
const { extractPalette, classifySwatches, rgbToOklch } = require('colorthief/internals')
const { MmcqQuantizer } = require('colorthief/internals')
const { createColor } = require('colorthief')
const quantize14 = require('@lokesh.dhakar/quantize')
const quantize13 = require('quantize-1.3.0')
const quantize12 = require('quantize-1.2.0')
const { MMCQ: vibrant4 } = require('@vibrant/quantizer-mmcq')
const vibrant3 = require('vibrant-mmcq-3').default

/** The images of the tests, the same as `IMAGES` in `mmcq.rs`. */
const IMAGES = {
  photo: testImage(1, 97, 61, 'photo'),
  few: testImage(2, 50, 40, 'few-colors'),
  alpha: testImage(3, 64, 64, 'alpha'),
  large: testImage(4, 300, 200, 'photo'),
}

/** The pixels of `createPixelArray` of colorthief 3.5. */
function samples(image, step, minAlpha, white) {
  const out = []
  const n = image.width * image.height
  for (let i = 0; i < n; i += step) {
    const o = i * 4
    const [r, g, b, a] = image.data.subarray(o, o + 4)
    if (a < minAlpha) continue
    if (r > white && g > white && b > white) continue
    out.push([r, g, b])
  }
  return out
}

/** The cases of the tests, the same as `case_pixels` in `mmcq.rs`. */
const CASES = {
  'photo-all': samples(IMAGES.photo, 1, 0, 255),
  'photo-ct': samples(IMAGES.photo, 10, 125, 250),
  'few-all': samples(IMAGES.few, 1, 0, 255),
  'few-ct': samples(IMAGES.few, 10, 125, 250),
  'alpha-ct': samples(IMAGES.alpha, 1, 125, 250),
  'large-ct': samples(IMAGES.large, 10, 125, 250),
  'large-all': samples(IMAGES.large, 1, 0, 255),
  'two-images': [...samples(IMAGES.photo, 10, 125, 250), ...samples(IMAGES.few, 1, 0, 255)],
  'one-pixel': [[10, 200, 30]],
  'one-color': Array.from({ length: 50 }, () => [255, 0, 128]),
  'three-colors': Array.from({ length: 30 }, (_, i) => [[0, 0, 0], [250, 250, 250], [7, 100, 255]][i % 3]),
  'top-cell': Array.from({ length: 40 }, (_, i) => [i % 2 ? 255 : 248, (i * 37) % 256, (i * 91) % 256]),
}

const COLORS = [2, 5, 10, 16, 64, 256]

/** FNV-1a of r, g, b, and the population (4 bytes, little endian) of each color. */
function hash(palette) {
  let h = 0x811c9dc5
  const add = (byte) => {
    h ^= byte & 255
    h = Math.imul(h, 0x01000193) >>> 0
  }
  for (const [r, g, b, p] of palette) {
    add(r)
    add(g)
    add(b)
    for (let i = 0; i < 4; i++) add(Math.floor(p / 2 ** (8 * i)))
  }
  return h >>> 0
}

const clamp = (v) => Math.min(255, Math.max(0, v))
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b)

function colorthief3(pixels, colors, colorSpace) {
  const data = new Uint8Array(pixels.length * 4)
  pixels.forEach(([r, g, b], i) => data.set([r, g, b, 255], i * 4))
  const opts = {
    colorCount: colors,
    quality: 1,
    ignoreWhite: false,
    whiteThreshold: 255,
    alphaThreshold: 0,
    minSaturation: 0,
    colorSpace,
    gamut: 'srgb',
  }
  const result = extractPalette(data, pixels.length, 1, opts, new MmcqQuantizer())
  return result.map((c) => {
    const { r, g, b } = c.rgb()
    return [r, g, b, c.population]
  })
}

function fromCmap(cmap, pixels) {
  if (!cmap) return []
  const palette = cmap.palette()
  if (!cmap.vboxes) {
    // quantize 1.4.0 `SimpleColorMap`: count the pixels of each color.
    return palette.map((c) => [...c, pixels.filter((p) => same(p, c)).length])
  }
  const counts = cmap.vboxes.map((vb) => vb.vbox.count())
  return palette.map((c, i) => [...c, counts[i]])
}

function vibrant(mmcq, pixels, colors) {
  const data = new Uint8Array(pixels.length * 4)
  pixels.forEach(([r, g, b], i) => data.set([r, g, b, 255], i * 4))
  return mmcq(data, { colorCount: colors }).map((s) => [...s.rgb, s.population])
}

function check(label, a, b) {
  if (!same(a, b)) console.log(`// MISMATCH ${label}: ${JSON.stringify(a)} != ${JSON.stringify(b)}`)
}

function palettes() {
  console.log('// variant, case, colors, number of colors, hash')
  for (const [name, pixels] of Object.entries(CASES)) {
    for (const colors of COLORS) {
      const label = `${name} ${colors}`
      const rgb = colorthief3(pixels, colors, 'rgb')
      check(`quantize 1.4.0 ${label}`, fromCmap(quantize14(pixels, colors), pixels), rgb)
      const oklch = colorthief3(pixels, colors, 'oklch')
      const legacy = fromCmap(quantize12(pixels, colors), pixels)
      check(`quantize 1.3.0 ${label}`, fromCmap(quantize13(pixels, colors), pixels), legacy)
      const vib = vibrant(vibrant4, pixels, colors)
      check(`node-vibrant 3.2 ${label}`, vibrant(vibrant3, pixels, colors), vib)
      for (const [variant, palette] of [
        ['colorthief', rgb],
        ['colorthief-oklch', oklch],
        ['colorthief-legacy', legacy],
        ['node-vibrant', vib],
      ]) {
        if (palette.some(([r, g, b]) => [r, g, b].some((v) => v !== clamp(v)))) {
          console.log(`// ${variant} ${label}: a channel outside 0 to 255 is clamped`)
        }
        const clamped = palette.map(([r, g, b, p]) => [clamp(r), clamp(g), clamp(b), p])
        const hex = '0x' + hash(clamped).toString(16).padStart(8, '0')
        console.log(`("${variant}", "${name}", ${colors}, ${palette.length}, ${hex}),`)
      }
    }
  }
  // Whole palettes of a few cases, for readable failures.
  console.log('// photo-ct with 5 colors')
  for (const [variant, palette] of [
    ['colorthief', colorthief3(CASES['photo-ct'], 5, 'rgb')],
    ['colorthief-oklch', colorthief3(CASES['photo-ct'], 5, 'oklch')],
    ['colorthief-legacy', fromCmap(quantize12(CASES['photo-ct'], 5), CASES['photo-ct'])],
    ['node-vibrant', vibrant(vibrant4, CASES['photo-ct'], 5)],
  ]) {
    console.log(`// ${variant}: ${JSON.stringify(palette)}`)
  }
}

const ROLES = ['Vibrant', 'DarkVibrant', 'LightVibrant', 'Muted', 'DarkMuted', 'LightMuted']

function printSwatches(label, palette) {
  const map = classifySwatches(palette)
  const roles = ROLES.map((role) => {
    const swatch = map[role]
    if (!swatch) return 'None'
    const index = palette.indexOf(swatch.color)
    const { r, g, b } = swatch.color.rgb()
    const dark = swatch.titleTextColor.hex() === '#ffffff'
    if (swatch.bodyTextColor.hex() !== swatch.titleTextColor.hex()) console.log('// MISMATCH text colors')
    return `Some((${index}, [${r}, ${g}, ${b}], ${dark}))`
  })
  console.log(`// ${label}`)
  console.log(`[${roles.join(', ')}],`)
}

function swatches() {
  console.log('// (palette index, [r, g, b], white text) of each role in SwatchRole::ALL order')
  for (const name of ['photo-ct', 'large-ct', 'large-all', 'two-images', 'few-all']) {
    const pixels = CASES[name]
    const data = new Uint8Array(pixels.length * 4)
    pixels.forEach(([r, g, b], i) => data.set([r, g, b, 255], i * 4))
    const opts = {
      colorCount: 16,
      quality: 1,
      ignoreWhite: false,
      whiteThreshold: 255,
      alphaThreshold: 0,
      minSaturation: 0,
      colorSpace: 'oklch',
      gamut: 'srgb',
    }
    printSwatches(`${name}, 16 OKLCH colors`, extractPalette(data, pixels.length, 1, opts, new MmcqQuantizer()))
  }
  // Hand-made palettes, the same as `HAND_PALETTES` in `colorthief.rs`.
  const hand = {
    'equal colors': [
      [200, 40, 40, 10],
      [200, 40, 40, 10],
      [200, 40, 40, 10],
      [30, 30, 120, 5],
    ],
    'zero populations': [
      [255, 0, 0, 0],
      [0, 128, 0, 0],
      [240, 240, 250, 0],
      [20, 20, 20, 0],
    ],
    grays: [
      [0, 0, 0, 3],
      [128, 128, 128, 2],
      [255, 255, 255, 1],
    ],
    empty: [],
  }
  for (const [name, colors] of Object.entries(hand)) {
    printSwatches(name, colors.map(([r, g, b, p]) => createColor(r, g, b, p)))
  }
  // Values of the OKLCH conversion and the luminance for the unit tests.
  for (const [r, g, b] of [[0, 0, 0], [255, 255, 255], [200, 40, 40], [30, 30, 120], [10, 200, 30]]) {
    const { l, c, h } = rgbToOklch(r, g, b)
    console.log(`// oklch(${r}, ${g}, ${b}) = [${l}, ${c}, ${h}]`)
  }
}

if (process.argv[2] === 'swatches') swatches()
else palettes()
