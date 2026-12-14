import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  applyPalette,
  applyPaletteSync,
  decodeSync,
  encode,
  encodeSync,
  extractPalette,
  extractPaletteSync,
  extractSwatches,
  extractSwatchesSync,
  nearestColorSync,
  quantize,
  quantizeSync,
  readImageInfoSync,
  remapPaletteSync,
  resizeSync,
  selectSwatchesSync,
  swatchRoles,
  webPalette,
} from '../index.js'
import { testImage } from '../../../../crates/anyfiles_image/tests/palette-reference/test_image.mjs'

function solid(width, height, color) {
  const data = new Uint8Array(width * height * 4)
  for (let i = 0; i < data.length; i += 4) data.set(color, i)
  return { width, height, data }
}

// An image whose pixels are the colors of `colors`, one pixel each.
function row(colors) {
  const data = new Uint8Array(colors.length * 4)
  colors.forEach((color, i) => data.set(color.length === 3 ? [...color, 255] : color, i * 4))
  return { width: colors.length, height: 1, data }
}

function png(image) {
  return encodeSync(image, { format: 'png' })
}

// FNV-1a of the bytes, as the Rust tests.
function fnv(bytes) {
  let hash = 0x811c9dc5
  for (const byte of bytes) hash = Math.imul(hash ^ byte, 0x01000193) >>> 0
  return hash
}

const photo = testImage(7, 120, 90, 'photo')
const photoPng = png(photo)
const alpha = testImage(11, 64, 48, 'alpha')
const fewColors = testImage(2, 24, 24, 'few-colors')

const COLOR_KEYS = ['r', 'g', 'b', 'a', 'rgb', 'rgba', 'hex', 'hsl', 'population', 'proportion']
const SWATCH_KEYS = [...COLOR_KEYS, 'titleTextColor', 'bodyTextColor', 'derived']
const INDEXED_KEYS = ['width', 'height', 'palette', 'data', 'paletteData', 'quality']

function assertCode(fn, code) {
  assert.throws(fn, (error) => {
    assert.equal(error.code, code, error.message)
    return true
  })
}

async function assertRejects(promise, code) {
  await assert.rejects(promise, (error) => {
    assert.equal(error.code, code, error.message)
    return true
  })
}

// Constants

test('webPalette has the Pillow WEB palette', () => {
  assert.equal(webPalette.length, 226)
  for (let i = 0; i < 10; i++) assert.deepEqual(webPalette[i], [0, 0, 0])
  assert.deepEqual(webPalette[10], [0, 0, 0])
  assert.deepEqual(webPalette[11], [51, 0, 0])
  assert.deepEqual(webPalette[16], [0, 51, 0])
  assert.deepEqual(webPalette[225], [255, 255, 255])
  assert.ok(Object.isFrozen(webPalette))
  assert.ok(Object.isFrozen(webPalette[0]))
})

test('swatchRoles has the node-vibrant 3.2 and 4 order', () => {
  assert.deepEqual(swatchRoles, ['Vibrant', 'DarkVibrant', 'LightVibrant', 'Muted', 'DarkMuted', 'LightMuted'])
  assert.ok(Object.isFrozen(swatchRoles))
})

// extractPalette

test('extractPalette returns plain color objects', async () => {
  const colors = await extractPalette(photoPng, { colors: 5 })
  assert.equal(colors.length, 5)
  for (const color of colors) {
    assert.deepEqual(Object.keys(color), COLOR_KEYS)
    assert.equal(Object.getPrototypeOf(color), Object.prototype)
    assert.deepEqual(color.rgb, [color.r, color.g, color.b])
    assert.deepEqual(color.rgba, [color.r, color.g, color.b, 255])
    assert.match(color.hex, /^#[0-9a-f]{6}$/)
    assert.equal(color.a, 255)
  }
  // Largest first.
  for (let i = 1; i < colors.length; i++) assert.ok(colors[i - 1].population >= colors[i].population)
  const sum = colors.reduce((total, color) => total + color.proportion, 0)
  assert.ok(Math.abs(sum - 1) < 1e-12)
  assert.deepEqual(JSON.parse(JSON.stringify(colors)), colors)
  assert.deepEqual(structuredClone(colors), colors)
  assert.deepEqual(extractPaletteSync(photoPng, { colors: 5 }), colors)
})

test('hsl uses the node-vibrant and colorthief formulas', () => {
  const [color] = extractPaletteSync(solid(2, 2, [36, 36, 234, 255]))
  assert.equal(color.hex, '#2424ea')
  assert.equal(color.hsl[0], 240)
  assert.equal(color.hsl[1], 0.8249999999999997)
  assert.equal(color.population, 4)
  assert.equal(color.proportion, 1)
  const [gray] = extractPaletteSync(solid(1, 1, [7, 7, 7, 255]))
  assert.deepEqual(gray.hsl, [0, 0, 7 / 255])
})

test('extractPalette accepts every algorithm', () => {
  const image = testImage(5, 32, 24, 'photo')
  const names = [
    'wu',
    'mmcq',
    'neuquant',
    'neuquant-float',
    'rgbquant',
    'pnn',
    'median-cut',
    'max-coverage',
    'octree',
    'exact',
    'colorgram',
    'extcolors',
  ]
  for (const algorithm of names) {
    const colors = extractPaletteSync(image, { algorithm, colors: 8 })
    assert.ok(colors.length >= 1 && colors.length <= 8, `${algorithm}: ${colors.length}`)
  }
  assert.equal(extractPaletteSync(image, { algorithm: 'neuquant', colors: 8 }).length, 8)
})

test('extractPalette accepts the options of each algorithm', () => {
  const image = testImage(5, 32, 24, 'photo')
  const transparent = testImage(5, 32, 24, 'alpha')
  const options = [
    { name: 'wu', bits: 4 },
    { name: 'mmcq', variant: 'colorthief', colorSpace: 'oklch' },
    { name: 'mmcq', variant: 'colorthief-legacy' },
    { name: 'mmcq', variant: 'colorthief-py' },
    { name: 'mmcq', variant: 'node-vibrant', colorSpace: 'rgb' },
    { name: 'rgbquant', histogram: 'top-pop' },
    { name: 'pnn', bins: 'rgb444', sqrt: false },
    { name: 'extcolors', tolerance: 0 },
  ]
  for (const algorithm of options) {
    assert.ok(extractPaletteSync(image, { algorithm, colors: 8 }).length >= 1, algorithm.name)
  }
  const pnn = extractPaletteSync(transparent, {
    alpha: true,
    colors: 8,
    algorithm: { name: 'pnn', oneBitAlpha: true, clearAlphaThreshold: 10, clearAlphaColor: 0 },
  })
  assert.ok(pnn.every((color) => color.a === 0 || color.a === 255))
  // Values that are off or equal to the default never fail.
  extractPaletteSync(image, {
    colors: 8,
    algorithm: { name: 'pnn', oneBitAlpha: false, clearAlphaThreshold: 0, clearAlphaColor: null },
  })
  extractPaletteSync(image, { colors: 8, alpha: true, algorithm: { name: 'pnn', bins: 'rgb565' } })
})

test('extractPalette rejects algorithm options that do not apply', () => {
  const image = testImage(5, 16, 16, 'photo')
  const value = (algorithm, extra = {}) =>
    assertCode(() => extractPaletteSync(image, { colors: 8, algorithm, ...extra }), 'ERR_INVALID_ARG_VALUE')
  value({ name: 'pnn', oneBitAlpha: 128 })
  value({ name: 'pnn', clearAlphaThreshold: 3 })
  value({ name: 'pnn', bins: 'rgb444' }, { alpha: true })
  value({ name: 'mmcq', variant: 'node-vibrant', colorSpace: 'oklch' })
  value({ name: 'wu', tolerance: 10 })
  value({ name: 'wu', bits: 9 })
  value({ name: 'extcolors', tolerance: 101 })
  value('lzw')
  value('mmcq', { colors: 1 })
  value('mmcq', { colors: 257 })
  value('median-cut', { alpha: true })
  assertCode(() => extractPaletteSync(image, { algorithm: { bits: 4 } }), 'ERR_INVALID_ARG_TYPE')
  assertCode(() => extractPaletteSync(image, { algorithm: 5 }), 'ERR_INVALID_ARG_TYPE')
  assertCode(() => extractPaletteSync(image, { algorithm: { name: 'wu', bits: 7 }, alpha: true }), 'ERR_IMAGE_LIMIT')
})

test('extractPalette checks the numbers of colors, steps, and k-means', () => {
  const image = testImage(5, 16, 16, 'photo')
  assertCode(() => extractPaletteSync(image, { colors: '5' }), 'ERR_INVALID_ARG_TYPE')
  assertCode(() => extractPaletteSync(image, { colors: 1.5 }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { colors: 0 }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { step: 0 }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { step: '2' }), 'ERR_INVALID_ARG_TYPE')
  assertCode(() => extractPaletteSync(image, { kmeans: -1 }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { kmeans: 0.5 }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { preset: 'vibrant' }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { sort: 'hue' }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { distance: 'cie76' }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { minAlpha: 257 }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { minSaturation: 2 }), 'ERR_INVALID_ARG_VALUE')
  // A value above 2^31 - 1 acts as 2^31 - 1.
  const all = extractPaletteSync(fewColors, { algorithm: 'exact', colors: 1000 })
  assert.deepEqual(extractPaletteSync(fewColors, { algorithm: 'exact', colors: 2 ** 40 }), all)
})

test('extractPalette applies the sample options', () => {
  const image = row([
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 255],
    [0, 0, 0],
    [128, 128, 128],
  ])
  const exact = (options) =>
    extractPaletteSync(image, { algorithm: 'exact', colors: 10, sort: 'none', ...options }).map((c) => c.hex)
  assert.equal(exact().length, 6)
  assert.deepEqual(exact({ region: { x: 1, y: 0, width: 2, height: 5 } }), ['#00ff00', '#0000ff'])
  assert.deepEqual(exact({ regionFraction: { x: 0, y: 0, width: 0.5, height: 1 } }), ['#ff0000', '#00ff00', '#0000ff'])
  assert.deepEqual(exact({ step: 2 }), ['#ff0000', '#0000ff', '#000000'])
  assert.deepEqual(exact({ whiteThreshold: 250 }).includes('#ffffff'), false)
  assert.deepEqual(exact({ blackThreshold: 5 }).includes('#000000'), false)
  assert.deepEqual(exact({ minSaturation: 0.5 }), ['#ff0000', '#00ff00', '#0000ff'])
  assert.deepEqual(exact({ posterize: { rgb: 100 } }).includes('#646464'), true)
  assert.equal(exact({ maxDimension: 3 }).length <= 3, true)
  assert.equal(exact({ downscale: 2 }).length <= 3, true)
  const transparent = row([
    [10, 20, 30, 0],
    [40, 50, 60, 0],
    [1, 2, 3, 255],
  ])
  const colors = (options) =>
    extractPaletteSync(transparent, { algorithm: 'exact', colors: 10, alpha: true, ...options }).map((c) => c.rgba)
  assert.deepEqual(colors(), [
    [0, 0, 0, 0],
    [1, 2, 3, 255],
  ])
  assert.equal(colors({ clearTransparent: false }).length, 3)
  assert.deepEqual(colors({ minAlpha: 1 }), [[1, 2, 3, 255]])
  // Without alpha, pixels below 125 are skipped.
  assert.deepEqual(
    extractPaletteSync(transparent, { algorithm: 'exact' }).map((c) => c.hex),
    ['#010203'],
  )
  const oneBit = extractPaletteSync(row([[1, 2, 3, 100], [1, 2, 3, 200]]), {
    algorithm: 'exact',
    alpha: true,
    clearTransparent: false,
    posterize: { oneBitAlpha: 150 },
  })
  assert.deepEqual(
    oneBit.map((c) => c.a).sort((a, b) => a - b),
    [0, 255],
  )
})

test('extractPalette checks the regions', () => {
  const image = testImage(5, 16, 16, 'photo')
  const rect = { x: 0, y: 0, width: 4, height: 4 }
  assert.throws(
    () => extractPaletteSync(image, { region: { x: 0.1, y: 0, width: 0.5, height: 0.5 } }),
    (error) => error.code === 'ERR_INVALID_ARG_VALUE' && /regionFraction/.test(error.message),
  )
  assertCode(() => extractPaletteSync(image, { region: rect, regionFraction: rect }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { region: { x: 20, y: 0, width: 4, height: 4 } }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { regionFraction: { x: 1, y: 0, width: 1, height: 1 } }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { regionFraction: { x: 0, y: 0, width: 2, height: 1 } }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(image, { region: { x: 0, y: 0, width: 4 } }), 'ERR_INVALID_ARG_TYPE')
  // The part outside the image is cut off.
  assert.ok(extractPaletteSync(image, { region: { x: 12, y: 12, width: 100, height: 100 } }).length > 0)
})

test('fixedColors come first', () => {
  const pixels = fewColors.data
  const firstColor = [pixels[0], pixels[1], pixels[2]]
  let count = 0
  for (let i = 0; i < pixels.length; i += 4) {
    if (pixels[i] === firstColor[0] && pixels[i + 1] === firstColor[1] && pixels[i + 2] === firstColor[2]) count++
  }
  const colors = extractPaletteSync(fewColors, { colors: 4, fixedColors: [{ r: 1, g: 2, b: 3 }, firstColor] })
  assert.equal(colors.length, 4)
  assert.deepEqual(colors[0].rgba, [1, 2, 3, 255])
  assert.equal(colors[0].population, 0)
  assert.deepEqual(colors[1].rgb, firstColor)
  assert.equal(colors[1].population, count)
  assertCode(() => extractPaletteSync(fewColors, { colors: 1, fixedColors: [[1, 2, 3], [4, 5, 6]] }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(fewColors, { fixedColors: [[1, 2, 3.5]] }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(fewColors, { fixedColors: [[1, 2]] }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(fewColors, { fixedColors: [{ r: 1, g: 2, b: '3' }] }), 'ERR_INVALID_ARG_TYPE')
  assertCode(() => extractPaletteSync(fewColors, { fixedColors: [[1, 2, 256]] }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => extractPaletteSync(fewColors, { fixedColors: 'red' }), 'ERR_INVALID_ARG_TYPE')
})

test('k-means refines the palette', () => {
  const colors = extractPaletteSync(photo, { algorithm: 'median-cut', colors: 8, kmeans: 3 })
  assert.equal(colors.length, 8)
})

test('every preset gives a palette', () => {
  const presets = ['colorthief3', 'colorthief2', 'colorthief-py', 'node-vibrant', 'image-q', 'gifenc', 'pillow', 'colorgram', 'extcolors']
  for (const preset of presets) {
    const colors = extractPaletteSync(photoPng, { preset })
    assert.ok(colors.length > 0, preset)
  }
  assert.equal(extractPaletteSync(photoPng, { preset: 'colorthief3' }).length <= 10, true)
  assert.equal(extractPaletteSync(photoPng, { preset: 'colorgram' }).length, 12)
})

test('the preset gifenc gives the colors of gifenc', () => {
  // `api.mjs`: gifenc 1.0.3 `quantize(data, 32)`.
  const colors = extractPaletteSync(testImage(12, 64, 48, 'photo'), { preset: 'gifenc', colors: 32 })
  assert.equal(colors.length, 32)
  assert.deepEqual(
    colors.slice(0, 3).map((c) => c.rgba),
    [
      [17, 53, 29, 255],
      [15, 91, 51, 255],
      [22, 122, 76, 255],
    ],
  )
})

test('the preset pillow reads the color type of the file and of a DecodedImage', () => {
  const file = png(testImage(3, 40, 30, 'alpha'))
  const hasAlpha = (colors) => colors.some((color) => color.a < 255)
  assert.ok(hasAlpha(extractPaletteSync(file, { preset: 'pillow' })))
  const decoded = decodeSync(file)
  assert.equal(decoded.info.colorType, 'rgba')
  assert.ok(hasAlpha(extractPaletteSync(decoded, { preset: 'pillow' })))
  // A raw image has no color type: median cut without alpha.
  const raw = { width: decoded.width, height: decoded.height, data: decoded.data }
  assert.ok(!hasAlpha(extractPaletteSync(raw, { preset: 'pillow' })))
})

test('the colorthief fallback averages the pixels', () => {
  const white = row([
    [255, 255, 255, 0],
    [252, 254, 255, 0],
  ])
  assert.deepEqual(
    extractPaletteSync(white, { preset: 'colorthief2' }).map((c) => c.rgba),
    [[255, 255, 255, 255]],
  )
  assert.deepEqual(extractPaletteSync(white, { preset: 'colorthief2', fallback: 'none' }), [])
  assert.deepEqual(extractPaletteSync(white), [])
})

test('extractPalette takes several images', async () => {
  const a = solid(2, 2, [255, 0, 0, 255])
  const b = png(solid(3, 1, [0, 0, 255, 255]))
  const colors = await extractPalette([a, b], { algorithm: 'exact' })
  assert.deepEqual(
    colors.map((c) => [c.hex, c.population]),
    [
      ['#ff0000', 4],
      ['#0000ff', 3],
    ],
  )
  assertCode(() => extractPaletteSync([]), 'ERR_INVALID_ARG_VALUE')
})

test('an error of one image of a list has its index', async () => {
  const good = solid(2, 2, [255, 0, 0, 255])
  assert.throws(
    () => extractPaletteSync([good, new Uint8Array([1, 2, 3])]),
    (error) => error.code === 'ERR_UNSUPPORTED_FORMAT' && error.index === 1,
  )
  await assert.rejects(
    extractPalette([good, good, { width: 2, height: 2, data: new Uint8Array(3) }]),
    (error) => error.code === 'ERR_INVALID_IMAGE' && error.index === 2,
  )
  assert.throws(
    () => extractSwatchesSync([good, 'x']),
    (error) => error.code === 'ERR_INVALID_ARG_TYPE' && error.index === 1,
  )
  // One image that is not in a list has no index.
  assert.throws(
    () => extractPaletteSync(new Uint8Array([1, 2, 3])),
    (error) => error.code === 'ERR_UNSUPPORTED_FORMAT' && error.index === undefined && !/image 0/.test(error.message),
  )
})

test('extractPalette copies the input first', async () => {
  const image = solid(2, 2, [255, 0, 0, 255])
  const promise = extractPalette(image)
  image.data.fill(0)
  assert.equal((await promise)[0].hex, '#ff0000')
})

// Swatches

const VIBRANT = {
  // `api.mjs`: node-vibrant 4.0.4 `Vibrant.from(png).getPalette()`.
  Vibrant: [[228, 32, 112], 18],
  DarkVibrant: [[144, 14, 90], 15],
  LightVibrant: [[241, 81, 161], 6],
  Muted: [[151, 93, 162], 13],
  DarkMuted: [[108, 79, 82], 17],
  LightMuted: [[178, 204, 166], 4],
}

test('extractSwatches gives the swatches of node-vibrant', async () => {
  const swatches = await extractSwatches(photoPng)
  assert.deepEqual(Object.keys(swatches), swatchRoles)
  for (const [role, [rgb, population]] of Object.entries(VIBRANT)) {
    const swatch = swatches[role]
    assert.deepEqual(Object.keys(swatch), SWATCH_KEYS)
    assert.deepEqual(swatch.rgb, rgb, role)
    assert.equal(swatch.population, population, role)
    assert.equal(swatch.derived, false)
    assert.ok(swatch.titleTextColor === '#fff' || swatch.titleTextColor === '#000')
  }
  assert.equal(swatches.LightMuted.bodyTextColor, '#000')
  assert.deepEqual(extractSwatchesSync(photoPng), swatches)
  assert.deepEqual(JSON.parse(JSON.stringify(swatches)), swatches)
})

test('extractSwatches uses the colorthief3 generator', () => {
  const swatches = extractSwatchesSync(photoPng, { generator: 'colorthief3' })
  assert.deepEqual(Object.keys(swatches), swatchRoles)
  const found = Object.values(swatches).filter((swatch) => swatch !== null)
  assert.ok(found.length > 0)
  for (const swatch of found) assert.ok(swatch.titleTextColor === '#ffffff' || swatch.titleTextColor === '#000000')
  assertCode(
    () => extractSwatchesSync(photoPng, { generator: 'colorthief3', targets: { weightLuma: 2 } }),
    'ERR_INVALID_ARG_VALUE',
  )
  assertCode(() => extractSwatchesSync(photoPng, { generator: 'vibrant' }), 'ERR_INVALID_ARG_VALUE')
})

test('selectSwatchesSync selects from a palette', () => {
  const palette = extractPaletteSync(photoPng, { preset: 'node-vibrant' })
  const swatches = selectSwatchesSync(palette)
  for (const [role, [rgb]] of Object.entries(VIBRANT)) assert.deepEqual(swatches[role].rgb, rgb)
  const darker = selectSwatchesSync(palette, { targets: { targetDarkLuma: 0.2 } })
  assert.deepEqual(Object.keys(darker), swatchRoles)
  const empty = selectSwatchesSync([])
  assert.deepEqual(empty, Object.fromEntries(swatchRoles.map((role) => [role, null])))
  assert.deepEqual(selectSwatchesSync([], { generator: 'colorthief3' }), empty)
})

test('selectSwatchesSync accepts fractional channels', () => {
  const swatches = selectSwatchesSync([{ r: 200.7, g: 30.2, b: 100.9, population: 2.5 }])
  const vibrant = Object.values(swatches).find((swatch) => swatch !== null && !swatch.derived)
  assert.deepEqual(vibrant.rgb, [200, 30, 100])
  assert.equal(vibrant.population, 2.5)
  assert.equal(vibrant.proportion, 1)
  // Empty roles are derived.
  assert.ok(Object.values(swatches).some((swatch) => swatch?.derived && swatch.population === 0))
  assertCode(() => selectSwatchesSync([{ r: NaN, g: 0, b: 0, population: 1 }]), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => selectSwatchesSync([{ r: 256, g: 0, b: 0, population: 1 }], { generator: 'colorthief3' }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => selectSwatchesSync([{ r: 0, g: 0, b: 0, population: -1 }]), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => selectSwatchesSync([{ r: 0, g: 0, b: 0 }]), 'ERR_INVALID_ARG_TYPE')
  assertCode(() => selectSwatchesSync('x'), 'ERR_INVALID_ARG_TYPE')
})

test('selectSwatchesSync keeps the proportions when the population sum overflows', () => {
  const palette = [
    { r: 255, g: 0, b: 0, population: Number.MAX_VALUE },
    { r: 128, g: 128, b: 128, population: Number.MAX_VALUE },
  ]
  for (const options of [undefined, { generator: 'colorthief3' }]) {
    const swatches = selectSwatchesSync(palette, options)
    for (const role of ['Vibrant', 'Muted']) {
      assert.equal(swatches[role].population, Number.MAX_VALUE, role)
      assert.equal(swatches[role].proportion, 0.5, role)
    }
    // Ordinary totals.
    const small = selectSwatchesSync(
      [{ ...palette[0], population: 3 }, { ...palette[1], population: 1 }],
      options,
    )
    const selected = Object.values(small).filter((swatch) => swatch !== null && !swatch.derived)
    assert.ok(selected.length >= 2)
    for (const swatch of selected) assert.equal(swatch.proportion, swatch.population / 4)
  }
})

test('quantize uses one color when it reaches the quality target', () => {
  const image = row([[100, 100, 100, 255], [104, 104, 104, 255]])
  const wu = quantizeSync(image, { algorithm: 'wu', colors: 2, alpha: true, quality: { target: 80 }, dither: 'none' })
  assert.equal(wu.palette.length, 1)
  assert.ok(wu.quality >= 80, String(wu.quality))
  // One color does not reach the target for black and white.
  const far = quantizeSync(row([[0, 0, 0, 255], [255, 255, 255, 255]]), { algorithm: 'wu', colors: 2, alpha: true, quality: { target: 80 }, dither: 'none' })
  assert.equal(far.palette.length, 2)
  assert.ok(far.quality >= 80, String(far.quality))
})

// nearestColorSync

test('nearestColorSync finds the nearest color', () => {
  const palette = [[0, 0, 0], { r: 255, g: 255, b: 255 }, [0, 0, 0]]
  assert.deepEqual(nearestColorSync(palette, [10, 0, 0]), { index: 0, distance: 10 })
  assert.equal(nearestColorSync(palette, { r: 200, g: 200, b: 200 }).index, 1)
  // A color with 3 channels has alpha 255.
  assert.equal(nearestColorSync([[0, 0, 0, 0], [0, 0, 0, 255]], [0, 0, 0]).index, 1)
  assert.equal(nearestColorSync(palette, [10, 0, 0], { distance: 'manhattan' }).distance, 10)
  assert.equal(nearestColorSync(webPalette, [50, 0, 0]).index, 11)
  assertCode(() => nearestColorSync([], [0, 0, 0]), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => nearestColorSync(palette, [0, 0, 300]), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => nearestColorSync(palette, [0, 0, '0']), 'ERR_INVALID_ARG_TYPE')
  assertCode(() => nearestColorSync(palette, 'black'), 'ERR_INVALID_ARG_TYPE')
  assertCode(() => nearestColorSync(palette, [0, 0, 0], { distance: 'cie76' }), 'ERR_INVALID_ARG_VALUE')
})

// applyPalette

test('applyPalette maps the pixels and keeps the palette order', async () => {
  const image = row([
    [250, 0, 0],
    [0, 0, 5],
    [240, 10, 0],
  ])
  const result = await applyPalette(image, [[0, 0, 0], [255, 0, 0]])
  assert.deepEqual(Object.keys(result), INDEXED_KEYS)
  assert.deepEqual([...result.data], [1, 0, 1])
  assert.deepEqual(
    result.palette.map((c) => [c.hex, c.population, c.proportion]),
    [
      ['#000000', 1, 1 / 3],
      ['#ff0000', 2, 2 / 3],
    ],
  )
  assert.deepEqual([...result.paletteData], [0, 0, 0, 255, 255, 0, 0, 255])
  assert.equal(result.quality, null)
  assert.ok(Buffer.isBuffer(result.data))
  assert.deepEqual(applyPaletteSync(image, [[0, 0, 0], [255, 0, 0]]), result)
})

test('applyPalette clears transparent pixels when the palette has alpha', () => {
  const image = row([
    [255, 0, 0, 0],
    [250, 0, 0, 255],
  ])
  const palette = [
    [255, 0, 0],
    [0, 0, 0, 0],
  ]
  assert.deepEqual([...applyPaletteSync(image, palette).data], [1, 0])
  // Without the clear, (255, 0, 0, 0) is as far from both colors.
  assert.deepEqual([...applyPaletteSync(image, palette, { clearTransparent: false }).data], [0, 0])
  const raw = applyPaletteSync(image, palette, { output: 'raw' })
  assert.deepEqual([...raw.data], [0, 0, 0, 0, 255, 0, 0, 255])
  assert.equal(raw.pixelFormat, 'rgba8')
})

test('applyPalette writes an indexed PNG file in palette order', async () => {
  const file = await applyPalette(photoPng, webPalette, { preset: 'pillow', output: { format: 'png' } })
  const info = readImageInfoSync(file)
  assert.equal(info.colorType, 'indexed')
  const rgba = await applyPalette(photo, webPalette, { output: { format: 'png', colorType: 'rgba' } })
  assert.equal(readImageInfoSync(rgba).colorType, 'rgba')
})

test('applyPalette dithers', () => {
  const image = testImage(4, 32, 24, 'photo')
  const palette = [[0, 0, 0], [255, 255, 255], [255, 0, 0], [0, 0, 255]]
  const plain = applyPaletteSync(image, palette)
  for (const kernel of ['floyd-steinberg', 'false-floyd-steinberg', 'stucki', 'atkinson', 'jarvis', 'burkes', 'sierra', 'two-sierra', 'sierra-lite', 'riemersma']) {
    const dithered = applyPaletteSync(image, palette, { dither: kernel })
    assert.notDeepEqual(dithered.data, plain.data, kernel)
  }
  applyPaletteSync(image, palette, { dither: { kernel: 'floyd-steinberg', strength: 0.5, serpentine: false, minDistance: 0.1, gimpError: true } })
  applyPaletteSync(image, palette, { dither: { kernel: 'riemersma', queueSize: 8, propagation: 0.5 } })
  // A value equal to the default never fails.
  applyPaletteSync(image, palette, { dither: { kernel: 'none', strength: 1, serpentine: true, queueSize: 16, propagation: 1 } })
  const value = (dither) => assertCode(() => applyPaletteSync(image, palette, { dither }), 'ERR_INVALID_ARG_VALUE')
  value({ kernel: 'none', strength: 0.5 })
  value({ kernel: 'riemersma', serpentine: false })
  value({ kernel: 'riemersma', minDistance: 0.1 })
  value({ kernel: 'none', gimpError: true })
  value({ kernel: 'floyd-steinberg', queueSize: 8 })
  value({ kernel: 'floyd-steinberg', propagation: 0.5 })
  value({ kernel: 'floyd-steinberg', strength: 2 })
  value({ kernel: 'riemersma', queueSize: 1 })
  value('ordered')
  assertCode(() => applyPaletteSync(image, palette, { dither: { strength: 1 } }), 'ERR_INVALID_ARG_TYPE')
})

test('applyPalette limits the Riemersma queue size', () => {
  const image = solid(1, 1, [200, 200, 200, 255])
  const palette = [[0, 0, 0], [255, 255, 255]]
  const queue = (queueSize) => ({ dither: { kernel: 'riemersma', queueSize }, output: 'raw' })
  // A queue over the limit fails before it allocates, whatever the image.
  assertCode(() => applyPaletteSync(image, palette, queue(1048577)), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => applyPaletteSync(image, palette, queue(2 ** 32 - 1)), 'ERR_INVALID_ARG_VALUE')
  assert.deepEqual([...applyPaletteSync(image, palette, queue(1048576)).data], [255, 255, 255, 255])
  assert.deepEqual([...applyPaletteSync(image, palette, queue(16)).data], [255, 255, 255, 255])
})

test('applyPalette rejects an infinite Riemersma propagation', () => {
  const image = solid(1, 1, [255, 0, 0, 255])
  const palette = [[0, 0, 0], [255, 0, 0]]
  const dither = (propagation) => ({ dither: { kernel: 'riemersma', queueSize: 2, propagation } })
  assertCode(() => applyPaletteSync(image, palette, dither(Infinity)), 'ERR_INVALID_ARG_VALUE')
  const finite = applyPaletteSync(image, palette, { ...dither(1), output: 'raw' })
  assert.deepEqual([...finite.data], [255, 0, 0, 255])
})

test('applyPalette checks the palette', () => {
  const image = solid(2, 2, [0, 0, 0, 255])
  const many = Array.from({ length: 300 }, (_, i) => [i % 256, Math.floor(i / 256), 0])
  assertCode(() => applyPaletteSync(image, []), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => applyPaletteSync(image, many), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => applyPaletteSync(image, many, { output: { format: 'png' } }), 'ERR_INVALID_ARG_VALUE')
  assert.equal(applyPaletteSync(image, many, { output: 'raw' }).width, 2)
  assertCode(() => applyPaletteSync(image, [[0, 0, -1]]), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => applyPaletteSync(image, 'red'), 'ERR_INVALID_ARG_TYPE')
  assertCode(() => applyPaletteSync(image, [[0, 0, 0]], { output: 'gif' }), 'ERR_INVALID_ARG_VALUE')
})

// quantize

test('quantize with the preset image-q gives the result of image-q', async () => {
  // `api.mjs`: image-q 4.0.0 Wu, EuclideanBT709, and Floyd-Steinberg.
  const result = await quantize(alpha, { preset: 'image-q', colors: 16 })
  assert.deepEqual(
    result.palette.slice(0, 4).map((c) => c.rgba),
    [
      [90, 30, 35, 40],
      [255, 222, 158, 32],
      [238, 216, 202, 243],
      [67, 179, 51, 237],
    ],
  )
  const rgba = new Uint8Array(result.data.length * 4)
  result.data.forEach((index, i) => rgba.set(result.palette[index].rgba, i * 4))
  assert.equal(fnv(rgba), 3966375527)
  assert.equal(result.palette.reduce((sum, color) => sum + color.population, 0), alpha.width * alpha.height)
})

test('quantize keeps an image with few colors', () => {
  const first = quantizeSync(fewColors, { colors: 16 })
  const raw = quantizeSync(fewColors, { colors: 16, output: 'raw' })
  assert.deepEqual(raw.data, Buffer.from(fewColors.data))
  const second = quantizeSync(raw, { colors: 16 })
  assert.deepEqual(second, first)
})

test('quantize sorts the palette', () => {
  const sorted = quantizeSync(alpha, { colors: 16 })
  const transparent = sorted.palette.findIndex((color) => color.a === 255)
  assert.ok(sorted.palette.slice(transparent).every((color) => color.a === 255))
  const population = quantizeSync(alpha, { colors: 16, sort: 'population' })
  for (let i = 1; i < population.palette.length; i++) {
    assert.ok(population.palette[i - 1].population >= population.palette[i].population)
  }
  assertCode(() => quantizeSync(alpha, { sort: 'hue' }), 'ERR_INVALID_ARG_VALUE')
})

test('quantize reports the quality', async () => {
  const image = testImage(4, 48, 32, 'photo')
  const result = quantizeSync(image, { quality: { target: 50 } })
  assert.ok(result.quality >= 50, String(result.quality))
  assert.ok(result.palette.length < 256)
  assert.equal(quantizeSync(image, { quality: {} }).quality > 0, true)
  await assert.rejects(quantize(image, { colors: 2, quality: { min: 99.9 } }), (error) => {
    assert.equal(error.code, 'ERR_IMAGE_QUALITY')
    assert.equal(error.qualityMin, 99.9)
    assert.ok(error.quality < 99.9)
    return true
  })
  assertCode(() => quantizeSync(image, { quality: { min: 90, target: 80 } }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => quantizeSync(image, { quality: { target: 101 } }), 'ERR_INVALID_ARG_VALUE')
})

test('quantize uses the mapping of the algorithm', () => {
  const image = testImage(5, 16, 16, 'photo')
  assertCode(
    () => quantizeSync(image, { algorithm: 'median-cut', mapping: 'algorithm', dither: 'floyd-steinberg' }),
    'ERR_INVALID_ARG_VALUE',
  )
  assertCode(() => quantizeSync(image, { mapping: 'algorithm', step: 2 }), 'ERR_INVALID_ARG_VALUE')
  assert.ok(quantizeSync(image, { algorithm: 'median-cut', mapping: 'algorithm', dither: 'none' }).palette.length > 0)
  // The preset gives way.
  assert.ok(quantizeSync(image, { preset: 'pillow', dither: 'floyd-steinberg' }).palette.length > 0)
  assertCode(() => quantizeSync(image, { mapping: 'exact' }), 'ERR_INVALID_ARG_VALUE')
})

test('quantize checks the number of colors and the outputs', async () => {
  const image = testImage(6, 8, 8, 'photo')
  assertCode(() => quantizeSync(image, { colors: 300 }), 'ERR_INVALID_ARG_VALUE')
  assert.equal(quantizeSync(image, { colors: 300, output: 'raw' }).width, 8)
  const file = await quantize(png(image), { colors: 4, output: { format: 'png' } })
  assert.equal(readImageInfoSync(file).colorType, 'indexed')
  const jpeg = quantizeSync(image, { colors: 4, output: { format: 'jpeg' } })
  assert.equal(readImageInfoSync(jpeg).format, 'jpeg')
  await assertRejects(quantize(image, { fallback: 'none', colors: 0 }), 'ERR_INVALID_ARG_VALUE')
})

test('quantize gives a valid result for a transparent image', () => {
  const result = quantizeSync(solid(2, 2, [9, 9, 9, 0]))
  assert.equal(result.palette.length, 1)
  assert.deepEqual(result.palette[0].rgba, [0, 0, 0, 0])
})

// Indexed images

test('remapPaletteSync reorders the palette', () => {
  const image = quantizeSync(fewColors, { colors: 16, quality: {} })
  const n = image.palette.length
  const order = Array.from({ length: n }, (_, i) => n - 1 - i)
  const remapped = remapPaletteSync(image, order)
  assert.deepEqual(Object.keys(remapped), INDEXED_KEYS)
  assert.deepEqual(remapped.palette.map((c) => c.hex), [...image.palette].reverse().map((c) => c.hex))
  assert.equal(remapped.data[0], n - 1 - image.data[0])
  assert.equal(remapped.quality, image.quality)
  // `0..256` is the identity.
  const identity = remapPaletteSync(image, Array.from({ length: 256 }, (_, i) => i))
  assert.deepEqual(identity.data, image.data)
  assertCode(() => remapPaletteSync(image, [0]), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => remapPaletteSync(image, [300, 0]), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => remapPaletteSync(image, Array.from({ length: 257 }, (_, i) => i)), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => remapPaletteSync(image, [0.5]), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => remapPaletteSync(image, ['0']), 'ERR_INVALID_ARG_TYPE')
})

test('remapPaletteSync counts the populations of a caller-made image', () => {
  const image = { width: 3, height: 1, palette: [[255, 0, 0], { r: 0, g: 0, b: 255, a: 128 }], data: new Uint8Array([1, 1, 0]) }
  const remapped = remapPaletteSync(image, [1, 0])
  assert.deepEqual(
    remapped.palette.map((c) => [c.rgba, c.population]),
    [
      [[0, 0, 255, 128], 2],
      [[255, 0, 0, 255], 1],
    ],
  )
  assert.deepEqual([...remapped.data], [0, 0, 1])
  assert.equal(remapped.quality, null)
  assertCode(() => remapPaletteSync({ ...image, data: new Uint8Array([2, 0, 0]) }, [0, 1]), 'ERR_INVALID_IMAGE')
})

test('encode accepts an indexed image', async () => {
  const image = { width: 2, height: 2, palette: [[255, 0, 0], [0, 0, 255, 0]], data: new Uint8Array([0, 1, 1, 0]) }
  const file = await encode(image, { format: 'png' })
  const info = readImageInfoSync(file)
  assert.equal(info.colorType, 'indexed')
  assert.equal(info.bitDepth, 1)
  assert.deepEqual([...decodeSync(file).data], [255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 255, 0, 255, 0, 0, 255])
  assert.deepEqual(encodeSync(image, { format: 'png' }), file)
  assert.equal(readImageInfoSync(encodeSync(image, { format: 'png', colorType: 'rgba' })).colorType, 'rgba')
  assert.equal(readImageInfoSync(encodeSync(image, { format: 'jpeg' })).format, 'jpeg')
  // A returned indexed image is valid too.
  const quantized = quantizeSync(photo, { colors: 16 })
  assert.equal(readImageInfoSync(encodeSync(quantized, { format: 'png' })).colorType, 'indexed')
  assertCode(() => encodeSync({ ...image, data: new Uint8Array([0, 1, 2, 0]) }, { format: 'png' }), 'ERR_INVALID_IMAGE')
  assertCode(() => encodeSync({ ...image, palette: [] }, { format: 'png' }), 'ERR_INVALID_ARG_VALUE')
  assertCode(() => encodeSync({ ...image, data: new Uint8Array(3) }, { format: 'png' }), 'ERR_INVALID_IMAGE')
  await assertRejects(encode({ ...image, palette: [[0, 0]] }, { format: 'png' }), 'ERR_INVALID_ARG_VALUE')
  await assertRejects(encode({ ...image, data: 'x' }, { format: 'png' }), 'ERR_INVALID_ARG_TYPE')
})

test('encode writes an indexed PNG file of a raw image', () => {
  const file = encodeSync(fewColors, { format: 'png', colorType: 'indexed' })
  assert.equal(readImageInfoSync(file).colorType, 'indexed')
  assert.deepEqual(decodeSync(file).data, Buffer.from(fewColors.data))
  assertCode(() => encodeSync(photo, { format: 'png', colorType: 'indexed' }), 'ERR_IMAGE_ENCODE')
})

test('resize has the jimp filter', () => {
  const image = testImage(8, 10, 7, 'photo')
  const small = resizeSync(image, { width: 2, height: 1, filter: 'jimp' })
  assert.equal(small.width, 2)
  assert.equal(small.height, 1)
  assert.notDeepEqual(small.data, resizeSync(image, { width: 2, height: 1, filter: 'nearest' }).data)
})

// The examples of the documentation.

test('the Node.js examples of the documentation work', async () => {
  const data = photoPng

  // Five main colors, largest first.
  const colors = await extractPalette(data, { colors: 5 })
  assert.equal(colors.map((c) => c.hex).length, 5)

  // colorthief 3 getColor and getPalette.
  const [dominant] = await extractPalette(data, { preset: 'colorthief3', colors: 5 })
  const palette = await extractPalette(data, { preset: 'colorthief3' })
  assert.ok(dominant && palette.length > 0)

  // node-vibrant getPalette, the colors behind it, and other targets.
  const swatches = await extractSwatches(data)
  assert.equal(typeof swatches.Vibrant?.hex, 'string')
  const vibrantColors = await extractPalette(data, { preset: 'node-vibrant' })
  const darker = selectSwatchesSync(vibrantColors, { targets: { targetDarkLuma: 0.2 } })
  assert.ok(darker.DarkVibrant)

  // image-q defaults, written as an indexed PNG in palette order.
  const small = await quantize(data, { preset: 'image-q', colors: 64, output: { format: 'png' } })
  assert.equal(readImageInfoSync(small).colorType, 'indexed')

  // imagequant(min_quality=65, max_quality=80). The test photo has much
  // noise, so this example uses a smooth image.
  const smooth = { width: 64, height: 48, data: new Uint8Array(64 * 48 * 4) }
  for (let i = 0; i < 64 * 48; i++) smooth.data.set([i % 64 * 4, Math.floor(i / 64) * 5, 128, 255], i * 4)
  const q = await quantize(png(smooth), { quality: { min: 65, target: 80 }, dither: 'floyd-steinberg', output: { format: 'png' } })
  assert.equal(readImageInfoSync(q).colorType, 'indexed')

  // gifenc: one palette for all frames, one-bit alpha, indices for GIFEncoder.
  const frames = [testImage(21, 32, 24, 'alpha'), testImage(22, 32, 24, 'alpha')]
  const written = []
  const gif = { writeFrame: (...args) => written.push(args) }
  const posterize = { oneBitAlpha: true }
  const shared = await extractPalette(frames, {
    preset: 'gifenc',
    alpha: true,
    clearTransparent: true,
    posterize,
    algorithm: { name: 'pnn', oneBitAlpha: true },
  })
  const gifPalette = shared.map((c) => c.rgba)
  const transparentIndex = gifPalette.findIndex((c) => c[3] === 0)
  assert.notEqual(transparentIndex, -1)
  for (const [i, frame] of frames.entries()) {
    const { data: indices } = await applyPalette(frame, gifPalette, { posterize })
    gif.writeFrame(indices, frame.width, frame.height, {
      palette: i === 0 ? gifPalette : undefined,
      transparent: transparentIndex !== -1,
      transparentIndex,
    })
  }
  assert.equal(written.length, 2)
  assert.equal(written[0][0].length, 32 * 24)

  // The node-vibrant recipe with a custom pixel filter.
  const img = decodeSync(data, { orientation: 'ignore' })
  const quality = 5
  const maxDimension = 0
  const long = Math.max(img.width, img.height)
  const ratio = maxDimension > 0 ? (long > maxDimension ? maxDimension / long : 1) : 1 / quality
  const resized =
    ratio < 1
      ? resizeSync(img, {
          width: Math.round(img.width * ratio) || 1,
          height: Math.round(img.height * ratio) || 1,
          filter: 'jimp',
        })
      : img
  const recipe = await extractSwatches(resized, { downscale: 1 })
  for (const role of swatchRoles) assert.deepEqual(recipe[role]?.rgb, swatches[role]?.rgb, role)
})
