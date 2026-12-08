// @swc/anyfiles-image against image-q 4.
//
// The results go to apps/docs/docs/guide/node/migrate-from-image-q.mdx.

import { extractPaletteSync, quantizeSync } from '@swc/anyfiles-image'
import * as iq from 'image-q'
import { PNG } from 'pngjs'

import { measure, readInput, report, versions } from './measure.mjs'

// pngjs decodes the photo, as in a program that uses image-q today. Both
// packages get the same raw RGBA pixels.
const IMAGE = PNG.sync.read(readInput('photo-1920x1080.png'))
const { width, height, data } = IMAGE

function points() {
  return iq.utils.PointContainer.fromUint8Array(data, width, height)
}

function quantizeWithImageQ(paletteOptions, imageOptions) {
  const container = points()
  const palette = iq.buildPaletteSync([container], paletteOptions)
  return iq.applyPaletteSync(container, palette, imageOptions).toUint8Array()
}

// The example of "Build a palette" in the guide.
const NEUQUANT = { paletteQuantization: 'neuquant', colorDistanceFormula: 'euclidean', colors: 128 }
const NEUQUANT_OURS = { preset: 'image-q', algorithm: 'neuquant', distance: 'euclidean', colors: 128 }

function rgba(palette) {
  return palette
    .getPointContainer()
    .getPointArray()
    .map((p) => [p.r, p.g, p.b, p.a].join())
    .join(';')
}

function check() {
  const defaults = quantizeSync(IMAGE, { preset: 'image-q', output: 'raw' })
  if (!Buffer.from(defaults.data).equals(Buffer.from(quantizeWithImageQ()))) {
    throw new Error('the pixels of the default quantization are different')
  }
  const nearest = quantizeSync(IMAGE, { preset: 'image-q', colors: 16, dither: 'none', output: 'raw' })
  const theirs = quantizeWithImageQ({ colors: 16 }, { imageQuantization: 'nearest' })
  if (!Buffer.from(nearest.data).equals(Buffer.from(theirs))) {
    throw new Error('the pixels of the quantization without dithering are different')
  }
  const neuquant = extractPaletteSync(IMAGE, NEUQUANT_OURS)
  if (neuquant.map((c) => c.rgba.join()).join(';') !== rgba(iq.buildPaletteSync([points()], NEUQUANT))) {
    throw new Error('the NeuQuant palettes are different')
  }
  console.log('the pixels and the palettes of image-q and @swc/anyfiles-image are equal')
}

versions('@swc/anyfiles-image', 'image-q', 'pngjs')
check()

// image-q takes seconds for one call, so use fewer runs and calls.
const SLOW = { runs: 3, minCalls: 3 }

report(
  'Wu, 256 colors, Floyd–Steinberg (the defaults of the basic API)',
  measure(
    {
      'image-q buildPaletteSync and applyPaletteSync': () => quantizeWithImageQ(),
      quantizeSync: () => quantizeSync(IMAGE, { preset: 'image-q', output: 'raw' }),
    },
    SLOW,
  ),
)

report(
  'Wu, 16 colors, no dithering',
  measure(
    {
      'image-q buildPaletteSync and applyPaletteSync': () =>
        quantizeWithImageQ({ colors: 16 }, { imageQuantization: 'nearest' }),
      quantizeSync: () => quantizeSync(IMAGE, { preset: 'image-q', colors: 16, dither: 'none', output: 'raw' }),
    },
    SLOW,
  ),
)

report(
  'Palette only, NeuQuant, 128 colors',
  measure(
    {
      'image-q buildPaletteSync': () => iq.buildPaletteSync([points()], NEUQUANT),
      extractPaletteSync: () => extractPaletteSync(IMAGE, NEUQUANT_OURS),
    },
    SLOW,
  ),
)
