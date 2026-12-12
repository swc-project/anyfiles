import assert from 'node:assert/strict'
import { test } from 'node:test'

import { createArchiveStreamSync, detect, detectPrefixLenSync, detectSync, supportedFormats } from '../index.js'

const encoder = new TextEncoder()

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

test('detects a gzip header', () => {
  const data = Buffer.from('\x1f\x8b\x08\x00\x00\x00\x00\x00\x00\x03', 'latin1')
  assert.deepEqual(detectSync(data), { format: 'gzip', mimeType: 'application/gzip' })
})

test('detects a ZIP archive', () => {
  assert.deepEqual(detectSync(zipArchive('readme.txt', 'hello')), { format: 'zip', mimeType: 'application/zip' })
})

test('returns null for an office document', () => {
  assert.equal(detectSync(zipArchive('word/document.xml', '<w:document/>')), null)
})

test('detect excludes a workbook whose ZIP entries use data descriptors', async () => {
  const data = Buffer.concat([...createArchiveStreamSync([
    { name: '[Content_Types].xml', produce: sink => sink.write(encoder.encode('<Types/>')) },
    { name: 'xl/workbook.xml', data: encoder.encode('<workbook/>') },
  ], { format: 'zip' })])
  assert.equal(data.readUInt16LE(6) & 8, 8)
  assert.equal(data.readUInt32LE(18), 0xffffffff)
  assert.equal(detectSync(data), null)
  const result = detect(data)
  data.fill(0)
  assert.equal(await result, null)
})

test('accepts a Uint8Array', () => {
  const data = new Uint8Array(Buffer.from('\x1f\x8b\x08\x00', 'latin1'))
  assert.equal(detectSync(data)?.format, 'gzip')
})

test('returns null for unknown data', () => {
  assert.equal(detectSync(encoder.encode('plain text')), null)
  assert.equal(detectSync(new Uint8Array()), null)
})

test('detect gives the result of detectSync on the thread pool', async () => {
  const data = Buffer.from('\x1f\x8b\x08\x00', 'latin1')
  const promise = detect(data)
  assert.ok(promise instanceof Promise)
  assert.deepEqual(await promise, detectSync(data))
  assert.equal(await detect(encoder.encode('plain text')), null)
  assert.equal(await detect(new Uint8Array()), null)
})

test('detect copies the input before it returns', async () => {
  const data = Buffer.from('\x1f\x8b\x08\x00', 'latin1')
  const promise = detect(data)
  data.fill(0)
  assert.equal((await promise)?.format, 'gzip')
})

test('detection rejects non-byte data consistently', async () => {
  const expected = { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE', message: /"data"/ }
  await assert.rejects(detect('text'), expected)
  assert.throws(() => detectSync('text'), expected)
  assert.throws(() => detectPrefixLenSync('text'), expected)
})

test('lists supported formats', () => {
  assert.ok(supportedFormats().includes('gzip'))
})
