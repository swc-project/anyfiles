// Each published npm package ships the Apache-2.0 text. npm and pnpm always
// pack a LICENSE file from the package directory, whatever "files" says.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { readFileSync, readdirSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { test } from 'node:test'

const root = resolve(import.meta.dirname, '../..')
const license = readFileSync(join(root, 'LICENSE'))

const packages = ['bindings/node', 'packages'].flatMap((parent) =>
  readdirSync(join(root, parent), { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => join(parent, entry.name)),
)

for (const dir of packages) {
  const pkg = JSON.parse(readFileSync(join(root, dir, 'package.json'), 'utf8'))
  if (pkg.private) continue
  test(`${pkg.name} ships a copy of the repository LICENSE`, () => {
    assert.deepEqual(readFileSync(join(root, dir, 'LICENSE')), license)
    const packed = JSON.parse(
      execFileSync('pnpm', ['pack', '--dry-run', '--json'], { cwd: join(root, dir), encoding: 'utf8' }),
    )
    assert.ok(
      packed.files.some((file) => file.path === 'LICENSE'),
      `${dir}: pnpm pack does not include LICENSE`,
    )
  })
}
