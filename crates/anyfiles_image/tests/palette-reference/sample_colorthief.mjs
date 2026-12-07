// The expected values of the region fraction and of the `step` and filter
// sample options (src/palette/sample.rs), from colorthief 3.5.0
// (`validateRegion`, `regionToPixelRect`, and `createPixelArray`).
//
//   npm install --ignore-scripts colorthief@3.5.0
//   NODE_PATH=$PWD/node_modules node sample_colorthief.mjs
//
// The script calls `getPaletteSync` with an `ImageData` and a quantizer that
// records the pixels that it gets: the pixels that the region, `quality`,
// and the filters keep, in order. When the kept pixels have 20 or fewer
// colors, colorthief does not call the quantizer; the script then prints the
// colors in first-seen order with their counts.
//
// Each line is `case -> (count, fnv)` with the 32-bit FNV-1a hash of the r,
// g, and b bytes of the kept pixels, `case -> few [[r, g, b, count], ...]`,
// or `case -> error`.

import { createRequire } from 'node:module'
import { testImage } from './test_image.mjs'
import { fnv1a } from './fnv.mjs'

const require = createRequire(import.meta.url)
globalThis.ImageData = class ImageData {
  constructor(data, width, height) {
    this.data = data
    this.width = width
    this.height = height
    this.colorSpace = 'srgb'
  }
}
const { getPaletteSync } = await import(require.resolve('colorthief').replace(/index\.cjs$/, 'index.js'))

function run(kind, seed, width, height, options) {
  const image = testImage(seed, width, height, kind)
  let captured = null
  const quantizer = {
    init: async () => {},
    quantize(pixels) {
      captured = pixels
      return []
    },
  }
  let palette
  try {
    palette = getPaletteSync(new ImageData(image.data, width, height), {
      colorCount: 20,
      colorSpace: 'rgb',
      quantizer,
      ...options,
    })
  } catch (error) {
    return 'error'
  }
  if (captured) {
    return `(${captured.length}, 0x${fnv1a(captured.flat()).toString(16).padStart(8, '0')})`
  }
  return `few ${JSON.stringify((palette ?? []).map((c) => [...c.array(), c.population]))}`
}

const all = { ignoreWhite: false, alphaThreshold: 0, quality: 1 }
const regions = [
  ['photo', 1, 37, 23, { x: 0, y: 0, width: 1, height: 1 }],
  ['photo', 2, 37, 23, { x: 0.1, y: 0.2, width: 0.5, height: 0.5 }],
  ['photo', 3, 37, 23, { x: 0.5, y: 0.5, width: 1, height: 1 }],
  ['photo', 4, 37, 23, { x: 0.99, y: 0.99, width: 0.5, height: 0.5 }],
  ['photo', 5, 37, 23, { x: 1 / 3, y: 1 / 3, width: 1 / 3, height: 1 / 3 }],
  ['photo', 6, 37, 23, { x: 0.013, y: 0.021, width: 0.0001, height: 0.0001 }],
  ['photo', 7, 40, 20, { x: 0.0125, y: 0.025, width: 0.4375, height: 0.175 }],
  ['photo', 8, 40, 20, { x: 0.3875, y: 0.475, width: 0.6125, height: 0.525 }],
  ['photo', 9, 1, 1, { x: 0.7, y: 0.2, width: 0.1, height: 0.1 }],
  ['alpha', 10, 64, 48, { x: 0.25, y: 0.125, width: 0.6, height: 0.8 }],
  ['photo', 11, 37, 23, { x: 1, y: 0, width: 0.5, height: 0.5 }],
  ['photo', 12, 37, 23, { x: 0, y: 1, width: 0.5, height: 0.5 }],
  ['photo', 13, 37, 23, { x: 0, y: 0, width: 0, height: 0.5 }],
  ['photo', 14, 37, 23, { x: -0.1, y: 0, width: 0.5, height: 0.5 }],
  ['photo', 15, 37, 23, { x: 0, y: 0, width: 1.5, height: 0.5 }],
  ['photo', 16, 37, 23, { x: NaN, y: 0, width: 0.5, height: 0.5 }],
  ['photo', 17, 37, 23, { x: 0, y: 0, width: Infinity, height: 0.5 }],
]
console.log('// region')
for (const [kind, seed, w, h, region] of regions) {
  console.log(`('${kind}', ${seed}, ${w}, ${h}, ${JSON.stringify(region)}) -> ${run(kind, seed, w, h, { ...all, region })}`)
}

const filters = [
  ['photo', 21, 50, 40, { quality: 1, ignoreWhite: false, alphaThreshold: 0 }],
  ['photo', 22, 50, 40, { quality: 10, ignoreWhite: false, alphaThreshold: 0 }],
  ['photo', 23, 50, 40, { quality: 7, ignoreWhite: true, whiteThreshold: 200, alphaThreshold: 0 }],
  ['photo', 24, 50, 40, { quality: 1, ignoreWhite: true, whiteThreshold: 0, alphaThreshold: 0 }],
  ['photo', 25, 50, 40, { quality: 3, ignoreWhite: false, alphaThreshold: 0, minSaturation: 0.5 }],
  ['photo', 26, 50, 40, { quality: 1, ignoreWhite: false, alphaThreshold: 0, minSaturation: 1 }],
  ['photo', 27, 50, 40, { quality: 1, ignoreWhite: false, alphaThreshold: 0, minSaturation: 0.2 }],
  ['alpha', 28, 50, 40, { quality: 1, ignoreWhite: false, alphaThreshold: 125 }],
  ['alpha', 29, 50, 40, { quality: 1, ignoreWhite: false, alphaThreshold: 128 }],
  ['alpha', 30, 50, 40, { quality: 1, ignoreWhite: false, alphaThreshold: 255 }],
  ['alpha', 31, 50, 40, { quality: 2, ignoreWhite: false, alphaThreshold: 256 }],
  ['alpha', 32, 50, 40, { quality: 10, ignoreWhite: true, whiteThreshold: 250, alphaThreshold: 125 }],
  ['alpha', 33, 50, 40, { quality: 4, ignoreWhite: true, whiteThreshold: 100, alphaThreshold: 64, minSaturation: 0.3 }],
  ['few-colors', 34, 50, 40, { quality: 10, ignoreWhite: true, whiteThreshold: 250, alphaThreshold: 125 }],
  ['few-colors', 35, 50, 40, { quality: 1, ignoreWhite: false, alphaThreshold: 0, minSaturation: 0.6 }],
  ['photo', 36, 1, 1, { quality: 1, ignoreWhite: false, alphaThreshold: 0 }],
  ['photo', 37, 3, 2, { quality: 4, ignoreWhite: false, alphaThreshold: 0 }],
  ['alpha', 38, 50, 40, { quality: 3, ignoreWhite: false, alphaThreshold: 125, region: { x: 0.2, y: 0.1, width: 0.5, height: 0.7 } }],
]
console.log('// filters')
for (const [kind, seed, w, h, options] of filters) {
  console.log(`('${kind}', ${seed}, ${w}, ${h}, ${JSON.stringify(options)}) -> ${run(kind, seed, w, h, options)}`)
}
