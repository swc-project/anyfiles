import assert from 'node:assert/strict'
import test from 'node:test'
import { DEFAULT_MAX_PIXELS, resizeDimensions, resizeDimensionsSync, resizeSync } from '../index.js'

test('plan dimensions with the same rounding and fit as resize', async () => {
  assert.deepEqual(await resizeDimensions(4, 3, { width: 2 }), { width: 2, height: 2 })
  assert.equal(DEFAULT_MAX_PIXELS, 16384 * 16384)
  const image = { width: 4, height: 3, data: Buffer.alloc(48) }
  for (const fit of ['fill', 'inside', 'outside']) {
    const options = { width: 2, height: 4, fit }
    const { width, height } = resizeSync(image, options)
    assert.deepEqual(resizeDimensionsSync(4, 3, options), { width, height })
  }
  assert.deepEqual(resizeDimensionsSync(4, 3, { width: 2 }), { width: 2, height: 2 })
  assert.throws(() => resizeDimensionsSync(4, 3, {}), { code: 'ERR_INVALID_ARG_VALUE' })
  assert.throws(() => resizeDimensionsSync(0, 3, { height: 1 }))
})
