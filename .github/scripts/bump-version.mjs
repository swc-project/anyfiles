// Bumps the version of the binding packages. The Release workflow
// (.github/workflows/release.yml) uses this script.
//
//   node bump-version.mjs <major|minor|patch>
//
// The script reads the current version from `[workspace.package]` in
// Cargo.toml, calculates the next version, and writes it to these files:
//
// - Cargo.toml: the `[workspace.package]` version. The crates and the Python
//   packages read it.
// - bindings/node/*/package.json: the npm package versions.
// - bindings/node/*/binding.js: the version check against the platform
//   packages. `napi build` generates the same file.
// - apps/docs/docs/guide/introduction.md: the version line.
//
// Run `cargo update --workspace` after the script to update Cargo.lock.
// The script does not change packages/*: these packages have their own
// versions. When GITHUB_OUTPUT is set, the script also writes `previous` and
// `version` to it.

import { appendFileSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const root = join(import.meta.dirname, '..', '..')

const bump = process.argv[2]
if (!['major', 'minor', 'patch'].includes(bump)) {
  console.error('Usage: node bump-version.mjs <major|minor|patch>')
  process.exit(1)
}

// Replaces each pattern in the file. Each pattern must match exactly
// `count` times, or at least once when `count` is not set.
function update(file, replacements) {
  const path = join(root, file)
  let text = readFileSync(path, 'utf8')
  for (const [pattern, replacement, count] of replacements) {
    const global = new RegExp(pattern.source, pattern.flags.replace('g', '') + 'g')
    const matches = text.match(global)?.length ?? 0
    if (count === undefined ? matches === 0 : matches !== count) {
      throw new Error(`${file}: expected ${count ?? 'at least 1'} match(es) of ${pattern}, found ${matches}`)
    }
    text = text.replace(pattern, replacement)
  }
  writeFileSync(path, text)
  console.log(`Updated ${file}`)
}

function escape(text) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

const cargoToml = readFileSync(join(root, 'Cargo.toml'), 'utf8')
const workspacePackage = /^\[workspace\.package\]\n(?:(?!\[)[^\n]*\n)*?version = "(\d+)\.(\d+)\.(\d+)"\n/m.exec(cargoToml)
if (!workspacePackage) {
  throw new Error('Cargo.toml: no MAJOR.MINOR.PATCH version in [workspace.package]')
}
const [major, minor, patch] = workspacePackage.slice(1).map(Number)
const previous = `${major}.${minor}.${patch}`
const version = {
  major: `${major + 1}.0.0`,
  minor: `${major}.${minor + 1}.0`,
  patch: `${major}.${minor}.${patch + 1}`,
}[bump]
console.log(`Bump ${previous} to ${version} (${bump})`)

const old = escape(previous)

update('Cargo.toml', [
  [/^(\[workspace\.package\]\n(?:(?!\[)[^\n]*\n)*?version = ")[^"]+(")/m, `$1${version}$2`, 1],
])

const nodeBindings = readdirSync(join(root, 'bindings', 'node'), { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => join('bindings', 'node', entry.name))
for (const dir of nodeBindings) {
  update(join(dir, 'package.json'), [[new RegExp(`^(  "version": ")${old}(")`, 'm'), `$1${version}$2`, 1]])
  update(join(dir, 'binding.js'), [
    [new RegExp(`bindingPackageVersion !== '${old}'`, 'g'), `bindingPackageVersion !== '${version}'`],
    [new RegExp(`expected ${old} but`, 'g'), `expected ${version} but`],
  ])
  // Every version check must use the new version.
  if (readFileSync(join(root, dir, 'binding.js'), 'utf8').includes(`'${previous}'`)) {
    throw new Error(`${dir}/binding.js: the old version ${previous} remains`)
  }
}

update('apps/docs/docs/guide/introduction.md', [
  [new RegExp(`The packages are at version ${old}\\.`), `The packages are at version ${version}.`, 1],
])

if (process.env.GITHUB_OUTPUT) {
  appendFileSync(process.env.GITHUB_OUTPUT, `previous=${previous}\nversion=${version}\n`)
}
