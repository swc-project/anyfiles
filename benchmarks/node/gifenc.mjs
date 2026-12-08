// @swc/anyfiles-image against the color tools of gifenc.
//
// The results go to apps/docs/docs/guide/node/migrate-from-gifenc.mdx.

import { applyPaletteSync, extractPaletteSync, quantize, quantizeSync } from '@swc/anyfiles-image'
import gifenc from 'gifenc'
import { PNG } from 'pngjs'

import { measure, measureAsync, readInput, report, versions } from './measure.mjs'

// gifenc is a CommonJS module in Node.js, so it has no named exports.
const { applyPalette, quantize: quantizePalette } = gifenc

// One 1920 × 1080 frame. Both packages get the same raw RGBA pixels.
const FRAME = PNG.sync.read(readInput('photo-1920x1080.png'))
const { width, height, data } = FRAME
const PALETTE = quantizePalette(data, 256)

// Eight frames for the parallel case. Each frame is a copy, so that no call
// reads a buffer that another call reads.
const FRAMES = Array.from({ length: 8 }, () => ({ width, height, data: Buffer.from(data) }))

function check() {
  const ours = extractPaletteSync(FRAME, { preset: 'gifenc' }).map((c) => c.rgb)
  if (JSON.stringify(ours) !== JSON.stringify(PALETTE)) {
    throw new Error('the palettes are different')
  }
  // The remap of gifenc uses bins, so the indices differ for some pixels.
  // See "The remap" in the guide.
  const theirs = applyPalette(data, PALETTE)
  const indices = quantizeSync(FRAME, { preset: 'gifenc' }).data
  let different = 0
  for (let i = 0; i < theirs.length; i++) if (theirs[i] !== indices[i]) different++
  console.log(`the palettes are equal; ${different} of ${theirs.length} indices are different`)
}

versions('@swc/anyfiles-image', 'gifenc', 'pngjs')
check()

report(
  'Build a palette of 256 colors',
  measure({
    'gifenc quantize': () => quantizePalette(data, 256),
    extractPaletteSync: () => extractPaletteSync(FRAME, { preset: 'gifenc' }),
  }),
)

report(
  'Map the pixels to a palette of 256 colors',
  measure({
    'gifenc applyPalette': () => applyPalette(data, PALETTE),
    applyPaletteSync: () => applyPaletteSync(FRAME, PALETTE),
  }),
)

report(
  'Build a palette and map the pixels',
  measure({
    'gifenc quantize and applyPalette': () => applyPalette(data, quantizePalette(data, 256)),
    quantizeSync: () => quantizeSync(FRAME, { preset: 'gifenc' }),
  }),
)

report(
  'Build a palette and map the pixels of 8 frames',
  await measureAsync({
    'gifenc, one frame after the other': () => {
      for (const frame of FRAMES) applyPalette(frame.data, quantizePalette(frame.data, 256))
    },
    'quantize, Promise.all': () => Promise.all(FRAMES.map((frame) => quantize(frame, { preset: 'gifenc' }))),
  }),
)
