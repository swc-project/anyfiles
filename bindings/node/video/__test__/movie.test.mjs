import assert from 'node:assert/strict'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'
import { pathToFileURL } from 'node:url'
import { readVideoInfo, readVideoInfoSync, readVideoInfoFile, readVideoInfoFileSync } from '../index.js'

test('movie bytes are copied before the worker starts and agree with file input', async (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'video-'))
  t.after(() => rmSync(dir, { recursive: true }))
  const file = pathToFileURL(join(dir, 'movie.mp4'))
  const data = Buffer.from('000000106674797069736f6d00000000000000246d6f6f760000001c6d766864000000000000000000000000000003e8000005dc000000006d646174', 'hex')
  writeFileSync(file, data)
  const expected = readVideoInfoSync(data)
  const pending = readVideoInfo(data)
  data.fill(0)
  assert.equal(expected.duration, 1.5)
  assert.equal(expected.fastStart, true)
  assert.deepEqual(await pending, expected)
  assert.deepEqual(await readVideoInfoFile(file), expected)
  assert.deepEqual(readVideoInfoFileSync(file), expected)
  await assert.rejects(readVideoInfo(data), /expected an MP4/)
  await assert.rejects(readVideoInfoFile(join(dir, 'missing')), { code: 'ENOENT' })
})
