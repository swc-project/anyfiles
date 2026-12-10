import assert from 'node:assert/strict'
import { test } from 'node:test'

import { selectJobs } from './ci-changes.mjs'

const path = (name, kind = null) => ({ name, kind, path: `/repo/crates/${name}` })
const pkg = (name, dir, dependencies = []) => ({ name, dir, dependencies })

// The rules for Cargo.toml and Cargo.lock are tested in
// cargo-changes.test.mjs.
const packages = [
  pkg('anyfiles', 'crates/anyfiles', [path('anyfiles_malloc', 'dev')]),
  pkg('anyfiles_image', 'crates/anyfiles_image', [{ name: 'png', kind: null }, path('anyfiles_malloc', 'dev')]),
  pkg('anyfiles_audio', 'crates/anyfiles_audio', [path('anyfiles_malloc', 'dev')]),
  pkg('anyfiles_malloc', 'crates/anyfiles_malloc'),
  pkg('anyfiles_node', 'bindings/node/anyfiles', [path('anyfiles')]),
  pkg('anyfiles_image_node', 'bindings/node/image', [path('anyfiles_image'), path('anyfiles_malloc')]),
  pkg('anyfiles_audio_node', 'bindings/node/audio', [path('anyfiles_audio'), path('anyfiles_malloc')]),
  pkg('anyfiles_python', 'bindings/python/anyfiles', [path('anyfiles')]),
  pkg('anyfiles_image_python', 'bindings/python/image', [path('anyfiles_image'), path('anyfiles_malloc')]),
  pkg('anyfiles_audio_python', 'bindings/python/audio', [path('anyfiles_audio'), path('anyfiles_malloc')]),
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
  assert.deepEqual(selectJobs({ files: ['README.md', 'AGENTS.md'], packages }), none)
})

test('selects every job with --all', () => {
  const outputs = selectJobs({ files: [], packages, all: true })
  assert.equal(outputs.rust, true)
  assert.equal(outputs['rust-all'], true)
  assert.equal(outputs['rust-packages'], packages.map((pkg) => pkg.name).sort().join(' '))
  assert.equal(outputs['node-packages'], allNode)
  assert.equal(outputs['python-packages'], allPython)
  assert.equal(outputs.docs, true)
})

test('selects every job when the CI workflow changes', () => {
  for (const file of [
    '.github/workflows/CI.yml',
    '.github/actions/setup/action.yml',
    '.github/scripts/ci-changes.mjs',
    '.github/scripts/cargo-changes.mjs',
  ]) {
    const outputs = selectJobs({ files: [file], packages })
    assert.equal(outputs['rust-all'], true, file)
    assert.equal(outputs['node-packages'], allNode, file)
    assert.equal(outputs['python-packages'], allPython, file)
    assert.equal(outputs.docs, true, file)
  }
})

test('selects the changed crate and the bindings that depend on it', () => {
  const outputs = selectJobs({ files: ['crates/anyfiles_image/src/lib.rs'], packages })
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
  const outputs = selectJobs({ files: ['bindings/node/audio/__test__/index.test.mjs'], packages })
  assert.deepEqual(outputs, {
    ...none,
    rust: true,
    'rust-packages': 'anyfiles_audio_node',
    node: true,
    'node-packages': 'bindings/node/audio',
  })
})

test('adds the anyfiles crate for a changed fixture', () => {
  const outputs = selectJobs({ files: ['crates/anyfiles_image/tests/fixtures/pngsuite/basn0g01.png'], packages })
  assert.equal(outputs['rust-packages'], 'anyfiles anyfiles_image anyfiles_image_node anyfiles_image_python')
  assert.equal(outputs['node-packages'], 'bindings/node/image')
})

test('selects every Cargo package for a toolchain change', () => {
  for (const file of ['rust-toolchain.toml', '.cargo/config.toml', '.gitattributes']) {
    const outputs = selectJobs({ files: [file], packages })
    assert.equal(outputs['rust-all'], true, file)
    assert.equal(outputs['node-packages'], allNode, file)
    assert.equal(outputs['python-packages'], allPython, file)
    assert.equal(outputs.docs, false, file)
  }
})

test('checks the whole workspace for a rustfmt change only', () => {
  const outputs = selectJobs({ files: ['rustfmt.toml'], packages })
  assert.deepEqual(outputs, { ...none, rust: true, 'rust-all': true })
})

test('selects every binding and the docs for a pnpm or Turborepo change', () => {
  for (const file of ['pnpm-lock.yaml', 'package.json', 'turbo.json']) {
    const outputs = selectJobs({ files: [file], packages })
    assert.equal(outputs.rust, false, file)
    assert.equal(outputs['node-packages'], allNode, file)
    assert.equal(outputs['python-packages'], allPython, file)
    assert.equal(outputs.docs, true, file)
  }
})

test('selects every Node.js binding for a change to packages/utils', () => {
  const outputs = selectJobs({ files: ['packages/utils/input.js'], packages })
  assert.deepEqual(outputs, { ...none, node: true, 'node-packages': allNode })
})

test('selects every Python binding for a uv change', () => {
  const outputs = selectJobs({ files: ['uv.lock'], packages })
  assert.deepEqual(outputs, { ...none, python: true, 'python-packages': allPython })
})

test('selects the docs build for a docs site change', () => {
  const outputs = selectJobs({ files: ['apps/docs/docs/api/image.md'], packages })
  assert.deepEqual(outputs, { ...none, docs: true })
})

test('ignores AGENTS.md in a package', () => {
  assert.deepEqual(selectJobs({ files: ['crates/anyfiles_image/AGENTS.md'], packages }), none)
})

test('selects only the users of a changed workspace dependency', () => {
  const manifest = (png) => `[workspace]\nmembers = ["crates/*"]\n\n[workspace.dependencies]\npng = "${png}"\n`
  const outputs = selectJobs({
    files: ['Cargo.toml', 'Cargo.lock'],
    manifest: { base: manifest('0.18.1'), head: manifest('0.18.2') },
    // Cargo.lock has no package in this test, so it changes no package.
    lock: { base: 'version = 4\n', head: 'version = 4\n' },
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

test('selects every Cargo package when Cargo.toml changes a profile', () => {
  const manifest = (lto) => `[workspace]\nmembers = ["crates/*"]\n\n[profile.release]\nlto = ${lto}\n`
  const outputs = selectJobs({
    files: ['Cargo.toml'],
    manifest: { base: manifest('true'), head: manifest('false') },
    packages,
  })
  assert.equal(outputs['rust-all'], true)
  assert.equal(outputs['node-packages'], allNode)
  assert.equal(outputs['python-packages'], allPython)
  assert.equal(outputs.docs, false)
})

test('rejects an unexpected package directory', () => {
  assert.throws(() =>
    selectJobs({ files: ['crates/bad/src/lib.rs'], packages: [pkg('bad name', 'crates/bad')] }),
  )
})
