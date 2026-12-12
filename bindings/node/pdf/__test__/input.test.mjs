import assert from 'node:assert/strict'
import { mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ReadableStream } from 'node:stream/web'
import { after, test } from 'node:test'
import { pathToFileURL } from 'node:url'

import {
  detect, detectSync, detectFile, detectFileSync, detectStream, detectVersionStream, detectPrefixLenSync, supportedFormats,
  detectVersion,
  detectVersionFile,
  detectVersionFileSync,
  detectVersionSync,
  isPdf,
  isPdfFile,
  isPdfFileSync,
  isPdfStream,
  isPdfSync,
} from '../index.js'

const encoder = new TextEncoder()

// A header that starts at byte 1023, the last position that the functions
// search.
const lateHeader = new Uint8Array(2000).fill(0x20)
lateHeader.set(encoder.encode('%PDF-1.4\n'), 1023)

// A header that starts at byte 1024, after the last position.
const tooLateHeader = new Uint8Array(2000).fill(0x20)
tooLateHeader.set(encoder.encode('%PDF-1.4\n'), 1024)

const SAMPLES = [
  encoder.encode('%PDF-1.7\n%\xe2\xe3\xcf\xd3\n'),
  encoder.encode('%PDF-2.0\n'),
  lateHeader,
  tooLateHeader,
  encoder.encode('plain text'),
  new Uint8Array(),
]

const dir = mkdtempSync(join(tmpdir(), 'anyfiles-pdf-'))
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

test('the asynchronous bytes functions give the results of the Sync functions', async () => {
  for (const [index, data] of SAMPLES.entries()) {
    assert.equal(await isPdf(data), isPdfSync(data), `sample ${index}`)
    assert.equal(await detectVersion(data), detectVersionSync(data), `sample ${index}`)
  }
})

test('the file functions accept a path relative to the working directory', async () => {
  writeFileSync(join(dir, 'relative.pdf'), SAMPLES[0])
  const version = detectVersionSync(SAMPLES[0])
  assert.notEqual(version, null)
  await inDirectory(dir, async () => {
    assert.equal(await isPdfFile('relative.pdf'), true)
    assert.equal(isPdfFileSync('relative.pdf'), true)
    assert.equal(await detectVersionFile('relative.pdf'), version)
    assert.equal(detectVersionFileSync('relative.pdf'), version)
  })
})

test('the file functions give the result of the bytes functions', async () => {
  for (const [index, data] of SAMPLES.entries()) {
    const path = join(dir, `sample-${index}.pdf`)
    writeFileSync(path, data)
    for (const input of [path, pathToFileURL(path)]) {
      assert.equal(await isPdfFile(input), isPdfSync(data), `sample ${index}`)
      assert.equal(isPdfFileSync(input), isPdfSync(data), `sample ${index}`)
      assert.equal(await detectVersionFile(input), detectVersionSync(data), `sample ${index}`)
      assert.equal(detectVersionFileSync(input), detectVersionSync(data), `sample ${index}`)
    }
  }
  assert.equal(isPdfSync(lateHeader), true)
  assert.equal(isPdfSync(tooLateHeader), false)
})

test('the file functions report I/O errors', async () => {
  const path = join(dir, 'missing.pdf')
  await assert.rejects(isPdfFile(path), { code: 'ENOENT', path })
  assert.throws(() => isPdfFileSync(path), { code: 'ENOENT', path })
  await assert.rejects(detectVersionFile(path), { code: 'ENOENT', path })
  assert.throws(() => detectVersionFileSync(path), { code: 'ENOENT', path })
  await assert.rejects(isPdfFile(42), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
})

test('the file functions report a directory', { skip: process.platform === 'win32' }, async () => {
  await assert.rejects(isPdfFile(dir), { code: 'EISDIR' })
  assert.throws(() => detectVersionFileSync(dir), { code: 'EISDIR' })
})

test('the file functions report a loop of symbolic links', { skip: process.platform === 'win32' }, async () => {
  const loop = join(dir, 'loop')
  symlinkSync(loop, loop)
  await assert.rejects(isPdfFile(loop), { code: 'ELOOP', path: loop })
  assert.throws(() => isPdfFileSync(loop), { code: 'ELOOP', path: loop })
  await assert.rejects(detectVersionFile(loop), { code: 'ELOOP', path: loop })
  assert.throws(() => detectVersionFileSync(loop), { code: 'ELOOP', path: loop })
})

test('isPdfStream gives the result of isPdfSync and all of the bytes', async () => {
  for (const [index, data] of SAMPLES.entries()) {
    for (const size of [1, 100, 65536]) {
      const { result, stream } = await isPdfStream(chunks(data, size))
      assert.equal(result, isPdfSync(data), `sample ${index}, chunks of ${size}`)
      assert.deepEqual(await collect(stream), Buffer.from(data), `sample ${index}, chunks of ${size}`)
    }
  }
})

test('isPdfStream accepts a ReadableStream', async () => {
  const data = SAMPLES[0]
  const input = new ReadableStream({
    start(controller) {
      controller.enqueue(data)
      controller.close()
    },
  })
  const { result, stream } = await isPdfStream(input)
  assert.equal(result, true)
  assert.deepEqual(await collect(stream), Buffer.from(data))
})

test('isPdfStream reads only the first 1031 bytes', async () => {
  let pulled = 0
  async function* source() {
    for (;;) {
      pulled += 1
      yield new Uint8Array(1)
    }
  }
  const { result, stream } = await isPdfStream(source())
  assert.equal(result, false)
  assert.equal(pulled, 1031)
  await stream.cancel()
})

test('isPdfStream keeps the bytes of a chunk that the input reuses', async () => {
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
    const { result, stream } = await isPdfStream(reused(data, 4))
    assert.equal(result, isPdfSync(data), `sample ${index}`)
    const reader = stream.getReader()
    const first = await reader.read()
    if (!first.done) {
      assert.deepEqual(Buffer.from(first.value), Buffer.from(data.subarray(0, first.value.length)), `sample ${index}`)
    }
    await reader.cancel()
  }
})

test('format and version adapters preserve the header boundary and replay every byte', async () => {
  assert.deepEqual(supportedFormats(), ['pdf'])
  assert.equal(detectPrefixLenSync(lateHeader), 1031)
  const path = join(dir, 'header-only.pdf')
  writeFileSync(path, lateHeader)
  assert.deepEqual(await detectFile(path), detectSync(lateHeader))
  assert.deepEqual(detectFileSync(pathToFileURL(path)), detectSync(lateHeader))
  for (const data of SAMPLES) {
    const expected = isPdfSync(data) ? { format: 'pdf', mimeType: 'application/pdf' } : null
    assert.deepEqual(detectSync(data), expected)
    assert.deepEqual(await detect(data), expected)
    for (const [fn, match] of [[detectStream, expected], [detectVersionStream, detectVersionSync(data)]]) {
      const { result, stream } = await fn(chunks(data, 7))
      assert.deepEqual(result, match)
      assert.deepEqual(new Uint8Array(await new Response(stream).arrayBuffer()), data)
    }
  }
})
