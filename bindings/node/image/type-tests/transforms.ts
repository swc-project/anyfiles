import { crop, cropSync, quantizeSync, resize, resizeSync } from '../index.js'
import type { CropOptions, RawImage, ResizeOptions } from '../index.js'

declare const src: RawImage
declare const size: ResizeOptions
declare const options: CropOptions
const rect = { x: 0, y: 0, width: 1, height: 1 }
resizeSync(src, { height: 1 }).width
resizeSync(src, { width: 1, output: { format: 'png' } }).byteLength
cropSync(src, rect).width
cropSync(src, rect, { output: { format: 'png' } }).byteLength
resizeSync(quantizeSync(src, { output: 'raw' }), { width: 1 })
// @ts-expect-error An index byte is not an RGBA pixel.
resizeSync(quantizeSync(src), { width: 1 })
// @ts-expect-error A resize needs a dimension.
resizeSync(src, {})
// @ts-expect-error The result can be an encoded file.
resizeSync(src, size).width
// @ts-expect-error The result can be an encoded file.
cropSync(src, rect, options).width
// @ts-expect-error The result can be an encoded file.
resize(src, size).then(image => image.width)
// @ts-expect-error The result can be an encoded file.
crop(src, rect, options).then(image => image.width)
