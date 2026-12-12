import assert from 'node:assert/strict'
import test from 'node:test'
import { streamXlsxRows, streamXlsxRowsSync } from '../index.js'

test('row writers use the outer sheet name and reject conflicts', async () => {
  const sheet = { name: 'outer', rows: [[1]], settings: { name: 'inner' } }
  assert.throws(() => streamXlsxRowsSync([sheet]), { code: 'ERR_INVALID_ARG_VALUE' })
  await assert.rejects(streamXlsxRows([sheet]), { code: 'ERR_INVALID_ARG_VALUE' })
  streamXlsxRowsSync([{ ...sheet, settings: { name: 'outer' } }])
  const settings = { finish: async () => [] }
  await streamXlsxRows([{ ...sheet, settings }])
  assert.throws(() => streamXlsxRowsSync([{ ...sheet, settings }]), /synchronous/)
})
