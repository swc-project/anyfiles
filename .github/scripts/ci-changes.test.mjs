import assert from 'node:assert/strict'
import { test } from 'node:test'

import { selectJobs } from './ci-changes.mjs'

const packages = [
  { name: 'anyfiles', manifestPath: 'crates/anyfiles/Cargo.toml' },
  { name: 'anyfiles_image', manifestPath: 'crates/anyfiles_image/Cargo.toml' },
  { name: 'anyfiles_audio', manifestPath: 'crates/anyfiles_audio/Cargo.toml' },
  { name: 'anyfiles_node', manifestPath: 'bindings/node/anyfiles/Cargo.toml' },
  { name: 'anyfiles_image_node', manifestPath: 'bindings/node/image/Cargo.toml' },
  { name: 'anyfiles_audio_node', manifestPath: 'bindings/node/audio/Cargo.toml' },
  { name: 'anyfiles_python', manifestPath: 'bindings/python/anyfiles/Cargo.toml' },
  { name: 'anyfiles_image_python', manifestPath: 'bindings/python/image/Cargo.toml' },
  { name: 'anyfiles_audio_python', manifestPath: 'bindings/python/audio/Cargo.toml' },
]

const allNode = 'bindings/node/anyfiles bindings/node/audio bindings/node/image'
const allPython = 'bindings/python/anyfiles bindings/python/audio bindings/python/image'

const none = {
  rust: false,
  'rust-all': false,
  'rust-packages': '',
  node: false,
  'node-packages': '',
  python: false,
  'python-packages': '',
  docs: false,
}

test('selects nothing for documentation outside the docs site', () => {
  assert.deepEqual(selectJobs({ files: ['README.md', 'AGENTS.md'], changedPackages: [], packages }), none)
})

test('selects every job with --all', () => {
  const outputs = selectJobs({ files: [], changedPackages: [], packages, all: true })
  assert.equal(outputs.rust, true)
  assert.equal(outputs['rust-all'], true)
  assert.equal(outputs['rust-packages'], packages.map((pkg) => pkg.name).sort().join(' '))
  assert.equal(outputs['node-packages'], allNode)
  assert.equal(outputs['python-packages'], allPython)
  assert.equal(outputs.docs, true)
})

test('selects every job when the CI workflow changes', () => {
  for (const file of ['.github/workflows/CI.yml', '.github/actions/setup/action.yml', '.github/scripts/ci-changes.mjs']) {
    const outputs = selectJobs({ files: [file], changedPackages: [], packages })
    assert.equal(outputs['rust-all'], true, file)
    assert.equal(outputs['node-packages'], allNode, file)
    assert.equal(outputs['python-packages'], allPython, file)
    assert.equal(outputs.docs, true, file)
  }
})

test('selects the changed crate and the bindings that depend on it', () => {
  const outputs = selectJobs({
    files: ['crates/anyfiles_image/src/lib.rs'],
    changedPackages: ['anyfiles_image', 'anyfiles_image_node', 'anyfiles_image_python'],
    packages,
  })
  assert.deepEqual(outputs, {
    ...none,
    rust: true,
    'rust-packages': 'anyfiles_image anyfiles_image_node anyfiles_image_python',
    node: true,
    'node-packages': 'bindings/node/image',
    python: true,
    'python-packages': 'bindings/python/image',
  })
})

test('selects only the changed Node.js binding', () => {
  const outputs = selectJobs({
    files: ['bindings/node/audio/__test__/index.test.mjs'],
    changedPackages: ['anyfiles_audio_node'],
    packages,
  })
  assert.deepEqual(outputs, {
    ...none,
    rust: true,
    'rust-packages': 'anyfiles_audio_node',
    node: true,
    'node-packages': 'bindings/node/audio',
  })
})

test('adds the anyfiles crate for a changed fixture', () => {
  const outputs = selectJobs({
    files: ['crates/anyfiles_image/tests/fixtures/pngsuite/basn0g01.png'],
    changedPackages: ['anyfiles_image', 'anyfiles_image_node', 'anyfiles_image_python'],
    packages,
  })
  assert.equal(outputs['rust-packages'], 'anyfiles anyfiles_image anyfiles_image_node anyfiles_image_python')
  assert.equal(outputs['node-packages'], 'bindings/node/image')
})

test('selects every Cargo package for a toolchain change', () => {
  for (const file of ['rust-toolchain.toml', '.cargo/config.toml', '.gitattributes']) {
    const outputs = selectJobs({ files: [file], changedPackages: [], packages })
    assert.equal(outputs['rust-all'], true, file)
    assert.equal(outputs['node-packages'], allNode, file)
    assert.equal(outputs['python-packages'], allPython, file)
    assert.equal(outputs.docs, false, file)
  }
})

test('checks the whole workspace for a rustfmt change only', () => {
  const outputs = selectJobs({ files: ['rustfmt.toml'], changedPackages: [], packages })
  assert.deepEqual(outputs, { ...none, rust: true, 'rust-all': true })
})

test('selects every binding and the docs for a pnpm or Turborepo change', () => {
  for (const file of ['pnpm-lock.yaml', 'package.json', 'turbo.json']) {
    const outputs = selectJobs({ files: [file], changedPackages: [], packages })
    assert.equal(outputs.rust, false, file)
    assert.equal(outputs['node-packages'], allNode, file)
    assert.equal(outputs['python-packages'], allPython, file)
    assert.equal(outputs.docs, true, file)
  }
})

test('selects every Node.js binding for a change to packages/utils', () => {
  const outputs = selectJobs({ files: ['packages/utils/input.js'], changedPackages: [], packages })
  assert.deepEqual(outputs, { ...none, node: true, 'node-packages': allNode })
})

test('selects every Python binding for a uv change', () => {
  const outputs = selectJobs({ files: ['uv.lock'], changedPackages: [], packages })
  assert.deepEqual(outputs, { ...none, python: true, 'python-packages': allPython })
})

test('selects the docs build for a docs site change', () => {
  const outputs = selectJobs({ files: ['apps/docs/docs/api/image.md'], changedPackages: [], packages })
  assert.deepEqual(outputs, { ...none, docs: true })
})

test('rejects an unexpected package directory', () => {
  assert.throws(() =>
    selectJobs({
      files: [],
      changedPackages: ['bad name'],
      packages: [{ name: 'bad name', manifestPath: 'crates/bad/Cargo.toml' }],
    }),
  )
})
