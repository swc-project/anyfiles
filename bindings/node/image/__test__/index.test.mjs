import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  compareImages,
  compareImagesSync,
  decode,
  decodeSync,
  detect,
  encode,
  encodeSync,
  formatSupport,
  readImageInfo,
  readImageInfoSync,
  supportedFormats,
} from '../index.js'

const encoder = new TextEncoder()

function solid(width, height, color) {
  const data = new Uint8Array(width * height * 4)
  for (let i = 0; i < data.length; i += 4) data.set(color, i)
  return { width, height, data }
}

function checkered(width, height) {
  const image = solid(width, height, [255, 255, 255, 255])
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      if ((x + y) % 2) image.data.set([20, 40, 60, 128], (y * width + x) * 4)
    }
  }
  return image
}

test('detects a png header', () => {
  const data = Buffer.from('\x89PNG\r\n\x1a\n', 'latin1')
  assert.deepEqual(detect(data), { format: 'png', mimeType: 'image/png' })
})

test('accepts a Uint8Array', () => {
  const data = new Uint8Array(Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'))
  assert.equal(detect(data)?.format, 'png')
})

test('returns null for unknown data', () => {
  assert.equal(detect(encoder.encode('plain text')), null)
  assert.equal(detect(new Uint8Array()), null)
})

test('lists supported formats', () => {
  assert.ok(supportedFormats().includes('png'))
})

test('reports format support', () => {
  assert.ok(Object.isFrozen(formatSupport))
  assert.equal(formatSupport.length, supportedFormats().length)
  assert.deepEqual(
    formatSupport.find((support) => support.format === 'png'),
    { format: 'png', mimeType: 'image/png', readInfo: true, decode: true, encode: true },
  )
  assert.equal(formatSupport.find((support) => support.format === 'jpeg').decode, false)
})

test('encodes and decodes png', async () => {
  const image = checkered(7, 5)
  const png = encodeSync(image, { format: 'png' })
  assert.ok(Buffer.isBuffer(png))
  assert.equal(detect(png).format, 'png')

  const decoded = decodeSync(png)
  assert.equal(decoded.width, 7)
  assert.equal(decoded.height, 5)
  assert.equal(decoded.pixelFormat, 'rgba8')
  assert.ok(Buffer.isBuffer(decoded.data))
  assert.deepEqual(new Uint8Array(decoded.data), image.data)
  assert.deepEqual(decoded.info, {
    format: 'png',
    mimeType: 'image/png',
    width: 7,
    height: 5,
    hasAlpha: true,
    frameCount: 1,
    orientation: 1,
    hasIccProfile: false,
    bitDepth: 8,
    colorType: 'rgba',
    interlaced: false,
    gamma: null,
  })

  const asyncPng = await encode(image, { format: 'png' })
  const asyncDecoded = await decode(asyncPng)
  assert.deepEqual(asyncDecoded.data, decoded.data)
})

test('selects png color types', () => {
  const gray = solid(3, 2, [9, 9, 9, 255])
  for (const [image, colorType, expected] of [
    [gray, 'auto', 'gray'],
    [checkered(4, 4), 'auto', 'indexed'],
    [gray, 'rgb', 'rgb'],
    [gray, 'gray-alpha', 'gray-alpha'],
  ]) {
    const png = encodeSync(image, { format: 'png', colorType, compression: 'high', filter: 'paeth' })
    assert.equal(readImageInfoSync(png).colorType, expected, colorType)
    assert.deepEqual(new Uint8Array(decodeSync(png).data), image.data, colorType)
  }
})

test('accepts ImageData-like and pngjs-like images', () => {
  const image = checkered(2, 2)
  const clamped = { width: 2, height: 2, data: new Uint8ClampedArray(image.data) }
  const buffer = { width: 2, height: 2, data: Buffer.from(image.data), gamma: 0, depth: 8 }
  assert.deepEqual(encodeSync(clamped, { format: 'png' }), encodeSync(buffer, { format: 'png' }))
})

test('reads image info', async () => {
  const png = encodeSync(solid(9, 4, [1, 2, 3, 255]), { format: 'png', colorType: 'rgb' })
  const info = await readImageInfo(png)
  assert.equal(info.width, 9)
  assert.equal(info.colorType, 'rgb')
  assert.equal(info.hasAlpha, false)
})

test('reports decode errors with codes', async () => {
  const png = encodeSync(checkered(8, 8), { format: 'png' })
  assert.throws(() => decodeSync(png.subarray(0, png.length - 20)), {
    code: 'ERR_IMAGE_DECODE',
    format: 'png',
  })
  assert.throws(() => decodeSync(encoder.encode('plain text')), { code: 'ERR_UNSUPPORTED_FORMAT' })
  assert.throws(() => decodeSync(Buffer.from('\xff\xd8\xff\xe0', 'latin1')), {
    code: 'ERR_UNSUPPORTED_FORMAT',
    format: 'jpeg',
  })
  assert.throws(() => decodeSync(png, { formats: ['jpeg'] }), { code: 'ERR_UNSUPPORTED_FORMAT' })
  assert.throws(() => decodeSync(png, { maxPixels: 63 }), { code: 'ERR_IMAGE_LIMIT' })
  assert.throws(() => decodeSync(png, { orientation: 'sideways' }), {
    code: 'ERR_INVALID_ARG_VALUE',
  })
  await assert.rejects(decode(png.subarray(0, 40)), { code: 'ERR_IMAGE_DECODE' })
})

test('can skip the crc check', () => {
  const image = checkered(3, 3)
  const png = Buffer.from(encodeSync(image, { format: 'png' }))
  // The CRC of the IHDR chunk is at bytes 29 to 32.
  png[30] ^= 0xff
  assert.throws(() => decodeSync(png), { code: 'ERR_IMAGE_DECODE' })
  assert.deepEqual(new Uint8Array(decodeSync(png, { png: { checkCrc: false } }).data), image.data)
})

test('reports argument errors of async functions as rejections', async () => {
  const result = decode(42)
  assert.ok(result instanceof Promise)
  await assert.rejects(result, { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => decodeSync('text'), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(encode(solid(1, 1, [0, 0, 0, 0]), { format: 'gif' }), {
    code: 'ERR_UNSUPPORTED_FORMAT',
  })
})

test('validates raw images', () => {
  assert.throws(() => encodeSync({ width: 2, height: 2, data: new Uint8Array(15) }, { format: 'png' }), {
    code: 'ERR_INVALID_IMAGE',
  })
  assert.throws(() => encodeSync({ width: 1.5, height: 2, data: new Uint8Array(12) }, { format: 'png' }), {
    code: 'ERR_INVALID_IMAGE',
  })
  assert.throws(
    () => encodeSync(solid(1, 1, [0, 0, 0, 0]), { format: 'png', background: [0, 0, 256] }),
    { code: 'ERR_INVALID_ARG_VALUE' },
  )
})

test('compares raw images', async () => {
  const a = solid(6, 4, [255, 255, 255, 255])
  const b = solid(6, 4, [255, 255, 255, 255])
  b.data.set([0, 0, 0, 255], (2 * 6 + 3) * 4)

  const result = await compareImages(a, b, { diff: 'raw', windowSize: 3 })
  assert.equal(result.diffPixels, 1)
  assert.equal(result.antialiasedPixels, 0)
  assert.equal(result.windowDiffPixels, 1)
  assert.deepEqual(result.diffBounds, { x: 3, y: 2, width: 1, height: 1 })
  assert.equal(result.diffEncoded, null)
  assert.equal(result.diffImage.width, 6)
  assert.deepEqual([...result.diffImage.data.subarray(60, 64)], [255, 0, 0, 255])

  const same = compareImagesSync(a, a)
  assert.equal(same.diffPixels, 0)
  assert.equal(same.windowDiffPixels, null)
  assert.equal(same.diffBounds, null)
  assert.equal(same.diffImage, null)
})

test('compares encoded files and encodes the diff', () => {
  const a = solid(5, 5, [0, 0, 0, 255])
  const b = solid(5, 5, [255, 255, 255, 255])
  const aPng = encodeSync(a, { format: 'png' })
  const result = compareImagesSync(aPng, b, {
    diff: { format: 'png' },
    diffColorAlt: [0, 255, 0],
    includeAA: true,
  })
  assert.equal(result.diffPixels, 25)
  const diff = decodeSync(result.diffEncoded)
  assert.deepEqual([...diff.data.subarray(0, 4)], [255, 0, 0, 255])

  const reverse = compareImagesSync(b, aPng, { diff: 'raw', diffColorAlt: [0, 255, 0] })
  assert.deepEqual([...reverse.diffImage.data.subarray(0, 4)], [0, 255, 0, 255])

  const same = compareImagesSync(aPng, Buffer.from(aPng))
  assert.equal(same.diffPixels, 0)
  assert.equal(same.width, 5)
})

test('reports a size mismatch with the dimensions', async () => {
  await assert.rejects(compareImages(solid(2, 3, [0, 0, 0, 255]), solid(3, 2, [0, 0, 0, 255])), {
    code: 'ERR_IMAGE_SIZE_MISMATCH',
    expected: { width: 2, height: 3 },
    actual: { width: 3, height: 2 },
  })
})

test('validates compare options', () => {
  const image = solid(2, 2, [0, 0, 0, 255])
  for (const options of [
    { threshold: 1.5 },
    { algorithm: 'pixelmatch9' },
    { diffColor: [1, 2] },
    { diff: 'png' },
    { ignoreMask: new Uint8Array(3) },
  ]) {
    assert.throws(() => compareImagesSync(image, image, options), { code: 'ERR_INVALID_ARG_VALUE' })
  }
})

test('treats null options as the defaults', async () => {
  const a = solid(4, 4, [10, 20, 30, 255])
  const nulls = {
    algorithm: null,
    threshold: null,
    includeAA: null,
    alpha: null,
    aaColor: null,
    diffColor: null,
    diffColorAlt: null,
    diffMask: null,
    checkerboard: null,
    windowSize: null,
    ignoreMask: null,
    decode: { formats: null, maxPixels: null, orientation: null, pixelFormat: null, png: null },
    diff: null,
  }
  assert.equal(compareImagesSync(a, a, nulls).diffPixels, 0)
  assert.equal((await compareImages(a, a, null)).diffImage, null)
  const png = encodeSync(a, { format: 'png', colorType: null, compression: null, filter: null, background: null })
  assert.equal(decodeSync(png, { png: { checkCrc: null }, maxPixels: null }).width, 4)
  assert.equal(readImageInfoSync(png, { formats: null }).width, 4)
})

test('reports arguments of a wrong type as ERR_INVALID_ARG_TYPE', async () => {
  const image = solid(2, 2, [0, 0, 0, 255])
  const wrongType = { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' }
  assert.throws(() => compareImagesSync(image, image, { includeAA: 1 }), wrongType)
  assert.throws(() => compareImagesSync(image, image, { threshold: '0.1' }), wrongType)
  assert.throws(() => encodeSync(image), wrongType)
  assert.throws(() => encodeSync(image, { format: 'png', compression: 9 }), wrongType)
  assert.throws(() => decodeSync(encoder.encode('x'), { maxPixels: '5' }), wrongType)
  assert.throws(() => detect(123), wrongType)
  await assert.rejects(compareImages(image, image, { diffColor: 'red' }), wrongType)
})

test('copies the inputs of asynchronous calls', async () => {
  const a = solid(64, 64, [10, 20, 30, 255])
  const b = solid(64, 64, [10, 20, 30, 255])
  const pending = compareImages(a, b, { diff: 'raw' })
  b.data.fill(0)
  assert.equal((await pending).diffPixels, 0)

  const png = encodeSync(a, { format: 'png' })
  const decoding = decode(png)
  png.fill(0)
  assert.equal((await decoding).width, 64)

  const encoding = encode(a, { format: 'png' })
  a.data.fill(0)
  assert.deepEqual([...decodeSync(await encoding).data.subarray(0, 4)], [10, 20, 30, 255])
})

test('checks the header of identical encoded inputs', () => {
  const png = encodeSync(solid(4, 4, [0, 0, 0, 255]), { format: 'png' })
  assert.throws(() => compareImagesSync(png, Buffer.from(png), { decode: { maxPixels: 8 } }), {
    code: 'ERR_IMAGE_LIMIT',
  })
})

test('reads options from a prototype and from getters', () => {
  const a = solid(2, 1, [255, 255, 255, 255])
  const b = solid(2, 1, [255, 255, 255, 255])
  b.data.set([250, 250, 250, 255], 0)
  assert.equal(compareImagesSync(a, b, { threshold: 0 }).diffPixels, 1)
  assert.equal(compareImagesSync(a, b, Object.create({ threshold: 0 })).diffPixels, 1)
  class Options {
    get threshold() {
      return 0
    }
  }
  assert.equal(compareImagesSync(a, b, new Options()).diffPixels, 1)
  const png = encodeSync(a, Object.create({ format: 'png' }))
  assert.ok(compareImagesSync(a, b, { threshold: 0, diff: Object.create({ format: 'png' }) }).diffEncoded)
  assert.equal(decodeSync(png).width, 2)
})

test('rejects options that are not objects', async () => {
  const image = solid(1, 1, [0, 0, 0, 255])
  const wrongType = { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' }
  assert.throws(() => compareImagesSync(image, image, 0.5), wrongType)
  assert.throws(() => compareImagesSync(image, image, 'raw'), wrongType)
  assert.throws(() => decodeSync(encodeSync(image, { format: 'png' }), 'png'), wrongType)
  assert.throws(() => encodeSync(image, null), wrongType)
  await assert.rejects(compareImages(image, image, { decode: 1 }), wrongType)
})

test('names the input of a comparison that failed', async () => {
  const png = encodeSync(solid(2, 2, [0, 0, 0, 255]), { format: 'png' })
  const broken = png.subarray(0, png.length - 20)
  await assert.rejects(compareImages(png, broken), { code: 'ERR_IMAGE_DECODE', format: 'png', input: 'b' })
  assert.throws(() => compareImagesSync(broken, png), { code: 'ERR_IMAGE_DECODE', input: 'a' })
  assert.throws(() => compareImagesSync(encoder.encode('<html>'), png), {
    code: 'ERR_UNSUPPORTED_FORMAT',
    input: 'a',
  })
})

test('returns buffers that can be transferred', async () => {
  const image = solid(4, 4, [1, 2, 3, 255])
  const png = await encode(image, { format: 'png' })
  const decoded = decodeSync(png)
  const diff = compareImagesSync(image, image, { diff: 'raw' })
  for (const buffer of [png, decoded.data, diff.diffImage.data]) {
    const length = buffer.length
    const copy = structuredClone(buffer, { transfer: [buffer.buffer] })
    assert.equal(copy.length, length)
  }
})

test('describes arguments of a wrong type clearly', async () => {
  const png = encodeSync(solid(1, 1, [0, 0, 0, 255]), { format: 'png' })
  assert.throws(() => decodeSync(new Uint8ClampedArray(png)), {
    code: 'ERR_INVALID_ARG_TYPE',
    message: 'The "data" argument must be a Uint8Array, for example a Buffer. Received an instance of Uint8ClampedArray',
  })
  assert.throws(() => compareImagesSync(new Uint16Array(4), png), { code: 'ERR_INVALID_ARG_TYPE', message: /"a" argument/ })
  assert.throws(() => encodeSync({ width: 1, height: 1, data: 'x' }, { format: 'png' }), {
    code: 'ERR_INVALID_ARG_TYPE',
    message: /"image\.data" property/,
  })
  await assert.rejects(readImageInfo(new ArrayBuffer(4)), { code: 'ERR_INVALID_ARG_TYPE' })
  const broken = Buffer.from(png)
  broken[broken.length - 13] ^= 1
  assert.throws(() => decodeSync(broken), (error) => error.code === 'ERR_IMAGE_DECODE' && !error.message.includes('ChunkType'))
})

test('names the option of a wrong type', () => {
  const image = solid(2, 2, [0, 0, 0, 255])
  assert.throws(() => compareImagesSync(image, image, { diff: { format: 'png', compression: 9 } }), {
    code: 'ERR_INVALID_ARG_TYPE',
    message: 'The "options.diff.compression" property must be a string. Received type number',
  })
  assert.throws(() => compareImagesSync(image, image, { diff: {} }), { message: /"options\.diff\.format"/ })
  assert.throws(() => decodeSync(encodeSync(image, { format: 'png' }), { png: { checkCrc: 'no' } }), {
    message: /"options\.png\.checkCrc" property must be a boolean/,
  })
  assert.throws(() => compareImagesSync(image, image, { algorithm: 'pixelmatch5' }), {
    code: 'ERR_INVALID_ARG_VALUE',
    message: `algorithm must be 'pixelmatch8', 'pixelmatch7', or 'pixelmatch6', not "pixelmatch5"`,
  })
})

test('names the raw input of a comparison that is not valid', () => {
  const image = solid(2, 2, [0, 0, 0, 255])
  assert.throws(() => compareImagesSync(image, { width: 2, height: 2, data: new Uint8Array(3) }), {
    code: 'ERR_INVALID_IMAGE',
    input: 'b',
  })
})

test('records the stack of the call in asynchronous errors', async () => {
  const png = encodeSync(solid(2, 2, [0, 0, 0, 255]), { format: 'png' })
  async function callerOfDecode() {
    return decode(png.subarray(0, 20))
  }
  await assert.rejects(callerOfDecode(), (error) => error.stack.includes('callerOfDecode'))
})

test('checks the properties of raw images and keeps errors of the caller', () => {
  const image = solid(2, 2, [0, 0, 0, 255])
  assert.throws(() => encodeSync({ width: '2', height: 2, data: image.data }, { format: 'png' }), {
    code: 'ERR_INVALID_ARG_TYPE',
    message: 'The "image.width" property must be a number. Received type string',
  })
  assert.throws(() => compareImagesSync(image, { width: 2, height: 2 }), { code: 'ERR_INVALID_ARG_TYPE', input: 'b' })
  const own = new TypeError('thrown by a getter')
  const throwing = {
    get width() {
      throw own
    },
  }
  assert.throws(
    () => encodeSync(throwing, { format: 'png' }),
    (error) => error === own && error.code === undefined,
  )
  assert.throws(() => compareImagesSync(image, solid(2, 3, [0, 0, 0, 255])), {
    message: 'the images have different dimensions: a is 2x2, b is 2x3',
  })
})
