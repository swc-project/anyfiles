// Selects the crates whose benchmarks a pull request needs to run.
//
// Usage:
//   node .github/scripts/benchmark-changes.mjs [--base <ref>] [--all]
//
// A crate has benchmarks when it has a `[[bench]]` target. The script
// compares HEAD with the base ref (default `HEAD^1`, the base branch side of
// the merge commit that GitHub checks out for a pull request). It selects the
// crates with benchmarks that the change affects. See cargo-changes.mjs for
// the rules, including the rules for the root `Cargo.toml` and `Cargo.lock`.
//
// Changes to files that cannot change the benchmark results do not select a
// crate: Markdown files, and the `tests` directories, which also hold the
// test fixtures. The benchmarks make their inputs in code. Changes to the
// toolchain, `.cargo/`, the change detection scripts, and the Benchmark
// workflow affect every benchmark.
//
// `--all` selects every crate with benchmarks. The Benchmark workflow uses it
// for events other than `pull_request`, for example a push to `main`, so that
// CodSpeed has a full baseline for each commit of `main`.
//
// The script writes this output to `$GITHUB_OUTPUT`, or prints it when the
// variable is not set:
//   crates: JSON array of the Cargo package names to benchmark.

import { appendFileSync } from 'node:fs'
import { pathToFileURL } from 'node:url'

import { affectedPackages, changedPackages, readChanges, workspacePackages } from './cargo-changes.mjs'

// Changes to these files can change the result of every benchmark.
const ALL_FILES = [
  '.github/workflows/benchmark.yml',
  '.github/scripts/benchmark-changes.mjs',
  '.github/scripts/cargo-changes.mjs',
  'rust-toolchain',
  'rust-toolchain.toml',
]
const ALL_PREFIXES = ['.cargo/']

// Changed files that cannot change a benchmark result. The same rule is in
// .github/scripts/paired-walltime.mjs.
export const IGNORED = [/\.md$/, /^crates\/[^/]+\/tests\//]

const NAME_RE = /^[A-Za-z0-9_-]+$/

const hasBenches = (pkg) => pkg.targets.some((target) => target.kind.includes('bench'))

/**
 * Selects the crates to benchmark.
 *
 * @param {object} input
 * @param {string[]} input.files Changed file paths, relative to the root.
 * @param {object[]} input.packages The workspace packages, from
 *   `workspacePackages` in cargo-changes.mjs.
 * @param {{ base: string, head: string }} [input.manifest] The root
 *   `Cargo.toml`, when it changed.
 * @param {{ base: string, head: string }} [input.lock] `Cargo.lock`, when it
 *   changed.
 * @param {boolean} [input.all] Select every crate with benchmarks.
 * @param {(message: string) => void} [input.log]
 * @returns {string[]} The sorted names of the crates to benchmark.
 */
export function selectBenchmarks({ files, packages, manifest, lock, all = false, log = () => {} }) {
  const benchPackages = packages
    .filter(hasBenches)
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
  const result = changedPackages({ files: relevant, packages, manifest, lock })
  if (result.all) {
    log(`Every benchmark is affected: ${result.all}`)
    return benchPackages
  }
  const affected = affectedPackages(packages, result.changed, result.devChanged)
  return benchPackages.filter((name) => {
    log(affected.has(name) ? `${name}: affected by ${affected.get(name)}` : `${name}: not affected`)
    return affected.has(name)
  })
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

  const crates = selectBenchmarks({ ...changes, packages, all: options.all, log: console.log })
  const line = `crates=${JSON.stringify(crates)}`
  const benchPackages = packages.filter(hasBenches).map((pkg) => pkg.name)
  console.log(`Crates with benchmarks: ${benchPackages.sort().join(' ')}`)
  console.log(`Outputs:\n  ${line}`)
  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, `${line}\n`)
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  main()
}
