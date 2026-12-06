// The expected values of the `posterize` sample option
// (src/palette/sample.rs), from gifenc 1.0.3 `prequantize`.
//
//   npm install --ignore-scripts gifenc@1.0.3
//   NODE_PATH=$PWD/node_modules node posterize_gifenc.mjs
//
// gifenc does not clamp a value that rounds above 255, so the cases use steps
// that divide 255 (the Rust tests check the clamp separately). gifenc reads
// `oneBitAlpha: 0` as off, so the cases do not use 0.
//
// Each line is `case -> fnv`, the 32-bit FNV-1a hash of the RGBA bytes.

import { createRequire } from 'node:module'
import { testImage } from './test_image.mjs'
import { fnv1a } from './fnv.mjs'

const require = createRequire(import.meta.url)
const { prequantize } = require('gifenc')

const cases = [
  ['photo', 1, 40, 30, { roundRGB: 5, roundAlpha: 1, oneBitAlpha: null }],
  ['alpha', 2, 40, 30, { roundRGB: 5, roundAlpha: 5, oneBitAlpha: null }],
  ['alpha', 3, 40, 30, { roundRGB: 17, roundAlpha: 85, oneBitAlpha: null }],
  ['alpha', 4, 40, 30, { roundRGB: 1, roundAlpha: 1, oneBitAlpha: true }],
  ['alpha', 5, 40, 30, { roundRGB: 51, roundAlpha: 15, oneBitAlpha: 64 }],
  ['alpha', 6, 40, 30, { roundRGB: 3, roundAlpha: 51, oneBitAlpha: 200 }],
  ['alpha', 7, 40, 30, { roundRGB: 255, roundAlpha: 255, oneBitAlpha: null }],
]
for (const [kind, seed, w, h, options] of cases) {
  const image = testImage(seed, w, h, kind)
  prequantize(image.data, options)
  console.log(`('${kind}', ${seed}, ${w}, ${h}, ${JSON.stringify(options)}) -> 0x${fnv1a(image.data).toString(16).padStart(8, '0')}`)
}
