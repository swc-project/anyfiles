// @swc/anyformat-audio against music-metadata.
//
// The results go to apps/docs/docs/guide/node/migrate-from-music-metadata.mdx.

import { readdirSync } from 'node:fs'
import { join } from 'node:path'

import { readAudioInfoFile } from '@swc/anyformat-audio'
import { parseFile } from 'music-metadata'

import { inputPath, median, report, versions } from './measure.mjs'

const DIR = inputPath('audio')
const FILES = readdirSync(DIR)
  .sort()
  .map((name) => join(DIR, name))
const REPEAT = 50
const RUNS = 5

const CASES = {
  parseFile: (path) => parseFile(path),
  'parseFile, skipCovers: true': (path) => parseFile(path, { skipCovers: true }),
  "readAudioInfoFile, pictures: 'none'": (path) => readAudioInfoFile(path, { pictures: 'none' }),
  "readAudioInfoFile, pictures: 'info'": (path) => readAudioInfoFile(path),
  "readAudioInfoFile, pictures: 'data'": (path) => readAudioInfoFile(path, { pictures: 'data' }),
}

/** Wait for each call before the next call. */
async function sequential(fn) {
  for (const path of FILES) await fn(path)
  const start = performance.now()
  for (let i = 0; i < REPEAT; i++) {
    for (const path of FILES) await fn(path)
  }
  return performance.now() - start
}

/** Start the calls for all files at the same time. */
async function concurrent(fn) {
  await Promise.all(FILES.map(fn))
  const start = performance.now()
  for (let i = 0; i < REPEAT; i++) {
    await Promise.all(FILES.map(fn))
  }
  return performance.now() - start
}

/** Return the median of the mean time for each file, in microseconds. */
async function measureAll(mode) {
  const results = Object.fromEntries(Object.keys(CASES).map((name) => [name, []]))
  for (let run = 0; run < RUNS; run++) {
    for (const [name, fn] of Object.entries(CASES)) {
      const ms = await mode(fn)
      results[name].push((ms * 1000) / (REPEAT * FILES.length))
    }
  }
  return Object.fromEntries(Object.entries(results).map(([name, values]) => [name, median(values)]))
}

versions('@swc/anyformat-audio', 'music-metadata')
console.log(`${FILES.length} files`)
report('Sequential', await measureAll(sequential), 'µs')
report('Concurrent', await measureAll(concurrent), 'µs')
