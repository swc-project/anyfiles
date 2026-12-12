import assert from 'node:assert/strict'
import { test } from 'node:test'

import { detect, detectPrefixLenSync, detectSync, supportedFormats } from '../index.js'

const encoder = new TextEncoder()

test('detects a woff2 header', () => {
  const data = Buffer.from('wOF2OTTO', 'latin1')
  assert.deepEqual(detectSync(data), { format: 'woff2', mimeType: 'font/woff2' })
})

test('accepts a Uint8Array', () => {
  const data = new Uint8Array(Buffer.from('wOF2OTTO', 'latin1'))
  assert.equal(detectSync(data)?.format, 'woff2')
})

test('returns null for unknown data', () => {
  assert.equal(detectSync(encoder.encode('plain text')), null)
  assert.equal(detectSync(new Uint8Array()), null)
})

test('detect gives the result of detectSync on the thread pool', async () => {
  const data = Buffer.from('wOF2OTTO', 'latin1')
  const promise = detect(data)
  assert.ok(promise instanceof Promise)
  assert.deepEqual(await promise, detectSync(data))
  assert.equal(await detect(encoder.encode('plain text')), null)
  assert.equal(await detect(new Uint8Array()), null)
})

test('detect copies the input before it returns', async () => {
  const data = Buffer.from('wOF2OTTO', 'latin1')
  const promise = detect(data)
  data.fill(0)
  assert.equal((await promise)?.format, 'woff2')
})

test('detection rejects non-byte data consistently', async () => {
  const expected = { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE', message: /"data"/ }
  await assert.rejects(detect('text'), expected)
  assert.throws(() => detectSync('text'), expected)
  assert.throws(() => detectPrefixLenSync('text'), expected)
})

test('lists supported formats', () => {
  assert.ok(supportedFormats().includes('woff2'))
})
