import assert from 'node:assert/strict'
import { Blob } from 'node:buffer'
import test from 'node:test'
import { detect, detectSync } from '../index.js'

test('detect reads a Blob and snapshots the family selection before awaiting it', async () => {
  const bytes = Buffer.from('%PDF-1.5\n')
  const blob = new Blob(['prefix', bytes]).slice(6)
  const families = ['pdf']
  const pending = detect(blob, { families })
  families[0] = 'image'
  assert.deepEqual(await pending, detectSync(bytes))
  assert.equal(await detect(blob, { families }), null)
  assert.throws(() => detectSync(blob), { code: 'ERR_INVALID_ARG_TYPE' })
})

test('invalid or empty families never read the Blob', async () => {
  const blob = new Blob([])
  blob.arrayBuffer = () => { throw new Error('read failed') }
  assert.equal(await detect(blob, { families: [] }), null)
  await assert.rejects(detect(blob, { families: ['something'] }), { code: 'ERR_INVALID_ARG_VALUE' })
  await assert.rejects(detect(blob), /read failed/)
})
