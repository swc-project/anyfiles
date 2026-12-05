import assert from 'node:assert/strict'
import { test } from 'node:test'

import { detect, detectSync, supportedFormats } from '../index.js'

const encoder = new TextEncoder()

test('detects a flac header', () => {
  const data = Buffer.from('fLaC\x00\x00\x00\x22', 'latin1')
  assert.deepEqual(detectSync(data), { format: 'flac', mimeType: 'audio/flac' })
})

test('accepts a Uint8Array', () => {
  const data = new Uint8Array(Buffer.from('fLaC\x00\x00\x00\x22', 'latin1'))
  assert.equal(detectSync(data)?.format, 'flac')
})

test('returns null for unknown data', () => {
  assert.equal(detectSync(encoder.encode('plain text')), null)
  assert.equal(detectSync(new Uint8Array()), null)
})

test('detect gives the result of detectSync on the thread pool', async () => {
  const data = Buffer.from('fLaC\x00\x00\x00\x22', 'latin1')
  const promise = detect(data)
  assert.ok(promise instanceof Promise)
  assert.deepEqual(await promise, detectSync(data))
  assert.equal(await detect(encoder.encode('plain text')), null)
  assert.equal(await detect(new Uint8Array()), null)
})

test('detect copies the input before it returns', async () => {
  const data = Buffer.from('fLaC\x00\x00\x00\x22', 'latin1')
  const promise = detect(data)
  data.fill(0)
  assert.equal((await promise)?.format, 'flac')
})

test('detect rejects an argument of a wrong type', async () => {
  const promise = detect('text')
  assert.ok(promise instanceof Promise)
  await assert.rejects(promise)
})

test('lists supported formats', () => {
  assert.ok(supportedFormats().includes('flac'))
})
