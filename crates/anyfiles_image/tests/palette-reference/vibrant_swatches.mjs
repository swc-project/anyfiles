// Expected values of the tests in `src/palette/swatch/vibrant.rs`.
//
// Needs node-vibrant 4.0.4 (`@vibrant/generator-default`, `@vibrant/color`,
// and `@vibrant/quantizer-mmcq` 4.0.4). Run it with Node.js 18 or later:
//
//   npm install --ignore-scripts node-vibrant@4.0.4
//   NODE_PATH=$PWD/node_modules node vibrant_swatches.mjs
//
// The script runs the default generator of node-vibrant directly on palettes
// of `Swatch` objects and prints the Rust constant `CASES`: each palette as a
// flat list of `r, g, b, population`, and each role as
// `(r, g, b, [h, s, l], population, proportion, title, body, derived)`.
// The channels follow the rule of the design: `trunc(r)`, `trunc(g)`, and
// `trunc(2^24 + b) - 2^24`, clamped to 0 to 255. The script checks that this
// rule gives node-vibrant's `hex` when the channels are in range.

import { createRequire } from 'node:module'
import { testImage } from './test_image.mjs'

const require = createRequire(import.meta.url)
const { DefaultGenerator, DefaultOpts } = require('@vibrant/generator-default')
const { Swatch } = require('@vibrant/color')
const { MMCQ } = require('@vibrant/quantizer-mmcq')

// The key order of node-vibrant 4 and of `SwatchRole::ALL`.
const ROLES = ['Vibrant', 'DarkVibrant', 'LightVibrant', 'Muted', 'DarkMuted', 'LightMuted']

const TWO_24 = 2 ** 24
const clamp = (v) => (Number.isNaN(v) ? 0 : Math.min(255, Math.max(0, v)))

function num(x) {
  if (Number.isNaN(x)) return 'f64::NAN'
  if (x === Infinity) return 'f64::INFINITY'
  if (x === -Infinity) return 'f64::NEG_INFINITY'
  if (Object.is(x, -0)) return '-0.0'
  const s = String(x)
  return /[.e]/.test(s) ? s.replace(/e\+?/, 'e') : `${s}.0`
}

const RUST_NAMES = {
  targetDarkLuma: 'target_dark_luma',
  maxDarkLuma: 'max_dark_luma',
  minLightLuma: 'min_light_luma',
  targetLightLuma: 'target_light_luma',
  minNormalLuma: 'min_normal_luma',
  targetNormalLuma: 'target_normal_luma',
  maxNormalLuma: 'max_normal_luma',
  targetMutesSaturation: 'target_mutes_saturation',
  maxMutesSaturation: 'max_mutes_saturation',
  targetVibrantSaturation: 'target_vibrant_saturation',
  minVibrantSaturation: 'min_vibrant_saturation',
  weightSaturation: 'weight_saturation',
  weightLuma: 'weight_luma',
  weightPopulation: 'weight_population',
}

function targetsExpr(opts) {
  const fields = Object.entries(RUST_NAMES)
    .filter(([key]) => opts && opts[key] !== DefaultOpts[key])
    .map(([key, name]) => `${name}: ${num(opts[key])}, `)
  if (fields.length === 0) return 'DEFAULT_TARGETS'
  if (fields.length === Object.keys(RUST_NAMES).length) return `SwatchTargets { ${fields.join('').slice(0, -2)} }`
  return `SwatchTargets { ${fields.join('')}..DEFAULT_TARGETS }`
}

console.log('#[rustfmt::skip]')
console.log('const CASES: &[Case] = &[')

function run(name, palette, opts) {
  const swatches = palette.map(([r, g, b, p]) => new Swatch([r, g, b], p))
  const result = DefaultGenerator(swatches, opts)
  const total = palette.reduce((sum, [, , , p]) => sum + p, 0)
  const lines = []
  for (const role of ROLES) {
    const s = result[role]
    if (!s) {
      lines.push('None')
      continue
    }
    const r = clamp(Math.trunc(s.r))
    const g = clamp(Math.trunc(s.g))
    const b = clamp(Math.trunc(TWO_24 + s.b) - TWO_24)
    const inRange = [s.r, s.g, s.b].every((v) => v >= 0 && v < 256)
    if (inRange) {
      const hex = '#' + [r, g, b].map((v) => v.toString(16).padStart(2, '0')).join('')
      if (hex !== s.hex) throw new Error(`${name} ${role}: ${hex} != ${s.hex}`)
    }
    const derived = !swatches.includes(s)
    const [h, sat, l] = s.hsl
    const proportion = total === 0 ? 0 : s.population / total
    lines.push(
      `Some((${r}, ${g}, ${b}, [${num(h * 360)}, ${num(sat)}, ${num(l)}], ${num(s.population)}, ${num(proportion)}, "${s.titleTextColor}", "${s.bodyTextColor}", ${derived}))`,
    )
  }
  const rows = []
  for (let i = 0; i < palette.length; i += 4) {
    rows.push(palette.slice(i, i + 4).map((c) => c.map(num).join(', ')).join(',  '))
  }
  console.log('    Case {')
  console.log(`        name: "${name}",`)
  console.log(`        targets: ${targetsExpr(opts)},`)
  console.log('        palette: &[')
  for (const row of rows) console.log(`            ${row},`)
  console.log('        ],')
  console.log('        expected: [')
  for (const line of lines) console.log(`            ${line},`)
  console.log('        ],')
  console.log('    },')
}

function mmcq(seed, width, height, kind, colorCount) {
  const { data } = testImage(seed, width, height, kind)
  return MMCQ(data, { colorCount }).map((s) => [...s.rgb, s.population])
}

// Palettes of the MMCQ quantizer of node-vibrant.
run('PHOTO_1', mmcq(1, 64, 48, 'photo', 64))
run('PHOTO_2', mmcq(2, 40, 40, 'photo', 16))
run('PHOTO_3', mmcq(3, 33, 21, 'photo', 16))
run('ALPHA_4', mmcq(4, 40, 30, 'alpha', 16))
run('FEW_5', mmcq(5, 32, 32, 'few-colors', 16))

// Hand-made palettes.
run('ONE_COLOR', [[200, 30, 40, 7]])
run('GRAYS', [[128, 128, 128, 5], [60, 60, 60, 3], [220, 220, 220, 2]])
// Only DarkMuted fits: DarkVibrant, Vibrant, and then the rest are derived.
run('DARK_MUTED_ONLY', [[70, 50, 40, 10]])
// DarkMuted and LightMuted fit: the LightMuted quirk replaces DarkVibrant.
run('DARK_AND_LIGHT_MUTED', [[70, 50, 40, 10], [200, 190, 170, 4]])
// Only LightVibrant fits: Vibrant comes from LightVibrant.
run('LIGHT_VIBRANT_ONLY', [[250, 160, 170, 9]])
// Only DarkVibrant fits.
run('DARK_VIBRANT_ONLY', [[10, 40, 120, 9]])
// Two equal colors fill two roles.
run('EQUAL_COLORS', [[30, 160, 60, 5], [30, 160, 60, 5]])
// Fractional channels, also near the rounding of `rgbToHex`.
run('FRACTIONAL', [
  [200.7, 30.2, 40.99999999999999, 7.5],
  [70.5, 50.25, 254.99999999999997, 10],
  [240.9, 230.1, 180.5, 3.25],
  [100.1, 100.1, 100.1, 1],
  [20.6, 120.4, 30.9999999, 2],
])
// Populations of 0: the population term is 0 / 0 = NaN and is skipped.
run('ZERO_POPULATIONS', [[200, 30, 40, 0], [210, 60, 30, 0], [40, 30, 20, 0], [180, 170, 160, 0]])
run('SOME_ZERO_POPULATIONS', [[200, 30, 40, 0], [210, 60, 30, 5], [190, 50, 50, 0], [40, 30, 20, 2]])

// Non-default targets.
const MMCQ_2 = mmcq(2, 40, 40, 'photo', 16)
run('TARGETS_CUSTOM', MMCQ_2, {
  ...DefaultOpts,
  targetDarkLuma: 0.2,
  maxDarkLuma: 0.5,
  minLightLuma: 0.5,
  targetLightLuma: 0.8,
  minNormalLuma: 0.2,
  targetNormalLuma: 0.45,
  maxNormalLuma: 0.8,
  targetMutesSaturation: 0.2,
  maxMutesSaturation: 0.5,
  targetVibrantSaturation: 0.9,
  minVibrantSaturation: 0.3,
  weightSaturation: 1,
  weightLuma: 2,
  weightPopulation: 4,
})
// All weights 0: every score is 0 / 0 = NaN, so the first eligible color wins.
run('WEIGHTS_ZERO', MMCQ_2, { ...DefaultOpts, weightSaturation: 0, weightLuma: 0, weightPopulation: 0 })
// Derived lightness out of 0 to 1: the channels leave 0 to 255.
run('LUMA_OUT_OF_RANGE', [[70, 50, 40, 10]], {
  ...DefaultOpts,
  targetDarkLuma: -0.2,
  targetNormalLuma: 1.3,
  targetLightLuma: 0.9,
  targetMutesSaturation: 1.1,
})
// The first eligible color scores NaN (its only term is 0 / 5 = 0, which is
// skipped), so no later color replaces it.
run('NAN_FIRST', [[200, 30, 40, 0], [210, 60, 30, 5]], {
  ...DefaultOpts,
  weightSaturation: 0,
  weightLuma: 0,
})

console.log('];')
