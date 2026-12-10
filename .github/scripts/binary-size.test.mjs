import assert from 'node:assert/strict'
import { test } from 'node:test'

import { selectBindings } from './binary-size.mjs'

const path = (name) => ({ name, kind: null, path: `/repo/crates/${name}` })
const pkg = (name, dir, dependencies = []) => ({ name, dir, dependencies })

// The rules for Cargo.toml and Cargo.lock are tested in
// cargo-changes.test.mjs.
const packages = [
  pkg('anyfiles', 'crates/anyfiles'),
  pkg('anyfiles_image', 'crates/anyfiles_image', [{ name: 'png', kind: null }]),
  pkg('anyfiles_video', 'crates/anyfiles_video'),
  pkg('anyfiles_node', 'bindings/node/anyfiles', [path('anyfiles')]),
  pkg('anyfiles_image_node', 'bindings/node/image', [path('anyfiles_image')]),
  pkg('anyfiles_image_python', 'bindings/python/image', [path('anyfiles_image')]),
]

test('selects only bindings in the Cargo change set', () => {
  assert.equal(selectBindings({ files: ['crates/anyfiles_image/src/lib.rs'], packages }), 'anyfiles_image_node anyfiles_image_python')
  assert.equal(selectBindings({ files: ['crates/anyfiles_image/Cargo.toml'], packages }), 'anyfiles_image_node anyfiles_image_python')
})

test('skips measurement when no binding is affected', () => {
  for (const file of ['crates/anyfiles_video/tests/detect.rs', 'crates/anyfiles_image/benches/image.rs', 'crates/anyfiles_image/AGENTS.md']) {
    assert.equal(selectBindings({ files: [file], packages }), '', file)
  }
})

test('selects only the bindings that use a changed workspace dependency', () => {
  const manifest = (png) => `[workspace]\nmembers = ["crates/*"]\n\n[workspace.dependencies]\npng = "${png}"\n`
  const files = ['Cargo.toml']
  assert.equal(
    selectBindings({ files, packages, manifest: { base: manifest('0.18.1'), head: manifest('0.18.2') } }),
    'anyfiles_image_node anyfiles_image_python',
  )
})

test('measures both workspaces when a manifest or shared build input changes', () => {
  const manifest = (lto) => `[workspace]\nmembers = ["crates/*"]\n\n[profile.release]\nlto = ${lto}\n`
  assert.equal(selectBindings({ files: ['Cargo.toml'], packages, manifest: { base: manifest('true'), head: manifest('false') } }), '*')
  for (const file of [
    'bindings/python/removed/Cargo.toml',
    'pnpm-lock.yaml',
    '.cargo/config.toml',
    '.github/release-build.env',
    '.github/scripts/cargo-changes.mjs',
    '.github/workflows/binary-size.yml',
    'rust-toolchain.toml',
  ]) {
    assert.equal(selectBindings({ files: [file], packages }), '*', file)
  }
})
