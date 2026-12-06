// The expected values of the end-to-end tests in `src/palette/api.rs`.
// Needs node-vibrant 4.0.4, image-q 4.0.0, gifenc 1.0.3, and pngjs 6:
//
//   npm install --ignore-scripts node-vibrant@4.0.4 image-q@4.0.0 gifenc@1.0.3 pngjs@6
//   NODE_PATH=$PWD/node_modules node api.mjs
import { createRequire } from 'node:module'
import { testImage } from './test_image.mjs'

const require = createRequire(`${process.env.NODE_PATH}/`)
const { PNG } = require('pngjs')
const { Vibrant } = require('node-vibrant/node')
const iq = require('image-q')
const gifenc = require('gifenc')

function fnv(bytes) {
  let h = 0x811c9dc5
  for (const b of bytes) {
    h ^= b
    h = Math.imul(h, 0x01000193) >>> 0
  }
  return h
}

// node-vibrant `Vibrant.from(png).getPalette()`.
const photo = testImage(7, 120, 90, 'photo')
const png = new PNG({ width: photo.width, height: photo.height })
png.data = Buffer.from(photo.data)
const swatches = await Vibrant.from(PNG.sync.write(png)).getPalette()
for (const [role, swatch] of Object.entries(swatches)) {
  console.log(role, swatch ? `${swatch.rgb.join(',')} ${swatch.population}` : 'null')
}

// image-q: Wu with 16 colors, EuclideanBT709, Floyd-Steinberg.
const alpha = testImage(11, 64, 48, 'alpha')
const pc = iq.utils.PointContainer.fromUint8Array(alpha.data, alpha.width, alpha.height)
const options = { colorDistanceFormula: 'euclidean-bt709' }
const palette = iq.buildPaletteSync([pc], { ...options, colors: 16, paletteQuantization: 'wuquant' })
const out = iq.applyPaletteSync(pc, palette, { ...options, imageQuantization: 'floyd-steinberg' })
const colors = palette.getPointContainer().getPointArray()
console.log('image-q', fnv(out.toUint8Array()), colors.map((p) => [p.r, p.g, p.b, p.a].join(',')).join(' '))

// gifenc `quantize(data, 32)`.
const photo2 = testImage(12, 64, 48, 'photo')
console.log('gifenc', gifenc.quantize(photo2.data, 32).map((c) => c.join(',')).join(' '))
