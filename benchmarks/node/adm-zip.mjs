// @swc/anyfiles-archive against adm-zip.
//
// The results go to apps/docs/docs/guide/node/migrate-from-adm-zip.mdx.
//
// The inputs are the npm packages of lodash (1054 small files) and
// TypeScript (132 files, 24 MB), as ZIP files that the zipfile module of
// Python wrote, and as extracted trees. Each case starts from the path of the
// ZIP file or of the tree, as an application does.
//
// The extraction cases write into a new directory under `os.tmpdir()` for
// each call. The script removes the directories between the runs, outside of
// the measured time. Set TMPDIR to a directory on the disk to measure.

import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, relative } from 'node:path'

import {
  createArchive,
  createArchiveSync,
  extractArchive,
  extractArchiveSync,
  openArchiveSync,
} from '@swc/anyfiles-archive'
import AdmZip from 'adm-zip'

import { inputPath, measure, measureAsync, median, report, versions } from './measure.mjs'

const ZIPS = {
  lodash: inputPath('archive/lodash.zip'),
  typescript: inputPath('archive/typescript.zip'),
}
const TREES = {
  lodash: inputPath('archive/lodash/package'),
  typescript: inputPath('archive/typescript/package'),
}
const MEMBER = 'package/package.json'

// List the names and the sizes of the members.

function admList(path) {
  return new AdmZip(path).getEntries().map((entry) => [entry.entryName, entry.header.size])
}

function anyList(path) {
  const archive = openArchiveSync(path)
  try {
    return archive.entriesSync().map((entry) => [entry.name, Number(entry.size)])
  } finally {
    archive.closeSync()
  }
}

// Read one member.

function admReadOne(path) {
  return new AdmZip(path).readFile(MEMBER)
}

function anyReadOne(path) {
  const archive = openArchiveSync(path)
  try {
    return archive.readSync(MEMBER)
  } finally {
    archive.closeSync()
  }
}

// Read all regular files into a map from the name to the bytes.

function admReadAll(path) {
  const files = new Map()
  for (const entry of new AdmZip(path).getEntries()) {
    if (!entry.isDirectory) files.set(entry.entryName, entry.getData())
  }
  return files
}

function anyReadAll(path) {
  const files = new Map()
  const archive = openArchiveSync(path)
  try {
    for (const entry of archive.entriesSync()) {
      if (entry.kind === 'file') files.set(entry.name, archive.readSync(entry.index))
    }
  } finally {
    archive.closeSync()
  }
  return files
}

// Create a ZIP file in memory from a directory tree.

function admCreate(dir) {
  const zip = new AdmZip()
  zip.addLocalFolder(dir)
  return zip.toBuffer()
}

function admCreateAsync(dir) {
  const zip = new AdmZip()
  zip.addLocalFolder(dir)
  return zip.toBufferPromise()
}

function anyCreate(dir) {
  return createArchiveSync([{ name: '.', path: dir }], { format: 'zip' })
}

function anyCreateAsync(dir) {
  return createArchive([{ name: '.', path: dir }], { format: 'zip' })
}

// Replace one member and write the archive again, in memory.

const UPDATED = Buffer.from('{}\n')

function admUpdate(path) {
  const zip = new AdmZip(path)
  zip.updateFile(MEMBER, UPDATED)
  return zip.toBuffer()
}

function anyUpdate(path) {
  const source = openArchiveSync(path)
  try {
    const entries = source.entriesSync().map((entry) =>
      entry.name === MEMBER ? { name: MEMBER, data: UPDATED, mtime: entry.mtime } : { from: source, key: entry.index },
    )
    return createArchiveSync(entries, { format: 'zip' })
  } finally {
    source.closeSync()
  }
}

/** Return a map from the relative path of each file of `dir` to its bytes. */
function readTree(dir) {
  const files = new Map()
  for (const name of readdirSync(dir, { recursive: true })) {
    const path = join(dir, name)
    if (statSync(path).isFile()) files.set(relative(dir, path).split('\\').join('/'), readFileSync(path))
  }
  return files
}

function sameFiles(name, actual, expected) {
  if (actual.size !== expected.size) throw new Error(`${name}: ${actual.size} files, expected ${expected.size}`)
  for (const [key, bytes] of expected) {
    if (!actual.get(key)?.equals(bytes)) throw new Error(`${name}: ${key} differs`)
  }
}

/** Return a new empty directory for the output of one call. */
let root
function outputDir() {
  return mkdtempSync(join(root, 'out-'))
}

function clean() {
  for (const name of readdirSync(root)) rmSync(join(root, name), { recursive: true, force: true })
}

/** Check that both packages give the same results before the measurement. */
async function checkResults() {
  for (const [name, path] of Object.entries(ZIPS)) {
    const listed = JSON.stringify(anyList(path))
    if (JSON.stringify(admList(path)) !== listed) throw new Error(`${name}: the lists differ`)
    if (!admReadOne(path).equals(anyReadOne(path))) throw new Error(`${name}: ${MEMBER} differs`)

    // Prefix each name of the tree with `package/`, as in the ZIP file.
    const tree = new Map([...readTree(TREES[name])].map(([key, bytes]) => [`package/${key}`, bytes]))
    sameFiles(`${name}: adm-zip read`, admReadAll(path), tree)
    sameFiles(`${name}: anyfiles read`, anyReadAll(path), tree)

    for (const [label, extract] of [
      ['extractAllTo', (dir) => new AdmZip(path).extractAllTo(dir)],
      ['extractAllToAsync', (dir) => new AdmZip(path).extractAllToAsync(dir)],
      ['extractArchiveSync', (dir) => extractArchiveSync(path, dir)],
      ['extractArchive', (dir) => extractArchive(path, dir)],
    ]) {
      const dir = outputDir()
      await extract(dir)
      sameFiles(`${name}: ${label}`, readTree(dir), tree)
    }
    clean()

    const updated = new Map(tree).set(MEMBER, UPDATED)
    sameFiles(`${name}: adm-zip update`, anyReadAll(admUpdate(path)), updated)
    sameFiles(`${name}: anyfiles update`, anyReadAll(anyUpdate(path)), updated)

    const files = readTree(TREES[name])
    for (const [label, create] of [
      ['adm-zip', admCreate],
      ['adm-zip async', admCreateAsync],
      ['createArchiveSync', anyCreate],
      ['createArchive', anyCreateAsync],
    ]) {
      const zip = await create(TREES[name])
      sameFiles(`${name}: ${label}`, anyReadAll(zip), files)
      sameFiles(`${name}: ${label}, read by adm-zip`, admReadAll(zip), files)
    }
  }
}

/**
 * Measure cases that write files, as `measureAsync` does, and remove the
 * output after each run of each case, outside of the measured time.
 */
async function measureWrites(cases, { runs = 5 } = {}) {
  const results = Object.fromEntries(Object.keys(cases).map((name) => [name, []]))
  for (let run = 0; run < runs; run++) {
    for (const [name, fn] of Object.entries(cases)) {
      const result = await measureAsync({ [name]: fn }, { runs: 1, minMs: 300 })
      results[name].push(result[name])
      clean()
    }
  }
  return Object.fromEntries(Object.entries(results).map(([name, values]) => [name, median(values)]))
}

versions('@swc/anyfiles-archive', 'adm-zip')
root = mkdtempSync(join(tmpdir(), 'anyfiles-bench-adm-zip-'))
try {
  await checkResults()

  for (const [name, path] of Object.entries(ZIPS)) {
    report(
      `List the members of ${name}.zip`,
      measure({ 'adm-zip getEntries': () => admList(path), 'openArchiveSync, entriesSync': () => anyList(path) }),
    )
  }
  for (const [name, path] of Object.entries(ZIPS)) {
    report(
      `Read ${MEMBER} of ${name}.zip`,
      measure({ 'adm-zip readFile': () => admReadOne(path), 'openArchiveSync, readSync': () => anyReadOne(path) }),
    )
  }
  for (const [name, path] of Object.entries(ZIPS)) {
    report(
      `Read all members of ${name}.zip`,
      measure({ 'adm-zip getData': () => admReadAll(path), 'openArchiveSync, readSync': () => anyReadAll(path) }),
    )
  }
  for (const [name, path] of Object.entries(ZIPS)) {
    report(
      `Extract ${name}.zip to a new directory`,
      await measureWrites({
        'adm-zip extractAllTo': () => new AdmZip(path).extractAllTo(outputDir()),
        'adm-zip extractAllToAsync': () => new AdmZip(path).extractAllToAsync(outputDir()),
        extractArchiveSync: () => extractArchiveSync(path, outputDir()),
        extractArchive: () => extractArchive(path, outputDir()),
      }),
    )
  }
  for (const [name, path] of Object.entries(ZIPS)) {
    report(
      `Replace ${MEMBER} of ${name}.zip and write the ZIP file again in memory`,
      measure({
        'adm-zip updateFile, toBuffer': () => admUpdate(path),
        'openArchiveSync, createArchiveSync': () => anyUpdate(path),
      }),
    )
  }
  for (const [name, dir] of Object.entries(TREES)) {
    report(
      `Create a ZIP file in memory from the ${name} tree`,
      await measureAsync({
        'adm-zip addLocalFolder, toBuffer': () => admCreate(dir),
        'adm-zip addLocalFolder, toBufferPromise': () => admCreateAsync(dir),
        createArchiveSync: () => anyCreate(dir),
        createArchive: () => anyCreateAsync(dir),
      }),
    )
  }
} finally {
  rmSync(root, { recursive: true, force: true })
}
