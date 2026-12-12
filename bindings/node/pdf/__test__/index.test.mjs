import assert from 'node:assert/strict'
import { test } from 'node:test'

import { detectVersion, detectVersionSync, isPdf, isPdfSync } from '../index.js'

const encoder = new TextEncoder()

test('reads the header version', () => {
  assert.equal(detectVersionSync(encoder.encode('%PDF-1.7\n')), '1.7')
  assert.equal(detectVersionSync(Buffer.from('%PDF-2.0\n')), '2.0')
})

test('detects PDF data', () => {
  assert.equal(isPdfSync(encoder.encode('%PDF-1.4\n')), true)
  assert.equal(isPdfSync(encoder.encode('plain text')), false)
})

test('returns null for unknown data', () => {
  assert.equal(detectVersionSync(encoder.encode('plain text')), null)
  assert.equal(detectVersionSync(new Uint8Array()), null)
})

test('the asynchronous functions give the results of the Sync functions', async () => {
  for (const text of ['%PDF-1.7\n', '%PDF-2.0\n', 'plain text', '']) {
    const data = encoder.encode(text)
    const isPdfPromise = isPdf(data)
    const versionPromise = detectVersion(data)
    assert.ok(isPdfPromise instanceof Promise)
    assert.ok(versionPromise instanceof Promise)
    assert.equal(await isPdfPromise, isPdfSync(data))
    assert.equal(await versionPromise, detectVersionSync(data))
  }
})

test('the asynchronous functions copy the input before they return', async () => {
  const data = encoder.encode('%PDF-1.7\n')
  const isPdfPromise = isPdf(data)
  const versionPromise = detectVersion(data)
  data.fill(0)
  assert.equal(await isPdfPromise, true)
  assert.equal(await versionPromise, '1.7')
})

test('the asynchronous functions reject an argument of a wrong type', async () => {
  const expected = { name: 'TypeError', code: 'ERR_INVALID_ARG_TYPE', message: /"data"/ }
  await assert.rejects(isPdf('text'), expected)
  await assert.rejects(detectVersion('text'), expected)
  assert.throws(() => isPdfSync('text'), expected)
  assert.throws(() => detectVersionSync('text'), expected)
})
