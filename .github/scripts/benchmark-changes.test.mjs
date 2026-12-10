import assert from 'node:assert/strict'
import { test } from 'node:test'

import { selectBenchmarks } from './benchmark-changes.mjs'

const lib = { name: 'lib', kind: ['lib'] }
const bench = { name: 'bench', kind: ['bench'] }
const path = (name, kind = null) => ({ name, kind, path: `/repo/crates/${name}` })

// The rules for Cargo.toml and Cargo.lock are tested in
// cargo-changes.test.mjs.
const packages = [
  { name: 'anyfiles', dir: 'crates/anyfiles', targets: [lib, bench], dependencies: [path('anyfiles_malloc', 'dev')] },
  {
    name: 'anyfiles_image',
    dir: 'crates/anyfiles_image',
    targets: [lib, bench],
    dependencies: [{ name: 'png', kind: null }, path('anyfiles_malloc', 'dev')],
  },
  {
    name: 'anyfiles_audio',
    dir: 'crates/anyfiles_audio',
    targets: [lib, bench],
    dependencies: [path('anyfiles_image'), path('anyfiles_malloc', 'dev')],
  },
  { name: 'anyfiles_font', dir: 'crates/anyfiles_font', targets: [lib], dependencies: [] },
  { name: 'anyfiles_malloc', dir: 'crates/anyfiles_malloc', targets: [lib], dependencies: [] },
  { name: 'anyfiles_image_node', dir: 'bindings/node/image', targets: [lib], dependencies: [path('anyfiles_image')] },
]
const all = ['anyfiles', 'anyfiles_audio', 'anyfiles_image']

const select = (input) => selectBenchmarks({ packages, ...input })

test('selects every crate with --all', () => {
  assert.deepEqual(select({ files: [], all: true }), all)
})

test('selects nothing when no package changes', () => {
  assert.deepEqual(select({ files: ['README.md', '.github/workflows/CI.yml'] }), [])
})

test('ignores Markdown files and test fixtures', () => {
  assert.deepEqual(select({ files: ['crates/anyfiles_image/README.md', 'crates/anyfiles_image/tests/fixtures/a.png'] }), [])
})

test('selects nothing for a crate without benchmarks', () => {
  assert.deepEqual(select({ files: ['crates/anyfiles_font/src/lib.rs', 'bindings/node/image/src/lib.rs'] }), [])
})

test('selects the changed crate and the crates that depend on it', () => {
  assert.deepEqual(select({ files: ['crates/anyfiles_image/src/lib.rs'] }), ['anyfiles_audio', 'anyfiles_image'])
  assert.deepEqual(select({ files: ['crates/anyfiles_audio/benches/audio.rs'] }), ['anyfiles_audio'])
})

test('selects the crates that use a changed dev-dependency', () => {
  assert.deepEqual(select({ files: ['crates/anyfiles_malloc/src/lib.rs'] }), all)
})

test('selects every crate when a shared file changes', () => {
  for (const file of [
    '.github/workflows/benchmark.yml',
    '.github/scripts/benchmark-changes.mjs',
    '.github/scripts/cargo-changes.mjs',
    'rust-toolchain.toml',
    '.cargo/config.toml',
  ]) {
    assert.deepEqual(select({ files: [file] }), all, file)
  }
})

test('selects only the users of a changed workspace dependency', () => {
  const manifest = (png) => `[workspace]\nmembers = ["crates/*"]\n\n[workspace.dependencies]\npng = "${png}"\n`
  const files = ['Cargo.toml']
  assert.deepEqual(select({ files, manifest: { base: manifest('0.18.1'), head: manifest('0.18.2') } }), [
    'anyfiles_audio',
    'anyfiles_image',
  ])
})

test('selects every crate when Cargo.toml changes a profile', () => {
  const manifest = (lto) => `[workspace]\nmembers = ["crates/*"]\n\n[profile.release]\nlto = ${lto}\n`
  assert.deepEqual(select({ files: ['Cargo.toml'], manifest: { base: manifest('true'), head: manifest('false') } }), all)
})
