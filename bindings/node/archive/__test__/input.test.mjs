import assert from 'node:assert/strict'
import { mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ReadableStream } from 'node:stream/web'
import { after, test } from 'node:test'
import { pathToFileURL } from 'node:url'

import { detect, detectSync, detectFile, detectFileSync, detectPrefixLenSync, detectStream } from '../index.js'

const latin1 = (text) => Buffer.from(text, 'latin1')

// A ZIP archive with one entry, without the central directory.
function zipArchive(name, content) {
  const header = Buffer.alloc(30)
  header.write('PK\x03\x04', 0, 'latin1')
  header.writeUInt16LE(20, 4)
  header.writeUInt32LE(content.length, 18)
  header.writeUInt32LE(content.length, 22)
  header.writeUInt16LE(name.length, 26)
  return Buffer.concat([header, Buffer.from(name, 'latin1'), Buffer.from(content, 'latin1')])
}

// The samples of the detection tests of the Rust crate, and some unknown data.
const tar = new Uint8Array(512)
tar.set(latin1('hello.txt'), 0)
tar.set(latin1('ustar\x0000'), 257)
const gnuTar = new Uint8Array(512)
gnuTar.set(latin1('hello.txt'), 0)
gnuTar.set(latin1('ustar  \x00'), 257)

const SAMPLES = [
  zipArchive('readme.txt', 'hello'),
  latin1('PK\x05\x06\x00\x00\x00\x00\x00\x00\x00\x00'),
  tar,
  gnuTar,
  latin1('\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\x03'),
  latin1('BZh91AY&SY'),
  latin1('BZh9\x17\x72\x45\x38\x50\x90'),
  latin1('\xfd7zXZ\x00\x00\x04'),
  latin1('\x28\xb5\x2f\xfd\x24\x05'),
  latin1('\x04\x22\x4d\x18\x64\x40'),
  latin1('7z\xbc\xaf\x27\x1c\x00\x04'),
  latin1('Rar!\x1a\x07\x00\xcf'),
  latin1('Rar!\x1a\x07\x01\x00\x33'),
  // An office document is not a ZIP archive of this family.
  zipArchive('word/document.xml', '<w:document/>'),
  latin1('plain text'),
]

const dir = mkdtempSync(join(tmpdir(), 'anyfiles-archive-'))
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
