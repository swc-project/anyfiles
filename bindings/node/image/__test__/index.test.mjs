import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  alphaBounds,
  alphaBoundsSync,
  compareImages,
  compareImagesSync,
  crop,
  cropSync,
  decode,
  decodeSync,
  detect,
  detectSync,
  encode,
  encodeSync,
  formatSupport,
  readImageInfo,
  readImageInfoSync,
  resize,
  resizeSync,
  ssim,
  ssimSync,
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
  assert.deepEqual(detectSync(data), { format: 'png', mimeType: 'image/png' })
})

test('accepts a Uint8Array', () => {
  const data = new Uint8Array(Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'))
  assert.equal(detectSync(data)?.format, 'png')
})

test('returns null for unknown data', () => {
  assert.equal(detectSync(encoder.encode('plain text')), null)
  assert.equal(detectSync(new Uint8Array()), null)
})

test('detect gives the result of detectSync on the thread pool', async () => {
  const data = Buffer.from('\x89PNG\r\n\x1a\n', 'latin1')
  const promise = detect(data)
  assert.ok(promise instanceof Promise)
  assert.deepEqual(await promise, detectSync(data))
  assert.equal(await detect(encoder.encode('plain text')), null)
  assert.equal(await detect(new Uint8Array()), null)
})

test('detect copies the input before it returns', async () => {
  const data = Buffer.from('\x89PNG\r\n\x1a\n', 'latin1')
  const promise = detect(data)
  data.fill(0)
  assert.equal((await promise)?.format, 'png')
})

test('detect rejects an argument of a wrong type', async () => {
  const promise = detect('text')
  assert.ok(promise instanceof Promise)
  await assert.rejects(promise)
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
  assert.deepEqual(
    formatSupport.find((support) => support.format === 'jpeg'),
    { format: 'jpeg', mimeType: 'image/jpeg', readInfo: true, decode: true, encode: true },
  )
  assert.equal(formatSupport.find((support) => support.format === 'gif').decode, false)
})

test('encodes and decodes png', async () => {
  const image = checkered(7, 5)
  const png = encodeSync(image, { format: 'png' })
  assert.ok(Buffer.isBuffer(png))
  assert.equal(detectSync(png).format, 'png')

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

test('encodes and decodes jpeg', async () => {
  const image = solid(19, 7, [200, 100, 50, 255])
  const jpeg = await encode(image, { format: 'jpeg', quality: 95 })
  assert.ok(Buffer.isBuffer(jpeg))
  assert.equal(detectSync(jpeg).format, 'jpeg')
  const decoded = decodeSync(jpeg)
  assert.equal(decoded.width, 19)
  assert.equal(decoded.height, 7)
  for (let i = 0; i < decoded.data.length; i += 4) {
    const pixel = [...decoded.data.subarray(i, i + 4)]
    assert.ok(pixel.every((value, channel) => Math.abs(value - image.data[i + channel]) <= 3), `${pixel}`)
  }
  // The object has the fields of JPEG only, not the fields of PNG.
  assert.deepEqual(await readImageInfo(jpeg), {
    format: 'jpeg',
    mimeType: 'image/jpeg',
    width: 19,
    height: 7,
    hasAlpha: false,
    frameCount: 1,
    orientation: 1,
    hasIccProfile: false,
    progressive: false,
    colorSpace: 'ycbcr',
  })
})

test('applies the jpeg encode options', () => {
  const image = checkered(16, 16)
  const progressive = encodeSync(image, { format: 'jpeg', progressive: true, chromaSubsampling: '4:4:4' })
  assert.equal(readImageInfoSync(progressive).progressive, true)
  const gray = encodeSync(image, { format: 'jpeg', colorType: 'gray', background: [0, 0, 0] })
  assert.equal(readImageInfoSync(gray).colorSpace, 'gray')
  const low = encodeSync(image, { format: 'jpeg', quality: 1 })
  const high = encodeSync(image, { format: 'jpeg', quality: 100 })
  assert.ok(low.length < high.length)
})

test('rejects invalid jpeg encode options', () => {
  const image = solid(2, 2, [1, 2, 3, 255])
  for (const quality of [0, 101, 1.5]) {
    assert.throws(() => encodeSync(image, { format: 'jpeg', quality }), { code: 'ERR_INVALID_ARG_VALUE' })
  }
  assert.throws(() => encodeSync(image, { format: 'jpeg', quality: 'high' }), { code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => encodeSync(image, { format: 'jpeg', chromaSubsampling: '4:1:1' }), {
    code: 'ERR_INVALID_ARG_VALUE',
  })
  assert.throws(() => encodeSync(image, { format: 'jpeg', colorType: 'rgba' }), { code: 'ERR_INVALID_ARG_VALUE' })
  assert.throws(() => encodeSync(image, { format: 'jpeg', compression: 'high' }), {
    code: 'ERR_INVALID_ARG_VALUE',
    message: 'compression is not an option of jpeg',
  })
  assert.throws(() => encodeSync(image, { format: 'png', quality: 80 }), {
    code: 'ERR_INVALID_ARG_VALUE',
    message: 'quality is not an option of png',
  })
})

test('reports decode errors with codes', async () => {
  const png = encodeSync(checkered(8, 8), { format: 'png' })
  assert.throws(() => decodeSync(png.subarray(0, png.length - 20)), {
    code: 'ERR_IMAGE_DECODE',
    format: 'png',
  })
  assert.throws(() => decodeSync(encoder.encode('plain text')), { code: 'ERR_UNSUPPORTED_FORMAT' })
  assert.throws(() => decodeSync(Buffer.from('GIF89a\x01\x00\x01\x00', 'latin1')), {
    code: 'ERR_UNSUPPORTED_FORMAT',
    format: 'gif',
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

test('returns the decoded inputs', async () => {
  const a = solid(3, 2, [0, 0, 0, 255])
  const b = solid(3, 2, [255, 255, 255, 255])
  const aPng = encodeSync(a, { format: 'png' })
  const bPng = encodeSync(b, { format: 'png' })

  const result = await compareImages(aPng, bPng, { diff: 'raw', decoded: true })
  assert.equal(result.diffPixels, 6)
  assert.equal(result.diffImage.width, 3)
  for (const [decoded, expected] of [
    [result.decodedA, a],
    [result.decodedB, b],
  ]) {
    assert.equal(decoded.width, 3)
    assert.equal(decoded.height, 2)
    assert.equal(decoded.pixelFormat, 'rgba8')
    assert.ok(Buffer.isBuffer(decoded.data))
    assert.deepEqual([...decoded.data], [...expected.data])
  }

  // A raw input is not copied into the result.
  const mixed = compareImagesSync(a, bPng, { decoded: true })
  assert.equal(mixed.decodedA, null)
  assert.deepEqual([...mixed.decodedB.data], [...b.data])

  // Byte-identical files are decoded when `decoded` is true.
  const same = compareImagesSync(aPng, Buffer.from(aPng), { decoded: true })
  assert.equal(same.diffPixels, 0)
  assert.deepEqual([...same.decodedA.data], [...a.data])
  assert.deepEqual([...same.decodedB.data], [...a.data])

  const without = compareImagesSync(aPng, bPng)
  assert.equal(without.decodedA, null)
  assert.equal(without.decodedB, null)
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

test('shows the number of a bad option as JavaScript formats it', async () => {
  const image = solid(2, 2, [0, 0, 0, 255])
  const invalid = (message) => ({ code: 'ERR_INVALID_ARG_VALUE', message })
  assert.throws(() => compareImagesSync(image, image, { threshold: 1.5 }), invalid('threshold must be from 0 to 1, not 1.5'))
  assert.throws(() => compareImagesSync(image, image, { alpha: -1 }), invalid('alpha must be from 0 to 1, not -1'))
  assert.throws(() => compareImagesSync(image, image, { threshold: Infinity }), invalid('threshold must be from 0 to 1, not Infinity'))
  await assert.rejects(compareImages(image, image, { alpha: 2 }), invalid('alpha must be from 0 to 1, not 2'))
  await assert.rejects(decode(encoder.encode('x'), { maxPixels: 0.5 }), invalid('maxPixels must be a positive integer, not 0.5'))
  assert.throws(() => decodeSync(encoder.encode('x'), { maxPixels: 0.5 }), invalid('maxPixels must be a positive integer, not 0.5'))
  assert.throws(() => encodeSync(image, { format: 'jpeg', quality: 101 }), invalid('quality must be an integer from 1 to 100, not 101'))
  assert.throws(() => encodeSync(image, { format: 'jpeg', quality: 1e21 }), invalid('quality must be an integer from 1 to 100, not 1e+21'))
  assert.throws(() => cropSync(image, { x: 0.25, y: 0, width: 1, height: 1 }), invalid(/^rect\.x must be an integer from 0 to \d+, not 0\.25$/))
  assert.throws(() => compareImagesSync({ width: 1.5, height: 2, data: image.data }, image), {
    code: 'ERR_INVALID_IMAGE',
    input: 'a',
    message: /^input a: invalid image: width must be an integer from 1 to \d+, not 1\.5$/,
  })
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
    decoded: null,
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
  assert.throws(() => compareImagesSync(image, image, { decoded: 1 }), wrongType)
  assert.throws(() => encodeSync(image), wrongType)
  assert.throws(() => encodeSync(image, { format: 'png', compression: 9 }), wrongType)
  assert.throws(() => decodeSync(encoder.encode('x'), { maxPixels: '5' }), wrongType)
  assert.throws(() => detectSync(123), wrongType)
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

// A small pseudo-random generator, so that the failures can be repeated.
function random(seed) {
  let state = seed
  return () => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0
    return state >>> 8
  }
}

function noise(next, width, height) {
  const data = new Uint8Array(width * height * 4)
  for (let i = 0; i < data.length; i++) data[i] = next() & 255
  return { width, height, data }
}

// The reference of the box filter (issue #17).
function boxResample(source, sourceWidth, sourceHeight, target, targetWidth, targetHeight) {
  const xRatio = sourceWidth / targetWidth
  const yRatio = sourceHeight / targetHeight
  for (let ty = 0; ty < targetHeight; ty += 1) {
    const y0 = Math.floor(ty * yRatio)
    const y1 = Math.min(sourceHeight, Math.max(y0 + 1, Math.floor((ty + 1) * yRatio)))
    for (let tx = 0; tx < targetWidth; tx += 1) {
      const x0 = Math.floor(tx * xRatio)
      const x1 = Math.min(sourceWidth, Math.max(x0 + 1, Math.floor((tx + 1) * xRatio)))
      let r = 0, g = 0, b = 0, a = 0, count = 0
      for (let y = y0; y < y1; y += 1) {
        let offset = (y * sourceWidth + x0) * 4
        for (let x = x0; x < x1; x += 1) {
          r += source[offset]; g += source[offset + 1]; b += source[offset + 2]; a += source[offset + 3]
          offset += 4
          count += 1
        }
      }
      const at = (ty * targetWidth + tx) * 4
      target[at] = Math.round(r / count)
      target[at + 1] = Math.round(g / count)
      target[at + 2] = Math.round(b / count)
      target[at + 3] = Math.round(a / count)
    }
  }
}

function referenceResize(image, width, height) {
  const target = new Uint8Array(width * height * 4)
  boxResample(image.data, image.width, image.height, target, width, height)
  return target
}

// The reference of alphaBounds (issue #18).
function referenceAlphaBounds({ width, height, data }, minAlpha = 255) {
  let left = width, top = height, right = -1, bottom = -1
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      if (data[(y * width + x) * 4 + 3] < minAlpha) continue
      if (x < left) left = x
      if (x > right) right = x
      if (y < top) top = y
      if (y > bottom) bottom = y
    }
  }
  return right < 0 ? null : { x: left, y: top, width: right - left + 1, height: bottom - top + 1 }
}

test('resizes with the box filter as the reference does', async () => {
  const next = random(17)
  const sizes = [
    // Integer ratios, non-integer ratios, a ratio of 1, upscaling, and mixed.
    [[8, 6], [4, 3]],
    [[30, 18], [15, 9]],
    [[30, 18], [8, 5]],
    [[17, 13], [5, 4]],
    [[9, 9], [9, 9]],
    [[3, 2], [8, 7]],
    [[16, 3], [6, 9]],
    [[128, 1947], [5, 77]],
  ]
  for (let i = 0; i < 60; i++) {
    sizes.push([[1 + (next() % 50), 1 + (next() % 50)], [1 + (next() % 50), 1 + (next() % 50)]])
  }
  for (const [[sw, sh], [tw, th]] of sizes) {
    const image = noise(next, sw, sh)
    const expected = referenceResize(image, tw, th)
    const result = resizeSync(image, { width: tw, height: th, filter: 'box' })
    assert.equal(result.width, tw)
    assert.equal(result.height, th)
    assert.equal(result.pixelFormat, 'rgba8')
    assert.ok(Buffer.isBuffer(result.data))
    assert.deepEqual(new Uint8Array(result.data), expected, `${sw}x${sh} -> ${tw}x${th}`)
    const asyncResult = await resize(image, { width: tw, height: th })
    assert.deepEqual(new Uint8Array(asyncResult.data), expected)
  }
})

test('resizes an encoded file to an encoded file', async () => {
  const image = noise(random(3), 40, 30)
  const png = encodeSync(image, { format: 'png' })
  const output = await resize(png, { width: 20, output: { format: 'png', compression: 'fastest' } })
  assert.ok(Buffer.isBuffer(output))
  const decoded = decodeSync(output)
  assert.equal(decoded.width, 20)
  assert.equal(decoded.height, 15)
  assert.deepEqual(new Uint8Array(decoded.data), referenceResize(image, 20, 15))
  const raw = resizeSync(png, { width: 20, height: 15, output: 'raw' })
  assert.deepEqual(raw.data, decoded.data)
})

test('copies an image of the requested size', () => {
  const image = noise(random(4), 6, 5)
  for (const filter of ['box', 'nearest']) {
    const result = resizeSync(image, { width: 6, height: 5, filter })
    assert.deepEqual(new Uint8Array(result.data), image.data)
    assert.notEqual(result.data.buffer, image.data.buffer)
  }
})

test('keeps the aspect ratio', () => {
  const image = solid(2880, 1800, [1, 2, 3, 4])
  const size = (options) => {
    const { width, height } = resizeSync(image, { ...options, filter: 'nearest' })
    return [width, height]
  }
  assert.deepEqual(size({ width: 768 }), [768, 480])
  assert.deepEqual(size({ height: 480 }), [768, 480])
  assert.deepEqual(size({ width: 768, height: 768, fit: 'inside' }), [768, 480])
  assert.deepEqual(size({ width: 768, height: 768, fit: 'outside' }), [1229, 768])
  assert.deepEqual(size({ width: 100, height: 100 }), [100, 100])
})

test('resizes with the nearest filter', () => {
  const image = { width: 4, height: 1, data: Uint8Array.from({ length: 16 }, (_, i) => i) }
  const result = resizeSync(image, { width: 2, height: 1, filter: 'nearest' })
  assert.deepEqual([...result.data], [4, 5, 6, 7, 12, 13, 14, 15])
})

test('validates resize options', async () => {
  const image = solid(4, 4, [0, 0, 0, 255])
  const invalid = { code: 'ERR_INVALID_ARG_VALUE' }
  assert.throws(() => resizeSync(image, {}), invalid)
  assert.throws(() => resizeSync(image, { width: 0 }), invalid)
  assert.throws(() => resizeSync(image, { width: 1.5 }), invalid)
  assert.throws(() => resizeSync(image, { width: 2 ** 31 }), invalid)
  assert.throws(() => resizeSync(image, { width: 2, filter: 'lanczos' }), invalid)
  assert.throws(() => resizeSync(image, { width: 2, fit: 'cover' }), invalid)
  assert.throws(() => resizeSync(image, { width: 2, output: 'png' }), invalid)
  assert.throws(() => resizeSync(image, null), { code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => resizeSync(image, { width: '2' }), { code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => resizeSync(new Float32Array(4), { width: 2 }), { code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(resize(image, {}), invalid)
  await assert.rejects(resize(encoder.encode('plain text'), { width: 2 }), (error) => {
    assert.equal(error.code, 'ERR_UNSUPPORTED_FORMAT')
    assert.equal(error.input, undefined)
    return true
  })
})

test('crops an image', async () => {
  const image = noise(random(5), 7, 6)
  const rect = { x: 2, y: 1, width: 4, height: 3 }
  const expected = new Uint8Array(4 * 3 * 4)
  for (let y = 0; y < 3; y++) {
    expected.set(image.data.subarray(((y + 1) * 7 + 2) * 4, ((y + 1) * 7 + 6) * 4), y * 16)
  }
  const result = cropSync(image, rect)
  assert.deepEqual([result.width, result.height, result.pixelFormat], [4, 3, 'rgba8'])
  assert.deepEqual(new Uint8Array(result.data), expected)
  assert.deepEqual(new Uint8Array((await crop(image, rect)).data), expected)

  const png = encodeSync(image, { format: 'png' })
  const encoded = await crop(png, rect, { output: { format: 'png' } })
  assert.deepEqual(new Uint8Array(decodeSync(encoded).data), expected)

  const invalid = { code: 'ERR_INVALID_ARG_VALUE' }
  assert.throws(() => cropSync(image, { ...rect, x: 4 }), invalid)
  assert.throws(() => cropSync(image, { ...rect, width: 0 }), invalid)
  assert.throws(() => cropSync(image, { ...rect, x: -1 }), invalid)
  assert.throws(() => cropSync(image, { ...rect, y: 0.5 }), invalid)
  assert.throws(() => cropSync(image, null), { code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => cropSync(image, { ...rect, x: '1' }), { code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(crop(image, { ...rect, height: 10 }), invalid)
})

test('finds the bounds of pixels with a minimum alpha as the reference does', async () => {
  const next = random(18)
  for (let i = 0; i < 200; i++) {
    const image = noise(next, 1 + (next() % 16), 1 + (next() % 16))
    const density = next() % 64
    for (let p = 3; p < image.data.length; p += 4) {
      if (next() % 64 >= density) image.data[p] = next() % 200
    }
    for (const minAlpha of [undefined, 0, 1, 128, 200, 255]) {
      const expected = referenceAlphaBounds(image, minAlpha)
      assert.deepEqual(alphaBoundsSync(image, { minAlpha }), expected)
      assert.deepEqual(await alphaBounds(image, { minAlpha }), expected)
    }
  }
})

test('finds the bounds of transparent and opaque images', async () => {
  const transparent = solid(5, 4, [10, 20, 30, 254])
  assert.equal(alphaBoundsSync(transparent), null)
  assert.equal(await alphaBounds(transparent), null)
  assert.deepEqual(alphaBoundsSync(transparent, { minAlpha: 254 }), { x: 0, y: 0, width: 5, height: 4 })
  const opaque = solid(5, 4, [10, 20, 30, 255])
  assert.deepEqual(alphaBoundsSync(opaque), { x: 0, y: 0, width: 5, height: 4 })

  // A window with a shadow, as an encoded file, then a crop to its bounds.
  const capture = solid(9, 8, [0, 0, 0, 60])
  for (let y = 2; y < 6; y++) {
    for (let x = 3; x < 8; x++) capture.data.set([200, 100, 50, 255], (y * 9 + x) * 4)
  }
  const png = encodeSync(capture, { format: 'png' })
  const bounds = await alphaBounds(png)
  assert.deepEqual(bounds, { x: 3, y: 2, width: 5, height: 4 })
  const window = cropSync(png, bounds)
  assert.ok(window.data.every((value, i) => value === [200, 100, 50, 255][i % 4]))

  assert.throws(() => alphaBoundsSync(opaque, { minAlpha: 256 }), { code: 'ERR_INVALID_ARG_VALUE' })
  assert.throws(() => alphaBoundsSync(opaque, { minAlpha: -1 }), { code: 'ERR_INVALID_ARG_VALUE' })
  await assert.rejects(alphaBounds(encoder.encode('plain text')), { code: 'ERR_UNSUPPORTED_FORMAT' })
})


// A random gray image from the generator of the Rust tests of `ssim`.
function lcgGray(width, height, seed) {
  let state = BigInt(seed)
  const image = solid(width, height, [0, 0, 0, 255])
  for (let i = 0; i < width * height; i++) {
    state = (state * 6364136223846793005n + 1442695040888963407n) & 0xffffffffffffffffn
    const v = Number(state >> 56n)
    image.data.set([v, v, v], i * 4)
  }
  return image
}

test('calculates the ssim as scikit-image does', async () => {
  // skimage.metrics.structural_similarity(a, b, gaussian_weights=True,
  // sigma=1.5, use_sample_covariance=False, data_range=255), scikit-image
  // 0.26.0.
  const expected = -0.013429701834067763
  const a = lcgGray(32, 24, 1)
  const b = lcgGray(32, 24, 2)
  const result = await ssim(a, b)
  assert.ok(Math.abs(result.ssim - expected) < 1e-9, `${result.ssim}`)
  assert.equal(result.map, null)
  assert.equal(ssimSync(a, b, { map: null }).ssim, result.ssim)
})

test('gives an ssim of 1 and a white map for identical images', async () => {
  const image = lcgGray(40, 30, 3)
  for (const result of [ssimSync(image, image, { map: true }), await ssim(image, image, { map: true })]) {
    assert.equal(result.ssim, 1)
    assert.equal(result.map.width, 40)
    assert.equal(result.map.height, 30)
    assert.equal(result.map.pixelFormat, 'rgba8')
    assert.ok(result.map.data.every((byte) => byte === 255))
  }
})

test('makes a gray ssim map', () => {
  const result = ssimSync(lcgGray(20, 20, 4), lcgGray(20, 20, 5), { map: true })
  const { data } = result.map
  for (let i = 0; i < data.length; i += 4) {
    assert.equal(data[i], data[i + 1])
    assert.equal(data[i], data[i + 2])
    assert.equal(data[i + 3], 255)
  }
  assert.ok(data.some((byte) => byte !== 255))
})

test('compares a transparent png with the same pixels over white', async () => {
  const image = lcgGray(16, 16, 6)
  const white = lcgGray(16, 16, 6)
  for (let i = 0; i < 16 * 16; i += 3) {
    image.data[i * 4 + 3] = 0
    white.data.set([255, 255, 255, 255], i * 4)
  }
  const png = encodeSync(image, { format: 'png' })
  assert.equal((await ssim(png, white)).ssim, 1)
})

test('checks the sizes of the ssim inputs', async () => {
  await assert.rejects(ssim(solid(100, 100, [0, 0, 0, 255]), solid(100, 101, [0, 0, 0, 255])), {
    code: 'ERR_IMAGE_SIZE_MISMATCH',
    expected: { width: 100, height: 100 },
    actual: { width: 100, height: 101 },
  })
  assert.throws(() => ssimSync(solid(10, 10, [0, 0, 0, 255]), solid(10, 10, [0, 0, 0, 255])), {
    code: 'ERR_INVALID_ARG_VALUE',
    message: /11x11/,
  })
})

test('checks the arguments of ssim', async () => {
  const image = solid(11, 11, [0, 0, 0, 255])
  assert.throws(() => ssimSync(image, image, { map: 1 }), { code: 'ERR_INVALID_ARG_TYPE', name: 'TypeError' })
  await assert.rejects(ssim(image, new Uint16Array(4)), { code: 'ERR_INVALID_ARG_TYPE', input: 'b' })
  await assert.rejects(ssim(image, Buffer.from('not an image')), { code: 'ERR_UNSUPPORTED_FORMAT', input: 'b' })
})
