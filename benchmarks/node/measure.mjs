// Timing helpers that the comparison benchmarks share.
//
// The method is the same as in benchmarks/python/measure.py:
//
// - One run of a case calls its function at least `minCalls` times and for
//   at least `minMs`, after `warmup` calls. The result of the run is the
//   median time of one call.
// - The cases of a group run in turns: run 1 of each case, then run 2 of each
//   case, and so on. The result of a case is the median of its `runs` runs.
//
// Computers with two kinds of CPU cores, for example the performance cores
// and the efficient cores of Intel CPUs, can move a process to a slower core.
// The runs in turns and the median make one slow run less important.

import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'

export const INPUTS = fileURLToPath(new URL('../inputs/', import.meta.url))

// Set by `runOneThread` in the child process.
export const ONE_THREAD = process.env.ANYFORMAT_BENCH_ONE_THREAD === '1'

/** Return the path of a file or a directory that prepare_inputs.py made. */
export function inputPath(name) {
  const path = INPUTS + name
  if (!existsSync(path)) {
    console.error(`${path} does not exist. Run prepare_inputs.py first.`)
    process.exit(1)
  }
  return path
}

/** Read a file that prepare_inputs.py made. */
export function readInput(name) {
  return readFileSync(inputPath(name))
}

export function median(values) {
  const sorted = [...values].sort((a, b) => a - b)
  const mid = sorted.length >> 1
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2
}

function runOnce(fn, { minCalls, minMs, warmup }) {
  for (let i = 0; i < warmup; i++) fn()
  const times = []
  const start = performance.now()
  while (times.length < minCalls || performance.now() - start < minMs) {
    const t = performance.now()
    fn()
    times.push(performance.now() - t)
  }
  return median(times)
}

/**
 * Return the median time of one call of each synchronous case in
 * milliseconds.
 */
export function measure(cases, { runs = 5, minCalls = 5, minMs = 500, warmup = 2 } = {}) {
  const results = Object.fromEntries(Object.keys(cases).map((name) => [name, []]))
  for (let run = 0; run < runs; run++) {
    for (const [name, fn] of Object.entries(cases)) {
      results[name].push(runOnce(fn, { minCalls, minMs, warmup }))
    }
  }
  return Object.fromEntries(Object.entries(results).map(([name, values]) => [name, median(values)]))
}

async function runOnceAsync(fn, { minCalls, minMs, warmup }) {
  for (let i = 0; i < warmup; i++) await fn()
  const times = []
  const start = performance.now()
  while (times.length < minCalls || performance.now() - start < minMs) {
    const t = performance.now()
    await fn()
    times.push(performance.now() - t)
  }
  return median(times)
}

/**
 * Return the median time of one call of each case in milliseconds, as
 * `measure` does. Each case can return a promise. The next call starts after
 * the promise is fulfilled.
 */
export async function measureAsync(cases, { runs = 5, minCalls = 5, minMs = 500, warmup = 2 } = {}) {
  const results = Object.fromEntries(Object.keys(cases).map((name) => [name, []]))
  for (let run = 0; run < runs; run++) {
    for (const [name, fn] of Object.entries(cases)) {
      results[name].push(await runOnceAsync(fn, { minCalls, minMs, warmup }))
    }
  }
  return Object.fromEntries(Object.entries(results).map(([name, values]) => [name, median(values)]))
}

/**
 * Run `script` again with `RAYON_NUM_THREADS=1` and return its results.
 *
 * The thread pool of the native module reads `RAYON_NUM_THREADS` only when it
 * starts, so the measurement with one thread needs a new process. In that
 * process, `ONE_THREAD` is true, and the script prints its results as JSON.
 */
export function runOneThread(scriptUrl) {
  const out = execFileSync(process.execPath, [fileURLToPath(scriptUrl)], {
    env: { ...process.env, RAYON_NUM_THREADS: '1', ANYFORMAT_BENCH_ONE_THREAD: '1' },
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
  })
  return JSON.parse(out)
}

/** Print the results as a Markdown table. */
export function report(title, results, unit = 'ms') {
  const names = Object.keys(results)
  const width = Math.max(...names.map((n) => n.length))
  const column = 7 + unit.length
  console.log(`\n### ${title}\n`)
  console.log(`| ${'Case'.padEnd(width)} | Time (${unit}) |`)
  console.log(`| ${'-'.repeat(width)} | ${'-'.repeat(column)} |`)
  for (const [name, value] of Object.entries(results)) {
    const text = value.toFixed(value >= 1 ? 1 : 3)
    console.log(`| ${name.padEnd(width)} | ${text.padStart(column)} |`)
  }
}

/** Print the versions of Node.js and of the packages. */
export function versions(...packages) {
  const parts = [`Node.js ${process.versions.node}`]
  for (const name of packages) {
    // Some packages do not export their package.json, so read the file.
    const url = new URL(`./node_modules/${name}/package.json`, import.meta.url)
    const { version } = JSON.parse(readFileSync(url, 'utf8'))
    parts.push(`${name} ${version}`)
  }
  console.log(parts.join(', '))
}
