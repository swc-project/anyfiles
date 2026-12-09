import assert from 'node:assert/strict'
import { test } from 'node:test'

import { selectBenchmarks } from './benchmark-changes.mjs'

const benchPackages = ['anyfiles', 'anyfiles_image', 'anyfiles_audio', 'anyfiles_pdf']
const all = ['anyfiles', 'anyfiles_audio', 'anyfiles_image', 'anyfiles_pdf']

test('selects every crate with --all', () => {
  assert.deepEqual(selectBenchmarks({ files: [], changedPackages: [], benchPackages, all: true }), all)
})

test('selects nothing when no package changes', () => {
  assert.deepEqual(selectBenchmarks({ files: ['README.md'], changedPackages: [], benchPackages }), [])
})

test('selects nothing for a crate without benchmarks', () => {
  const outputs = selectBenchmarks({
    files: ['crates/anyfiles_font/src/lib.rs'],
    changedPackages: ['anyfiles_font', 'anyfiles_font_node', 'anyfiles_font_python'],
    benchPackages,
  })
  assert.deepEqual(outputs, [])
})

test('selects only the changed crate with benchmarks', () => {
  const outputs = selectBenchmarks({
    files: ['crates/anyfiles_image/src/lib.rs'],
    changedPackages: ['anyfiles_image', 'anyfiles_image_node', 'anyfiles_image_python'],
    benchPackages,
  })
  assert.deepEqual(outputs, ['anyfiles_image'])
})

test('selects the crates that depend on a changed crate', () => {
  const outputs = selectBenchmarks({
    files: ['crates/anyfiles/src/image.rs'],
    changedPackages: ['anyfiles', 'anyfiles_audio', 'anyfiles_image', 'anyfiles_node', 'anyfiles_pdf'],
    benchPackages,
  })
  assert.deepEqual(outputs, all)
})

test('selects every crate when a shared file changes', () => {
  for (const file of [
    '.github/workflows/benchmark.yml',
    '.github/scripts/benchmark-changes.mjs',
    '.github/actions/install-cargo-mono/action.yml',
    'Cargo.toml',
    'Cargo.lock',
    'rust-toolchain.toml',
    '.cargo/config.toml',
  ]) {
    assert.deepEqual(selectBenchmarks({ files: [file], changedPackages: [], benchPackages }), all, file)
  }
})
