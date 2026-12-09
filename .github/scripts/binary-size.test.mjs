import assert from 'node:assert/strict'
import { test } from 'node:test'

import { selectBindings } from './binary-size.mjs'

const bindingCrates = ['anyfiles_node', 'anyfiles_image_python', 'anyfiles_image_node']

test('selects only bindings in the Cargo change set', () => {
  assert.equal(selectBindings({
    files: ['crates/anyfiles_image/src/lib.rs'],
    changedPackages: ['anyfiles_image', 'anyfiles_image_python', 'anyfiles_image_node'],
    bindingCrates,
  }), 'anyfiles_image_node anyfiles_image_python')
})

test('skips measurement when no binding is affected', () => {
  assert.equal(selectBindings({
    files: ['crates/anyfiles_video/tests/detect.rs'],
    changedPackages: [],
    bindingCrates,
  }), '')
})

test('measures both workspaces when a manifest or shared build input changes', () => {
  for (const file of [
    'bindings/python/removed/Cargo.toml',
    'Cargo.toml',
    'Cargo.lock',
    'pnpm-lock.yaml',
    '.cargo/config.toml',
    '.github/release-build.env',
    '.github/workflows/binary-size.yml',
    'rust-toolchain.toml',
  ]) {
    assert.equal(selectBindings({ files: [file], changedPackages: [], bindingCrates }), '*', file)
  }
})
