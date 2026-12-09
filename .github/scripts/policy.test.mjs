// Tests of policy.mjs. Each test breaks one rule in a copy of the repository
// and checks that the matching check reports it.

import assert from 'node:assert/strict'
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { after, before, describe, it } from 'node:test'

import { execFileSync } from 'node:child_process'
import { mkdirSync } from 'node:fs'

import {
  CHECKS,
  checkChange,
  camelToSnake,
  componentsOfFile,
  pythonAll,
  rustAttributedItems,
  sidebarLinks,
  stripJs,
} from './policy.mjs'

const ROOT = resolve(import.meta.dirname, '..', '..')
const ts = createRequire(join(ROOT, 'package.json'))('typescript')
const SKIP = /(^|\/)(node_modules|target|dist|\.venv|\.turbo|\.git|\.t3-tmp|fixtures|__pycache__)(\/|$)|\.(node|wasm|so|dylib|dll)$/

let sandbox
before(() => {
  sandbox = mkdtempSync(join(process.env.RUNNER_TEMP ?? tmpdir(), 'policy-'))
  for (const path of ['Cargo.toml', 'README.md', '.gitattributes', '.cargo', '.github/workflows', 'crates', 'bindings', 'packages', 'apps/docs/docs', 'apps/docs/rspress.config.ts']) {
    cpSync(join(ROOT, path), join(sandbox, path), { recursive: true, filter: (src) => !SKIP.test(src.slice(ROOT.length)) })
  }
})
after(() => rmSync(sandbox, { recursive: true, force: true }))

const run = (name) => (name === 'binding-api' ? CHECKS[name](sandbox, ts) : CHECKS[name](sandbox))

// Changes `file` in the sandbox, runs the check, and restores the file.
function mutate(file, edit, check) {
  const path = join(sandbox, file)
  const original = readFileSync(path, 'utf8')
  const changed = edit(original)
  assert.notEqual(changed, original, `the mutation of ${file} changed nothing`)
  writeFileSync(path, changed)
  try {
    return run(check)
  } finally {
    writeFileSync(path, original)
  }
}

describe('the repository', () => {
  for (const name of Object.keys(CHECKS)) {
    if (name === 'lfs') continue
    it(`passes ${name}`, () => assert.deepEqual(run(name), []))
  }
})

describe('violations', () => {
  const cases = [
    ['crates', 'crates/anyfiles_image/src/lib.rs', (t) => t.replace('#![deny(unsafe_code)]', ''), /deny\(unsafe_code\)/],
    ['crates', 'crates/anyfiles_image/Cargo.toml', (t) => t.replace('license.workspace = true', 'license = "MIT"'), /license\.workspace/],
    ['crates', 'crates/anyfiles_image/Cargo.toml', (t) => t.replace(/\[lints\]\nworkspace = true\n/, ''), /\[lints\]/],
    ['dependencies', 'crates/anyfiles_image/Cargo.toml', (t) => t.replace('[dependencies]\n', '[dependencies]\nfoo = "1"\n'), /workspace = true/],
    ['dependencies', 'crates/anyfiles_image/Cargo.toml', (t) => t.replace('[dependencies]\n', '[dependencies]\nwide = { workspace = true }\n'), /fearless_simd/],
    ['dependencies', 'crates/anyfiles_image/Cargo.toml', (t) => t.replace('[dev-dependencies]\n', '[dev-dependencies]\ncriterion = { workspace = true }\n'), /divan/],
    ['rust-sources', 'crates/anyfiles_image/src/lib.rs', (t) => `${t}\nfn f() { let _ = core::arch::x86_64::_mm_setzero_si128; }\n`, /fearless_simd/],
    ['rust-sources', 'bindings/python/image/src/lib.rs', (t) => t.replace('#[pymodule(name = "_native"', '#[pymodule(gil_used = true, name = "_native"'), /gil_used/],
    ['rust-sources', 'bindings/node/audio/src/lib.rs', (t) => `${t}\nfn f() { AsyncTask::new(x) }\n`, /async_task/],
    ['source-licenses', 'crates/anyfiles_audio/src/lib.rs', (t) => `${t}\n//! The rules of libavformat/mov.c.\n`, /source of FFmpeg/],
    ['source-licenses', 'crates/anyfiles_image/src/lib.rs', (t) => `${t}\n// After libimagequant/src/pal.rs.\n`, /source of libimagequant/],
    ['source-licenses', 'bindings/python/audio/python/anyfiles_audio/__init__.py', (t) => `${t}\n# As mutagen/mp4/__init__.py does.\n`, /source of mutagen/],
    ['benchmarks', 'crates/anyfiles_audio/benches/audio.rs', (t) => t.replace('use anyfiles_malloc as _;', ''), /anyfiles_malloc as _/],
    ['benchmarks', 'crates/anyfiles_audio/Cargo.toml', (t) => t.replace('harness = false', 'harness = true'), /harness = false/],
    ['benchmarks', 'crates/anyfiles_audio/benches/audio.rs', (t) => t.replace('name = "audio/read_info_default", ', ''), /read_info_default a name that starts with the family/],
    ['benchmarks', 'crates/anyfiles_audio/benches/audio.rs', (t) => t.replace('name = "audio/read_info_default"', 'name = "audio_read_info_default"'), /name = "audio\/read_info_default"/],
    ['benchmarks', 'crates/anyfiles/benches/detect.rs', (t) => t.replace('name = "misc/detect_image"', 'name = "image/detect"'), /name = "misc\/detect_image"/],
    ['benchmarks', 'crates/anyfiles_audio/benches/audio.rs', (t) => `${t}\nconst P: &str = "tests/data/a.bin";\n`, /ignores changes to tests/],
    ['benchmarks', 'crates/anyfiles_audio/benches/audio.rs', (t) => `${t}\nconst P: &str = "../README.md";\n`, /Markdown/],
    ['benchmarks', 'crates/anyfiles_audio/benches/audio.rs', (t) => `${t}\nconst P: &str = "../tests/fixtures/a.mp3";\n`, /Git LFS/],
    ['binding-crates', 'bindings/node/audio/Cargo.toml', (t) => t.replace('test = false', 'test = true'), /test = false/],
    ['binding-crates', 'bindings/python/audio/src/lib.rs', (t) => t.replace('use anyfiles_malloc as _;', ''), /mimalloc/],
    ['binding-crates', '.cargo/config.toml', (t) => t.replace('[env]\n', '[env]\nPYO3_NO_PYTHON = "1"\n'), /PYO3_NO_PYTHON/],
    ['node-packages', 'bindings/node/audio/src/lib.rs', (t) => t.replace(/#\[napi\(catch_unwind, ts_return_type = "Promise<AudioInfo>"\)\]/, '#[napi(ts_return_type = "Promise<AudioInfo>")]'), /catch_unwind/],
    ['node-packages', 'bindings/node/audio/src/lib.rs', (t) => t.replace(/#\[napi\(catch_unwind, ts_return_type = "Promise<AudioInfo>"\)\]/, '#[napi(catch_unwind)]'), /ts_return_type/],
    ['node-packages', 'bindings/node/audio/index.js', (t) => t.replace("module.exports.detectSync = binding.detectSync", "Object.assign(module.exports, binding)"), /one by one/],
    ['node-packages', 'bindings/node/audio/index.js', (t) => t.replace('fileFunction(binding.detectFile, binding)', 'fileFunction(binding.detectFile)'), /pass the binding object/],
    ['node-packages', 'bindings/node/audio/index.js', (t) => t.replace("const binding = require('./binding.js')", "const binding = require('./binding.js');"), /semicolons/],
    ['node-packages', 'bindings/node/audio/index.js', (t) => t.replace("'use strict'", ''), /use strict/],
    ['node-packages', 'bindings/node/archive/package.json', (t) => t.replace('"scan.js",', ''), /scan\.js/],
    ['node-packages', 'bindings/node/audio/__test__/index.test.mjs', (t) => t.replace("'../index.js'", "'../binding.js'"), /not \.\.\/binding\.js/],
    ['node-packages', 'bindings/node/audio/package.json', (t) => t.replace('"workspace:*"', '"^0.2.0"'), /workspace:\*/],
    ['python-packages', 'bindings/python/audio/tests/test_audio.py', (t) => `from anyfiles_audio import _native\n${t}`, /_native/],
    ['python-packages', 'bindings/python/audio/README.md', (t) => `${t}\n[guide](docs/guide.md)\n`, /absolute URL/],
    ['python-packages', 'bindings/python/audio/python/anyfiles_audio/__init__.py', (t) => t.replace('__all__', '__public__'), /__all__/],
    ['binding-api', 'bindings/node/audio/index.d.ts', (t) => t.replace(/export declare function readAudioInfoSync\(([^)]*)\): AudioInfo/, 'export declare function readAudioInfoSync($1): Promise<AudioInfo>'), /Sync suffix/],
    ['binding-api', 'bindings/node/audio/index.d.ts', (t) => t.replace(/export declare function readAudioInfo\(([^)]*)\): Promise<AudioInfo>/, 'export declare function readAudioInfo($1): AudioInfo'), /name it readAudioInfoSync/],
    ['binding-api', 'bindings/python/audio/python/anyfiles_audio/__init__.py', (t) => t.replace(/\s*"read_audio_info_file",/, ''), /add read_audio_info_file/],
    ['binding-api', 'bindings/node/audio/index.d.ts', (t) => `${t}\nexport declare function trimAudio(data: Uint8Array): Promise<Uint8Array>\n`, /trimAudio|trim_audio/],
    ['binding-api', 'apps/docs/docs/api/audio/metadata.md', (t) => t.replaceAll('readAudioInfoFile', 'readFile'), /document readAudioInfoFile/],
    ['families', 'Cargo.toml', (t) => t.replace('    "bindings/python/video",\n', ''), /bindings\/python\/video/],
    ['families', 'README.md', (t) => t.replaceAll('`@swc/anyfiles-video`', 'video'), /@swc\/anyfiles-video/],
    ['families', 'apps/docs/rspress.config.ts', (t) => t.replace("link: '/api/office'", "link: '/api/documents'"), /office/],
    ['docs-sidebar', 'apps/docs/rspress.config.ts', (t) => t.replace("link: '/api/image/hashing'", "link: '/api/image/hashes'"), /image\/hashing/],
  ]
  for (const [check, file, edit, pattern] of cases) {
    it(`${check}: ${file} ${pattern}`, () => {
      const errors = mutate(file, edit, check)
      assert.ok(errors.some((e) => pattern.test(e)), `expected an error that matches ${pattern}, got:\n${errors.join('\n')}`)
    })
  }
})

describe('port notices', () => {
  it('checks both binding copies when a family adds notices', () => {
    const root = mkdtempSync(join(process.env.RUNNER_TEMP ?? tmpdir(), 'port-notices-'))
    try {
      for (const dir of ['crates/anyfiles_x', 'bindings/node/x', 'bindings/python/x']) {
        mkdirSync(join(root, dir), { recursive: true })
      }
      writeFileSync(join(root, 'crates/anyfiles_x/Cargo.toml'), '[package]\nname = "anyfiles_x"\n')
      const nodeCopy = 'bindings/node/x/THIRD_PARTY_NOTICES.md'
      const pythonCopy = 'bindings/python/x/THIRD_PARTY_NOTICES.md'
      const check = () => CHECKS['port-notices'](root)
      assert.deepEqual(check(), [])

      writeFileSync(join(root, 'crates/anyfiles_x/THIRD_PARTY_NOTICES.md'), 'Component notice\n')
      writeFileSync(join(root, pythonCopy), 'Old notice\n')
      const errors = check()
      assert.ok(errors.some((error) => error.startsWith(nodeCopy)))
      assert.ok(errors.some((error) => error.startsWith(pythonCopy)))

      for (const copy of [nodeCopy, pythonCopy]) writeFileSync(join(root, copy), 'Component notice\n')
      assert.deepEqual(check(), [])
    } finally {
      rmSync(root, { recursive: true, force: true })
    }
  })
})

describe('the change check', () => {
  const manifest = '[package]\nname = "anyfiles_x"\nversion = "0.1.0"\n\n[lints]\nworkspace = true\n'
  const bench = '[dev-dependencies]\ndivan = { workspace = true }\n\n[[bench]]\nname = "x"\nharness = false\n'

  // A small Git repository with one family, `x`.
  function repo() {
    const dir = mkdtempSync(join(process.env.RUNNER_TEMP ?? tmpdir(), 'policy-git-'))
    const git = (...args) => execFileSync('git', args, { cwd: dir, encoding: 'utf8' })
    for (const d of ['bindings/node/x', 'bindings/python/x', 'crates/anyfiles_x/src', '.github/scripts', '.changeset']) mkdirSync(join(dir, d), { recursive: true })
    writeFileSync(join(dir, 'crates/anyfiles_x/Cargo.toml'), manifest)
    writeFileSync(join(dir, 'crates/anyfiles_x/src/lib.rs'), '//! x\n')
    writeFileSync(join(dir, '.github/scripts/policy.mjs'), 'export const A = 1\n')
    git('init', '-q', '-b', 'main')
    git('-c', 'user.name=t', '-c', 'user.email=t@t', 'commit', '-q', '--allow-empty', '-m', 'base')
    git('add', '-A')
    git('-c', 'user.name=t', '-c', 'user.email=t@t', 'commit', '-q', '-m', 'files')
    const base = git('rev-parse', 'HEAD').trim()
    const commit = (files) => {
      for (const [path, text] of Object.entries(files)) writeFileSync(join(dir, path), text)
      git('add', '-A')
      git('-c', 'user.name=t', '-c', 'user.email=t@t', 'commit', '-q', '-m', 'change')
    }
    return { dir, base, commit }
  }

  it('requires a changeset for a changed component', () => {
    const { dir, base, commit } = repo()
    commit({ 'crates/anyfiles_x/src/lib.rs': '//! y\n' })
    assert.ok(checkChange(dir, base).some((e) => /lists `x`/.test(e)))
    commit({ '.changeset/x.md': '---\nx: patch\n---\n\nFix.\n' })
    assert.deepEqual(checkChange(dir, base), [])
    rmSync(dir, { recursive: true, force: true })
  })

  it('allows benchmark-only manifest edits alongside the policy fix', () => {
    const { dir, base, commit } = repo()
    commit({
      'crates/anyfiles_x/Cargo.toml': manifest.replace('[lints]', `${bench}\n[lints]`),
      '.github/scripts/policy.mjs': 'export const A = 2\n',
    })
    assert.deepEqual(checkChange(dir, base), [])
    rmSync(dir, { recursive: true, force: true })
  })

  it('requires a changeset for a runtime dependency added alongside a benchmark', () => {
    const { dir, base, commit } = repo()
    commit({
      'crates/anyfiles_x/Cargo.toml': `${manifest}\n${bench}\n[dependencies]\nanyfiles = { workspace = true }\n`,
    })
    assert.ok(checkChange(dir, base).some((e) => /lists `x`/.test(e)))
    rmSync(dir, { recursive: true, force: true })
  })

  it('rejects a policy change together with package code', () => {
    const { dir, base, commit } = repo()
    commit({ 'crates/anyfiles_x/src/lib.rs': '//! y\n', '.github/scripts/policy.mjs': 'export const A = 2\n', '.changeset/x.md': '---\nx: patch\n---\n\nFix.\n' })
    assert.ok(checkChange(dir, base).some((e) => /own pull request/.test(e)))
    rmSync(dir, { recursive: true, force: true })
  })
})

describe('helpers', () => {
  it('maps a changed file to its changeset components', () => {
    const families = ['anyfiles', 'archive', 'audio', 'image']
    assert.deepEqual(componentsOfFile('crates/anyfiles/src/image.rs', families), ['anyfiles', 'image'])
    assert.deepEqual(componentsOfFile('crates/anyfiles/src/lib.rs', families), ['anyfiles'])
    assert.deepEqual(componentsOfFile('crates/anyfiles/src/source.rs', families), families)
    assert.deepEqual(componentsOfFile('crates/anyfiles_napi/src/lib.rs', families), families)
    assert.deepEqual(componentsOfFile('crates/anyfiles_image/src/png.rs', families), ['image'])
    assert.deepEqual(componentsOfFile('bindings/python/audio/src/lib.rs', families), ['audio'])
    assert.deepEqual(componentsOfFile('packages/utils/input.js', families), ['utils'])
    assert.equal(componentsOfFile('crates/anyfiles_image/tests/fixtures/a.png', families), null)
    assert.equal(componentsOfFile('bindings/node/image/__test__/index.test.mjs', families), null)
    assert.equal(componentsOfFile('apps/docs/docs/api/image.md', families), null)
  })
  it('parses the helpers inputs', () => {
    assert.equal(camelToSnake('readAudioInfoFile'), 'read_audio_info_file')
    assert.deepEqual(pythonAll('__all__ = [\n    "a",\n    "b_c",\n]\n'), ['a', 'b_c'])
    assert.equal(stripJs("const a = 'x;' // y;\n"), "const a = '' \n")
    const items = rustAttributedItems('#[napi(catch_unwind)]\npub fn a() {}\n#[napi]\npub struct B {}\n', 'napi')
    assert.deepEqual(items.map((i) => i.item), ['pub fn a() {}', 'pub struct B {}'])
    const links = sidebarLinks("{ link: '/api/' }, { text: 'Image', items: [{ link: '/api/image' }, { link: '/api/image/hashing' }] }")
    assert.deepEqual([...links], ['/api/', '/api/image', '/api/image/hashing'])
  })
})
