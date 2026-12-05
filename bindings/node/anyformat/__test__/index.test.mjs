import assert from 'node:assert/strict'
import { test } from 'node:test'

import { detect, detectSync, supportedFormats } from '../index.js'

const encoder = new TextEncoder()

const PNG = Buffer.from('\x89PNG\r\n\x1a\n\0\0\0\rIHDR', 'latin1')
const M4A = Buffer.from('\0\0\0\x18ftypM4A \0\0\0\0M4A mp42', 'latin1')
const MP4 = Buffer.from('\0\0\0\x18ftypisom\0\0\x02\0isomiso2', 'latin1')
const PDF = Buffer.from('%PDF-1.7\n%\xe2\xe3\xcf\xd3\n', 'latin1')

test('detects a PNG file', () => {
  assert.deepEqual(detectSync(PNG), {
    family: 'image',
    format: 'png',
    mimeType: 'image/png',
    extensions: ['png'],
  })
})

test('detects M4A as audio and MP4 as video', () => {
  assert.equal(detectSync(M4A)?.family, 'audio')
  assert.equal(detectSync(M4A)?.format, 'm4a')
  assert.equal(detectSync(MP4)?.family, 'video')
  assert.equal(detectSync(MP4)?.format, 'mp4')
})

test('detects a PDF file', () => {
  assert.deepEqual(detectSync(PDF), {
    family: 'pdf',
    format: 'pdf',
    mimeType: 'application/pdf',
    extensions: ['pdf'],
  })
})

test('detects a format of each family', () => {
  const samples = [
    ['font', 'woff2', Buffer.from('wOF2OTTO', 'latin1')],
    ['office', 'rtf', Buffer.from('{\\rtf1\\ansi', 'latin1')],
    ['image', 'jpeg', Buffer.from('\xff\xd8\xff\xe0\0\x10JFIF\0', 'latin1')],
  ]
  for (const [family, format, data] of samples) {
    const result = detectSync(data)
    assert.equal(result?.family, family)
    assert.equal(result?.format, format)
  }
  assert.deepEqual(detectSync(Buffer.from('\xff\xd8\xff', 'latin1'))?.extensions, ['jpg', 'jpeg'])
})

test('accepts a Uint8Array', () => {
  assert.equal(detectSync(new Uint8Array(PNG))?.format, 'png')
})

test('returns null for unknown data', () => {
  assert.equal(detectSync(encoder.encode('plain text')), null)
  assert.equal(detectSync(new Uint8Array()), null)
  // 16 bytes from a fixed seed, so that the test is repeatable.
  let seed = 0x2545f491
  const random = new Uint8Array(16).map(() => {
    seed = (seed * 1103515245 + 12345) >>> 0
    return seed >>> 24
  })
  assert.equal(detectSync(random), null)
})

test('limits the detection to the families', () => {
  assert.equal(detectSync(PNG, { families: ['audio'] }), null)
  assert.equal(detectSync(PNG, { families: [] }), null)
  assert.equal(detectSync(PNG, { families: ['audio', 'image'] })?.format, 'png')
  assert.equal(detectSync(PNG, { families: null })?.format, 'png')
  assert.equal(detectSync(PNG, {})?.format, 'png')
  assert.equal(detectSync(PNG, null)?.format, 'png')
})

test('rejects arguments of a wrong type', () => {
  assert.throws(() => detectSync('text'), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => detectSync(PNG, 'image'), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => detectSync(PNG, { families: 'image' }), {
    name: 'TypeError',
    code: 'ERR_INVALID_ARG_TYPE',
  })
  assert.throws(() => detectSync(PNG, { families: ['zip'] }), {
    name: 'TypeError',
    code: 'ERR_INVALID_ARG_VALUE',
    message: /'image', 'video', 'audio', 'font', 'pdf', 'office'\. Received 'zip'/,
  })
})

test('detect gives the result of detectSync on the thread pool', async () => {
  for (const data of [PNG, M4A, MP4, PDF, encoder.encode('plain text'), new Uint8Array()]) {
    const promise = detect(data)
    assert.ok(promise instanceof Promise)
    assert.deepEqual(await promise, detectSync(data))
  }
  // The bytes after the prefix that the families need do not change the
  // result.
  const padded = Buffer.concat([PDF, Buffer.alloc(65536, 0x20)])
  assert.deepEqual(await detect(padded), detectSync(padded))
})

test('detect limits the detection to the families', async () => {
  assert.equal(await detect(PNG, { families: ['audio'] }), null)
  assert.equal(await detect(PNG, { families: [] }), null)
  assert.equal((await detect(PNG, { families: ['audio', 'image'] }))?.format, 'png')
  assert.equal((await detect(PNG, null))?.format, 'png')
})

test('detect copies the input before it returns', async () => {
  const data = Buffer.from(PNG)
  const promise = detect(data)
  data.fill(0)
  assert.equal((await promise)?.format, 'png')
})

test('detect rejects arguments of a wrong type', async () => {
  const promise = detect('text')
  assert.ok(promise instanceof Promise)
  await assert.rejects(promise, { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(detect(PNG, 'image'), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(detect(PNG, { families: ['zip'] }), {
    name: 'TypeError',
    code: 'ERR_INVALID_ARG_VALUE',
  })
})

test('lists the formats of every family', () => {
  assert.ok(Object.isFrozen(supportedFormats))
  assert.deepEqual(
    [...new Set(supportedFormats.map((format) => format.family))],
    ['image', 'video', 'audio', 'font', 'pdf', 'office'],
  )
  assert.deepEqual(supportedFormats[0], {
    family: 'image',
    format: 'png',
    mimeType: 'image/png',
    extensions: ['png'],
  })
  assert.ok(supportedFormats.some((format) => format.family === 'pdf' && format.format === 'pdf'))
  for (const format of supportedFormats) {
    assert.ok(Object.isFrozen(format))
    assert.ok(Object.isFrozen(format.extensions))
    assert.ok(format.extensions.length > 0)
  }
  const keys = supportedFormats.map((format) => `${format.family}/${format.format}`)
  assert.equal(new Set(keys).size, keys.length)
})

test('returns a result that matches an entry of supportedFormats', () => {
  for (const data of [PNG, M4A, MP4, PDF]) {
    const result = detectSync(data)
    const entry = supportedFormats.find(
      (format) => format.family === result.family && format.format === result.format,
    )
    assert.deepEqual(result, { ...entry, extensions: [...entry.extensions] })
  }
})
