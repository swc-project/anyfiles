import assert from 'node:assert/strict'
import { mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ReadableStream } from 'node:stream/web'
import { after, test } from 'node:test'
import { pathToFileURL } from 'node:url'

import {
  decode,
  decodeFile,
  decodeFileSync,
  detect,
  detectFile,
  detectFileSync,
  detectPrefixLenSync,
  detectStream,
  detectSync,
  readImageInfo,
  readImageInfoFile,
  readImageInfoFileSync,
} from '../index.js'

const latin1 = (text) => Buffer.from(text, 'latin1')

// The samples of the detection tests of the Rust crate, and some unknown data.
const avif = latin1('\x00\x00\x00\x60ftypmif1\x00\x00\x00\x00' + 'mif1'.repeat(19) + 'avif')

const SAMPLES = [
  latin1('\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR'),
  latin1('\xff\xd8\xff\xe0\x00\x10JFIF\x00'),
  latin1('GIF89a\x01\x00\x01\x00'),
  latin1('RIFF\x1a\x00\x00\x00WEBPVP8L'),
  latin1('\x00\x00\x00\x1cftypavif\x00\x00\x00\x00avifmif1miaf'),
  latin1('\x00\x00\x00\x18ftypmif1\x00\x00\x00\x00mif1heic'),
  latin1('\xff\x0a\xfa\x7f'),
  latin1('II*\x00\x08\x00\x00\x00'),
  latin1('BM\x46\x00\x00\x00\x00\x00\x00\x00\x36\x00\x00\x00\x28\x00\x00\x00'),
  latin1('\x00\x00\x01\x00\x01\x00\x10\x10'),
  latin1('qoif\x00\x00\x00\x01\x00\x00\x00\x01\x04\x00'),
  avif,
  latin1('plain text'),
]

test('detectPrefixLenSync reads a whole ftyp box', () => {
  assert.equal(detectPrefixLenSync(avif), 96)
  assert.equal(detectSync(avif.subarray(0, 64)), null)
  assert.equal(detectSync(avif)?.format, 'avif')
})

const dir = mkdtempSync(join(tmpdir(), 'anyfiles-image-'))
after(() => rmSync(dir, { recursive: true, force: true }))

// Runs `fn` with `directory` as the working directory of the process.
async function inDirectory(directory, fn) {
  const cwd = process.cwd()
  process.chdir(directory)
  try {
    await fn()
  } finally {
    process.chdir(cwd)
  }
}

// Yields `data` in chunks of `size` bytes.
async function* chunks(data, size) {
  for (let offset = 0; offset < data.length; offset += size) {
    yield data.subarray(offset, offset + size)
  }
}

async function collect(stream) {
  const parts = []
  for await (const chunk of stream) parts.push(chunk)
  return Buffer.concat(parts)
}

test('detect gives the result of detectSync', async () => {
  for (const [index, data] of SAMPLES.entries()) {
    assert.deepEqual(await detect(data), detectSync(data), `sample ${index}`)
    // detect copies only the prefix that detectPrefixLenSync asks for. The
    // bytes after the prefix do not change the result.
    const padded = Buffer.concat([data, Buffer.alloc(65536, 0x20)])
    assert.deepEqual(await detect(padded), detectSync(padded), `sample ${index}, padded`)
  }
})

test('detectFile gives the result of detectSync on the bytes of the file', async () => {
  for (const [index, data] of SAMPLES.entries()) {
    const path = join(dir, `sample-${index}`)
    writeFileSync(path, data)
    const expected = detectSync(data)
    assert.deepEqual(await detectFile(path), expected, `sample ${index}`)
    assert.deepEqual(detectFileSync(path), expected, `sample ${index}`)
    assert.deepEqual(await detectFile(pathToFileURL(path)), expected, `sample ${index}`)
    assert.deepEqual(detectFileSync(pathToFileURL(path)), expected, `sample ${index}`)
  }
})

test('detectFile accepts a path relative to the working directory', async () => {
  writeFileSync(join(dir, 'relative'), SAMPLES[0])
  const expected = detectSync(SAMPLES[0])
  assert.notEqual(expected, null)
  await inDirectory(dir, async () => {
    assert.deepEqual(await detectFile('relative'), expected)
    assert.deepEqual(detectFileSync('relative'), expected)
  })
})

test('detectFile reports a missing file', async () => {
  const path = join(dir, 'missing')
  await assert.rejects(detectFile(path), { code: 'ENOENT', path })
  assert.throws(() => detectFileSync(path), { code: 'ENOENT', path })
})

test('detectFile reports a directory', { skip: process.platform === 'win32' }, async () => {
  await assert.rejects(detectFile(dir), { code: 'EISDIR' })
  assert.throws(() => detectFileSync(dir), { code: 'EISDIR' })
})

test('detectFile reports a loop of symbolic links', { skip: process.platform === 'win32' }, async () => {
  const loop = join(dir, 'loop')
  symlinkSync(loop, loop)
  await assert.rejects(detectFile(loop), { code: 'ELOOP', path: loop })
  assert.throws(() => detectFileSync(loop), { code: 'ELOOP', path: loop })
})

test('detectFile rejects a path of a wrong type', async () => {
  await assert.rejects(detectFile(42), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => detectFileSync(null), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(detectFile(new URL('https://example.com/a')), { code: 'ERR_INVALID_URL_SCHEME' })
})

test('detectPrefixLenSync gives the number of bytes that detect needs', () => {
  assert.equal(typeof detectPrefixLenSync(new Uint8Array()), 'number')
  for (const data of SAMPLES) {
    assert.ok(detectPrefixLenSync(data) >= 1)
  }
})

test('detectStream gives the result of detectSync and all of the bytes', async () => {
  for (const [index, data] of SAMPLES.entries()) {
    for (const size of [1, 7, 65536]) {
      const { result, stream } = await detectStream(chunks(data, size))
      assert.deepEqual(result, detectSync(data), `sample ${index}, chunks of ${size}`)
      assert.deepEqual(await collect(stream), Buffer.from(data), `sample ${index}, chunks of ${size}`)
    }
  }
})

test('detectStream accepts a ReadableStream', async () => {
  const data = SAMPLES[0]
  const input = new ReadableStream({
    start(controller) {
      controller.enqueue(data.subarray(0, 2))
      controller.enqueue(data.subarray(2))
      controller.close()
    },
  })
  const { result, stream } = await detectStream(input)
  assert.deepEqual(result, detectSync(data))
  assert.deepEqual(await collect(stream), Buffer.from(data))
})

test('detectStream gives null for an empty stream', async () => {
  const { result, stream } = await detectStream(chunks(new Uint8Array(), 1))
  assert.equal(result, null)
  assert.equal((await collect(stream)).length, 0)
})

test('detectStream reads only the prefix', async () => {
  let pulled = 0
  async function* source() {
    for (;;) {
      pulled += 1
      yield new Uint8Array(1024)
    }
  }
  const { result, stream } = await detectStream(source())
  assert.equal(result, null)
  assert.equal(pulled, Math.ceil(detectPrefixLenSync(new Uint8Array(pulled * 1024)) / 1024))
  await stream.cancel()
})

test('detectStream rejects bad input', async () => {
  await assert.rejects(detectStream(42), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  async function* strings() {
    yield 'text'
  }
  await assert.rejects(detectStream(strings()), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
})

const PNGSUITE = new URL('../../../../crates/anyfiles_image/tests/fixtures/pngsuite/', import.meta.url)

// Runs a function and returns its result or the code and message of its error.
async function outcome(fn) {
  try {
    return { value: await fn() }
  } catch (error) {
    return { code: error.code, message: error.message }
  }
}

test('readImageInfoFile gives the result of readImageInfo for each PNG fixture', async () => {
  const names = readdirSync(PNGSUITE).filter((name) => name.endsWith('.png'))
  assert.ok(names.length > 100)
  for (const name of names) {
    const url = new URL(name, PNGSUITE)
    const expected = await outcome(() => readImageInfo(readFileSync(url)))
    assert.deepEqual(await outcome(() => readImageInfoFile(url)), expected, name)
    assert.deepEqual(await outcome(() => readImageInfoFileSync(url)), expected, name)
  }
})

test('readImageInfoFile checks the options and reports I/O errors', async () => {
  const path = join(dir, 'missing.png')
  await assert.rejects(readImageInfoFile(path), { code: 'ENOENT', path })
  assert.throws(() => readImageInfoFileSync(path), { code: 'ENOENT', path })
  const png = new URL('basn0g01.png', PNGSUITE)
  await assert.rejects(readImageInfoFile(png, { formats: ['jpeg'] }), { code: 'ERR_UNSUPPORTED_FORMAT' })
  await assert.rejects(readImageInfoFile(png, { formats: 'png' }), { code: 'ERR_INVALID_ARG_TYPE' })
})

test('decodeFile gives the result of decode for each PNG fixture', async () => {
  const names = readdirSync(PNGSUITE).filter((name) => name.endsWith('.png'))
  assert.ok(names.length > 100)
  for (const name of names) {
    const url = new URL(name, PNGSUITE)
    const expected = await outcome(() => decode(readFileSync(url)))
    assert.deepEqual(await outcome(() => decodeFile(url)), expected, name)
    assert.deepEqual(await outcome(() => decodeFileSync(url)), expected, name)
  }
})

test('decodeFile checks the options and reports I/O errors', async () => {
  const path = join(dir, 'missing.png')
  await assert.rejects(decodeFile(path), { code: 'ENOENT', path })
  assert.throws(() => decodeFileSync(path), { code: 'ENOENT', path })
  const png = new URL('basn0g01.png', PNGSUITE)
  await assert.rejects(decodeFile(png, { formats: ['jpeg'] }), { code: 'ERR_UNSUPPORTED_FORMAT', format: 'png' })
  assert.throws(() => decodeFileSync(png, { maxPixels: 1 }), { code: 'ERR_IMAGE_LIMIT' })
  await assert.rejects(decodeFile(png, { formats: 'png' }), { code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(decodeFile(42), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => decodeFileSync(null), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
})

test('decodeFile reports a directory', { skip: process.platform === 'win32' }, async () => {
  await assert.rejects(decodeFile(dir), { code: 'EISDIR' })
  assert.throws(() => decodeFileSync(dir), { code: 'EISDIR' })
})

test('decodeFile accepts a path relative to the working directory', async () => {
  const data = readFileSync(new URL('basn0g01.png', PNGSUITE))
  writeFileSync(join(dir, 'relative.png'), data)
  const expected = await decode(data)
  await inDirectory(dir, async () => {
    assert.deepEqual(await decodeFile('relative.png'), expected)
    assert.deepEqual(decodeFileSync('relative.png'), expected)
  })
})

test('detectStream keeps the bytes of a chunk that the input reuses', async () => {
  // An async iterable that gives every chunk in the same buffer.
  async function* reused(data, size) {
    const buffer = new Uint8Array(size)
    for (let offset = 0; offset < data.length; offset += size) {
      const chunk = data.subarray(offset, offset + size)
      buffer.set(chunk)
      yield buffer.subarray(0, chunk.length)
    }
  }
  for (const [index, data] of SAMPLES.entries()) {
    const { result, stream } = await detectStream(reused(data, 4))
    assert.deepEqual(result, detectSync(data), `sample ${index}`)
    const reader = stream.getReader()
    const first = await reader.read()
    if (!first.done) {
      assert.deepEqual(Buffer.from(first.value), Buffer.from(data.subarray(0, first.value.length)), `sample ${index}`)
    }
    await reader.cancel()
  }
})
