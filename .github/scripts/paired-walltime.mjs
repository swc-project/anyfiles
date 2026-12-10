// Paired wall-time comparison of the divan benchmarks in `crates/*/benches`.
//
//   node paired-walltime.mjs select <base-rev> <head-rev> [affected|all|<targets>]
//   node paired-walltime.mjs build <bin-dir>
//   node paired-walltime.mjs run <base-bin-dir> <head-bin-dir> <results.json>
//   node paired-walltime.mjs render <results.json>
//
// A target is a `[[bench]]` target of a workspace package, for example
// `image` (crates/anyfiles_image/benches/image.rs) or `detect`
// (crates/anyfiles/benches/detect.rs).
//
// `select` prints the comma-separated targets to measure. `affected` selects
// the targets that depend on a file changed between the two revisions, using
// the workspace dependency graph from `cargo metadata`. Run it in the head
// checkout. `build` and `run` measure only the targets in
// PAIRED_WALLTIME_TARGETS when it is set, and all targets otherwise.
// `build` compiles the benchmark targets of the current checkout and copies the
// executables to <bin-dir>. `run` measures every benchmark that exists in both
// builds in rounds; each round runs each benchmark function with the base
// binary and with the head binary on the same machine, so both see the same
// runner noise. The order alternates between rounds (base first, then head
// first), so an even number of rounds cancels the effect of the run order.
// `render` prints Markdown.
//
// `run` reads these environment variables:
//   PAIRED_WALLTIME_ROUNDS        number of rounds, a positive even integer (6)
//   PAIRED_WALLTIME_MIN_TIME      divan `--min-time` per case, in seconds (0.3)
//   PAIRED_WALLTIME_SAMPLE_COUNT  divan `--sample-count` (divan default)
//   PAIRED_WALLTIME_MAX_TIME      divan `--max-time`, in seconds (divan default)
//   BASE_SHA, HEAD_SHA            the revisions to record in the results
//
// This file must not import repository files: the workflow copies it out of the
// checkout before it checks out the base revision.

import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { cpus, machine, release } from 'node:os'
import { dirname, join, relative, resolve, sep } from 'node:path'
import { pathToFileURL } from 'node:url'

// A change is reported only when every round agrees on its direction and the
// median paired change is at least this large.
const THRESHOLD = 0.02
// Files that change how every target is built or measured.
const GLOBAL_FILES = [
  'Cargo.toml',
  'Cargo.lock',
  'rust-toolchain',
  'rust-toolchain.toml',
  '.github/scripts/paired-walltime.mjs',
  '.github/workflows/paired-walltime.yml',
]
const GLOBAL_DIRS = ['.cargo/']
// Changed files that cannot change a benchmark result. The benchmarks make
// their inputs in code, so they do not read the test fixtures. The same rule
// is in .github/scripts/benchmark-changes.mjs.
const IGNORED = [/\.md$/, /^crates\/[^/]+\/tests\//]
// divan formats times with these units.
const UNITS = { ps: 1e-3, ns: 1, µs: 1e3, us: 1e3, ms: 1e6, s: 1e9 }

const env = (name, fallback) => process.env[name] || fallback
const read = (exe, args, options = {}) =>
  execFileSync(exe, args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 1 << 28, ...options })

function workspaceMetadata() {
  const metadata = JSON.parse(read('cargo', ['metadata', '--locked', '--no-deps', '--format-version=1']))
  const members = new Set(metadata.workspace_members)
  const packages = metadata.packages.filter((p) => members.has(p.id))
  // Every `[[bench]]` target of the workspace, by name.
  const benches = new Map()
  for (const pkg of packages) {
    for (const target of pkg.targets.filter((t) => t.kind.includes('bench'))) {
      assert(!benches.has(target.name), `two packages have a bench target named ${target.name}`)
      benches.set(target.name, { pkg, target })
    }
  }
  return { root: metadata.workspace_root, packages, benches }
}

function parseTargets(list, available) {
  const names = list
    .split(',')
    .map((name) => name.trim())
    .filter(Boolean)
  for (const name of names) assert(available.includes(name), `unknown wall-time target ${name}`)
  return available.filter((target) => names.includes(target))
}

// The targets in PAIRED_WALLTIME_TARGETS, or all available targets when it is
// not set. An empty PAIRED_WALLTIME_TARGETS selects no target. The base
// revision can lack a target that the head revision adds, so this ignores the
// names that are not available.
const selectedTargets = (available) => {
  if (process.env.PAIRED_WALLTIME_TARGETS === undefined) return available
  const names = process.env.PAIRED_WALLTIME_TARGETS.split(',').map((name) => name.trim())
  return available.filter((target) => names.includes(target))
}

// A target is affected when a changed file is in its package, or in a
// workspace package that the target uses: a normal or build dependency of its
// package, a dev-dependency of its package (for example the allocator or the
// benchmark harness), and their normal and build dependencies. A global file
// affects every target.
function affectedTargets(base, head) {
  const { root, packages, benches } = workspaceMetadata()
  const rel = (path) => relative(root, path).split(sep).join('/')
  const byName = new Map(packages.map((p) => [p.name, p]))
  const dirs = new Map(packages.map((p) => [p, rel(dirname(p.manifest_path))]))
  const owner = (file) => {
    let found = null
    for (const [p, dir] of dirs) {
      if (file.startsWith(`${dir}/`) && (!found || dir.length > dirs.get(found).length)) found = p
    }
    return found
  }
  const workspaceDeps = (p, kinds) =>
    p.dependencies.filter((dep) => dep.path && byName.has(dep.name) && kinds.includes(dep.kind)).map((dep) => dep.name)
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

  const changed = read('git', ['diff', '--no-renames', '--name-only', '-z', base, head, '--'])
    .split('\0')
    .filter(Boolean)
    .filter((file) => !IGNORED.some((pattern) => pattern.test(file)))
  const available = [...benches.keys()].sort()
  const global = changed.filter(
    (file) => GLOBAL_FILES.includes(file) || GLOBAL_DIRS.some((dir) => file.startsWith(dir)),
  )
  if (global.length) {
    console.error(`All targets are affected by ${global.join(', ')}`)
    return available
  }
  return available.filter((name) => {
    const { pkg } = benches.get(name)
    const deps = closure([pkg.name, ...workspaceDeps(pkg, ['dev'])])
    const cause = changed.find((file) => {
      const p = owner(file)
      return p !== null && deps.has(p.name)
    })
    console.error(cause ? `${name}: affected by ${cause}` : `${name}: not affected`)
    return cause !== undefined
  })
}

function select(base, head, spec = 'affected') {
  const available = [...workspaceMetadata().benches.keys()].sort()
  const targets =
    spec === 'affected' ? affectedTargets(base, head) : spec === 'all' ? available : parseTargets(spec, available)
  process.stdout.write(`${targets.join(',')}\n`)
}

function build(binDir) {
  const { benches } = workspaceMetadata()
  const targets = selectedTargets([...benches.keys()].sort())
  mkdirSync(binDir, { recursive: true })
  if (targets.length === 0) {
    console.log(`No wall-time target was selected; ${binDir} is empty`)
    return
  }

  const args = ['bench', '--locked', '--no-run', '--message-format=json']
  for (const name of new Set(targets.map((target) => benches.get(target).pkg.name))) args.push('-p', name)
  for (const target of targets) args.push('--bench', target)
  const messages = read('cargo', args)
    .split('\n')
    .filter(Boolean)
    .map((line) => JSON.parse(line))

  for (const target of targets) {
    const artifact = messages.find(
      (m) =>
        m.executable &&
        m.package_id === benches.get(target).pkg.id &&
        m.target?.name === target &&
        m.target.kind.includes('bench'),
    )
    assert(artifact, `executable for ${target} was not produced`)
    copyFileSync(artifact.executable, join(binDir, target))
  }
  console.log(`Built ${targets.join(', ')} into ${binDir}`)
}

// divan prints its benchmarks as a tree. Each entry starts with `├─ ` or `╰─ `
// after a prefix of three characters per level; other lines are the root, the
// header, or the throughput of the entry above.
function parseTreeLine(line) {
  const match = /^((?:[│ ] {2})*)[├╰]─ (.*)$/u.exec(line)
  if (!match) return null
  return { depth: [...match[1]].length / 3 + 1, rest: match[2] }
}

// Returns the paths of the benchmark functions in the `--list` output of a
// binary, for example `image::image/decode_bytes`. `--list` does not print the
// arguments.
export function parseList(text) {
  const lines = text.split('\n')
  const root = lines.find((line) => line.trim())?.trim()
  assert(root, '--list printed no benchmark')
  const entries = lines.map(parseTreeLine)
  const functions = []
  const stack = [root]
  entries.forEach((entry, i) => {
    if (!entry) return
    stack.length = entry.depth
    stack.push(entry.rest.trim())
    const next = entries.slice(i + 1).find(Boolean)
    if (!next || next.depth <= entry.depth) functions.push(stack.join('::'))
  })
  return functions
}

const listFunctions = (binary) => parseList(read(binary, ['--list', '--color', 'never']))

function parseTime(text) {
  const match = /^(\d+(?:\.\d+)?(?:e[+-]?\d+)?) (\S+)$/.exec(text.trim())
  return match && match[2] in UNITS ? Number(match[1]) * UNITS[match[2]] : null
}

// The divan filter that selects the benchmark function `fn` with all its
// arguments. divan filters with regex-lite; this escapes the characters that
// `regex_lite::escape` escapes.
export const functionFilter = (fn) => `^${fn.replace(/[\\.+*?()|[\]{}^$#&\-~]/g, '\\$&')}(::|$)`

// Returns the median time per iteration of each case in the output of a
// divan run, in nanoseconds, by case ID. The case ID is the path that divan
// filters by, for example `font::font/info::CffOtf`.
export function parseResults(text) {
  const lines = text.split('\n')
  const header = lines.findIndex((line) => / fastest +│ slowest +│ median +│/.test(line))
  assert(header >= 0, 'divan printed no result table')
  const stack = [lines[header].split(/\s+/)[0]]
  const cases = new Map()
  for (const line of lines.slice(header + 1)) {
    const entry = parseTreeLine(line)
    if (!entry) continue
    const columns = entry.rest.split('│')
    const first = /^(.*?)\s+(\S+ \S+)\s*$/.exec(columns[0])
    const name = (first && parseTime(first[2]) !== null ? first[1] : columns[0]).trim()
    stack.length = entry.depth
    stack.push(name)
    const median = parseTime(columns[2] ?? '')
    if (median !== null) cases.set(stack.join('::'), median)
  }
  return cases
}

// Runs one benchmark function with all its arguments and returns the median
// time of each case, as `parseResults` does.
function measure(binary, fn, options) {
  const args = ['--bench', functionFilter(fn), '--color', 'never', ...options]
  let output
  try {
    output = execFileSync(binary, args, {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'pipe'],
      maxBuffer: 1 << 26,
    })
  } catch (error) {
    process.stderr.write(error.stdout ?? '')
    process.stderr.write(error.stderr ?? '')
    throw error
  }
  const cases = parseResults(output)
  assert(cases.size > 0, `${binary} measured no case of ${fn}`)
  return cases
}

// Records the machine that ran both builds. GitHub-hosted runners do not all
// use the same CPU, so compare results from different runs with care.
function describeEnvironment() {
  const lscpu = new Map()
  try {
    const walk = (items) => {
      for (const item of items ?? []) {
        lscpu.set(item.field.replace(/:$/, ''), item.data)
        walk(item.children)
      }
    }
    walk(JSON.parse(read('lscpu', ['-J'], { env: { ...process.env, LC_ALL: 'C' } })).lscpu)
  } catch {
    // lscpu is optional; fall back to Node.js data below.
  }
  const flags = new Set((lscpu.get('Flags') ?? '').split(/\s+/))
  const simd = ['sse4_2', 'avx', 'avx2', 'bmi2', 'avx512f', 'avx512bw', 'avx512vl', 'asimd', 'sve', 'sve2'].filter(
    (flag) => flags.has(flag),
  )
  const osRelease = existsSync('/etc/os-release') ? readFileSync('/etc/os-release', 'utf8') : ''
  const image = [process.env.ImageOS, process.env.ImageVersion].filter(Boolean).join(' ')
  return {
    // The same value as `std::env::consts::ARCH`.
    arch: machine(),
    cpu_model: lscpu.get('Model name') ?? cpus()[0]?.model ?? 'unknown',
    vendor: lscpu.get('Vendor ID') ?? null,
    family_model_stepping: ['CPU family', 'Model', 'Stepping'].map((key) => lscpu.get(key) ?? '?').join('/'),
    logical_cpus: cpus().length,
    sockets: lscpu.get('Socket(s)') ?? null,
    cores_per_socket: lscpu.get('Core(s) per socket') ?? null,
    threads_per_core: lscpu.get('Thread(s) per core') ?? null,
    max_mhz: lscpu.get('CPU max MHz') ?? null,
    caches: ['L1d', 'L1i', 'L2', 'L3']
      .filter((level) => lscpu.has(`${level} cache`))
      .map((level) => `${level} ${lscpu.get(`${level} cache`)}`),
    simd: lscpu.has('Flags') ? simd : null,
    hypervisor: lscpu.get('Hypervisor vendor') ?? null,
    os: osRelease.match(/^PRETTY_NAME="?([^"\n]*)"?$/m)?.[1] ?? process.platform,
    kernel: release(),
    runner_image: image || null,
    runner_name: process.env.RUNNER_NAME ?? null,
    rustc: process.env.PAIRED_WALLTIME_RUSTC || read('rustc', ['--version']).trim(),
  }
}

// The divan options of every run. Most cases take nanoseconds or
// microseconds, and with only the default 100 samples divan measures them for
// a few milliseconds, which is too short to be stable. A minimum time of
// 0.3 seconds per case keeps a run of every target at a few minutes per
// revision and round. An unset sample count or maximum time uses the divan
// default (100 samples, no maximum time).
function divanOptions() {
  const settings = {
    sample_count: process.env.PAIRED_WALLTIME_SAMPLE_COUNT || null,
    min_time: env('PAIRED_WALLTIME_MIN_TIME', '0.3'),
    max_time: process.env.PAIRED_WALLTIME_MAX_TIME || null,
  }
  const args = []
  if (settings.sample_count) args.push('--sample-count', settings.sample_count)
  if (settings.min_time) args.push('--min-time', settings.min_time)
  if (settings.max_time) args.push('--max-time', settings.max_time)
  const recorded = Object.fromEntries(
    Object.entries(settings).map(([key, value]) => [key, value === null ? null : Number(value)]),
  )
  return { args, recorded }
}

function runComparison(baseDir, headDir, output) {
  const rounds = Number(env('PAIRED_WALLTIME_ROUNDS', '6'))
  // Each binary must run first in the same number of rounds.
  assert(
    Number.isInteger(rounds) && rounds > 0 && rounds % 2 === 0,
    'PAIRED_WALLTIME_ROUNDS must be a positive even integer',
  )
  const divan = divanOptions()

  // Run this in the head checkout: its workspace lists the targets.
  const all = [...workspaceMetadata().benches.keys()].sort()
  const measured = selectedTargets(all)
  // The benchmark functions that exist in both builds.
  const functions = []
  const headOnly = []
  const baseOnly = []
  for (const target of measured) {
    const base = join(baseDir, target)
    const head = join(headDir, target)
    const baseFns = existsSync(base) ? listFunctions(base) : []
    const headFns = existsSync(head) ? listFunctions(head) : []
    for (const fn of headFns) {
      if (baseFns.includes(fn)) functions.push({ target, fn })
      else headOnly.push(fn)
    }
    baseOnly.push(...baseFns.filter((fn) => !headFns.includes(fn)))
  }
  // A selected target can exist only in head, for example when a change adds it.
  assert(measured.length === 0 || functions.length > 0 || headOnly.length > 0, 'no benchmark exists in the builds')

  const benchmarks = new Map()
  const dirs = { base: baseDir, head: headDir }
  for (let round = 1; round <= rounds; round++) {
    const order = round % 2 ? ['base', 'head'] : ['head', 'base']
    console.log(`Round ${round}/${rounds} (${order.join(' first, then ')})`)
    for (const { target, fn } of functions) {
      const results = {}
      for (const side of order) results[side] = measure(join(dirs[side], target), fn, divan.args)
      for (const id of new Set([...results.base.keys(), ...results.head.keys()])) {
        if (!results.base.has(id) || !results.head.has(id)) {
          assert(round === 1, `${id} was measured in round 1 but not in round ${round}`)
          ;(results.head.has(id) ? headOnly : baseOnly).push(id)
          continue
        }
        if (round === 1) benchmarks.set(id, { target, id, base: [], head: [] })
        const bench = benchmarks.get(id)
        assert(bench, `${id} was not measured in round 1`)
        bench.base.push(results.base.get(id))
        bench.head.push(results.head.get(id))
        const change = (bench.head.at(-1) / bench.base.at(-1) - 1) * 100
        console.log(`  ${id}: ${change >= 0 ? '+' : ''}${change.toFixed(2)}%`)
      }
    }
  }
  for (const bench of benchmarks.values()) {
    assert(bench.base.length === rounds && bench.head.length === rounds, `${bench.id} was not measured in every round`)
  }

  const results = {
    schema_version: 1,
    base_sha: env('BASE_SHA', ''),
    head_sha: env('HEAD_SHA', ''),
    environment: describeEnvironment(),
    rounds,
    divan: divan.recorded,
    threshold: THRESHOLD,
    targets: measured,
    skipped_targets: all.filter((target) => !measured.includes(target)),
    benchmarks: [...benchmarks.values()],
    head_only: headOnly,
    base_only: baseOnly,
  }
  writeFileSync(output, `${JSON.stringify(results, null, 2)}\n`)
}

const median = (values) => {
  const sorted = [...values].sort((a, b) => a - b)
  const mid = sorted.length >> 1
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2
}

function formatTime(ns) {
  if (ns >= 1e9) return `${(ns / 1e9).toFixed(3)} s`
  if (ns >= 1e6) return `${(ns / 1e6).toFixed(3)} ms`
  if (ns >= 1e3) return `${(ns / 1e3).toFixed(2)} µs`
  return `${ns.toFixed(1)} ns`
}

const formatChange = (ratio) => {
  const percent = (ratio - 1) * 100
  return `${percent >= 0 ? '+' : ''}${percent.toFixed(2)}%`
}

function classify(ratios, threshold) {
  const change = median(ratios) - 1
  if (ratios.every((r) => r > 1) && change >= threshold) return 'slower'
  if (ratios.every((r) => r < 1) && change <= -threshold) return 'faster'
  return 'unchanged'
}

function renderEnvironment(env) {
  const layout =
    env.sockets && env.cores_per_socket && env.threads_per_core
      ? ` (${env.sockets} socket × ${env.cores_per_socket} cores × ${env.threads_per_core} threads)`
      : ''
  const rows = [
    ['Architecture', env.arch],
    [
      'CPU',
      `${env.cpu_model}${env.vendor ? ` (${env.vendor}, family/model/stepping ${env.family_model_stepping})` : ''}`,
    ],
    ['Topology', `${env.logical_cpus} logical CPUs${layout}`],
    ['Max frequency', env.max_mhz ? `${Number(env.max_mhz).toFixed(0)} MHz` : null],
    ['Caches', env.caches.length ? env.caches.join(', ') : null],
    ['SIMD', env.simd ? env.simd.join(', ') || 'none detected' : null],
    ['Hypervisor', env.hypervisor],
    ['OS', `${env.os}, kernel ${env.kernel}`],
    ['Runner image', env.runner_image],
    ['Runner', env.runner_name],
    ['Toolchain', env.rustc],
  ].filter(([, value]) => value)
  return [
    '### Environment',
    '',
    'Base and head ran on this machine in the same job.',
    '',
    '| | |',
    '| --- | --- |',
    ...rows.map(([key, value]) => `| ${key} | ${String(value).replaceAll('|', '\\|')} |`),
  ]
}

function describeDivan(divan) {
  const parts = [
    `${divan.sample_count ?? 100} samples`,
    divan.min_time === null ? null : `at least ${divan.min_time} s`,
    divan.max_time === null ? null : `at most ${divan.max_time} s`,
  ].filter(Boolean)
  return `divan, ${parts.join(', ')} per case`
}

function render(path) {
  const results = JSON.parse(readFileSync(path, 'utf8'))
  const icons = { slower: '🔴 Slower', faster: '🟢 Faster' }
  const counts = { slower: 0, faster: 0, unchanged: 0 }
  // Show only changed benchmarks to keep the summary short. The artifact's
  // results.json keeps every measurement.
  const rows = results.benchmarks.flatMap((bench) => {
    const ratios = bench.head.map((head, i) => head / bench.base[i])
    const verdict = classify(ratios, results.threshold)
    counts[verdict]++
    if (verdict === 'unchanged') return []
    return [
      [
        `\`${bench.id}\``,
        formatTime(median(bench.base)),
        formatTime(median(bench.head)),
        `**${formatChange(median(ratios))}**`,
        `${formatChange(Math.min(...ratios))} … ${formatChange(Math.max(...ratios))}`,
        icons[verdict],
      ],
    ]
  })

  const short = (sha) => (sha ? `\`${sha.slice(0, 12)}\`` : 'unknown')
  const lines = [
    `## Paired wall-time benchmark (${results.environment.arch ?? 'unknown architecture'})`,
    '',
    `Base ${short(results.base_sha)} → head ${short(results.head_sha)}: ` +
      `${counts.slower} slower, ${counts.faster} faster, ${counts.unchanged} unchanged.`,
    '',
    ...(rows.length
      ? [
          '| Benchmark | Base median | Head median | Change | Range of rounds | Result |',
          '| --- | ---: | ---: | ---: | --- | --- |',
          ...rows.map((row) => `| ${row.join(' | ')} |`),
        ]
      : [results.benchmarks.length ? 'No benchmark changed.' : 'No benchmark was compared.']),
    '',
  ]
  const skipped = results.skipped_targets ?? []
  if (skipped.length) {
    lines.push(
      `Targets not measured (not affected by the change, or not selected): ${skipped.map((target) => `\`${target}\``).join(', ')}`,
      '',
    )
  }
  lines.push(...renderEnvironment(results.environment), '')
  if (results.head_only.length) {
    lines.push(`New benchmarks (not compared): ${results.head_only.map((id) => `\`${id}\``).join(', ')}`, '')
  }
  if (results.base_only.length) {
    lines.push(`Removed benchmarks: ${results.base_only.map((id) => `\`${id}\``).join(', ')}`, '')
  }
  lines.push(
    '<details>',
    '<summary>Method</summary>',
    '',
    `Each of ${results.rounds} rounds runs every benchmark function with the base binary and with the head binary ` +
      `in the same job (${describeDivan(results.divan)}). ` +
      'Odd rounds run base first and even rounds run head first, so the run order does not bias the change. ' +
      'Change is the median of the per-round head/base ratios of the divan median times. ' +
      `A benchmark is marked slower or faster only when all rounds agree on the direction and the change is at least ${(results.threshold * 100).toFixed(0)}%. ` +
      'Unchanged benchmarks are not listed; the `paired-walltime` artifact has all results.',
    '',
    '</details>',
  )
  process.stdout.write(`${lines.join('\n')}\n`)
}

function main() {
  const [command, ...args] = process.argv.slice(2)
  if (command === 'select' && (args.length === 2 || args.length === 3)) select(...args)
  else if (command === 'build' && args.length === 1) build(resolve(args[0]))
  else if (command === 'run' && args.length === 3) runComparison(resolve(args[0]), resolve(args[1]), resolve(args[2]))
  else if (command === 'render' && args.length === 1) render(resolve(args[0]))
  else {
    console.error(
      'usage: paired-walltime.mjs select <base-rev> <head-rev> [affected|all|<targets>] | build <bin-dir> | run <base-bin-dir> <head-bin-dir> <results.json> | render <results.json>',
    )
    process.exit(2)
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  main()
}
