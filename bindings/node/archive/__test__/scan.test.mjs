import assert from 'node:assert/strict'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { createArchiveSync, extractArchiveSync, scanArchiveSync } from '../index.js'

function directory(t) {
  const dir = mkdtempSync(join(tmpdir(), 'archive-scan-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  return dir
}

test('sequential scan and extraction classify invalid gzip trailers', t => {
  const tar = createArchiveSync([{ name: 'payload', data: Buffer.from('data') }], { format: 'tar.gz' })
  assert.equal([...scanArchiveSync(tar)].length, 1)
  for (const damaged of [Buffer.from(tar), tar.subarray(0, -8)]) {
    if (damaged.length === tar.length) damaged[damaged.length - 8] ^= 1
    assert.throws(() => [...scanArchiveSync(damaged)], { code: 'INVALID_ARCHIVE' })
    assert.throws(() => {
      for (const entry of scanArchiveSync(damaged)) [...entry.chunksSync()]
    }, { code: 'INVALID_ARCHIVE' })
    assert.throws(() => extractArchiveSync(damaged, directory(t)), { code: 'INVALID_ARCHIVE' })
  }
})
