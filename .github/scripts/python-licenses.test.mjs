// Each Python build needs its own license file relative to pyproject.toml.
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { test } from 'node:test'

const root = resolve(import.meta.dirname, '../..')
const bindings = join(root, 'bindings/python')
const license = readFileSync(join(root, 'LICENSE'))

for (const entry of readdirSync(bindings, { withFileTypes: true })) {
  if (entry.isDirectory()) {
    test(`${entry.name} ships a copy of the repository LICENSE`, () => {
      assert.deepEqual(readFileSync(join(bindings, entry.name, 'LICENSE')), license)
    })
  }
}
