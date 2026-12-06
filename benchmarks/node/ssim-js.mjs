// @swc/anyformat-image against ssim.js 5 and 3.
//
// The results go to apps/docs/docs/guide/node/migrate-from-ssim-js.mdx.

import { createRequire } from 'node:module'

import { decodeSync, resizeSync, ssimSync } from '@swc/anyformat-image'
import { PNG } from 'pngjs'
import { ssim as ssim5 } from 'ssim.js'

import { ONE_THREAD, measure, readInput, report, runOneThread, versions } from './measure.mjs'

const require = createRequire(import.meta.url)
const ssim3 = require('ssim.js-3').default ?? require('ssim.js-3')

const FILE_A = readInput('astronaut-1920x1080.png')
const FILE_B = readInput('astronaut-1920x1080-jpeg30.png')
const A = PNG.sync.read(FILE_A)
const B = PNG.sync.read(FILE_B)

// The downsampling of the guide: the factor of ssim.js, with an area average.
function downsample(file) {
  const image = decodeSync(file)
  const factor = Math.round(Math.min(image.width, image.height) / 256)
  if (factor <= 1) return image
  return resizeSync(image, {
    width: Math.ceil(image.width / factor),
    height: Math.ceil(image.height / factor),
  })
}

const ANYFORMAT = {
  raw: () => ssimSync(A, B),
  files: () => ssimSync(FILE_A, FILE_B),
}

if (ONE_THREAD) {
  console.log(JSON.stringify(measure(ANYFORMAT)))
  process.exit(0)
}

versions('@swc/anyformat-image', 'ssim.js', 'ssim.js-3', 'pngjs')
const ours = ssimSync(FILE_A, FILE_B).ssim
const theirs = ssim5(A, B, { downsample: false }).mssim
console.log(`ssim ${ours.toFixed(4)}, ssim.js 5 with downsample: false ${theirs.toFixed(4)}`)
const single = runOneThread(import.meta.url)

const raw = measure({
  "ssim.js 3, ssim: 'fast', downsample: false": () => ssim3(A, B, { ssim: 'fast', downsample: false }),
  'ssim.js 5, downsample: false': () => ssim5(A, B, { downsample: false }),
  '@swc/anyformat-image': ANYFORMAT.raw,
})
report('Raw images, full resolution', {
  ...raw,
  '@swc/anyformat-image, one thread': single.raw,
})

const files = measure({
  'pngjs and ssim.js 5, downsample: false': () =>
    ssim5(PNG.sync.read(FILE_A), PNG.sync.read(FILE_B), { downsample: false }),
  '@swc/anyformat-image': ANYFORMAT.files,
})
report('Decode two PNG files, full resolution', {
  ...files,
  '@swc/anyformat-image, one thread': single.files,
})

report(
  'Decode two PNG files, downsampled to 480 × 270',
  measure({
    'pngjs and ssim.js 3, defaults': () => ssim3(PNG.sync.read(FILE_A), PNG.sync.read(FILE_B)),
    'pngjs and ssim.js 5, defaults': () => ssim5(PNG.sync.read(FILE_A), PNG.sync.read(FILE_B)),
    '@swc/anyformat-image, decode, resize, ssim': () => ssimSync(downsample(FILE_A), downsample(FILE_B)),
  }),
)
