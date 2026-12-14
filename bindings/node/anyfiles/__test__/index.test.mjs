import assert from 'node:assert/strict'
import { mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { ReadableStream } from 'node:stream/web'
import { after, test } from 'node:test'
import { pathToFileURL } from 'node:url'

import {
  detect,
  detectFile,
  detectFileSync,
  detectPrefixLenSync,
  detectStream,
  detectSync,
  supportedFormats,
} from '../index.js'

const encoder = new TextEncoder()

// A ZIP archive whose entries store their sizes in data descriptors. A scan
// of the local headers stops at the first entry, so the central directory
// at the end names the workbook.
function descriptorZip(entries) {
  const parts = []
  const directory = []
  let offset = 0
  for (const [name, content] of entries) {
    const header = Buffer.alloc(30)
    header.write('PK\x03\x04', 0, 'latin1')
    header.writeUInt16LE(20, 4)
    header.writeUInt16LE(8, 6)
    header.writeUInt16LE(name.length, 26)
    const descriptor = Buffer.alloc(16)
    descriptor.write('PK\x07\x08', 0, 'latin1')
    descriptor.writeUInt32LE(content.length, 8)
    descriptor.writeUInt32LE(content.length, 12)
    const local = Buffer.concat([header, Buffer.from(name, 'latin1'), content, descriptor])
    const entry = Buffer.alloc(46)
    entry.write('PK\x01\x02', 0, 'latin1')
    entry.writeUInt16LE(20, 4)
    entry.writeUInt16LE(20, 6)
    entry.writeUInt16LE(8, 8)
    entry.writeUInt32LE(content.length, 20)
    entry.writeUInt32LE(content.length, 24)
    entry.writeUInt16LE(name.length, 28)
    entry.writeUInt32LE(offset, 42)
    directory.push(entry, Buffer.from(name, 'latin1'))
    parts.push(local)
    offset += local.length
  }
  const central = Buffer.concat(directory)
  const end = Buffer.alloc(22)
  end.write('PK\x05\x06', 0, 'latin1')
  end.writeUInt16LE(entries.length, 8)
  end.writeUInt16LE(entries.length, 10)
  end.writeUInt32LE(central.length, 12)
  end.writeUInt32LE(offset, 16)
  return Buffer.concat([...parts, central, end])
}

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
    ['archive', 'gzip', Buffer.from('\x1f\x8b\x08\x00', 'latin1')],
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
    message: /'image', 'video', 'audio', 'font', 'archive', 'pdf', 'office'\. Received 'zip'/,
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
    ['image', 'video', 'audio', 'font', 'archive', 'pdf', 'office'],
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

// An MP3 file that starts with an ID3v2 tag: a header of 10 bytes and a body
// of 100000 bytes. The audio family needs the whole tag and 4096 more bytes.
const ID3_LEN = 10 + 100000
const MP3 = Buffer.concat([
  Buffer.from('ID3\x04\0\0\x00\x06\x0d\x20', 'latin1'),
  Buffer.alloc(ID3_LEN - 10),
  Buffer.from('\xff\xfb\x90\x00', 'latin1'),
  Buffer.alloc(8192),
])

const SAMPLES = [PNG, M4A, MP4, PDF, MP3, encoder.encode('plain text'), new Uint8Array()]

test('detectPrefixLenSync gives the largest prefix of the families', () => {
  assert.equal(detectPrefixLenSync(MP3), ID3_LEN + 4096)
  assert.ok(detectPrefixLenSync(MP3, { families: ['image'] }) < 1024)
  assert.equal(detectPrefixLenSync(MP3, { families: [] }), 0)
  assert.equal(detectSync(MP3)?.format, 'mp3')
  assert.equal(detectSync(MP3.subarray(0, detectPrefixLenSync(MP3)))?.format, 'mp3')
  assert.throws(() => detectPrefixLenSync('text'), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => detectPrefixLenSync(PNG, { families: ['zip'] }), { code: 'ERR_INVALID_ARG_VALUE' })
})

const dir = mkdtempSync(join(tmpdir(), 'anyfiles-'))
after(() => rmSync(dir, { recursive: true, force: true }))

test('detectFile gives the result of detectSync on the bytes of the file', async () => {
  for (const [index, data] of SAMPLES.entries()) {
    const path = join(dir, `sample-${index}`)
    writeFileSync(path, data)
    const expected = detectSync(data)
    assert.deepEqual(await detectFile(path), expected, `sample ${index}`)
    assert.deepEqual(detectFileSync(path), expected, `sample ${index}`)
    assert.deepEqual(await detectFile(pathToFileURL(path)), expected, `sample ${index}`)
    for (const families of [['image'], ['audio', 'pdf'], []]) {
      const limited = detectSync(data, { families })
      assert.deepEqual(await detectFile(path, { families }), limited, `sample ${index}`)
      assert.deepEqual(detectFileSync(path, { families }), limited, `sample ${index}`)
    }
  }
})

test('detectFile accepts a path relative to the working directory', async () => {
  writeFileSync(join(dir, 'relative'), PNG)
  const cwd = process.cwd()
  process.chdir(dir)
  try {
    assert.equal((await detectFile('relative'))?.format, 'png')
    assert.equal(detectFileSync('relative')?.format, 'png')
  } finally {
    process.chdir(cwd)
  }
})

test('detectFile reports I/O errors and arguments of a wrong type', async () => {
  const path = join(dir, 'missing')
  await assert.rejects(detectFile(path), { code: 'ENOENT', path })
  assert.throws(() => detectFileSync(path), { code: 'ENOENT', path })
  await assert.rejects(detectFile(42), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => detectFileSync(null), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(detectFile(new URL('https://example.com/a')), { code: 'ERR_INVALID_URL_SCHEME' })
  await assert.rejects(detectFile(path, { families: 'image' }), { code: 'ERR_INVALID_ARG_TYPE' })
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

// Gives `data` in chunks of `size` bytes, and counts the chunks that it gave.
function chunked(data, size) {
  const counter = { chunks: 0 }
  async function* generate() {
    for (let offset = 0; offset < data.length; offset += size) {
      counter.chunks += 1
      yield data.subarray(offset, offset + size)
    }
  }
  return { iterable: generate(), counter }
}

async function readAll(stream) {
  const chunks = []
  for await (const chunk of stream) chunks.push(chunk)
  return Buffer.concat(chunks)
}

test('detectStream gives the result of detectSync and all of the bytes', async () => {
  for (const [index, data] of SAMPLES.entries()) {
    for (const families of [undefined, ['image'], ['audio'], []]) {
      const options = families === undefined ? undefined : { families }
      const { iterable } = chunked(data, 1000)
      const { result, stream } = await detectStream(iterable, options)
      assert.deepEqual(result, detectSync(data, options), `sample ${index}`)
      assert.deepEqual(await readAll(stream), Buffer.from(data), `sample ${index}`)
    }
  }
})

test('detectStream reads only the prefix that the families need', async () => {
  const { iterable, counter } = chunked(MP3, 1000)
  const { result } = await detectStream(iterable, { families: ['image'] })
  assert.equal(result, null)
  // The image family needs 64 bytes: one chunk.
  assert.equal(counter.chunks, 1)

  const all = chunked(MP3, 1000)
  assert.equal((await detectStream(all.iterable)).result?.format, 'mp3')
  assert.equal(all.counter.chunks, Math.ceil((ID3_LEN + 4096) / 1000))
})

test('detectStream releases the lock of a ReadableStream', async () => {
  // The returned stream reads the input to its end.
  const input = new ReadableStream({
    start(controller) {
      controller.enqueue(new Uint8Array([1]))
      controller.close()
    },
  })
  const { stream } = await detectStream(input)
  assert.deepEqual(await readAll(stream), Buffer.from([1]))
  assert.equal(input.locked, false)
  await input.cancel()

  // The returned stream reads the end of the input after the prefix.
  const chunks = [PNG, new Uint8Array(5000), new Uint8Array([2])]
  const long = new ReadableStream({
    pull(controller) {
      if (chunks.length > 0) controller.enqueue(chunks.shift())
      else controller.close()
    },
  })
  const result = await detectStream(long, { families: ['image'] })
  assert.equal(result.result?.format, 'png')
  assert.equal(long.locked, true)
  assert.equal((await readAll(result.stream)).length, PNG.length + 5001)
  assert.equal(long.locked, false)

  // The returned stream is canceled before the input ends.
  let canceled = false
  const endless = new ReadableStream({
    pull(controller) {
      controller.enqueue(new Uint8Array(1024))
    },
    cancel() {
      canceled = true
    },
  })
  const { stream: replay } = await detectStream(endless)
  await replay.cancel()
  assert.equal(canceled, true)
  assert.equal(endless.locked, false)
  await endless.cancel()

  // An input with a chunk that is not a Uint8Array.
  const bad = new ReadableStream({
    start(controller) {
      controller.enqueue('text')
    },
  })
  await assert.rejects(detectStream(bad), { code: 'ERR_INVALID_ARG_TYPE' })
  assert.equal(bad.locked, false)
})

test('detectStream keeps the bytes of a Buffer that the input reuses', async () => {
  // `Buffer#slice` gives a view of the same memory, not a copy.
  async function* reused() {
    const buffer = Buffer.alloc(2)
    buffer.write('AB')
    yield buffer
    buffer.write('CD')
    yield buffer
  }
  const { result, stream } = await detectStream(reused())
  assert.equal(result, null)
  assert.deepEqual(await readAll(stream), Buffer.from('ABCD'))
})

test('detectStream snapshots reused chunks after the detection prefix', async () => {
  const prefix = Buffer.concat([PNG, Buffer.alloc(64)])
  async function* reused() {
    yield prefix
    const buffer = Buffer.alloc(2)
    for (const text of ['AB', 'CD', 'EF']) {
      buffer.write(text)
      yield buffer
    }
  }
  const options = { families: ['image'] }
  const expected = Buffer.concat([prefix, Buffer.from('ABCDEF')])
  const { result, stream } = await detectStream(reused(), options)
  assert.deepEqual(result, detectSync(expected, options))
  assert.deepEqual(await readAll(stream), expected)
})

test('detectStream accepts a ReadableStream and rejects bad input', async () => {
  const stream = new ReadableStream({
    start(controller) {
      controller.enqueue(new Uint8Array(PNG))
      controller.close()
    },
  })
  assert.equal((await detectStream(stream)).result?.format, 'png')
  await assert.rejects(detectStream('text'), { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(detectStream(chunked(PNG, 4).iterable, { families: ['zip'] }), {
    code: 'ERR_INVALID_ARG_VALUE',
  })
})

test('complete detection preserves family filters and replays the input', async () => {
  const options = { mode: 'complete', maxInputBytes: PNG.length, families: ['font'] }
  const { complete, result, stream } = await detectStream(chunked(PNG, 1).iterable, options)
  assert.equal(complete, true)
  assert.equal(result, null)
  assert.deepEqual(await readAll(stream), Buffer.from(PNG))
})

test('detect finds a workbook whose ZIP entries use data descriptors', async () => {
  const filler = Buffer.alloc(8192, 'x')
  const workbook = descriptorZip([['[Content_Types].xml', filler], ['xl/workbook.xml', filler]])
  const other = descriptorZip([['[Content_Types].xml', filler], ['other.xml', filler]])
  for (const options of [undefined, { families: ['office'] }]) {
    assert.equal(detectSync(workbook, options)?.format, 'xlsx')
    const promise = detect(workbook, options)
    assert.ok(promise instanceof Promise)
    const copy = Buffer.from(workbook)
    const pending = detect(copy, options)
    copy.fill(0)
    assert.equal((await promise)?.format, 'xlsx')
    assert.equal((await pending)?.format, 'xlsx')
    assert.deepEqual(await detect(other, options), detectSync(other, options))
  }
})
