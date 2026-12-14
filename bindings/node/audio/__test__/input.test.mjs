import assert from 'node:assert/strict'
import { mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ReadableStream } from 'node:stream/web'
import { after, test } from 'node:test'
import { pathToFileURL } from 'node:url'

import { wrap } from '@swc/anyfiles-utils'

import { detect, detectSync, detectFile, detectFileSync, detectPrefixLenSync, detectStream } from '../index.js'

const latin1 = (text) => Buffer.from(text, 'latin1')

// The samples of the detection tests of the Rust crate, and some unknown data.
const oggOpus = new Uint8Array(36)
oggOpus.set(latin1('OggS'))
oggOpus[26] = 1
oggOpus.set(latin1('OpusHead'), 28)

const SAMPLES = [
  latin1('\xff\xfb\x90\x64'),
  latin1('ID3\x04\x00\x00\x00\x00\x00\x02\x00\x00\xff\xfb\x90\x64'),
  latin1('ID3\x04\x00\x00\x00\x00\x00\x00fLaC\x00\x00\x00\x22'),
  latin1('\xff\xf1\x50\x80'),
  latin1('\x00\x00\x00\x18ftypM4A \x00\x00\x00\x00M4A mp42'),
  latin1('fLaC\x00\x00\x00\x22'),
  latin1('RIFF\x24\x00\x00\x00WAVEfmt '),
  latin1('FORM\x00\x00\x00\x2eAIFFCOMM'),
  oggOpus,
  latin1('OggS\x00\x02\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x01\x1e\x01vorbis'),
  latin1('MThd\x00\x00\x00\x06'),
  latin1('#!AMR\n'),
  latin1('plain text'),
]

// An MP3 file with a 200 KiB ID3v2 tag.
function mp3WithTag() {
  const size = 200 * 1024
  const data = new Uint8Array(10 + size + 4 + 100)
  data.set(latin1('ID3\x04\x00\x00'))
  for (let i = 0; i < 4; i += 1) data[6 + i] = (size >> (7 * (3 - i))) & 0x7f
  data.set(latin1('\xff\xfb\x90\x64'), 10 + size)
  return data
}

test('detectStream reads a whole ID3v2 tag in 1-byte chunks', async () => {
  const data = mp3WithTag()
  assert.equal(detectPrefixLenSync(data), 10 + 200 * 1024 + 4096)
  const { result, stream } = await detectStream(chunks(data, 1))
  assert.deepEqual(result, { format: 'mp3', mimeType: 'audio/mpeg' })
  assert.deepEqual(await collect(stream), Buffer.from(data))
})

// An MP3 file with an ID3v2 tag larger than the 16 MiB prefix limit.
function mp3WithLargeTag(frame = '\xff\xfb\x90\x64') {
  const size = (16 << 20) + 1000
  const data = new Uint8Array(10 + size + 4 + 4096)
  data.set(latin1('ID3\x04\x00\x00'))
  for (let i = 0; i < 4; i += 1) data[6 + i] = (size >> (7 * (3 - i))) & 0x7f
  data.set(latin1(frame), 10 + size)
  return data
}

test('detection finds the stream after a tag larger than the prefix limit', async () => {
  const data = mp3WithLargeTag()
  const expected = { format: 'mp3', mimeType: 'audio/mpeg' }
  assert.equal(detectPrefixLenSync(data.subarray(0, 10)), 16 << 20)
  assert.deepEqual(detectSync(data), expected)
  assert.deepEqual(await detect(data), expected)
  const path = join(dir, 'large-tag.mp3')
  writeFileSync(path, data)
  assert.deepEqual(await detectFile(path), expected)
  assert.deepEqual(detectFileSync(path), expected)

  const flac = mp3WithLargeTag('fLaC\x00\x00\x00\x22')
  assert.deepEqual(await detect(flac), detectSync(flac))
  assert.equal((await detect(flac)).format, 'flac')
  const none = mp3WithLargeTag('\xff\xd8\xff\xe0')
  assert.equal(await detect(none), null)
  assert.equal(detectSync(none), null)

  // The header declares a tag of 20 MiB, but the input ends in it.
  const short = new Uint8Array(1 << 20)
  short.set(latin1('ID3\x04\x00\x00\x0a\x00\x00\x00'))
  assert.equal(await detect(short), null)
  assert.equal(detectSync(short), null)
})

const dir = mkdtempSync(join(tmpdir(), 'anyfiles-audio-'))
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

test('an asynchronous wrapper returns a promise for a plain value', async () => {
  const promise = wrap((x) => x + 1, true)(2)
  assert.ok(promise instanceof Promise)
  assert.equal(await promise, 3)
})
