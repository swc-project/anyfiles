import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { test } from 'node:test'
import {
  openFont, readFontInfo, readFontInfoSync, readFontGlyphs, readFontGlyphsSync, listFontFaces, readFontCoverage,
  convertFontSync, subsetFont, subsetFontSync,
} from '../index.js'

const fixture = new URL('../../../../crates/anyfiles_font/tests/fixtures/web.ttf', import.meta.url)

test('read font info for a bitmap-only face', async () => {
  const info = await readFontInfo(new URL('bitmap-only.ttf', fixture))
  assert.equal(info.outline, null)
  assert.equal(info.numGlyphs, 3)
  assert.equal(info.unitsPerEm, 1000)
  assert.equal(info.created, 3800000000n)
  assert.ok(info.tables.includes('sbix'))
  assert.equal((await readFontInfo(fixture)).outline, 'glyf')
})

test('snapshot a byte view and share it between independent subset operations', async () => {
  const original = await readFile(fixture)
  const padded = Buffer.concat([Buffer.alloc(13), original])
  const promise = openFont(padded.subarray(13))
  padded.fill(0)
  const file = await promise
  assert.deepEqual([file.format, file.faceCount], ['ttf', 1])
  const [face] = await listFontFaces(file)
  assert.equal(face.postscriptName, 'AnyfilesTest-Regular')
  const info = await readFontInfo(file, { face: face.postscriptName })
  assert.equal(info.created, 3800000000n)
  assert.equal(info.numGlyphs, 3)
  assert.deepEqual(readFontGlyphsSync(file, { text: '한한?' }).map(g => g.id), [2, 2, null])
  const [latin, korean] = await Promise.all(['A', '한'].map(text => subsetFont(file, { text, format: 'woff2' })))
  assert.ok(Buffer.isBuffer(latin))
  assert.deepEqual((await readFontCoverage(latin)).ranges, [[65, 65]])
  assert.deepEqual((await readFontCoverage(korean)).ranges, [[0xd55c, 0xd55c]])
  assert.equal(convertFontSync(fixture, { format: 'woff' }).subarray(0, 4).toString(), 'wOFF')
})

test('report argument and font errors through both entry points', async () => {
  await assert.rejects(readFontInfo(Buffer.alloc(0)), { code: 'ERR_FONT_PARSE' })
  await assert.rejects(readFontInfo(fixture, { face: 1 }), { code: 'ERR_FONT_FACE' })
  assert.throws(() => subsetFontSync(fixture, { text: '\ud800' }), { code: 'ERR_INVALID_ARG_VALUE' })
  await assert.rejects(subsetFont(fixture, { text: 'A', features: ['bad'] }), { code: 'ERR_INVALID_ARG_VALUE' })
})


test('read an alternate collection member from an independently encoded WOFF2', async () => {
  const input = new URL('../../../../crates/anyfiles_font/tests/fixtures/pair.woff2', import.meta.url)
  const file = await openFont(input)
  assert.deepEqual([file.format, file.faceCount], ['woff2', 2])
  for (const collection of [true, false]) {
    const converted = convertFontSync(file, { format: 'sfnt', collection })
    assert.equal((await openFont(converted)).faceCount, collection ? 2 : 1)
  }
  assert.throws(() => convertFontSync(file, { format: 'sfnt', face: 0, collection: true }), { code: 'ERR_INVALID_ARG_VALUE' })
  const info = await readFontInfo(file, { face: 'AnyfilesTest-Second' })
  assert.equal(info.format, 'woff2')
  assert.deepEqual(info.tables, [...info.tables].sort())
  const bytes = convertFontSync(file, { format: 'sfnt', face: 1 })
  assert.equal((await listFontFaces(bytes)).length, 1)
})

test('keep full-width font timestamps and accept paired surrogates', async () => {
  const bytes = await readFile(fixture)
  const tableCount = bytes.readUInt16BE(4)
  let head
  for (let i = 0; i < tableCount; i++) {
    const entry = 12 + 16 * i
    if (bytes.toString('ascii', entry, entry + 4) === 'head') {
      head = bytes.readUInt32BE(entry + 8)
      break
    }
  }
  assert.notEqual(head, undefined)
  const created = (1n << 63n) - 1n
  const modified = -(1n << 63n)
  bytes.writeBigInt64BE(created, head + 20)
  bytes.writeBigInt64BE(modified, head + 28)
  for (const info of [readFontInfoSync(bytes), await readFontInfo(bytes)]) {
    assert.equal(info.created, created)
    assert.equal(info.modified, modified)
  }

  assert.equal(readFontGlyphsSync(fixture, { text: '😀' }).length, 1)
  assert.equal((await readFontGlyphs(fixture, { text: '😀' })).length, 1)
  assert.ok(subsetFontSync(fixture, { text: 'A😀' }).length > 0)
  assert.ok((await subsetFont(fixture, { text: 'A😀' })).length > 0)
  for (const text of ['\ud800', '\udc00', 'a\ud800b', '\udc00\ud800']) {
    const expected = { name: 'RangeError', code: 'ERR_INVALID_ARG_VALUE' }
    assert.throws(() => subsetFontSync(fixture, { text }), expected)
    await assert.rejects(readFontGlyphs(fixture, { text }), expected)
  }
})

test('WOFF2 effort applies to single faces, subsets, and collections', async () => {
  const pair = await openFont(new URL('pair.woff2', fixture))
  const options = { format: 'woff2' }
  assert.deepEqual(convertFontSync(fixture, options), convertFontSync(fixture, { ...options, woff2Quality: 8 }))
  for (const woff2Quality of [0, 11]) {
    const opts = { ...options, woff2Quality }
    assert.equal((await openFont(convertFontSync(fixture, opts))).format, 'woff2')
    assert.equal((await openFont(convertFontSync(pair, opts))).faceCount, 2)
    assert.deepEqual((await readFontCoverage(await subsetFont(fixture, { ...opts, text: 'A' }))).ranges, [[65, 65]])
  }
  assert.throws(() => convertFontSync(pair, { ...options, woff2Quality: 12 }), RangeError)
  await assert.rejects(subsetFont(fixture, { text: 'A', format: 'woff', woff2Quality: 4 }), { code: 'ERR_INVALID_ARG_VALUE' })
})
