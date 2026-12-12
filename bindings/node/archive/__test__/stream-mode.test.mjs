import assert from 'node:assert/strict'
import test from 'node:test'
import { createArchiveStreamSync, detectStream, detectSync } from '../index.js'

test('a ZIP descriptor gives the same result at every chunk size', async () => {
  const data = Buffer.concat([...createArchiveStreamSync([
    { name: '[Content_Types].xml', produce: sink => sink.write(Buffer.alloc(8192)) },
    { name: 'xl/workbook.xml', data: Buffer.from('<workbook/>') },
  ], { format: 'zip', level: 0 })])
  assert.equal(data.readUInt16LE(6) & 8, 8)
  assert.equal(detectSync(data), null)
  for (const size of [64, 1024, data.length]) {
    async function* chunks() {
      for (let i = 0; i < data.length; i += size) yield data.subarray(i, i + size)
    }
    for (const options of [undefined, { mode: 'complete', maxInputBytes: data.length }]) {
      const { result, complete, stream } = await detectStream(chunks(), options)
      assert.equal(complete, !!options)
      assert.equal(result?.format, options ? undefined : 'zip')
      const replay = []
      for await (const chunk of stream) replay.push(chunk)
      assert.deepEqual(Buffer.concat(replay), data)
    }
  }
})

test('complete mode requires a byte limit and cancels on overflow', async () => {
  let closed = false
  async function* source() {
    try { yield Buffer.alloc(4) } finally { closed = true }
  }
  await assert.rejects(detectStream(source(), { mode: 'complete' }), { code: 'ERR_INVALID_ARG_VALUE' })
  await assert.rejects(detectStream(source(), { mode: 'complete', maxInputBytes: 3 }), { code: 'ERR_OUT_OF_RANGE' })
  assert.ok(closed)
})
