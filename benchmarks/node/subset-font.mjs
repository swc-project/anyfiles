// @swc/anyfiles-font against subset-font.
//
// The results go to apps/docs/docs/guide/node/migrate-from-subset-font.mdx.
//
// subset-font subsets with the WebAssembly build of HarfBuzz and writes
// WOFF2 with wawoff2, on the main thread. It runs one call at a time. The
// fonts are buffers in memory for both packages.

import {
  detectSync,
  openFontSync,
  readFontCoverageSync,
  readFontInfoSync,
  subsetFont,
  subsetFontSync,
} from '@swc/anyfiles-font'
import oldSubsetFont from 'subset-font'

import { measureAsync, readInput, report, versions } from './measure.mjs'

// Inter 4 (axes opsz and wght) and Noto Sans KR (axis wght).
const INTER = readInput('font/Inter.ttf')
const NOTO_KR = readInput('font/NotoSansKR.ttf')

// The 95 printable ASCII characters.
const ASCII = String.fromCharCode(...Array.from({ length: 95 }, (_, i) => 0x20 + i))

// The 2350 Hangul syllables of KS X 1001, the common syllables of Korean
// text. EUC-KR encodes them in the rows 0xB0 to 0xC8.
const SYLLABLES = [
  ...new TextDecoder('euc-kr').decode(
    Uint8Array.from({ length: 25 * 94 * 2 }, (_, i) =>
      i % 2 ? 0xa1 + ((i >> 1) % 94) : 0xb0 + Math.floor((i >> 1) / 94),
    ),
  ),
]
const PAGES = 8
// Eight texts of 293 or 294 different syllables each, for example the
// characters of eight pages of a site.
const PAGE_TEXTS = Array.from({ length: PAGES }, (_, page) =>
  SYLLABLES.filter((_, i) => i % PAGES === page).join(''),
)
const KOREAN = PAGE_TEXTS[0] + ASCII

const STATIC_AXES = { wght: 700, opsz: 14 }

const INTER_FILE = openFontSync(INTER)
const NOTO_KR_FILE = openFontSync(NOTO_KR)

const sizes = []

/** Reopen a subset and check its format, its axes, and its characters. */
function check(name, bytes, format, text, axes) {
  const detected = detectSync(bytes)?.format
  const expected = format === 'sfnt' ? 'ttf' : format
  if (detected !== expected) throw new Error(`${name}: ${detected}, not ${expected}`)
  const info = readFontInfoSync(bytes)
  if (info.axes.length !== axes) throw new Error(`${name}: ${info.axes.length} axes`)
  const covered = new Set()
  for (const [first, last] of readFontCoverageSync(bytes).ranges) {
    for (let cp = first; cp <= last; cp++) covered.add(cp)
  }
  const wanted = new Set([...text].map((c) => c.codePointAt(0)))
  if (covered.size !== wanted.size || [...wanted].some((cp) => !covered.has(cp))) {
    throw new Error(`${name}: ${covered.size} characters, not the ${wanted.size} of the text`)
  }
  return bytes.length
}

/** Check that both packages make valid subsets before the measurement. */
async function checkResults() {
  if (SYLLABLES.length !== 2350) throw new Error(`${SYLLABLES.length} syllables`)
  const cases = [
    ['Inter, ASCII', INTER, INTER_FILE, ASCII, 'woff2', undefined, 2],
    ['Noto Sans KR, 294 syllables and ASCII', NOTO_KR, NOTO_KR_FILE, KOREAN, 'woff2', undefined, 1],
    ['Inter, ASCII, wght 700 and opsz 14', INTER, INTER_FILE, ASCII, 'woff2', STATIC_AXES, 0],
    ['Inter, ASCII', INTER, INTER_FILE, ASCII, 'sfnt', undefined, 2],
    ['Noto Sans KR, 294 syllables and ASCII', NOTO_KR, NOTO_KR_FILE, KOREAN, 'sfnt', undefined, 1],
  ]
  for (const [name, data, file, text, format, axes, axisCount] of cases) {
    const theirs = await oldSubsetFont(data, text, { targetFormat: format, variationAxes: axes })
    const ours = subsetFontSync(data, { text, format, axes })
    const fromFile = await subsetFont(file, { text, format, axes })
    if (!ours.equals(fromFile)) throw new Error(`${name}: the snapshot gives other bytes`)
    sizes.push([
      `${name}, ${format}`,
      check(`subset-font ${name}`, theirs, format, text, axisCount),
      check(`subsetFontSync ${name}`, ours, format, text, axisCount),
    ])
  }
  for (const text of PAGE_TEXTS) {
    check('page subset', subsetFontSync(NOTO_KR_FILE, { text, format: 'woff2' }), 'woff2', text, 1)
  }
}

versions('@swc/anyfiles-font', 'subset-font')
await checkResults()

console.log('\n### Output size (bytes)\n')
console.log('| Subset | subset-font | subsetFontSync |')
console.log('| ------ | ----------: | -------------: |')
for (const [name, theirs, ours] of sizes) console.log(`| ${name} | ${theirs} | ${ours} |`)

report(
  'Subset Inter to WOFF2: the 95 printable ASCII characters',
  await measureAsync({
    'subset-font': () => oldSubsetFont(INTER, ASCII, { targetFormat: 'woff2' }),
    subsetFontSync: () => subsetFontSync(INTER, { text: ASCII, format: 'woff2' }),
    subsetFont: () => subsetFont(INTER, { text: ASCII, format: 'woff2' }),
    'subsetFontSync, openFont snapshot': () => subsetFontSync(INTER_FILE, { text: ASCII, format: 'woff2' }),
  }),
)

report(
  'Subset Noto Sans KR to WOFF2: 294 Hangul syllables and ASCII',
  await measureAsync({
    'subset-font': () => oldSubsetFont(NOTO_KR, KOREAN, { targetFormat: 'woff2' }),
    subsetFontSync: () => subsetFontSync(NOTO_KR, { text: KOREAN, format: 'woff2' }),
    subsetFont: () => subsetFont(NOTO_KR, { text: KOREAN, format: 'woff2' }),
    'subsetFontSync, openFont snapshot': () => subsetFontSync(NOTO_KR_FILE, { text: KOREAN, format: 'woff2' }),
  }),
)

report(
  'Static instance of Inter (wght 700, opsz 14) to WOFF2: ASCII',
  await measureAsync({
    'subset-font': () => oldSubsetFont(INTER, ASCII, { targetFormat: 'woff2', variationAxes: STATIC_AXES }),
    subsetFontSync: () => subsetFontSync(INTER, { text: ASCII, format: 'woff2', axes: STATIC_AXES }),
  }),
)

report(
  'Subset to TrueType (sfnt), no WOFF2 compression',
  await measureAsync({
    'subset-font, Inter': () => oldSubsetFont(INTER, ASCII, { targetFormat: 'sfnt' }),
    'subsetFontSync, Inter': () => subsetFontSync(INTER, { text: ASCII, format: 'sfnt' }),
    'subset-font, Noto Sans KR': () => oldSubsetFont(NOTO_KR, KOREAN, { targetFormat: 'sfnt' }),
    'subsetFontSync, Noto Sans KR': () => subsetFontSync(NOTO_KR, { text: KOREAN, format: 'sfnt' }),
  }),
)

// subset-font runs one call at a time, so Promise.all does not make it
// faster. subsetFont runs on the libuv thread pool, which has 4 threads by
// default (UV_THREADPOOL_SIZE).
report(
  `${PAGES} WOFF2 subsets of Noto Sans KR, 293 or 294 syllables each`,
  await measureAsync(
    {
      'subset-font, Promise.all': () =>
        Promise.all(PAGE_TEXTS.map((text) => oldSubsetFont(NOTO_KR, text, { targetFormat: 'woff2' }))),
      'subsetFontSync, one at a time': () =>
        PAGE_TEXTS.map((text) => subsetFontSync(NOTO_KR_FILE, { text, format: 'woff2' })),
      'subsetFont, Promise.all': () =>
        Promise.all(PAGE_TEXTS.map((text) => subsetFont(NOTO_KR_FILE, { text, format: 'woff2' }))),
    },
    { runs: 3, minCalls: 3, warmup: 1 },
  ),
)
