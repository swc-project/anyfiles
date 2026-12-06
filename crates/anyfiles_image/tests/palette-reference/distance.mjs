// The expected values of the tests in `src/palette/distance.rs`: image-q
// 4.0.0 `calculateRaw` of every formula on deterministic color pairs.
//
// Run with Node.js 18 or later after `npm install --ignore-scripts
// image-q@4.0.0` in a temporary directory, with `NODE_PATH` set to its
// `node_modules`:
//
//   NODE_PATH=/tmp/x/node_modules node distance.mjs
//
// `node distance.mjs dump <count>` prints every pair and every result as the
// hexadecimal bits of the f64 values, one pair for each line.

import { createRequire } from 'node:module'
import { xorshift } from './test_image.mjs'

const require = createRequire(import.meta.url)
const iq = require('image-q')

export const FORMULAS = {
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

/**
 * Returns `count` color pairs `[r1, g1, b1, a1, r2, g2, b2, a2]`. The kinds
 * repeat: integers, fractions from -25 to 275, grays, and near colors that
 * can be out of range. `src/palette/distance.rs` makes the same pairs.
 */
export function pairs(seed, count) {
  const next = xorshift(seed)
  const byte = () => next() & 255
  const fraction = () => (next() % 30001) / 100 - 25
  const result = []
  for (let i = 0; i < count; i++) {
    let p
    switch (i % 4) {
      case 0:
        p = Array.from({ length: 8 }, byte)
        break
      case 1:
        p = Array.from({ length: 8 }, fraction)
        break
      case 2: {
        const v1 = byte()
        const a1 = byte()
        const v2 = byte()
        const a2 = byte()
        p = [v1, v1, v1, a1, v2, v2, v2, a2]
        break
      }
      default: {
        const c = Array.from({ length: 4 }, byte)
        p = [...c, ...c.map((v) => v + (next() % 7) - 3)]
      }
    }
    result.push(p)
  }
  return result
}

const bitsView = new DataView(new ArrayBuffer(8))

export function bits(value) {
  bitsView.setFloat64(0, value)
  return bitsView.getBigUint64(0)
}

/** FNV-1a 64 over the bits of the values. */
export function hash(values) {
  let h = 0xcbf29ce484222325n
  for (const value of values) {
    let b = bits(value)
    for (let i = 0; i < 8; i++) {
      h ^= b & 0xffn
      h = (h * 0x100000001b3n) & 0xffffffffffffffffn
      b >>= 8n
    }
  }
  return h
}

function raw(calculator, p) {
  return calculator.calculateRaw(p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7])
}

if (import.meta.url === `file://${process.argv[1]}`) {
  if (process.argv[2] === 'dump') {
    const count = Number(process.argv[3])
    const calculators = Object.values(FORMULAS).map((C) => new C())
    for (const p of pairs(7, count)) {
      const values = [...p, ...calculators.map((c) => raw(c, p))]
      console.log(values.map((v) => bits(v).toString(16)).join(' '))
    }
  } else {
    // The hash of the 4000 results of each formula, and for 'ciede2000' (not
    // bit-exact in Rust) also the sum and the first values.
    const list = pairs(1, 4000)
    for (const [name, C] of Object.entries(FORMULAS)) {
      const c = new C()
      const values = list.map((p) => raw(c, p))
      const max = c.calculateRaw(255, 255, 255, 255, 0, 0, 0, 0)
      console.log(`("${name}", 0x${hash(values).toString(16).padStart(16, '0')}, ${max}),`)
      if (name === 'ciede2000') {
        console.log(`sum ${values.reduce((a, b) => a + b, 0)}`)
        console.log(`first [${values.slice(0, 8).join(', ')}]`)
      }
    }
  }
}
