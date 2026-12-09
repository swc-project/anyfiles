// Selects the crates whose benchmarks a pull request needs to run.
//
// Usage:
//   node .github/scripts/benchmark-changes.mjs [--base <ref>] [--all]
//
// A crate has benchmarks when it has a `benches` directory. The script
// compares HEAD with the base ref (default `HEAD^1`, the base branch side of
// the merge commit that GitHub checks out for a pull request). `cargo mono
// changed` gives the changed Cargo packages and the packages that depend on
// them. The script selects the crates with benchmarks in that list.
//
// Changes to files that cannot change the benchmark results do not select a
// crate: Markdown files, and the `tests` directories, which also hold the
// test fixtures. The benchmarks make their inputs in code.
//
// `--all` selects every crate with benchmarks. The Benchmark workflow uses it
// for events other than `pull_request`, for example a push to `main`, so that
// CodSpeed has a full baseline for each commit of `main`.
//
// The script writes this output to `$GITHUB_OUTPUT`, or prints it when the
// variable is not set:
//   crates: JSON array of the Cargo package names to benchmark.

import { execFileSync } from 'node:child_process'
import { appendFileSync, existsSync } from 'node:fs'
import { resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

const ROOT = resolve(import.meta.dirname, '..', '..')

// Changes to these files can change the result of every benchmark.
// `cargo mono` already selects every package for `Cargo.toml` and
// `Cargo.lock`.
const ALL_FILES = [
  '.github/workflows/benchmark.yml',
  '.github/scripts/benchmark-changes.mjs',
  '.github/actions/install-cargo-mono/action.yml',
  'Cargo.toml',
  'Cargo.lock',
  'rust-toolchain.toml',
]
const ALL_PREFIXES = ['.cargo/']

// `cargo mono changed` ignores the changed files that match these globs.
export const EXCLUDE_PATHS = ['**/*.md', 'crates/*/tests/**']

const NAME_RE = /^[A-Za-z0-9_-]+$/

/**
 * Selects the crates to benchmark.
 *
 * @param {object} input
 * @param {string[]} input.files Changed file paths, relative to the root.
 * @param {string[]} input.changedPackages Changed Cargo packages and their
 *   dependents, from `cargo mono changed`.
 * @param {string[]} input.benchPackages The Cargo packages with benchmarks.
 * @param {boolean} [input.all] Select every crate with benchmarks.
 * @returns {string[]} The sorted names of the crates to benchmark.
 */
export function selectBenchmarks({ files, changedPackages, benchPackages, all = false }) {
  const runAll =
    all || files.some((file) => ALL_FILES.includes(file) || ALL_PREFIXES.some((prefix) => file.startsWith(prefix)))
  const changed = new Set(changedPackages)
  const crates = benchPackages.filter((name) => runAll || changed.has(name)).sort()
  for (const name of crates) {
    if (!NAME_RE.test(name)) {
      throw new Error(`Unexpected package name: ${JSON.stringify(name)}`)
    }
  }
  return crates
}

function cargoMono(args) {
  const stdout = execFileSync('cargo', ['mono', ...args, '--output', 'json', '--color', 'never'], {
    cwd: ROOT,
    encoding: 'utf8',
    // cargo-mono writes its logs to standard output. Turn them off so that
    // the output is only the JSON result.
    env: { ...process.env, RUST_LOG: 'off' },
    stdio: ['ignore', 'pipe', 'inherit'],
  })
  return JSON.parse(stdout)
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
  const benchPackages = cargoMono(['list'])
    .packages.filter((pkg) => existsSync(resolve(pkg.manifest_path, '..', 'benches')))
    .map((pkg) => pkg.name)
  let files = []
  let changedPackages = []
  if (!options.all) {
    // `--exclude-path` replaces the default glob of cargo-mono,
    // `**/AGENTS.md`. `**/*.md` includes it.
    const excludes = EXCLUDE_PATHS.flatMap((glob) => ['--exclude-path', glob])
    const changed = cargoMono(['changed', '--base', options.base, ...excludes])
    files = changed.files
    changedPackages = changed.packages
    console.log(`Changed files:\n${files.map((file) => `  ${file}`).join('\n') || '  (none)'}`)
  }

  const crates = selectBenchmarks({ files, changedPackages, benchPackages, all: options.all })
  const line = `crates=${JSON.stringify(crates)}`
  console.log(`Crates with benchmarks: ${benchPackages.join(' ')}`)
  console.log(`Outputs:\n  ${line}`)
  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, `${line}\n`)
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  main()
}
