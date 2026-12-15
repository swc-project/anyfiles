// Writes the THIRD_PARTY_LICENSES.md file of each binding: the licenses of the
// Rust crates that the binding compiles into its native module, with the
// license texts and copyright notices that the packages must ship.
//
// Usage:
//   node .github/scripts/third-party-licenses.mjs           write the files
//   node .github/scripts/third-party-licenses.mjs --check   fail if a file is
//                                                            not up to date
//
// The script runs cargo-about (CARGO_ABOUT_VERSION) with the configuration in
// about.toml. Install it with
//   cargo install cargo-about --version <CARGO_ABOUT_VERSION> --locked --features cli
// and set CARGO_ABOUT to its path if it is not `cargo-about` on PATH. It needs
// network access to download crates and some license files.
//
// The Node.js packages copy the file of bindings/node/<family> into each
// platform package (.github/workflows/publish.yml). The Python packages list
// the file of bindings/python/<family> in `license-files` of pyproject.toml.

import { execFile, execFileSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { promisify } from 'node:util'

export const CARGO_ABOUT_VERSION = '0.9.3'
export const FILE_NAME = 'THIRD_PARTY_LICENSES.md'

const DEFAULT_ROOT = resolve(import.meta.dirname, '..', '..')

// Statements that a license requires in the documentation of a binary.
const STATEMENTS = {
  // Condition (2) of the IJG license.
  IJG: 'This software is based in part on the work of the Independent JPEG Group.',
}

// A license text that cargo-about takes from the SPDX license list when a
// crate packages no license file. It has no copyright notice.
const PLACEHOLDER = /<\s*(?:year|owner|copyright holders?)\s*>/i

// The binding directories, for example bindings/node/font, with the name of
// the package that each one publishes.
export function bindings(root = DEFAULT_ROOT) {
  const result = []
  for (const kind of ['node', 'python']) {
    const parent = join(root, 'bindings', kind)
    for (const entry of readdirSync(parent, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue
      const dir = `bindings/${kind}/${entry.name}`
      if (!existsSync(join(root, dir, 'Cargo.toml'))) continue
      const name =
        kind === 'node'
          ? JSON.parse(readFileSync(join(root, dir, 'package.json'), 'utf8')).name
          : /^name\s*=\s*"([^"]+)"/m.exec(readFileSync(join(root, dir, 'pyproject.toml'), 'utf8'))[1]
      result.push({ kind, dir, name })
    }
  }
  return result.sort((a, b) => a.dir.localeCompare(b.dir))
}

const compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0)
const crateKey = (c) => `${c.name} ${c.version}`

function fence(text) {
  const longest = Math.max(0, ...[...text.matchAll(/`+/g)].map((m) => m[0].length))
  return '`'.repeat(Math.max(3, longest + 1))
}

function normalize(text) {
  return text
    .replace(/\r\n?/g, '\n')
    .split('\n')
    .map((line) => line.trimEnd())
    .join('\n')
    .replace(/^\n+|\n+$/g, '')
}

// Renders the Markdown file from the JSON output of `cargo about generate
// --format json`. Throws when a crate has no license text, or when a text has
// no copyright notice because the crate packages no license file.
export function render(about, { kind, name }) {
  const crates = about.crates.map(({ package: p, license }) => ({
    name: p.name,
    version: p.version,
    repository: p.repository ?? null,
    expression: p.license ?? license,
    used: new Set(),
  }))
  crates.sort((a, b) => compare(a.name, b.name) || compare(a.version, b.version))
  const byKey = new Map(crates.map((c) => [crateKey(c), c]))

  const texts = []
  const errors = []
  for (const license of about.licenses) {
    const text = normalize(license.text)
    const users = license.used_by.map((u) => byKey.get(crateKey(u.crate))).filter(Boolean)
    users.sort((a, b) => compare(a.name, b.name) || compare(a.version, b.version))
    for (const user of users) user.used.add(license.id)
    if (PLACEHOLDER.test(text)) {
      errors.push(`${users.map(crateKey).join(', ')}: the ${license.id} text has no copyright notice; add a clarification with the license file of the crate to about.toml`)
    }
    texts.push({ id: license.id, name: license.name, text, users })
  }
  for (const crate of crates) {
    if (crate.used.size === 0) errors.push(`${crateKey(crate)}: no license text; add a clarification to about.toml`)
  }
  if (errors.length > 0) throw new Error(errors.join('\n'))
  texts.sort((a, b) => compare(a.id, b.id) || compare(crateKey(a.users[0]), crateKey(b.users[0])) || compare(a.text, b.text))

  const what =
    kind === 'node'
      ? `the native addons and the WebAssembly module in the platform packages of \`${name}\``
      : `the native extension modules in the wheels of \`${name}\``
  const lines = [
    '# Third-party licenses',
    '',
    `<!-- Generated by .github/scripts/third-party-licenses.mjs with cargo-about ${CARGO_ABOUT_VERSION} and about.toml. Do not edit. -->`,
    '',
    `The Rust crates below are compiled into ${what}.`,
    'This file gives the license of each crate, and the license texts with their',
    'copyright notices. anyfiles itself is licensed under Apache-2.0; see LICENSE.',
    '',
    'The list covers every release target, and also the crates that only run',
    'during the build, for example procedural macros. The module for one target',
    'can contain fewer crates. For a crate that offers a choice of licenses, the',
    '"Used under" column gives the license that applies.',
    '',
    '## Crates',
    '',
    '| Crate | Version | License | Used under |',
    '| --- | --- | --- | --- |',
  ]
  for (const crate of crates) {
    const label = crate.repository ? `[${crate.name}](${crate.repository})` : crate.name
    lines.push(`| ${label} | ${crate.version} | ${crate.expression} | ${[...crate.used].sort().join(' AND ')} |`)
  }
  lines.push('', '## License texts')
  for (const { id, name: licenseName, text, users } of texts) {
    const marker = fence(text)
    lines.push('', `### ${licenseName} (${id})`, '', `Used by ${users.map((u) => `${u.name} ${u.version}`).join(', ')}.`)
    if (STATEMENTS[id]) lines.push('', STATEMENTS[id])
    lines.push('', `${marker}text`, text, marker)
  }
  return `${lines.join('\n')}\n`
}

const run = promisify(execFile)

async function generate(root, binding, cargoAbout) {
  const args = ['generate', '--format', 'json', '--locked', '--fail', '-c', join(root, 'about.toml'), '-m', join(root, binding.dir, 'Cargo.toml')]
  let stdout
  try {
    ;({ stdout } = await run(cargoAbout, args, { cwd: root, maxBuffer: 256 * 1024 * 1024 }))
  } catch (error) {
    throw new Error(`${binding.dir}: cargo-about failed\n${error.stderr ?? error.message}`)
  }
  return render(JSON.parse(stdout), binding)
}

async function main(argv) {
  const root = DEFAULT_ROOT
  const check = argv.includes('--check')
  const cargoAbout = process.env.CARGO_ABOUT || 'cargo-about'
  const version = execFileSync(cargoAbout, ['--version'], { encoding: 'utf8' }).trim()
  if (version !== `cargo-about ${CARGO_ABOUT_VERSION}`) {
    throw new Error(`${version}: use cargo-about ${CARGO_ABOUT_VERSION} (cargo install cargo-about --version ${CARGO_ABOUT_VERSION} --locked --features cli)`)
  }
  const list = bindings(root)
  // cargo-about runs `cargo metadata` and reads many files. A few runs at a
  // time keep the total time low.
  const results = new Array(list.length)
  let next = 0
  await Promise.all(
    Array.from({ length: 4 }, async () => {
      while (next < list.length) {
        const index = next++
        results[index] = await generate(root, list[index], cargoAbout)
      }
    }),
  )
  const stale = []
  list.forEach((binding, index) => {
    const file = join(root, binding.dir, FILE_NAME)
    const current = existsSync(file) ? readFileSync(file, 'utf8') : null
    if (current === results[index]) return
    if (check) stale.push(`${binding.dir}/${FILE_NAME}`)
    else writeFileSync(file, results[index])
  })
  if (stale.length > 0) {
    console.error(`These files are not up to date. Run \`node .github/scripts/third-party-licenses.mjs\` and commit the result:\n${stale.map((f) => `  ${f}`).join('\n')}`)
    process.exit(1)
  }
  console.log(check ? `ok: ${list.length} files are up to date` : `wrote ${list.length} files`)
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(error.message)
    process.exit(1)
  })
}
