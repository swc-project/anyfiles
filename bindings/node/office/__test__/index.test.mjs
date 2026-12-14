import assert from 'node:assert/strict'
import { test } from 'node:test'

import { detect, detectPrefixLenSync, detectSync, supportedFormats } from '../index.js'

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

test('detects a rtf header', () => {
  const data = Buffer.from('{\\rtf1\\ansi', 'latin1')
  assert.deepEqual(detectSync(data), { format: 'rtf', mimeType: 'application/rtf' })
})

test('accepts a Uint8Array', () => {
  const data = new Uint8Array(Buffer.from('{\\rtf1\\ansi', 'latin1'))
  assert.equal(detectSync(data)?.format, 'rtf')
})

test('returns null for unknown data', () => {
  assert.equal(detectSync(encoder.encode('plain text')), null)
  assert.equal(detectSync(new Uint8Array()), null)
})

test('detect gives the result of detectSync on the thread pool', async () => {
  const data = Buffer.from('{\\rtf1\\ansi', 'latin1')
  const promise = detect(data)
  assert.ok(promise instanceof Promise)
  assert.deepEqual(await promise, detectSync(data))
  assert.equal(await detect(encoder.encode('plain text')), null)
  assert.equal(await detect(new Uint8Array()), null)
})

test('detect copies the input before it returns', async () => {
  const data = Buffer.from('{\\rtf1\\ansi', 'latin1')
  const promise = detect(data)
  data.fill(0)
  assert.equal((await promise)?.format, 'rtf')
})

test('detection rejects non-byte data consistently', async () => {
  const expected = { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE', message: /"data"/ }
  await assert.rejects(detect('text'), expected)
  assert.throws(() => detectSync('text'), expected)
  assert.throws(() => detectPrefixLenSync('text'), expected)
})

test('lists supported formats', () => {
  assert.ok(supportedFormats().includes('rtf'))
})

test('detect finds a workbook whose ZIP entries use data descriptors', async () => {
  const filler = Buffer.alloc(8192, 'x')
  const workbook = descriptorZip([['[Content_Types].xml', filler], ['xl/workbook.xml', filler]])
  const other = descriptorZip([['[Content_Types].xml', filler], ['other.xml', filler]])
  assert.equal(detectSync(workbook)?.format, 'xlsx')
  const promise = detect(workbook)
  assert.ok(promise instanceof Promise)
  const copy = Buffer.from(workbook)
  const pending = detect(copy)
  copy.fill(0)
  assert.equal((await promise)?.format, 'xlsx')
  assert.equal((await pending)?.format, 'xlsx')
  assert.equal(await detect(other), null)
  assert.equal(detectSync(other), null)
})
