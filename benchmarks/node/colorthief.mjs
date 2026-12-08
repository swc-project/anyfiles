// @swc/anyfiles-image against colorthief 3.
//
// The results go to apps/docs/docs/guide/node/migrate-from-colorthief.mdx.

import { extractPalette, extractPaletteSync } from '@swc/anyfiles-image'
import { getColor, getPalette } from 'colorthief'

import { measureAsync, readInput, report, versions } from './measure.mjs'

// colorthief 3 decodes this file with sharp to the same pixels as
// @swc/anyfiles-image, so the palettes are equal. See "Decoders" in the guide.
const FILE = readInput('photo-1920x1080.png')

async function check() {
  for (const colors of [5, 10]) {
    const theirs = await getPalette(FILE, { colorCount: colors })
    const ours = extractPaletteSync(FILE, { preset: 'colorthief3', colors })
    if (theirs.map((c) => c.hex()).join() !== ours.map((c) => c.hex).join()) {
      throw new Error(`the palettes of ${colors} colors are different`)
    }
  }
  console.log('the palettes of colorthief and extractPalette are equal')
}

versions('@swc/anyfiles-image', 'colorthief', 'sharp')
await check()

report(
  'Dominant color of a PNG file',
  await measureAsync({
    'colorthief getColor': () => getColor(FILE),
    extractPalette: () => extractPalette(FILE, { preset: 'colorthief3', colors: 5 }),
    extractPaletteSync: () => extractPaletteSync(FILE, { preset: 'colorthief3', colors: 5 }),
  }),
)

report(
  'Palette of 10 colors of a PNG file',
  await measureAsync({
    'colorthief getPalette': () => getPalette(FILE, { colorCount: 10 }),
    extractPalette: () => extractPalette(FILE, { preset: 'colorthief3', colors: 10 }),
    extractPaletteSync: () => extractPaletteSync(FILE, { preset: 'colorthief3', colors: 10 }),
  }),
)
