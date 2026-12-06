// The expected values of the 'jimp' resize filter and of the `downscale` and
// `maxDimension` sample options (src/transform/jimp.rs and
// src/palette/sample.rs).
//
// Needs @jimp/custom, @jimp/types, and @jimp/plugin-resize 0.22.12 (the
// versions that @vibrant/image-node 4.0.4 uses):
//
//   npm install --ignore-scripts @jimp/custom@0.22.12 @jimp/types@0.22.12 @jimp/plugin-resize@0.22.12
//   NODE_PATH=$PWD/node_modules node jimp_resize.mjs
//
// Each line is `[kind, seed, width, height, ...] -> [w, h, fnv]`, where `fnv`
// is the 32-bit FNV-1a hash of the RGBA bytes of the result.

import { createRequire } from 'node:module'
import { testImage } from './test_image.mjs'
import { fnv1a } from './fnv.mjs'

const require = createRequire(import.meta.url)
const configure = require('@jimp/custom')
const types = require('@jimp/types')
const resize = require('@jimp/plugin-resize')
const Jimp = (configure.default || configure)({
  types: [types.default || types],
  plugins: [resize.default || resize],
})

function jimpImage(kind, seed, width, height) {
  const image = testImage(seed, width, height, kind)
  return new Jimp({ data: Buffer.from(image.data), width, height })
}

function result(image) {
  const { width, height, data } = image.bitmap
  return `${width}, ${height}, 0x${fnv1a(data).toString(16).padStart(8, '0')}`
}

// `Jimp.resize(w, h)` with integer sizes.
const sizes = [
  ['photo', 1, 37, 23, 12, 7],
  ['photo', 2, 37, 23, 37, 5],
  ['photo', 3, 37, 23, 5, 23],
  ['photo', 4, 13, 9, 40, 31],
  ['photo', 5, 13, 9, 40, 4],
  ['photo', 6, 13, 9, 3, 30],
  ['photo', 7, 13, 9, 13, 30],
  ['photo', 8, 13, 9, 40, 9],
  ['alpha', 9, 41, 29, 9, 6],
  ['alpha', 10, 41, 29, 41, 3],
  ['alpha', 11, 41, 29, 3, 29],
  ['alpha', 12, 10, 8, 33, 27],
  ['alpha', 13, 64, 48, 63, 47],
  ['few-colors', 14, 50, 50, 7, 7],
  ['photo', 15, 1, 1, 1, 3],
  ['photo', 16, 1, 1, 4, 1],
  ['alpha', 17, 5, 1, 1, 1],
  ['alpha', 18, 1, 7, 1, 2],
  ['photo', 19, 100, 3, 3, 100],
  ['alpha', 20, 300, 200, 61, 41],
]
console.log('// Jimp.resize(w, h)')
for (const [kind, seed, w, h, tw, th] of sizes) {
  const image = jimpImage(kind, seed, w, h)
  image.resize(tw, th)
  console.log(`('${kind}', ${seed}, ${w}, ${h}, ${tw}, ${th}) -> (${result(image)})`)
}

// node-vibrant 4 `ImageBase.scaleDown`, then `NodeImage.resize`.
function scaleDown(image, quality, maxDimension) {
  const width = image.bitmap.width
  const height = image.bitmap.height
  let ratio = 1
  if (maxDimension > 0) {
    const maxSide = Math.max(width, height)
    if (maxSide > maxDimension) ratio = maxDimension / maxSide
  } else {
    ratio = 1 / quality
  }
  if (ratio < 1) image.resize(width * ratio, height * ratio)
}

const scales = [
  ['photo', 21, 97, 61, 2, 0],
  ['photo', 22, 97, 61, 3, 0],
  ['photo', 23, 97, 61, 5, 0],
  ['photo', 24, 97, 61, 7.5, 0],
  ['alpha', 25, 97, 61, 2, 0],
  ['alpha', 26, 97, 61, 3, 0],
  ['alpha', 27, 97, 61, 5, 0],
  ['alpha', 28, 97, 61, 7.5, 0],
  ['few-colors', 29, 97, 61, 5, 0],
  ['photo', 30, 97, 61, 5, 10],
  ['photo', 31, 97, 61, 5, 50],
  ['alpha', 32, 61, 97, 5, 33],
  ['photo', 33, 97, 61, 5, 97],
  ['photo', 34, 9, 4, 5, 0],
  ['photo', 35, 2, 9, 7.5, 0],
  ['alpha', 36, 250, 170, 5, 0],
  ['alpha', 37, 250, 170, 1, 64],
]
console.log('// scaleDown(quality, maxDimension)')
for (const [kind, seed, w, h, quality, maxDimension] of scales) {
  const image = jimpImage(kind, seed, w, h)
  scaleDown(image, quality, maxDimension)
  console.log(`('${kind}', ${seed}, ${w}, ${h}, ${quality}, ${maxDimension}) -> (${result(image)})`)
}
