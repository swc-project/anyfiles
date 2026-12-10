import assert from 'node:assert/strict'
import { test } from 'node:test'

import { functionFilter, parseList, parseResults } from './paired-walltime.mjs'

test('lists the benchmark functions without their arguments', () => {
  const text = ['font', '├─ font/convert_collection', '├─ font/coverage', '╰─ font/subset', ''].join('\n')
  assert.deepEqual(parseList(text), ['font::font/convert_collection', 'font::font/coverage', 'font::font/subset'])
})

test('lists the functions in nested modules', () => {
  const text = ['pdf', '├─ pdf/merge', '╰─ codec', '   ├─ inflate', '   ╰─ deflate', ''].join('\n')
  assert.deepEqual(parseList(text), ['pdf::pdf/merge', 'pdf::codec::inflate', 'pdf::codec::deflate'])
})

test('reads the median of each argument and skips the throughput rows', () => {
  const text = [
    'Timer precision: 20 ns',
    'archive            fastest       │ slowest       │ median        │ mean          │ samples │ iters',
    '╰─ archive/create                │               │               │               │         │',
    '   ├─ Tar          42.37 µs      │ 140.1 µs      │ 42.69 µs      │ 45.05 µs      │ 100     │ 100',
    '   │               7.388 GB/s    │ 2.235 GB/s    │ 7.334 GB/s    │ 6.949 GB/s    │         │',
    '   ├─ TarGz        2.244 ms      │ 2.406 ms      │ 2.262 ms      │ 2.28 ms       │ 22      │ 22',
    '   │               139.5 MB/s    │ 130.1 MB/s    │ 138.4 MB/s    │ 137.3 MB/s    │         │',
    '   ╰─ ZipStored    68.62 µs      │ 109.4 µs      │ 69.05 µs      │ 70.92 µs      │ 100     │ 100',
    '                   4.562 GB/s    │ 2.861 GB/s    │ 4.534 GB/s    │ 4.414 GB/s    │         │',
    '',
  ].join('\n')
  const cases = parseResults(text)
  assert.deepEqual([...cases.keys()], [
    'archive::archive/create::Tar',
    'archive::archive/create::TarGz',
    'archive::archive/create::ZipStored',
  ])
  assert.ok(Math.abs(cases.get('archive::archive/create::Tar') - 42_690) < 1e-6)
  assert.ok(Math.abs(cases.get('archive::archive/create::TarGz') - 2_262_000) < 1e-6)
  assert.ok(Math.abs(cases.get('archive::archive/create::ZipStored') - 69_050) < 1e-6)
})

test('reads functions with and without arguments', () => {
  const text = [
    'font                        fastest       │ slowest       │ median        │ mean          │ samples │ iters',
    '├─ font/convert_collection  481 µs        │ 1.561 ms      │ 818.6 µs      │ 847.4 µs      │ 51      │ 51',
    '├─ font/glyph               1.2 ns        │ 3 ns          │ 950 ps        │ 1.1 ns        │ 100     │ 409600',
    '╰─ font/faces                             │               │               │               │         │',
    '   ├─ Ttc                   13.63 µs      │ 26.5 µs       │ 13.95 µs      │ 14.43 µs      │ 100     │ 100',
    '   ╰─ Woff2Collection       1.2 s         │ 1.3 s         │ 1.25 s        │ 1.25 s        │ 100     │ 100',
    '',
  ].join('\n')
  const cases = parseResults(text)
  assert.deepEqual([...cases.keys()], [
    'font::font/convert_collection',
    'font::font/glyph',
    'font::font/faces::Ttc',
    'font::font/faces::Woff2Collection',
  ])
  assert.ok(Math.abs(cases.get('font::font/convert_collection') - 818_600) < 1e-6)
  assert.ok(Math.abs(cases.get('font::font/glyph') - 0.95) < 1e-9)
  assert.ok(Math.abs(cases.get('font::font/faces::Woff2Collection') - 1.25e9) < 1e-3)
})

test('fails when divan printed no table', () => {
  assert.throws(() => parseResults('Timer precision: 20 ns\n'), /no result table/)
})

test('selects one function and its arguments', () => {
  const filter = new RegExp(functionFilter('detect::misc/detect'))
  assert.ok(filter.test('detect::misc/detect'))
  assert.ok(filter.test('detect::misc/detect::png'))
  assert.ok(!filter.test('detect::misc/detect_archive::zip'))
  assert.equal(functionFilter('image::image/resize[f32]'), '^image::image/resize\\[f32\\](::|$)')
})
