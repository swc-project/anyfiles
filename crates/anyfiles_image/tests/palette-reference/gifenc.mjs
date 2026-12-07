// Prints the reference cases of the 'pnn' algorithm with gifenc 1.0.3.
//
// Run: `npm install --ignore-scripts gifenc@1.0.3` in a temporary directory,
// then `NODE_PATH=<dir>/node_modules node gifenc.mjs`.
// The output is Rust source for the `CASES` constant of
// `src/palette/algorithm/pnn.rs`. gifenc gives no populations, so the cases
// have population 0.

import { createRequire } from 'node:module'
import { fnv, hex, images } from './imageq.mjs'

const require = createRequire(import.meta.url)
const { quantize } = require('gifenc')

function emit(option, spec, colors, alpha) {
  const imgs = images(spec, alpha)
  const data = new Uint8Array(imgs.reduce((n, i) => n + i.data.length, 0))
  let offset = 0
  for (const image of imgs) {
    data.set(image.data, offset)
    offset += image.data.length
  }
  const opts = { useSqrt: false, format: alpha ? 'rgba4444' : 'rgb565' }
  for (const part of option.split(',')) {
    const [name, value] = part.split('=')
    if (name === 'rgb565' || name === 'rgb444') {
      if (!alpha) opts.format = name
    } else if (name === 'sqrt') opts.useSqrt = true
    else if (name === '1bit') opts.oneBitAlpha = Number(value)
    else if (name === 'clear') opts.clearAlphaThreshold = Number(value)
    else if (name === 'color') opts.clearAlphaColor = Number(value)
    else throw new Error(`unknown option ${name}`)
  }
  const palette = quantize(data, colors, opts).map((c) => (c.length === 4 ? c : [...c, 255]))
  console.log(
    `        Case { option: ${JSON.stringify(option)}, images: ${JSON.stringify(spec)}, colors: ${colors}, alpha: ${alpha}, distance: "euclidean", len: ${palette.length}, hash: ${hex(fnv(palette.flat()))}, population: 0 },`,
  )
}

const SPECS = [
  'photo:1:1x1',
  'few-colors:2:3x2',
  'photo:3:40x30',
  'alpha:4:40x30',
  'few-colors:5:64x64',
  'photo:6:150x100',
  'alpha:7:150x100',
  'photo:8:40x30+alpha:9:20x50',
]
const COLORS = [1, 2, 16, 256, 5000]

for (const spec of SPECS) {
  for (const colors of COLORS) {
    for (const option of ['rgb565,sqrt', 'rgb565', 'rgb444,sqrt', 'rgb444'])
      emit(option, spec, colors, false)
    for (const option of [
      'rgb565,sqrt',
      'rgb565',
      'rgb565,sqrt,1bit=127',
      'rgb565,sqrt,1bit=200,clear=100,color=255',
      'rgb565,clear=100',
    ]) {
      emit(option, spec, colors, true)
    }
  }
}
// The square-root rule: `colors^2 / bins` around 0.022.
for (const colors of [3, 4, 5, 6, 8, 10, 12, 14])
  emit('rgb565,sqrt', 'photo:12:200x150', colors, false)
