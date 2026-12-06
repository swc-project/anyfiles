// @swc/anyformat-image against jpeg-js.
//
// The results go to apps/docs/docs/guide/node/migrate-from-jpeg-js.mdx.

import { decodeSync, encodeSync } from '@swc/anyformat-image'
import jpeg from 'jpeg-js'

import { measure, readInput, report, versions } from './measure.mjs'

const DECODE_INPUTS = {
  'Decode 1200 × 800, baseline, 4:2:0': 'photo-1200x800-420.jpg',
  'Decode 2268 × 1512, baseline, 4:4:4': 'photo-2268x1512-444.jpg',
  'Decode 3840 × 2160, progressive, 4:4:4': 'photo-3840x2160-444-progressive.jpg',
}

versions('@swc/anyformat-image', 'jpeg-js')

for (const [title, name] of Object.entries(DECODE_INPUTS)) {
  const file = readInput(name)
  report(
    title,
    measure({
      'jpeg-js': () => jpeg.decode(file, { maxMemoryUsageInMB: 4096 }),
      '@swc/anyformat-image': () => decodeSync(file),
    }),
  )
}

// The encode input is the decoded 2268 × 1512 photo.
const decoded = decodeSync(readInput('photo-2268x1512-444.jpg'))
const image = { width: decoded.width, height: decoded.height, data: decoded.data }
const options = {
  "@swc/anyformat-image, '4:4:4'": { format: 'jpeg', quality: 80, chromaSubsampling: '4:4:4' },
  "@swc/anyformat-image, '4:2:0' (default)": { format: 'jpeg', quality: 80 },
}
for (const [name, option] of Object.entries(options)) {
  console.log(`${name}: ${Math.round(encodeSync(image, option).length / 1024)} KiB`)
}
console.log(`jpeg-js: ${Math.round(jpeg.encode(image, 80).data.length / 1024)} KiB`)
report(
  'Encode 2268 × 1512 at quality 80',
  measure({
    'jpeg-js': () => jpeg.encode(image, 80),
    ...Object.fromEntries(Object.entries(options).map(([name, option]) => [name, () => encodeSync(image, option)])),
  }),
)
