// @swc/anyformat-image against pngjs and pixelmatch.
//
// The results go to
// apps/docs/docs/guide/node/migrate-from-pngjs-and-pixelmatch.mdx.

import { compareImagesSync, decodeSync, encodeSync } from '@swc/anyformat-image'
import pixelmatch from 'pixelmatch'
import { PNG } from 'pngjs'

import { ONE_THREAD, measure, readInput, report, runOneThread, versions } from './measure.mjs'

// pngjs writes the input files, as in a program that uses pngjs today.
const FILE_A = PNG.sync.write(PNG.sync.read(readInput('screenshot-a.png')))
const FILE_B = PNG.sync.write(PNG.sync.read(readInput('screenshot-b.png')))
const A = PNG.sync.read(FILE_A)
const B = PNG.sync.read(FILE_B)
const { width, height } = A

const ANYFORMAT = {
  'compare raw': () => compareImagesSync(A, B, { threshold: 0.1, diff: 'raw' }),
  'decode two files, compare, encode': () =>
    compareImagesSync(FILE_A, FILE_B, { threshold: 0.1, diff: { format: 'png' } }),
}

if (ONE_THREAD) {
  console.log(JSON.stringify(measure(ANYFORMAT)))
  process.exit(0)
}

function compareWithPixelmatch() {
  const diff = new Uint8Array(width * height * 4)
  return pixelmatch(A.data, B.data, diff, width, height, { threshold: 0.1 })
}

function compareFilesWithPixelmatch() {
  const img1 = PNG.sync.read(FILE_A)
  const img2 = PNG.sync.read(FILE_B)
  const diff = new PNG({ width, height })
  pixelmatch(img1.data, img2.data, diff.data, width, height, { threshold: 0.1 })
  return PNG.sync.write(diff)
}

function check() {
  const diff = new Uint8Array(width * height * 4)
  const count = pixelmatch(A.data, B.data, diff, width, height, { threshold: 0.1 })
  const result = compareImagesSync(A, B, { threshold: 0.1, diff: 'raw' })
  if (result.diffPixels !== count || !Buffer.from(result.diffImage.data).equals(Buffer.from(diff))) {
    throw new Error('the results of pixelmatch and compareImagesSync are different')
  }
  console.log(`${count} different pixels; the diff images are identical`)
}

versions('@swc/anyformat-image', 'pngjs', 'pixelmatch')
check()
const single = runOneThread(import.meta.url)

report(
  'Decode PNG',
  measure({
    pngjs: () => PNG.sync.read(FILE_A),
    '@swc/anyformat-image': () => decodeSync(FILE_A),
  }),
)

report(
  "Encode PNG ('balanced')",
  measure({
    pngjs: () => PNG.sync.write(A),
    '@swc/anyformat-image': () => encodeSync(A, { format: 'png', compression: 'balanced' }),
  }),
)

const r = measure({
  pixelmatch: compareWithPixelmatch,
  'pngjs and pixelmatch': compareFilesWithPixelmatch,
  ...ANYFORMAT,
})
report('Compare raw images with a diff image', {
  pixelmatch: r.pixelmatch,
  '@swc/anyformat-image': r['compare raw'],
  '@swc/anyformat-image, one thread': single['compare raw'],
})
report('Decode two files, compare, encode the diff', {
  'pngjs and pixelmatch': r['pngjs and pixelmatch'],
  '@swc/anyformat-image': r['decode two files, compare, encode'],
  '@swc/anyformat-image, one thread': single['decode two files, compare, encode'],
})

// A file from the encoder of @swc/anyformat-image, decoded by both packages.
const balanced = encodeSync(A, { format: 'png', compression: 'balanced' })
report(
  "Decode the file of compression: 'balanced'",
  measure({
    pngjs: () => PNG.sync.read(balanced),
    '@swc/anyformat-image': () => decodeSync(balanced),
  }),
)

// The size and the encode time of each setting.
const encoders = {
  "compression: 'fastest'": { format: 'png', compression: 'fastest' },
  "compression: 'fast'": { format: 'png', compression: 'fast' },
  "compression: 'balanced'": { format: 'png', compression: 'balanced' },
  "compression: 'high'": { format: 'png', compression: 'high' },
}
const pngjsOptions = {
  'pngjs default (deflateLevel: 9, deflateStrategy: 3)': {},
  'pngjs deflateLevel: 1, deflateStrategy: 3': { deflateLevel: 1 },
  'pngjs deflateLevel: 1, deflateStrategy: 0': { deflateLevel: 1, deflateStrategy: 0 },
  'pngjs deflateLevel: 6, deflateStrategy: 0': { deflateLevel: 6, deflateStrategy: 0 },
  'pngjs deflateLevel: 9, deflateStrategy: 0': { deflateLevel: 9, deflateStrategy: 0 },
}
const cases = {
  ...Object.fromEntries(Object.entries(encoders).map(([name, o]) => [name, () => encodeSync(A, o)])),
  ...Object.fromEntries(Object.entries(pngjsOptions).map(([name, o]) => [name, () => PNG.sync.write(A, o)])),
}
const times = measure(cases)
console.log('\n### PNG encoder: size and time\n')
console.log('| Setting | Time (ms) | Size (KiB) |')
console.log('| ------- | --------- | ---------- |')
for (const [name, fn] of Object.entries(cases)) {
  const size = fn().length / 1024
  console.log(`| ${name} | ${times[name].toFixed(1)} | ${size.toFixed(0)} |`)
}
