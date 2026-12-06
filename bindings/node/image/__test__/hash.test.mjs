import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

import { decodeSync, hashDistanceSync, hashImage, hashImageSync } from '../index.js'

// The expected hashes of imagehash 4.3.2. The fixtures and the script that
// makes them are in crates/anyformat_image/tests/fixtures/imagehash.
const fixtures = new URL('../../../../crates/anyformat_image/tests/fixtures/imagehash/', import.meta.url)

const OPTION_NAMES = {
  hash_size: 'hashSize',
  highfreq_factor: 'highFreqFactor',
  image_scale: 'imageScale',
  mode: 'wavelet',
  remove_max_haar_ll: 'removeMaxHaarLL',
  binbits: 'binBits',
}

function imagehashCases() {
  const files = new Map()
  const text = readFileSync(new URL('cases.tsv', fixtures), 'utf8')
  for (const line of text.split('\n')) {
    if (line === '' || line.startsWith('#')) continue
    const [file, algorithm, options, rows, columns, hex] = line.split('\t')
    const spec = { algorithm }
    if (options !== '-') {
      for (const pair of options.split(';')) {
        const [key, value] = pair.split('=')
        spec[OPTION_NAMES[key]] =
          key === 'mode' ? value : key === 'remove_max_haar_ll' ? value === 'True' : Number(value)
      }
    }
    if (!files.has(file)) files.set(file, [])
    files.get(file).push({ spec, expected: { algorithm, rows: Number(rows), columns: Number(columns), hex } })
  }
  return files
}

test('hashImage gives the hashes of imagehash', async () => {
  const files = imagehashCases()
  assert.ok(files.size >= 10)
  for (const [file, cases] of files) {
    const data = readFileSync(new URL(file, fixtures))
    const hashes = await hashImage(data, { hashes: cases.map((item) => item.spec) })
    assert.deepEqual(
      hashes,
      cases.map((item) => item.expected),
      file,
    )
  }
})

test('hashImage takes one algorithm and a raw image', async () => {
  const data = readFileSync(new URL('smooth.png', fixtures))
  const expected = imagehashCases()
    .get('smooth.png')
    .find(({ spec }) => spec.algorithm === 'dhash' && spec.hashSize === 16).expected
  assert.deepEqual(await hashImage(data, { algorithm: 'dhash', hashSize: 16 }), expected)
  assert.deepEqual(hashImageSync(decodeSync(data), { algorithm: 'dhash', hashSize: 16 }), expected)
  assert.deepEqual(hashImageSync(data, { hashes: [] }), [])
  // The items are read by index, whatever the `map` method or the species of the array.
  const shadowed = [{ algorithm: 'dhash', hashSize: 16 }]
  shadowed.map = undefined
  assert.deepEqual(hashImageSync(data, { hashes: shadowed }), [expected])
  class Specs extends Array {
    static get [Symbol.species]() {
      return Uint16Array
    }
  }
  assert.deepEqual(hashImageSync(data, { hashes: Specs.from([{ algorithm: 'dhash', hashSize: 16 }]) }), [expected])
})

test('hashImage checks the options', async () => {
  const image = { width: 4, height: 4, data: new Uint8Array(64) }
  const invalid = (message) => ({ code: 'ERR_INVALID_ARG_VALUE', message })
  assert.throws(() => hashImageSync(image, {}), invalid(/give algorithm or hashes/))
  assert.throws(
    () => hashImageSync(image, { algorithm: 'phash', hashes: [{ algorithm: 'dhash' }] }),
    invalid(/not both/),
  )
  assert.throws(() => hashImageSync(image, { hashes: [{ algorithm: 'dhash' }], hashSize: 8 }), invalid(/each hash/))
  assert.throws(() => hashImageSync(image, { algorithm: 'md5' }), invalid(/algorithm must be/))
  assert.throws(() => hashImageSync(image, { algorithm: 'phash', hashSize: 1 }), invalid(/hashSize must be an integer from 2 to 256/))
  assert.throws(() => hashImageSync(image, { algorithm: 'dhash', binBits: 3 }), invalid(/not an option of dhash/))
  assert.throws(() => hashImageSync(image, { algorithm: 'whash', hashSize: 12 }), invalid(/power of 2/))
  assert.throws(() => hashImageSync(image, { algorithm: 'phash', hashSize: 137 }), invalid(/prime factor/))
  assert.throws(() => hashImageSync(image, { algorithm: 'phash', hashSize: '8' }), { code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(() => hashImageSync(image, { hashes: [null] }), { code: 'ERR_INVALID_ARG_TYPE' })
  assert.throws(
    () => hashImageSync(image, { hashes: [{ algorithm: 'dhash', decode: { maxPixels: 1 } }] }),
    invalid(/options\.hashes\[0\]\.decode is not valid/),
  )
  const batch = { hashes: [{ algorithm: 'phash' }] }
  assert.throws(
    () => hashImageSync(image, { hashes: [{ ...batch, algorithm: 'dhash' }] }),
    invalid(/options\.hashes\[0\]\.hashes is not valid/),
  )
  assert.throws(() => hashImageSync(image), { code: 'ERR_INVALID_ARG_TYPE' })
  await assert.rejects(hashImage(image, { algorithm: 'md5' }), invalid(/algorithm must be/))
  // The options are checked before the input is decoded.
  const garbage = Buffer.from('not an image')
  assert.throws(() => hashImageSync(garbage, { algorithm: 'dhash', binBits: 3 }), invalid(/not an option of dhash/))
  await assert.rejects(hashImage(garbage, { algorithm: 'phash', hashSize: 137 }), invalid(/prime factor/))
})

test('hashDistanceSync counts the bits that differ', () => {
  const a = { algorithm: 'phash', rows: 4, columns: 4, hex: 'ff00' }
  assert.equal(hashDistanceSync(a, { rows: 4, columns: 4, hex: 'FF01' }), 1)
  assert.equal(hashDistanceSync(a, '0000'), 8)
  assert.equal(hashDistanceSync('ff', '0f'), 4)
  const invalid = (message) => ({ code: 'ERR_INVALID_ARG_VALUE', message })
  assert.throws(() => hashDistanceSync('ff', 'fff'), invalid(/different lengths/))
  assert.throws(() => hashDistanceSync(a, { ...a, algorithm: 'dhash' }), invalid(/different algorithms/))
  assert.throws(() => hashDistanceSync(a, { ...a, rows: 2, columns: 8 }), invalid(/different shapes/))
  assert.throws(() => hashDistanceSync('xyz', 'abc'), invalid(/hexadecimal/))
  // A 3x3 hash has 3 padding bits. A string with other padding is not a 3x3 hash.
  const odd = { rows: 3, columns: 3, hex: '000' }
  assert.equal(hashDistanceSync(odd, '001'), 1)
  assert.throws(() => hashDistanceSync(odd, 'e00'), invalid(/zero bits/))
  assert.throws(() => hashDistanceSync('e00', odd), invalid(/zero bits/))
  assert.throws(() => hashDistanceSync(a, 1), { code: 'ERR_INVALID_ARG_TYPE' })
})

test('the package publishes the third-party notices of the hash code', () => {
  const copy = readFileSync(new URL('../THIRD_PARTY_NOTICES.md', import.meta.url), 'utf8')
  const source = readFileSync(new URL('../../../../crates/anyformat_image/THIRD_PARTY_NOTICES.md', import.meta.url), 'utf8')
  assert.equal(copy, source)
  const pkg = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'))
  assert.ok(pkg.files.includes('THIRD_PARTY_NOTICES.md'))
})
