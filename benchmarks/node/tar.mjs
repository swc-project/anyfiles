// @swc/anyfiles-archive against tar (node-tar).
//
// The results go to apps/docs/docs/guide/node/migrate-from-tar.mdx.
//
// The inputs are the npm tarballs of lodash (1054 small files) and of
// TypeScript (132 files, 24 MB). Each extraction writes into a new directory.
// The script removes the directories after each run of a case, so the time
// of a call does not include the removal. All output goes to a directory
// that `mkdtemp` makes in `os.tmpdir()`. Set `TMPDIR` to put it on another
// disk.

import { createHash } from 'node:crypto'
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, relative } from 'node:path'

import {
  createArchiveFile,
  createArchiveFileSync,
  extractArchive,
  extractArchiveSync,
  scanArchive,
  scanArchiveSync,
} from '@swc/anyfiles-archive'
import { create, createSync, extract, extractSync, list, listSync } from 'tar'

import { inputPath, measureAsync, median, report, versions } from './measure.mjs'

const LODASH = inputPath('archive/lodash.tgz')
const TYPESCRIPT = inputPath('archive/typescript.tgz')
// The extracted lodash tarball. It has the directory `package`.
const LODASH_TREE = inputPath('archive/lodash')
const RUNS = 5

const OUT = mkdtempSync(join(tmpdir(), 'anyfiles-tar-bench-'))
process.on('exit', () => rmSync(OUT, { recursive: true, force: true }))

let counter = 0
/** Return the path of a new directory name in OUT. */
function fresh() {
  return join(OUT, `x${counter++}`)
}

/** Remove all output of the previous calls. */
function clean() {
  for (const name of readdirSync(OUT)) rmSync(join(OUT, name), { recursive: true, force: true })
}

/**
 * Measure as `measureAsync` does: the cases run in turns, and the result is
 * the median of `RUNS` runs. Between two runs, remove the output of the
 * calls, so that the disk does not fill up.
 */
async function measureWithCleanup(cases) {
  const times = Object.fromEntries(Object.keys(cases).map((name) => [name, []]))
  for (let run = 0; run < RUNS; run++) {
    for (const [name, fn] of Object.entries(cases)) {
      const result = await measureAsync({ [name]: fn }, { runs: 1 })
      times[name].push(result[name])
      clean()
    }
  }
  return Object.fromEntries(Object.entries(times).map(([name, values]) => [name, median(values)]))
}

// The extraction code of the guide.

async function tarExtract(file) {
  const dir = fresh()
  mkdirSync(dir)
  await extract({ file, cwd: dir })
  return dir
}

function tarExtractSync(file) {
  const dir = fresh()
  mkdirSync(dir)
  extractSync({ file, cwd: dir })
  return dir
}

async function anyExtract(file) {
  const dir = fresh()
  await extractArchive(file, dir)
  return dir
}

function anyExtractSync(file) {
  const dir = fresh()
  extractArchiveSync(file, dir)
  return dir
}

// The list code of the guide. Each function returns the names and the sizes.

async function tarList(file) {
  const entries = []
  await list({ file, onEntry: (entry) => entries.push([entry.path, entry.size]) })
  return entries
}

function tarListSync(file) {
  const entries = []
  listSync({ file, onEntry: (entry) => entries.push([entry.path, entry.size]) })
  return entries
}

async function anyList(file) {
  const entries = []
  for await (const entry of await scanArchive(file)) entries.push([entry.name, Number(entry.size)])
  return entries
}

function anyListSync(file) {
  const entries = []
  for (const entry of scanArchiveSync(file)) entries.push([entry.name, Number(entry.size)])
  return entries
}

// The create code of the guide. Each call writes the same file again.

const CREATED = join(OUT, 'created.tgz')

function tarCreate() {
  return create({ file: CREATED, gzip: true, cwd: LODASH_TREE, portable: true }, ['package'])
}

function tarCreateSync() {
  createSync({ file: CREATED, gzip: true, cwd: LODASH_TREE, portable: true }, ['package'])
}

function anyCreate() {
  return createArchiveFile(CREATED, [{ name: 'package', path: join(LODASH_TREE, 'package') }], {
    format: 'tar.gz',
  })
}

function anyCreateSync() {
  createArchiveFileSync(CREATED, [{ name: 'package', path: join(LODASH_TREE, 'package') }], {
    format: 'tar.gz',
  })
}

/** Return the relative path and the SHA-256 of each file in `dir`. */
function digest(dir) {
  const out = []
  const walk = (d) => {
    for (const entry of readdirSync(d, { withFileTypes: true })) {
      const path = join(d, entry.name)
      if (entry.isDirectory()) walk(path)
      else out.push(`${relative(dir, path)} ${createHash('sha256').update(readFileSync(path)).digest('hex')}`)
    }
  }
  walk(dir)
  return out.sort().join('\n')
}

/** Return the names and the SHA-256 of the files in a .tgz file. */
async function archiveDigest(file) {
  const [a, b] = [digest(await tarExtract(file)), digest(await anyExtract(file))]
  if (a !== b) throw new Error(`${file}: tar and extractArchive give different files`)
  return a
}

/** Check that both packages give the same results before the measurement. */
async function checkResults() {
  for (const [file, count] of [
    [LODASH, 1054],
    [TYPESCRIPT, 132],
  ]) {
    const trees = [await tarExtract(file), tarExtractSync(file), await anyExtract(file), anyExtractSync(file)]
    const digests = trees.map(digest)
    if (digests[0].split('\n').length !== count) throw new Error(`${file}: ${digests[0].split('\n').length} files`)
    if (digests.some((d) => d !== digests[0])) throw new Error(`${file}: the extracted files differ`)

    const lists = [await tarList(file), tarListSync(file), await anyList(file), anyListSync(file)]
    const expected = JSON.stringify(lists[0])
    if (lists[0].length !== count || lists.some((l) => JSON.stringify(l) !== expected)) {
      throw new Error(`${file}: the lists differ`)
    }
  }

  // The archives have the same files with the same contents.
  const source = digest(LODASH_TREE)
  for (const fn of [tarCreate, tarCreateSync, anyCreate, anyCreateSync]) {
    await fn()
    if ((await archiveDigest(CREATED)) !== source) throw new Error(`${fn.name}: the archive differs`)
  }
  clean()
}

versions('@swc/anyfiles-archive', 'tar')
await checkResults()

for (const [name, file] of [
  ['lodash.tgz (1054 files, 1.4 MB)', LODASH],
  ['typescript.tgz (132 files, 24 MB)', TYPESCRIPT],
]) {
  report(
    `Extract ${name} into a new directory`,
    await measureWithCleanup({
      'tar extract': () => tarExtract(file),
      extractArchive: () => anyExtract(file),
      'tar extractSync': () => tarExtractSync(file),
      extractArchiveSync: () => anyExtractSync(file),
    }),
  )
}

report(
  'List the names and the sizes of the entries of lodash.tgz',
  await measureAsync({
    'tar list': () => tarList(LODASH),
    scanArchive: () => anyList(LODASH),
    'tar listSync': () => tarListSync(LODASH),
    scanArchiveSync: () => anyListSync(LODASH),
  }),
)

report(
  'Create a .tgz file of the lodash package directory',
  await measureAsync({
    'tar create': tarCreate,
    createArchiveFile: anyCreate,
    'tar createSync': tarCreateSync,
    createArchiveFileSync: anyCreateSync,
  }),
)
