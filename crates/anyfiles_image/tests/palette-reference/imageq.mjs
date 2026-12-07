// Prints the reference cases of the 'wu', 'neuquant', 'neuquant-float', and
// 'rgbquant' algorithms and of `Palette.sort()` with image-q 4.0.0.
//
// Run: `npm install --ignore-scripts image-q@4.0.0` in a temporary
// directory, then
// `NODE_PATH=<dir>/node_modules node imageq.mjs <wu|neuquant|neuquant-float|rgbquant|sort>`.
// 'wu' needs `--max-old-space-size=8192` for 6 bits.
// The output is Rust source for the `CASES` constants of
// `src/palette/algorithm/{wu,neuquant,rgbquant}.rs`.

import { createRequire } from 'node:module'
import { testImage } from './test_image.mjs'

const require = createRequire(import.meta.url)
const iq = require('image-q')

const DISTANCES = {
  euclidean: 'Euclidean',
  'euclidean-bt709': 'EuclideanBT709',
  'euclidean-bt709-noalpha': 'EuclideanBT709NoAlpha',
  manhattan: 'Manhattan',
  'manhattan-bt709': 'ManhattanBT709',
  'manhattan-nommyde': 'ManhattanNommyde',
  'cie94-textiles': 'CIE94Textiles',
  'cie94-graphic-arts': 'CIE94GraphicArts',
  ciede2000: 'CIEDE2000',
  'color-metric': 'CMetric',
  pngquant: 'PNGQuant',
}

const newDistance = (name) => new iq.distance[DISTANCES[name]]()

/** Returns the images of a spec `kind:seed:WxH+...` with alpha 255 when `alpha` is false. */
export function images(spec, alpha) {
  return spec.split('+').map((one) => {
    const [kind, seed, size] = one.split(':')
    const [w, h] = size.split('x').map(Number)
    const image = testImage(Number(seed), w, h, kind)
    if (!alpha) for (let i = 3; i < image.data.length; i += 4) image.data[i] = 255
    return image
  })
}

export function fnv(bytes) {
  let hash = 0xcbf29ce484222325n
  for (const byte of bytes) {
    hash ^= BigInt(byte)
    hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn
  }
  return hash
}

export const hex = (v) => '0x' + v.toString(16).padStart(16, '0')

/** The population of each color: the samples whose nearest color (`calculateRaw(sample, color)`, ties to the lowest index) it is. */
function populations(colors, imgs, distanceName) {
  const distance = newDistance(distanceName)
  const counts = colors.map(() => 0n)
  const cache = new Map()
  for (const image of imgs) {
    const d = image.data
    for (let i = 0; i < d.length; i += 4) {
      const key = d[i] | (d[i + 1] << 8) | (d[i + 2] << 16) | (d[i + 3] * 2 ** 24)
      let best = cache.get(key)
      if (best === undefined) {
        let min = Number.MAX_VALUE
        best = 0
        colors.forEach((c, j) => {
          const v = distance.calculateRaw(
            d[i],
            d[i + 1],
            d[i + 2],
            d[i + 3],
            c[0],
            c[1],
            c[2],
            c[3],
          )
          if (v < min) {
            min = v
            best = j
          }
        })
        cache.set(key, best)
      }
      counts[best]++
    }
  }
  return counts
}

function populationHash(counts) {
  const bytes = []
  for (let c of counts) {
    for (let i = 0; i < 8; i++) {
      bytes.push(Number(c & 0xffn))
      c >>= 8n
    }
  }
  return fnv(bytes)
}

function run(algorithm, option, imgs, colors, distanceName) {
  const distance = newDistance(distanceName)
  let quantizer
  switch (algorithm) {
    case 'wu':
      quantizer = new iq.palette.WuQuant(distance, colors, Number(option))
      break
    case 'neuquant':
      quantizer = new iq.palette.NeuQuant(distance, colors)
      break
    case 'neuquant-float':
      quantizer = new iq.palette.NeuQuantFloat(distance, colors)
      break
    case 'rgbquant':
      quantizer = new iq.palette.RGBQuant(distance, colors, option === 'min-pop' ? 2 : 1)
      break
  }
  for (const image of imgs) {
    quantizer.sample(iq.utils.PointContainer.fromUint8Array(image.data, image.width, image.height))
  }
  const palette = quantizer.quantizeSync()
  return palette
    .getPointContainer()
    .getPointArray()
    .map((p) => [p.r, p.g, p.b, p.a])
}

function emit(algorithm, option, spec, colors, alpha, distanceName) {
  const imgs = images(spec, alpha)
  const palette = run(algorithm, option, imgs, colors, distanceName)
  const counts = populations(palette, imgs, distanceName)
  console.log(
    `        Case { option: ${JSON.stringify(option)}, images: ${JSON.stringify(spec)}, colors: ${colors}, alpha: ${alpha}, distance: ${JSON.stringify(distanceName)}, len: ${palette.length}, hash: ${hex(fnv(palette.flat()))}, population: ${hex(populationHash(counts))} },`,
  )
}

const SMALL = [
  'photo:1:1x1',
  'few-colors:2:3x2',
  'photo:3:40x30',
  'alpha:4:40x30',
  'few-colors:5:64x64',
]
const LARGE = ['photo:6:150x100', 'alpha:7:150x100']
const TWO = 'photo:8:40x30+alpha:9:20x50'
const ALL_DISTANCES = Object.keys(DISTANCES)

function cases(algorithm, options, colorList, distanceSpec) {
  for (const option of options) {
    for (const alpha of [false, true]) {
      for (const spec of [...SMALL, ...LARGE, TWO]) {
        for (const colors of colorList) emit(algorithm, option, spec, colors, alpha, 'euclidean')
      }
    }
  }
  for (const option of options) {
    for (const name of ALL_DISTANCES) {
      emit(algorithm, option, distanceSpec, 16, true, name)
      emit(algorithm, option, 'photo:10:30x20', 16, false, name)
    }
  }
}

function main(which) {
  switch (which) {
    case 'wu':
      cases('wu', ['5'], [1, 2, 16, 256, 1000], 'alpha:4:40x30')
      // image-q runs out of memory with 7 and 8 bits: it always allocates the
      // four-dimensional tables.
      for (const bits of ['1', '2', '3', '4', '6']) {
        emit('wu', bits, 'photo:3:40x30', 16, false, 'euclidean')
        emit('wu', bits, 'few-colors:5:64x64', 256, false, 'euclidean')
      }
      for (const bits of ['1', '2', '3', '4']) {
        emit('wu', bits, 'alpha:4:40x30', 16, true, 'euclidean')
      }
      break
    case 'neuquant':
    case 'neuquant-float':
      cases(which, [''], [1, 2, 16, 256, 300], 'alpha:4:40x30')
      emit(which, '', 'photo:11:600x1', 64, false, 'euclidean')
      break
    case 'rgbquant':
      cases('rgbquant', ['min-pop', 'top-pop'], [1, 2, 16, 256, 300], 'alpha:4:40x30')
      break
    case 'sort': {
      const palette = new iq.utils.Palette()
      for (const c of [
        [255, 0, 0, 255],
        [10, 10, 10, 255],
        [0, 0, 255, 255],
        [250, 250, 250, 255],
        [0, 255, 0, 255],
        [255, 0, 0, 0],
        [128, 64, 64, 255],
        [200, 100, 100, 255],
        [255, 0, 10, 255],
        [255, 10, 0, 255],
      ]) {
        palette.add(iq.utils.Point.createByQuadruplet(c))
      }
      palette.sort()
      for (const p of palette.getPointContainer().getPointArray()) {
        console.log(
          `"#${[p.r, p.g, p.b, p.a].map((v) => v.toString(16).padStart(2, '0')).join('')}",`,
        )
      }
      break
    }
    default:
      throw new Error(`unknown case set ${which}`)
  }
}

if (import.meta.url === `file://${process.argv[1]}`) main(process.argv[2])
