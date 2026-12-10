// Selects the CI jobs and packages that a pull request needs to test.
//
// Usage:
//   node .github/scripts/ci-changes.mjs [--base <ref>] [--all]
//
// The script compares HEAD with the base ref (default `HEAD^1`, the base
// branch side of the merge commit that GitHub checks out for a pull request).
// It selects the Cargo packages that the change affects: the changed packages
// and the packages that use them. See cargo-changes.mjs for the rules,
// including the rules for the root `Cargo.toml` and `Cargo.lock`. Each
// Node.js and Python binding is also a Cargo package, so the same list
// selects the bindings to test. The script adds the files that affect more
// than one package, for example the pnpm lock file.
//
// `--all` selects every job and every package. The CI workflow uses it for
// events other than `pull_request`, for example a push to `main`.
//
// The script writes these outputs to `$GITHUB_OUTPUT`, or prints them when
// the variable is not set:
//   rust, node, python, docs: `true` when the job must run.
//   rust-all: `true` when the Rust job must check the whole workspace.
//   rust-packages, node-packages, python-packages: space-separated Cargo
//   package names or package directories to test.

import { appendFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

import { affectedPackages, changedPackages, readChanges, workspacePackages } from './cargo-changes.mjs'

// Changes to these files can change the result of every job.
const CI_FILES = ['.github/workflows/CI.yml', '.github/scripts/ci-changes.mjs', '.github/scripts/cargo-changes.mjs']
const CI_PREFIXES = ['.github/actions/']

// Changes to these files can change the result of every Cargo package.
// `.gitattributes` selects the files that Git LFS stores, for example the
// test fixtures. cargo-changes.mjs reads the root `Cargo.toml` and
// `Cargo.lock`: a change to them selects only the packages that use the
// changed dependencies.
const CARGO_FILES = ['rust-toolchain.toml', '.gitattributes']
const CARGO_PREFIXES = ['.cargo/']

// Changed files that do not change a Cargo package.
const IGNORED = [/(^|\/)AGENTS\.md$/]

// Changes to these files can change the result of every Turborepo task, and
// of `pnpm install` in every job.
const JS_FILES = ['package.json', 'pnpm-lock.yaml', 'pnpm-workspace.yaml', 'turbo.json', '.npmrc']

// Changes to these files can change the result of every Python package.
const PYTHON_FILES = ['pyproject.toml', 'uv.lock']

// `crates/anyfiles/tests/families.rs` reads the fixtures of every crate and
// binding.
const FIXTURE_RE = /^(crates|bindings)\/(.+\/)?fixtures\//

const NAME_RE = /^[A-Za-z0-9_.\/-]+$/

function matches(files, names, prefixes = []) {
  return files.some((file) => names.includes(file) || prefixes.some((prefix) => file.startsWith(prefix)))
}

/**
 * Selects the jobs and packages to test.
 *
 * @param {object} input
 * @param {string[]} input.files Changed file paths, relative to the root.
 * @param {object[]} input.packages Every Cargo package of the workspace,
 *   from `workspacePackages` in cargo-changes.mjs.
 * @param {{ base: string, head: string }} [input.manifest] The root
 *   `Cargo.toml`, when it changed.
 * @param {{ base: string, head: string }} [input.lock] `Cargo.lock`, when it
 *   changed.
 * @param {boolean} [input.all] Select every job and package.
 * @param {(message: string) => void} [input.log]
 */
export function selectJobs({ files, packages, manifest, lock, all = false, log = () => {} }) {
  const ci = all || matches(files, CI_FILES, CI_PREFIXES)
  let cargoAll = ci || matches(files, CARGO_FILES, CARGO_PREFIXES)
  let affected = new Map()
  if (!cargoAll) {
    const relevant = files.filter((file) => !IGNORED.some((pattern) => pattern.test(file)))
    const result = changedPackages({ files: relevant, packages, manifest, lock })
    if (result.all) {
      log(`Every Cargo package is affected: ${result.all}`)
      cargoAll = true
    } else {
      affected = affectedPackages(packages, result.changed, result.devChanged)
      for (const [name, cause] of affected) log(`${name}: affected by ${cause}`)
    }
  }
  const js = ci || matches(files, JS_FILES)
  const python = ci || matches(files, PYTHON_FILES)
  const utils = files.some((file) => file.startsWith('packages/'))
  const docs = ci || js || files.some((file) => file.startsWith('apps/docs/'))

  const rustAll = cargoAll || files.includes('rustfmt.toml')
  const rust = new Set(cargoAll ? packages.map((pkg) => pkg.name) : affected.keys())
  if (files.some((file) => FIXTURE_RE.test(file)) && packages.some((pkg) => pkg.name === 'anyfiles')) {
    rust.add('anyfiles')
  }

  const selected = packages.filter((pkg) => rust.has(pkg.name))
  const bindingDirs = (kind, allPackages) =>
    (allPackages ? packages : selected)
      .map((pkg) => pkg.dir)
      .filter((dir) => dir.startsWith(`bindings/${kind}/`))
      .sort()

  const nodePackages = bindingDirs('node', js || utils)
  const pythonPackages = bindingDirs('python', js || python)
  const rustPackages = [...rust].sort()

  for (const name of [...rustPackages, ...nodePackages, ...pythonPackages]) {
    if (!NAME_RE.test(name)) {
      throw new Error(`Unexpected package name or directory: ${JSON.stringify(name)}`)
    }
  }

  return {
    rust: rustAll || rustPackages.length > 0,
    'rust-all': rustAll,
    'rust-packages': rustPackages.join(' '),
    node: nodePackages.length > 0,
    'node-packages': nodePackages.join(' '),
    python: pythonPackages.length > 0,
    'python-packages': pythonPackages.join(' '),
    docs,
  }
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
  let changes = { files: [] }
  if (!options.all) {
    changes = readChanges(options.base)
    console.log(`Changed files:\n${changes.files.map((file) => `  ${file}`).join('\n') || '  (none)'}`)
  }

  const outputs = selectJobs({ ...changes, packages, all: options.all, log: console.log })
  const lines = Object.entries(outputs).map(([key, value]) => `${key}=${value}`)
  console.log(`Outputs:\n${lines.map((line) => `  ${line}`).join('\n')}`)
  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, `${lines.join('\n')}\n`)
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  main()
}
