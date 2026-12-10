// Selects the crates whose benchmarks a pull request needs to run.
//
// Usage:
//   node .github/scripts/benchmark-changes.mjs [--base <ref>] [--all]
//
// A crate has benchmarks when it has a `[[bench]]` target. The script
// compares HEAD with the base ref (default `HEAD^1`, the base branch side of
// the merge commit that GitHub checks out for a pull request).
//
// A benchmark is affected when a changed workspace package is its crate, or a
// workspace package that its crate uses: a normal or build dependency, a
// dev-dependency (for example `anyfiles_malloc`), and their normal and build
// dependencies. `cargo metadata` gives the workspace dependency graph. A
// workspace package changes when:
//
// - A file in its directory changes.
// - The root `Cargo.toml` changes an entry of `[workspace.dependencies]` that
//   the package uses. A change to another part of the root `Cargo.toml`, for
//   example `[profile.*]` or `[workspace.package]`, affects every benchmark.
// - `Cargo.lock` changes an external package that the package uses, directly
//   or through other external packages. `Cargo.lock` does not tell the kinds
//   of the dependencies of a workspace package apart, so a change to its
//   external dev-dependencies also affects the crates that depend on it.
//
// Changes to files that cannot change the benchmark results do not select a
// crate: Markdown files, and the `tests` directories, which also hold the
// test fixtures. The benchmarks make their inputs in code. Changes to the
// toolchain, `.cargo/`, this script, and the Benchmark workflow affect every
// benchmark.
//
// `--all` selects every crate with benchmarks. The Benchmark workflow uses it
// for events other than `pull_request`, for example a push to `main`, so that
// CodSpeed has a full baseline for each commit of `main`.
//
// The script writes this output to `$GITHUB_OUTPUT`, or prints it when the
// variable is not set:
//   crates: JSON array of the Cargo package names to benchmark.

import { execFileSync } from 'node:child_process'
import { appendFileSync } from 'node:fs'
import { dirname, relative, resolve, sep } from 'node:path'
import { pathToFileURL } from 'node:url'

const ROOT = resolve(import.meta.dirname, '..', '..')

// Changes to these files can change the result of every benchmark.
const ALL_FILES = [
  '.github/workflows/benchmark.yml',
  '.github/scripts/benchmark-changes.mjs',
  'rust-toolchain',
  'rust-toolchain.toml',
]
const ALL_PREFIXES = ['.cargo/']

// Changed files that cannot change a benchmark result. The same rule is in
// .github/scripts/paired-walltime.mjs.
export const IGNORED = [/\.md$/, /^crates\/[^/]+\/tests\//]

const NAME_RE = /^[A-Za-z0-9_-]+$/

// A TOML table header, `[a.b]` or `[[a.b]]`, on its own line.
const HEADER_RE = /^\s*(\[\[?)\s*([^\]]+?)\s*\]\]?\s*(?:#.*)?$/
// The first part of the key of a key/value pair: a bare or quoted key.
const KEY_RE = /^\s*("(?:[^"\\]|\\.)*"|'[^']*'|[A-Za-z0-9_-]+)\s*[.=]/

const unquote = (key) => (/^["']/.test(key) ? key.slice(1, -1) : key)
const isBlankOrComment = (line) => /^\s*(?:#.*)?$/.test(line)

/**
 * Splits a TOML document into its tables. The text before the first header
 * has the name `''`. An array of tables (`[[a]]`) gets the names `a[0]`,
 * `a[1]`, and so on. Blank lines and comment lines are removed.
 *
 * This reads the line structure that Cargo manifests and lockfiles use. It
 * does not parse every TOML document.
 *
 * @param {string} text
 * @returns {Map<string, string[]>} The lines of each table, by name.
 */
export function tomlTables(text) {
  const tables = new Map([['', []]])
  const counts = new Map()
  let current = tables.get('')
  for (const line of text.split(/\r?\n/)) {
    const header = HEADER_RE.exec(line)
    if (header) {
      let name = header[2].replace(/\s*\.\s*/g, '.')
      if (header[1] === '[[') {
        const index = counts.get(name) ?? 0
        counts.set(name, index + 1)
        name = `${name}[${index}]`
      }
      current = []
      tables.set(name, current)
    } else if (!isBlankOrComment(line)) {
      current.push(line.trimEnd())
    }
  }
  return tables
}

/**
 * Splits the lines of a table into its entries, by the first part of their
 * key. A line without a key, for example an element of a multi-line array,
 * belongs to the entry above it.
 *
 * @param {string[]} lines
 * @returns {Map<string, string>} The text of each entry, by key.
 */
function tableEntries(lines) {
  const entries = new Map()
  let key = ''
  for (const line of lines) {
    const match = KEY_RE.exec(line)
    if (match) key = unquote(match[1])
    entries.set(key, entries.has(key) ? `${entries.get(key)}\n${line}` : line)
  }
  return entries
}

const sameMap = (a, b) => a.size === b.size && [...a].every(([key, value]) => b.get(key) === value)

/**
 * Compares two versions of the root `Cargo.toml`.
 *
 * @param {string} base
 * @param {string} head
 * @returns {{ all: string | null, keys: Set<string> }} `all` is the reason why
 *   every benchmark is affected, or null. `keys` are the changed keys of
 *   `[workspace.dependencies]`.
 */
export function changedWorkspaceDependencies(base, head) {
  const PREFIX = 'workspace.dependencies'
  const split = (text) => {
    const deps = new Map()
    const other = new Map()
    for (const [name, lines] of tomlTables(text)) {
      if (name === PREFIX) {
        for (const [key, entry] of tableEntries(lines)) deps.set(key, entry)
      } else if (name.startsWith(`${PREFIX}.`)) {
        // `[workspace.dependencies.foo]` or `[workspace.dependencies."foo"]`.
        const key = unquote(name.slice(PREFIX.length + 1))
        deps.set(key, `${deps.get(key) ?? ''}\n[${name}]\n${lines.join('\n')}`)
      } else {
        other.set(name, lines.join('\n'))
      }
    }
    return { deps, other }
  }
  const before = split(base)
  const after = split(head)
  for (const name of new Set([...before.other.keys(), ...after.other.keys()])) {
    if (before.other.get(name) !== after.other.get(name)) {
      return { all: `Cargo.toml changes ${name ? `[${name}]` : 'the keys before the first table'}`, keys: new Set() }
    }
  }
  const keys = new Set()
  for (const key of new Set([...before.deps.keys(), ...after.deps.keys()])) {
    if (before.deps.get(key) !== after.deps.get(key)) keys.add(key)
  }
  return { all: null, keys }
}

const STRING_RE = /^\s*"((?:[^"\\]|\\.)*)",?$/

/**
 * Parses a `Cargo.lock` file.
 *
 * @param {string} text
 * @returns {{ other: Map<string, string>, packages: object[] }} `other` is the
 *   text of the tables other than `[[package]]`. Each package has `name`,
 *   `version`, `source` (undefined for a path package), `fields` (the text of
 *   its other keys), and `dependencies` (the strings that name its
 *   dependencies).
 */
export function parseLockfile(text) {
  const other = new Map()
  const packages = []
  for (const [name, lines] of tomlTables(text)) {
    if (!name.startsWith('package[')) {
      other.set(name, lines.join('\n'))
      continue
    }
    const pkg = { fields: [], dependencies: [] }
    let inDependencies = false
    for (const line of lines) {
      if (inDependencies) {
        if (/^\s*\]\s*$/.test(line)) {
          inDependencies = false
          continue
        }
        const match = STRING_RE.exec(line)
        if (!match) throw new Error(`Cargo.lock: unexpected dependency line ${JSON.stringify(line)}`)
        pkg.dependencies.push(match[1])
        continue
      }
      if (/^dependencies\s*=\s*\[\s*$/.test(line)) {
        inDependencies = true
        continue
      }
      const field = /^(name|version|source)\s*=\s*"([^"]*)"$/.exec(line)
      if (field) {
        pkg[field[1]] = field[2]
      } else {
        pkg.fields.push(line)
      }
    }
    if (inDependencies || !pkg.name || !pkg.version) {
      throw new Error(`Cargo.lock: cannot read the package ${JSON.stringify(pkg.name ?? lines[0])}`)
    }
    pkg.fields = pkg.fields.join('\n')
    packages.push(pkg)
  }
  return { other, packages }
}

/**
 * Gives, for each workspace package in a lockfile, a fingerprint of the
 * external packages that it uses, directly or through other external
 * packages. The traversal stops at workspace packages: the workspace
 * dependency graph handles them.
 *
 * @param {ReturnType<typeof parseLockfile>} lock
 * @param {Set<string>} workspace The names of the workspace packages.
 * @returns {Map<string, string>}
 */
function externalFingerprints(lock, workspace) {
  const id = (pkg) => `${pkg.name} ${pkg.version} ${pkg.source ?? '(path)'}`
  const isWorkspace = (pkg) => pkg.source === undefined && workspace.has(pkg.name)
  const byName = new Map()
  for (const pkg of lock.packages) byName.set(pkg.name, [...(byName.get(pkg.name) ?? []), pkg])
  // A dependency is `name`, `name version`, or `name version (source)`.
  const resolveDependency = (from, spec) => {
    const match = /^(\S+)(?: (\S+))?(?: \((.+)\))?$/.exec(spec)
    const candidates = (match && byName.get(match[1])) || []
    const found = candidates.filter(
      (pkg) => (!match[2] || pkg.version === match[2]) && (!match[3] || pkg.source === match[3]),
    )
    if (found.length !== 1) throw new Error(`Cargo.lock: cannot resolve the dependency ${spec} of ${from.name}`)
    return found[0]
  }
  const fingerprints = new Map()
  for (const root of lock.packages.filter(isWorkspace)) {
    const lines = []
    const seen = new Set()
    const stack = [root]
    while (stack.length) {
      const pkg = stack.pop()
      const deps = pkg.dependencies.map((spec) => resolveDependency(pkg, spec))
      lines.push(`${pkg === root ? pkg.name : id(pkg)} ${pkg === root ? '' : pkg.fields} -> ${deps.map(id).sort().join(', ')}`)
      for (const dep of deps) {
        if (!isWorkspace(dep) && !seen.has(id(dep))) {
          seen.add(id(dep))
          stack.push(dep)
        }
      }
    }
    fingerprints.set(root.name, lines.sort().join('\n'))
  }
  return fingerprints
}

/**
 * Compares two versions of `Cargo.lock`.
 *
 * @param {string} base
 * @param {string} head
 * @param {Set<string>} workspace The names of the workspace packages.
 * @returns {{ all: string | null, packages: Set<string> }} `all` is the reason
 *   why every benchmark is affected, or null. `packages` are the workspace
 *   packages whose external dependencies changed.
 */
export function changedLockPackages(base, head, workspace) {
  let before
  let after
  try {
    before = parseLockfile(base)
    after = parseLockfile(head)
  } catch (error) {
    return { all: error.message, packages: new Set() }
  }
  if (!sameMap(before.other, after.other)) {
    return { all: 'Cargo.lock changes a table other than [[package]]', packages: new Set() }
  }
  let fingerprintsBefore
  let fingerprintsAfter
  try {
    fingerprintsBefore = externalFingerprints(before, workspace)
    fingerprintsAfter = externalFingerprints(after, workspace)
  } catch (error) {
    return { all: error.message, packages: new Set() }
  }
  const packages = new Set()
  for (const name of workspace) {
    if (fingerprintsBefore.get(name) !== fingerprintsAfter.get(name)) packages.add(name)
  }
  return { all: null, packages }
}

/**
 * Selects the crates to benchmark.
 *
 * @param {object} input
 * @param {string[]} input.files Changed file paths, relative to the root.
 * @param {object[]} input.packages The workspace packages: `name`, `dir` (the
 *   directory, relative to the root), `benches` (true when the package has a
 *   benchmark target), and `dependencies` (from `cargo metadata`: `name`,
 *   `rename`, `kind`, and `path` for a path dependency).
 * @param {{ base: string, head: string }} [input.manifest] The root
 *   `Cargo.toml`, when it changed.
 * @param {{ base: string, head: string }} [input.lock] `Cargo.lock`, when it
 *   changed.
 * @param {boolean} [input.all] Select every crate with benchmarks.
 * @param {(message: string) => void} [input.log]
 * @returns {string[]} The sorted names of the crates to benchmark.
 */
export function selectBenchmarks({ files, packages, manifest, lock, all = false, log = () => {} }) {
  const byName = new Map(packages.map((pkg) => [pkg.name, pkg]))
  const benchPackages = packages
    .filter((pkg) => pkg.benches)
    .map((pkg) => pkg.name)
    .sort()
  for (const name of benchPackages) {
    if (!NAME_RE.test(name)) {
      throw new Error(`Unexpected package name: ${JSON.stringify(name)}`)
    }
  }
  if (all) return benchPackages

  const relevant = files.filter((file) => !IGNORED.some((pattern) => pattern.test(file)))
  const global = relevant.find((file) => ALL_FILES.includes(file) || ALL_PREFIXES.some((p) => file.startsWith(p)))
  if (global) {
    log(`Every benchmark is affected by ${global}`)
    return benchPackages
  }

  // The reason why each workspace package changed, by name.
  const changed = new Map()
  const mark = (name, reason) => {
    if (!changed.has(name)) changed.set(name, reason)
  }
  const owner = (file) => {
    let found = null
    for (const pkg of packages) {
      if (file.startsWith(`${pkg.dir}/`) && (!found || pkg.dir.length > found.dir.length)) found = pkg
    }
    return found
  }
  for (const file of relevant) {
    if (file === 'Cargo.toml' || file === 'Cargo.lock') continue
    const pkg = owner(file)
    if (pkg) mark(pkg.name, file)
  }
  if (relevant.includes('Cargo.toml')) {
    if (!manifest) throw new Error('The root Cargo.toml changed, but its versions were not given')
    const result = changedWorkspaceDependencies(manifest.base, manifest.head)
    if (result.all) {
      log(`Every benchmark is affected: ${result.all}`)
      return benchPackages
    }
    for (const pkg of packages) {
      const key = pkg.dependencies.map((dep) => dep.rename ?? dep.name).find((name) => result.keys.has(name))
      if (key) mark(pkg.name, `Cargo.toml [workspace.dependencies] ${key}`)
    }
  }
  if (relevant.includes('Cargo.lock')) {
    if (!lock) throw new Error('Cargo.lock changed, but its versions were not given')
    const result = changedLockPackages(lock.base, lock.head, new Set(byName.keys()))
    if (result.all) {
      log(`Every benchmark is affected: ${result.all}`)
      return benchPackages
    }
    for (const name of result.packages) mark(name, 'Cargo.lock')
  }

  const workspaceDeps = (pkg, kinds) =>
    pkg.dependencies
      .filter((dep) => dep.path && byName.has(dep.name) && kinds.includes(dep.kind ?? null))
      .map((dep) => dep.name)
  const closure = (names) => {
    const seen = new Set()
    const stack = [...names]
    while (stack.length) {
      const name = stack.pop()
      if (seen.has(name)) continue
      seen.add(name)
      stack.push(...workspaceDeps(byName.get(name), [null, 'build']))
    }
    return seen
  }
  return benchPackages.filter((name) => {
    const pkg = byName.get(name)
    const cause = [...closure([name, ...workspaceDeps(pkg, ['dev'])])].sort().find((dep) => changed.has(dep))
    log(cause ? `${name}: affected by ${cause} (${changed.get(cause)})` : `${name}: not affected`)
    return cause !== undefined
  })
}

const run = (exe, args) =>
  execFileSync(exe, args, { cwd: ROOT, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 1 << 28 })

function workspacePackages() {
  const metadata = JSON.parse(run('cargo', ['metadata', '--no-deps', '--format-version=1']))
  const members = new Set(metadata.workspace_members)
  return metadata.packages
    .filter((pkg) => members.has(pkg.id))
    .map((pkg) => ({
      name: pkg.name,
      dir: relative(metadata.workspace_root, dirname(pkg.manifest_path)).split(sep).join('/'),
      benches: pkg.targets.some((target) => target.kind.includes('bench')),
      dependencies: pkg.dependencies,
    }))
}

function parseArgs(argv) {
  const options = { base: 'HEAD^1', all: false }
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--all') {
      options.all = true
    } else if (argv[i] === '--base' && i + 1 < argv.length) {
      options.base = argv[++i]
    } else {
      throw new Error(`Unknown argument: ${argv[i]}`)
    }
  }
  return options
}

function main() {
  const options = parseArgs(process.argv.slice(2))
  const packages = workspacePackages()
  let files = []
  let manifest
  let lock
  if (!options.all) {
    files = run('git', ['diff', '--no-renames', '--name-only', '-z', options.base, 'HEAD', '--'])
      .split('\0')
      .filter(Boolean)
    console.log(`Changed files:\n${files.map((file) => `  ${file}`).join('\n') || '  (none)'}`)
    const versions = (file) => ({ base: run('git', ['show', `${options.base}:${file}`]), head: run('git', ['show', `HEAD:${file}`]) })
    if (files.includes('Cargo.toml')) manifest = versions('Cargo.toml')
    if (files.includes('Cargo.lock')) lock = versions('Cargo.lock')
  }

  const crates = selectBenchmarks({ files, packages, manifest, lock, all: options.all, log: console.log })
  const line = `crates=${JSON.stringify(crates)}`
  console.log(`Crates with benchmarks: ${packages.filter((pkg) => pkg.benches).map((pkg) => pkg.name).sort().join(' ')}`)
  console.log(`Outputs:\n  ${line}`)
  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, `${line}\n`)
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  main()
}
