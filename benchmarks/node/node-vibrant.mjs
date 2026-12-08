// @swc/anyfiles-image against node-vibrant 4.
//
// The results go to apps/docs/docs/guide/node/migrate-from-node-vibrant.mdx.

import { extractSwatches, extractSwatchesSync } from '@swc/anyfiles-image'
import { Vibrant } from 'node-vibrant/node'

import { measureAsync, readInput, report, versions } from './measure.mjs'

// For a PNG file, node-vibrant and @swc/anyfiles-image use the same pixels.
const FILE = readInput('photo-1920x1080.png')

const ROLES = ['Vibrant', 'DarkVibrant', 'LightVibrant', 'Muted', 'DarkMuted', 'LightMuted']

function describe(swatch) {
  if (!swatch) return null
  return [swatch.hex, swatch.population, swatch.titleTextColor, swatch.bodyTextColor].join()
}

async function check() {
  const theirs = await Vibrant.from(FILE).getPalette()
  const ours = extractSwatchesSync(FILE)
  for (const role of ROLES) {
    if (describe(theirs[role]) !== describe(ours[role])) {
      throw new Error(`the ${role} swatches are different`)
    }
  }
  console.log('the swatches of node-vibrant and extractSwatches are equal')
}

versions('@swc/anyfiles-image', 'node-vibrant')
await check()

report(
  'Swatches of a PNG file',
  await measureAsync({
    'node-vibrant getPalette': () => Vibrant.from(FILE).getPalette(),
    extractSwatches: () => extractSwatches(FILE),
    extractSwatchesSync: () => extractSwatchesSync(FILE),
  }),
)
