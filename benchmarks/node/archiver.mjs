// @swc/anyfiles-archive against archiver.
//
// The results go to apps/docs/docs/guide/node/migrate-from-archiver.mdx.
//
// Each case writes an archive of a directory tree to a file in a temporary
// directory. archiver pipes to fs.createWriteStream and adds the tree with
// `directory(dir, false)`. @swc/anyfiles-archive uses `createArchiveFile`
// and `createArchiveFileSync` with the entry `{ name: '.', path: dir }`.
// Both put the contents of the tree at the root of the archive. The trees
// are the extracted npm tarballs of lodash (many small files) and
// typescript (few large files).

import fs from 'node:fs'
import { mkdtemp, readdir, rm, stat } from 'node:fs/promises'
import os from 'node:os'
import { join, relative, sep } from 'node:path'
import { finished } from 'node:stream/promises'

import { createArchiveFile, createArchiveFileSync, openArchiveSync } from '@swc/anyfiles-archive'
import { TarArchive, ZipArchive } from 'archiver'

import { inputPath, measureAsync, report, versions } from './measure.mjs'

const TREES = {
  lodash: inputPath('archive/lodash/package'),
  typescript: inputPath('archive/typescript/package'),
}

const OUT = await mkdtemp(join(os.tmpdir(), 'anyfiles-archiver-'))

async function archiverFile(format, dir, dest, level) {
  const archive =
    format === 'zip'
      ? new ZipArchive({ zlib: { level } })
      : new TarArchive({ gzip: true, gzipOptions: { level } })
  const output = fs.createWriteStream(dest)
  const done = finished(output)
  archive.on('warning', (err) => output.destroy(err))
  archive.pipe(output)
  archive.directory(dir, false)
  await archive.finalize()
  await done
}

function anyfilesFile(format, dir, dest, level) {
  return createArchiveFile(dest, [{ name: '.', path: dir }], { format, level })
}

function anyfilesFileSync(format, dir, dest, level) {
  createArchiveFileSync(dest, [{ name: '.', path: dir }], { format, level })
}

/** Return the name and the size of each member of the tree, as an archive names them. */
async function treeMembers(dir) {
  const members = new Map()
  async function walk(path) {
    for (const child of await readdir(path, { withFileTypes: true })) {
      const full = join(path, child.name)
      const name = relative(dir, full).split(sep).join('/')
      if (child.isDirectory()) {
        members.set(name + '/', 0)
        await walk(full)
      } else {
        members.set(name, (await stat(full)).size)
      }
    }
  }
  await walk(dir)
  return members
}

/** Check that the archive has the members of the tree and that their data is valid. */
function check(path, expected, label) {
  const archive = openArchiveSync(path)
  try {
    const entries = archive.entriesSync()
    const actual = new Map(entries.map((e) => [e.name, Number(e.size)]))
    if (entries.length !== expected.size || actual.size !== expected.size) {
      throw new Error(`${label}: ${entries.length} members, expected ${expected.size}`)
    }
    for (const [name, size] of expected) {
      if (actual.get(name) !== size) {
        throw new Error(`${label}: ${name} has the size ${actual.get(name)}, expected ${size}`)
      }
    }
    // Read each member to its end and check its CRC-32 or its tar size.
    archive.verifySync()
  } finally {
    archive.closeSync()
  }
}

const FORMATS = [
  { title: 'ZIP, DEFLATE level 6', format: 'zip', level: 6, ext: 'zip' },
  { title: 'ZIP, DEFLATE level 1 (the default of archiver)', format: 'zip', level: 1, ext: 'zip' },
  { title: 'tar.gz, gzip level 6', format: 'tar.gz', level: 6, ext: 'tar.gz' },
]

const sizes = []

async function checkResults() {
  for (const [tree, dir] of Object.entries(TREES)) {
    const expected = await treeMembers(dir)
    for (const { format, level, ext } of FORMATS) {
      for (const [lib, write] of [
        ['archiver', archiverFile],
        ['createArchiveFile', anyfilesFile],
        ['createArchiveFileSync', anyfilesFileSync],
      ]) {
        const dest = join(OUT, `check-${lib}.${ext}`)
        await write(format, dir, dest, level)
        check(dest, expected, `${lib} ${format} level ${level} ${tree}`)
        sizes.push({ tree, format, level, lib, members: expected.size, bytes: fs.statSync(dest).size })
        fs.rmSync(dest)
      }
    }
  }
}

try {
  versions('@swc/anyfiles-archive', 'archiver')
  await checkResults()

  console.log('\n### Output sizes\n')
  console.log('| Tree | Members | Format | Level | Package | Size (bytes) |')
  console.log('| ---- | ------- | ------ | ----- | ------- | ------------ |')
  for (const s of sizes) {
    console.log(`| ${s.tree} | ${s.members} | ${s.format} | ${s.level} | ${s.lib} | ${s.bytes} |`)
  }

  for (const { title, format, level, ext } of FORMATS) {
    for (const [tree, dir] of Object.entries(TREES)) {
      const a = join(OUT, `archiver.${ext}`)
      const b = join(OUT, `anyfiles.${ext}`)
      const c = join(OUT, `anyfiles-sync.${ext}`)
      report(
        `${title}: write the ${tree} tree to a file`,
        await measureAsync(
          {
            archiver: () => archiverFile(format, dir, a, level),
            createArchiveFile: () => anyfilesFile(format, dir, b, level),
            createArchiveFileSync: () => anyfilesFileSync(format, dir, c, level),
          },
          { runs: 5, minCalls: 5, minMs: 500 },
        ),
      )
    }
  }
} finally {
  await rm(OUT, { recursive: true, force: true })
}
