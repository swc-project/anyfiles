// The expected values of the tests in `src/palette/remap.rs`: the palette
// index of each pixel after image-q 4.0.0 `NearestColor`,
// `ErrorDiffusionArray`, and `ErrorDiffusionRiemersma`.
//
// Run with Node.js 18 or later after `npm install --ignore-scripts
// image-q@4.0.0` in a temporary directory, with `NODE_PATH` set to its
// `node_modules`:
//
//   NODE_PATH=/tmp/x/node_modules node remap.mjs
//
// It prints `EXPECTED` of `remap.rs`: a hash for each case of `cases`, in
// order. `cases` in `remap.rs` makes the same list. The hash is FNV-1a 32
// over the indices as 4-byte little-endian values. `node remap.mjs verbose`
// also prints each case to stderr. image-q returns colors, not
// indices: the index of a pixel is the lowest palette index of its color.

import { createRequire } from 'node:module'
import { testImage, xorshift } from './test_image.mjs'

const require = createRequire(import.meta.url)
const iq = require('image-q')

const DISTANCES = {
  euclidean: iq.distance.Euclidean,
  'euclidean-bt709': iq.distance.EuclideanBT709,
  'euclidean-bt709-noalpha': iq.distance.EuclideanBT709NoAlpha,
  manhattan: iq.distance.Manhattan,
  'manhattan-bt709': iq.distance.ManhattanBT709,
  'manhattan-nommyde': iq.distance.ManhattanNommyde,
  'cie94-textiles': iq.distance.CIE94Textiles,
  'cie94-graphic-arts': iq.distance.CIE94GraphicArts,
  ciede2000: iq.distance.CIEDE2000,
  'color-metric': iq.distance.CMetric,
  pngquant: iq.distance.PNGQuant,
}

const KERNELS = {
  'floyd-steinberg': iq.image.ErrorDiffusionArrayKernel.FloydSteinberg,
  'false-floyd-steinberg': iq.image.ErrorDiffusionArrayKernel.FalseFloydSteinberg,
  stucki: iq.image.ErrorDiffusionArrayKernel.Stucki,
  atkinson: iq.image.ErrorDiffusionArrayKernel.Atkinson,
  jarvis: iq.image.ErrorDiffusionArrayKernel.Jarvis,
  burkes: iq.image.ErrorDiffusionArrayKernel.Burkes,
  sierra: iq.image.ErrorDiffusionArrayKernel.Sierra,
  'two-sierra': iq.image.ErrorDiffusionArrayKernel.TwoSierra,
  'sierra-lite': iq.image.ErrorDiffusionArrayKernel.SierraLite,
}

/** The test palettes, the same as `test_palette` in `remap.rs`. */
export function testPalette(name) {
  switch (name) {
    case 'one':
      return [[90, 140, 30, 255]]
    case 'two':
      return [
        [20, 30, 40, 255],
        [230, 220, 200, 128],
      ]
    case 'web': {
      // Pillow's WEB palette: 10 black entries, then the 6x6x6 cube.
      const colors = []
      for (let i = 0; i < 10; i++) colors.push([0, 0, 0, 255])
      for (let i = 0; i < 216; i++) {
        colors.push([(i % 6) * 51, (Math.floor(i / 6) % 6) * 51, Math.floor(i / 36) * 51, 255])
      }
      return colors
    }
    default: {
      // 'random16' and 'random256': random colors with alpha 255, 200,
      // 128, 64, or 0; the last color repeats the color 5.
      const count = name === 'random16' ? 16 : 256
      const next = xorshift(count)
      const colors = []
      for (let i = 0; i < count; i++) {
        const v = next()
        const a = [255, 200, 128, 64, 0][next() % 5]
        colors.push([v & 255, (v >>> 8) & 255, (v >>> 16) & 255, a])
      }
      colors[count - 1] = colors[5].slice()
      return colors
    }
  }
}

function fnv1a32(indices) {
  let h = 0x811c9dc5
  for (const index of indices) {
    for (let k = 0; k < 4; k++) {
      h ^= (index >>> (8 * k)) & 255
      h = Math.imul(h, 0x01000193) >>> 0
    }
  }
  return h
}

/** Runs image-q and returns the palette index of each pixel. */
export function remap(image, colors, distance, kernel, options) {
  const container = iq.utils.PointContainer.fromUint8Array(
    new Uint8Array(image.data),
    image.width,
    image.height,
  )
  const palette = new iq.utils.Palette()
  for (const [r, g, b, a] of colors) palette.add(iq.utils.Point.createByRGBA(r, g, b, a))
  const calculator = new DISTANCES[distance]()
  let quantizer
  if (kernel === 'none') {
    quantizer = new iq.image.NearestColor(calculator)
  } else if (kernel === 'riemersma') {
    quantizer = new iq.image.ErrorDiffusionRiemersma(calculator, options.queueSize, options.propagation)
  } else {
    quantizer = new iq.image.ErrorDiffusionArray(
      calculator,
      KERNELS[kernel],
      options.serpentine,
      options.minDistance,
      options.gimpError,
    )
  }
  const result = quantizer.quantizeSync(container, palette).toUint32Array()
  const first = new Map()
  colors.forEach(([r, g, b, a], i) => {
    const key = ((a << 24) | (b << 16) | (g << 8) | r) >>> 0
    if (!first.has(key)) first.set(key, i)
  })
  return Array.from(result, (key) => first.get(key))
}

const DEFAULTS = { serpentine: true, minDistance: 0, gimpError: false, queueSize: 16, propagation: 1 }

/** `[kind, seed, width, height, palette, distance, kernel, options]` */
function cases() {
  const list = []
  const images = [
    ['photo', 1, 40, 30],
    ['alpha', 2, 40, 30],
  ]
  const add = (image, palette, distance, kernel, options = {}) =>
    list.push([...image, palette, distance, kernel, { ...DEFAULTS, ...options }])
  for (const image of images) {
    // Every kernel with every palette, and serpentine off.
    for (const kernel of ['none', ...Object.keys(KERNELS), 'riemersma']) {
      for (const palette of ['two', 'random16', 'web', 'random256']) {
        add(image, palette, 'euclidean', kernel)
      }
      if (kernel !== 'none' && kernel !== 'riemersma') {
        add(image, 'random16', 'euclidean', kernel, { serpentine: false })
      }
    }
    // Every distance with 'none', Floyd–Steinberg, and Riemersma.
    for (const distance of Object.keys(DISTANCES)) {
      for (const palette of ['two', 'random16', 'random256']) {
        for (const kernel of ['none', 'floyd-steinberg', 'riemersma']) {
          if (distance !== 'euclidean') add(image, palette, distance, kernel)
        }
      }
    }
    // minDistance and gimpError.
    for (const kernel of ['floyd-steinberg', 'stucki', 'atkinson']) {
      for (const distance of ['euclidean', 'ciede2000', 'manhattan']) {
        add(image, 'random16', distance, kernel, { minDistance: 0.05 })
        add(image, 'random16', distance, kernel, { minDistance: 0.2 })
        add(image, 'random16', distance, kernel, { gimpError: true })
        add(image, 'web', distance, kernel, { gimpError: true, serpentine: false, minDistance: 0.02 })
      }
    }
    // The Riemersma options.
    for (const [queueSize, propagation] of [
      [2, 1],
      [4, 0.5],
      [5, 1],
      [32, 1],
      [16, 0],
      [16, 2],
      [100, 0.25],
    ]) {
      add(image, 'random16', 'euclidean', 'riemersma', { queueSize, propagation })
      add(image, 'web', 'pngquant', 'riemersma', { queueSize, propagation })
    }
  }
  // Tiny and narrow images, and one color.
  for (const [w, h] of [
    [1, 1],
    [3, 1],
    [1, 5],
    [2, 2],
    [70, 9],
    [9, 70],
    [33, 1],
  ]) {
    for (const kernel of ['none', 'floyd-steinberg', 'jarvis', 'riemersma']) {
      add(['photo', 3, w, h], 'random16', 'euclidean', kernel)
      add(['alpha', 4, w, h], 'one', 'euclidean', kernel)
    }
  }
  return list
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const list = cases()
  const hashes = []
  for (const [kind, seed, width, height, palette, distance, kernel, options] of list) {
    const image = testImage(seed, width, height, kind)
    const indices = remap(image, testPalette(palette), distance, kernel, options)
    hashes.push(`0x${fnv1a32(indices).toString(16).padStart(8, '0')}`)
    if (process.argv[2] === 'verbose') {
      console.error(kind, seed, width, height, palette, distance, kernel, JSON.stringify(options), hashes.at(-1))
    }
  }
  console.log(`const EXPECTED: [u32; ${hashes.length}] = [`)
  for (let i = 0; i < hashes.length; i += 8) console.log(`    ${hashes.slice(i, i + 8).join(', ')},`)
  console.log('];')
}
