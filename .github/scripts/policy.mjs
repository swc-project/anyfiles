// Repository policy checks. Each check turns a rule that used to be prose in
// AGENTS.md into a test, so that CI fails instead of a reviewer.
//
// Commands:
//   node .github/scripts/policy.mjs                 run every check; the change check
//                                                   uses the merge base with origin/main
//   node .github/scripts/policy.mjs --base <ref>    check the change since <ref>
//                                                   (changesets, docs redirects)
//   node .github/scripts/policy.mjs --no-base       run only the static checks
//   node .github/scripts/policy.mjs --toolchain     also check rust-version against rustc
//   node .github/scripts/policy.mjs --only <a,b>    run only the named checks
//
// Each failure message says what to change. Add a new rule here, not to
// AGENTS.md, when a script can check it.

import { execFileSync } from 'node:child_process'
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs'
import { createRequire } from 'node:module'
import { basename, join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

import { discoverComponents } from './release.mjs'

const DEFAULT_ROOT = resolve(import.meta.dirname, '..', '..')

// Functions that return their result synchronously without the `Sync` suffix.
// They do no I/O and only return constant or argument-derived data.
export const SYNC_WITHOUT_SUFFIX = new Set(['supportedFormats', 'parsePageRanges'])

// SIMD crates other than fearless_simd.
const OTHER_SIMD_CRATES = ['wide', 'packed_simd', 'packed_simd_2', 'pulp', 'safe_arch', 'simdeez', 'faster', 'generic-simd']

// Benchmark frameworks other than divan (codspeed-divan-compat).
const OTHER_BENCH_CRATES = ['criterion', 'codspeed-criterion-compat', 'iai', 'iai-callgrind', 'gungraun', 'bencher']

// ---------------------------------------------------------------------------
// Helpers

function read(root, rel) {
  return readFileSync(join(root, rel), 'utf8')
}

function list(root, rel, filter = () => true) {
  const dir = join(root, rel)
  if (!existsSync(dir)) return []
  return readdirSync(dir, { withFileTypes: true })
    .filter(filter)
    .map((entry) => entry.name)
    .sort()
}

const dirs = (entry) => entry.isDirectory() && entry.name !== 'node_modules'

function walk(root, rel, predicate, out = []) {
  for (const entry of readdirSync(join(root, rel), { withFileTypes: true })) {
    if (['node_modules', 'target', 'dist', '.venv', '.turbo', '.git', '.t3-tmp'].includes(entry.name)) continue
    const path = `${rel}/${entry.name}`
    if (entry.isDirectory()) walk(root, path, predicate, out)
    else if (predicate(path)) out.push(path)
  }
  return out
}

// Returns the lines of a TOML table, for example `[package]`, without the
// header. A minimal reader: the manifests of this repository use simple
// tables only.
export function tomlTable(text, header) {
  const lines = text.split(/\r?\n/)
  const out = []
  let inside = false
  for (const line of lines) {
    if (/^\s*\[/.test(line)) {
      inside = line.trim() === header
      continue
    }
    if (inside) out.push(line)
  }
  return out
}

export function tomlKeys(lines) {
  const keys = new Map()
  for (const line of lines) {
    const m = /^\s*([A-Za-z0-9_.-]+)\s*=\s*(.*?)\s*$/.exec(line)
    if (m) keys.set(m[1], m[2])
  }
  return keys
}

// The names of the dependencies of every dependency table of a manifest.
export function manifestDependencies(text) {
  const deps = []
  for (const table of ['[dependencies]', '[dev-dependencies]', '[build-dependencies]']) {
    for (const [key, value] of tomlKeys(tomlTable(text, table))) {
      deps.push({ table, name: key.replace(/\.workspace$/, ''), key, value })
    }
  }
  return deps
}

export function camelToSnake(name) {
  return name.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`)
}

// The names in `__all__ = [...]` of a Python module.
export function pythonAll(text) {
  const m = /^__all__\s*=\s*[[(]([\s\S]*?)[\])]/m.exec(text)
  if (!m) return null
  return [...m[1].matchAll(/["']([A-Za-z_][A-Za-z0-9_]*)["']/g)].map((x) => x[1])
}

// Removes comments, strings, and template literals from JavaScript source, so
// that a check on the code does not match text in them.
export function stripJs(text) {
  return text
    .replace(/\/\*[\s\S]*?\*\//g, '')
    .replace(/(^|[^:])\/\/.*$/gm, '$1')
    .replace(/'(?:\\.|[^'\\\n])*'/g, "''")
    .replace(/"(?:\\.|[^"\\\n])*"/g, '""')
    .replace(/`(?:\\.|[^`\\])*`/g, '``')
}

// Each item of a Rust file that an attribute such as `#[napi(...)]` marks:
// the attribute text and the first line of the item.
export function rustAttributedItems(text, attr) {
  const out = []
  const lines = text.split('\n')
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i].trim()
    if (!line.startsWith(`#[${attr}`)) continue
    let attrText = line
    let j = i
    while (!attrText.endsWith(']') && j + 1 < lines.length) attrText += ` ${lines[++j].trim()}`
    j++
    while (j < lines.length && (/^\s*(#\[|\/\/)/.test(lines[j]) || lines[j].trim() === '')) j++
    let item = lines[j] ?? ''
    let k = j
    // A function ends at its body; a field ends at its comma.
    const end = /^\s*(pub(\([^)]*\))?\s+)?(async\s+)?fn\s/.test(item) ? /[{};]\s*$/ : /[{};,]\s*$/
    while (!end.test(item) && k + 1 < lines.length) item += ` ${lines[++k].trim()}`
    item = item.trim()
    out.push({ line: i + 1, attr: attrText, item })
  }
  return out
}

function lfsFiles(root) {
  try {
    return new Set(execFileSync('git', ['lfs', 'ls-files', '--name-only'], { cwd: root, encoding: 'utf8' }).split('\n').filter(Boolean))
  } catch {
    return null
  }
}

function gitFiles(root) {
  return execFileSync('git', ['ls-files', '-z'], { cwd: root, encoding: 'utf8' }).split('\0').filter(Boolean)
}

function loadTypeScript(root) {
  try {
    return createRequire(join(root, 'package.json'))('typescript')
  } catch {
    return null
  }
}

// ---------------------------------------------------------------------------
// Checks. Each returns a list of error messages.

export function checkCrates(root) {
  const errors = []
  for (const crate of list(root, 'crates', dirs)) {
    const dir = `crates/${crate}`
    const manifestPath = `${dir}/Cargo.toml`
    if (!existsSync(join(root, manifestPath))) continue
    const manifest = read(root, manifestPath)
    const pkg = tomlKeys(tomlTable(manifest, '[package]'))
    if (pkg.get('publish') !== 'false') errors.push(`${manifestPath}: set publish = false`)
    for (const key of ['edition', 'license', 'repository', 'rust-version']) {
      if (pkg.get(`${key}.workspace`) !== 'true') errors.push(`${manifestPath}: set ${key}.workspace = true`)
    }
    const internal = crate === 'anyfiles_malloc' || crate === 'anyfiles_napi'
    if (internal && pkg.get('version.workspace') !== 'true') {
      errors.push(`${manifestPath}: an internal helper crate keeps version.workspace = true`)
    }
    if (tomlKeys(tomlTable(manifest, '[lints]')).get('workspace') !== 'true') {
      errors.push(`${manifestPath}: add [lints] workspace = true (workspace lints, for example missing_docs)`)
    }
    const lib = `${dir}/src/lib.rs`
    if (existsSync(join(root, lib))) {
      const text = read(root, lib)
      if (!/^#!\[deny\(unsafe_code\)\]/m.test(text)) errors.push(`${lib}: keep #![deny(unsafe_code)]`)
      if (/^#!\[no_std\]/m.test(text)) errors.push(`${lib}: do not use #![no_std]; every crate uses std`)
    }
  }
  return errors
}

export function checkDependencies(root) {
  const errors = []
  const manifests = [
    ...list(root, 'crates', dirs).map((c) => `crates/${c}/Cargo.toml`),
    ...['node', 'python'].flatMap((lang) => list(root, `bindings/${lang}`, dirs).map((f) => `bindings/${lang}/${f}/Cargo.toml`)),
  ].filter((m) => existsSync(join(root, m)))
  for (const manifest of manifests) {
    for (const dep of manifestDependencies(read(root, manifest))) {
      const ok = dep.key.endsWith('.workspace') ? dep.value === 'true' : /\bworkspace\s*=\s*true\b/.test(dep.value)
      if (!ok) {
        errors.push(`${manifest}: ${dep.table} ${dep.name}: add it to [workspace.dependencies] in the root Cargo.toml and use { workspace = true }`)
      }
      if (OTHER_SIMD_CRATES.includes(dep.name)) errors.push(`${manifest}: use fearless_simd for SIMD, not ${dep.name}`)
      if (OTHER_BENCH_CRATES.includes(dep.name)) errors.push(`${manifest}: use the divan workspace dependency for benchmarks, not ${dep.name}`)
    }
  }
  const rootDeps = tomlKeys(tomlTable(read(root, 'Cargo.toml'), '[workspace.dependencies]'))
  for (const name of rootDeps.keys()) {
    if (OTHER_SIMD_CRATES.includes(name)) errors.push(`Cargo.toml: use fearless_simd for SIMD, not ${name}`)
    if (OTHER_BENCH_CRATES.includes(name)) errors.push(`Cargo.toml: use divan for benchmarks, not ${name}`)
  }
  return errors
}

export function checkRustSources(root) {
  const errors = []
  const files = [...walk(root, 'crates', (p) => p.endsWith('.rs')), ...walk(root, 'bindings', (p) => p.endsWith('.rs'))]
  for (const file of files) {
    const text = read(root, file)
    const code = text.replace(/\/\/.*$/gm, '')
    if (/\b(core|std)::arch\b|\bstd::simd\b|feature\(portable_simd\)/.test(code)) {
      errors.push(`${file}: use fearless_simd (Level::new() and dispatch!) instead of core::arch or std::simd intrinsics`)
    }
    if (/gil_used\s*=\s*true/.test(code)) {
      errors.push(`${file}: do not set gil_used = true; it enables the GIL on free-threaded Python. Make the module thread-safe`)
    }
    if (!file.startsWith('crates/anyfiles_napi/') && /AsyncTask::new\s*\(/.test(code)) {
      errors.push(`${file}: make the task with anyfiles_napi::async_task, not AsyncTask::new: napi-rs does not catch a panic on the thread pool`)
    }
  }
  return errors
}

// The sources of projects under a copyleft license. anyfiles is Apache-2.0
// and its packages ship compiled binaries, so code that is ported from these
// sources cannot be distributed under the terms of anyfiles. A reference to
// such a source in a comment shows a port. Each pattern matches the source
// paths of the project, not a mention of its name: a comment can still say
// that a value matches the output of the program.
export const COPYLEFT_SOURCES = [
  ['FFmpeg', 'LGPL-2.1-or-later or GPL-2.0-or-later', /\blib(?:av(?:format|codec|util|filter|device)|sw(?:scale|resample)|postproc)\b/],
  ['libimagequant', 'GPL-3.0-or-later', /\blibimagequant\/[\w./-]+\.(?:c|h|rs)\b/],
  ['mutagen', 'GPL-2.0-or-later', /\bmutagen\/[\w./-]+\.py\b/],
  ['MuPDF', 'AGPL-3.0-or-later', /\bmupdf\/|\bsource\/(?:fitz|pdf)\/[\w-]+\.c\b/i],
  ['Poppler', 'GPL-2.0-or-later', /\bpoppler\/[\w./-]+\.(?:cc|h)\b/i],
  ['Ghostscript', 'AGPL-3.0-or-later', /\bghostscript\b/i],
  ['x264 or x265', 'GPL-2.0-or-later', /\bx26[45]\/[\w./-]+\.(?:c|h|cpp)\b/],
  ['libvips', 'LGPL-2.1-or-later', /\blibvips\/[\w./-]+\.(?:c|h|cpp)\b/],
  ['FontForge', 'GPL-3.0-or-later', /\bfontforge\b/i],
]

export function checkSourceLicenses(root) {
  const errors = []
  const source = (p) => /\.(?:rs|c|h|js|mjs|cjs|ts|mts|cts|py|pyi)$/.test(p)
  const files = ['crates', 'bindings', 'packages'].filter((dir) => existsSync(join(root, dir))).flatMap((dir) => walk(root, dir, source))
  for (const file of files) {
    const lines = read(root, file).split('\n')
    lines.forEach((line, index) => {
      for (const [project, license, pattern] of COPYLEFT_SOURCES) {
        if (pattern.test(line)) {
          errors.push(`${file}:${index + 1}: refers to the source of ${project} (${license}). Do not port code, tables, or strings from a copyleft project. Match its output, and implement from public specifications. See the Licenses section of AGENTS.md`)
        }
      }
    })
  }
  return errors
}

export function checkPortNotices(root) {
  const errors = []
  for (const { crateDir, nodeBindingDir, pythonBindingDir } of discoverComponents(root).values()) {
    if (!crateDir) continue
    const source = `${crateDir}/THIRD_PARTY_NOTICES.md`
    if (!existsSync(join(root, source))) continue
    const notices = readFileSync(join(root, source))
    for (const dir of [nodeBindingDir, pythonBindingDir]) {
      const copy = `${dir}/THIRD_PARTY_NOTICES.md`
      const path = join(root, copy)
      if (!existsSync(path) || !readFileSync(path).equals(notices)) {
        errors.push(`${copy}: copy ${source} here so both bindings have the family crate's port notices`)
      }
    }
  }
  return errors
}

export function checkBenchmarks(root) {
  const errors = []
  const families = [...discoverComponents(root).values()].filter((c) => c.kind === 'family').map((c) => c.name)
  for (const crate of list(root, 'crates', dirs)) {
    const benches = list(root, `crates/${crate}/benches`, (e) => e.isFile() && e.name.endsWith('.rs'))
    if (benches.length === 0) continue
    // CodSpeed shows the benchmarks of all crates in one list, so the name of
    // a benchmark starts with its family and a slash. The anyfiles crate is
    // not one family, so its benchmarks start with `misc/`.
    const family = /^anyfiles_([a-z]+)$/.exec(crate)?.[1]
    const prefix = crate === 'anyfiles' ? 'misc' : families.includes(family) ? family : null
    const manifestPath = `crates/${crate}/Cargo.toml`
    const manifest = read(root, manifestPath)
    const devDeps = manifestDependencies(manifest).filter((d) => d.table === '[dev-dependencies]').map((d) => d.name)
    if (!devDeps.includes('anyfiles_malloc')) errors.push(`${manifestPath}: add anyfiles_malloc to [dev-dependencies] for the benchmarks`)
    if (!devDeps.includes('divan')) errors.push(`${manifestPath}: add divan to [dev-dependencies] for the benchmarks`)
    const blocks = manifest.split(/^\[\[bench\]\]\s*$/m).slice(1).map((b) => tomlKeys(b.split(/^\[/m)[0].split('\n')))
    for (const bench of benches) {
      const file = `crates/${crate}/benches/${bench}`
      const name = basename(bench, '.rs')
      const block = blocks.find((b) => b.get('name') === `"${name}"`)
      if (!block || block.get('harness') !== 'false') errors.push(`${manifestPath}: declare benches/${bench} in [[bench]] with name = "${name}" and harness = false`)
      const text = read(root, file)
      if (!/^use anyfiles_malloc as _;/m.test(text)) errors.push(`${file}: add \`use anyfiles_malloc as _;\` so the benchmark uses the allocator of the bindings`)
      for (const { line, attr, item } of rustAttributedItems(text, 'divan::bench')) {
        const fn = /\bfn\s+(\w+)/.exec(item)?.[1]
        const name = /\bname\s*=\s*"([^"]*)"/.exec(attr)?.[1]
        if (prefix && !name?.startsWith(`${prefix}/`)) {
          errors.push(`${file}:${line}: give the benchmark ${fn} a name that starts with the family, for example #[divan::bench(name = "${prefix}/${fn}")], so that CodSpeed shows the family`)
        }
      }
      // The benchmark job does not fetch the Git LFS fixtures, and for a pull
      // request benchmark-changes.mjs ignores changes to tests/ and Markdown.
      // Check the string literals that can name a file; byte strings are
      // synthetic input.
      for (const m of text.replace(/\/\/.*$/gm, '').matchAll(/(?<![bB\w])"((?:[^"\\]|\\.)*)"/g)) {
        if (/fixtures|(^|\/)tests\/|\.md$/.test(m[1])) {
          errors.push(`${file}: make the inputs in the benchmark, not from "${m[1]}"; the benchmark job does not fetch the Git LFS fixtures and ignores changes to tests/ and Markdown files`)
        }
      }
    }
  }
  return errors
}

export function checkBindingCrates(root) {
  const errors = []
  for (const lang of ['node', 'python']) {
    for (const family of list(root, `bindings/${lang}`, dirs)) {
      const dir = `bindings/${lang}/${family}`
      const manifestPath = `${dir}/Cargo.toml`
      const manifest = read(root, manifestPath)
      const pkg = tomlKeys(tomlTable(manifest, '[package]'))
      const lib = tomlKeys(tomlTable(manifest, '[lib]'))
      if (pkg.get('publish') !== 'false') errors.push(`${manifestPath}: set publish = false`)
      if (lib.get('crate-type') !== '["cdylib"]') errors.push(`${manifestPath}: set crate-type = ["cdylib"] in [lib]`)
      if (lib.get('doctest') !== 'false' || lib.get('test') !== 'false') {
        errors.push(`${manifestPath}: set doctest = false and test = false in [lib]; test the binding through its package tests`)
      }
      const deps = manifestDependencies(manifest).map((d) => d.name)
      if (!deps.includes('anyfiles_malloc')) errors.push(`${manifestPath}: depend on anyfiles_malloc`)
      if (!/^use anyfiles_malloc as _;/m.test(read(root, `${dir}/src/lib.rs`))) {
        errors.push(`${dir}/src/lib.rs: add \`use anyfiles_malloc as _;\`, or the crate does not link mimalloc`)
      }
    }
  }
  if (!existsSync(join(root, '.cargo/config.toml'))) {
    errors.push('.cargo/config.toml: keep it; the Python binding crates need it to build without libpython')
    return errors
  }
  const env = tomlKeys(tomlTable(read(root, '.cargo/config.toml'), '[env]'))
  if (env.has('PYO3_NO_PYTHON')) errors.push('.cargo/config.toml: do not set PYO3_NO_PYTHON (see the comment in the file)')
  if (env.get('PYO3_BUILD_EXTENSION_MODULE') !== '"1"') errors.push('.cargo/config.toml: keep PYO3_BUILD_EXTENSION_MODULE = "1"')
  return errors
}

export function checkNodePackages(root) {
  const errors = []
  for (const family of list(root, 'bindings/node', dirs)) {
    const dir = `bindings/node/${family}`
    const pkg = JSON.parse(read(root, `${dir}/package.json`))
    const files = new Set(pkg.files ?? [])
    for (const required of ['index.js', 'index.d.ts', 'binding.js', 'binding.d.ts']) {
      if (!files.has(required)) errors.push(`${dir}/package.json: add ${required} to "files"`)
    }
    const deps = pkg.dependencies ?? {}
    if ('@swc/anyfiles-utils' in deps && deps['@swc/anyfiles-utils'] !== 'workspace:*') {
      errors.push(`${dir}/package.json: depend on @swc/anyfiles-utils with "workspace:*"`)
    }

    // The hand-written JavaScript files of the package.
    const jsFiles = list(root, dir, (e) => e.isFile() && e.name.endsWith('.js') && e.name !== 'binding.js')
    for (const name of jsFiles) {
      const file = `${dir}/${name}`
      const text = read(root, file)
      const code = stripJs(text)
      if (!files.has(name)) errors.push(`${dir}/package.json: add ${name} to "files"; the package must publish it`)
      if (!/^'use strict'/m.test(text)) errors.push(`${file}: start the file with 'use strict' (CommonJS)`)
      if (/^\s*(import|export)\s[^(]/m.test(code)) errors.push(`${file}: use CommonJS (require and module.exports), not ES modules`)
      if (/;\s*$/m.test(code.replace(/for\s*\([^)]*\)/g, ''))) errors.push(`${file}: do not end statements with semicolons`)
      for (const m of text.matchAll(/require\('\.\/([^']+)'\)/g)) {
        if (!files.has(m[1])) errors.push(`${dir}/package.json: add ${m[1]} to "files"; ${name} requires it`)
      }
      if (/\.\.\.\s*binding\b|module\.exports\s*=\s*(binding|require\('\.\/binding\.js'\))|Object\.assign\(\s*module\.exports\s*,\s*binding\b/.test(code)) {
        errors.push(`${file}: re-export the public names of binding.js one by one; the generated loader exports internal names`)
      }
      // A path that reaches native code must be made absolute for WASI. A
      // path that only Node.js fs functions use needs no binding.
      for (const m of text.matchAll(/\b(fileFunction|fileFunctionSync)\(([^()]*(?:\([^()]*\))?[^()]*)\)/g)) {
        if (!/,\s*binding\s*$/.test(m[2])) errors.push(`${file}: pass the binding object to ${m[1]}, for example ${m[1]}(..., binding); WASI resolves a relative path against /`)
      }
    }
    if (/export\s*\*\s*from\s*'\.\/binding\.js'/.test(read(root, `${dir}/index.d.ts`))) {
      errors.push(`${dir}/index.d.ts: export the public names of binding.js one by one, not with export *`)
    }
    for (const test of list(root, `${dir}/__test__`, (e) => e.isFile() && /\.m?js$/.test(e.name))) {
      if (/from\s+'\.\.\/binding\.js'|require\('\.\.\/binding\.js'\)/.test(read(root, `${dir}/__test__/${test}`))) {
        errors.push(`${dir}/__test__/${test}: import from ../index.js, not ../binding.js`)
      }
    }

    // Panics must not abort Node.js.
    for (const file of walk(root, `${dir}/src`, (p) => p.endsWith('.rs'))) {
      for (const { line, attr, item } of rustAttributedItems(read(root, file), 'napi')) {
        if (!/^(pub(\([^)]*\))?\s+)?(async\s+)?fn\s/.test(item) || /^\s*#\[napi\((constructor|getter|setter|factory)/.test(attr)) continue
        if (!/\bcatch_unwind\b/.test(attr)) errors.push(`${file}:${line}: use #[napi(catch_unwind, ...)] on each exported function so a panic throws instead of aborting`)
        if (/AsyncTask</.test(item) && !/ts_return_type\s*=\s*"Promise</.test(attr)) {
          errors.push(`${file}:${line}: an AsyncTask<PanicSafe> hides its type; give ts_return_type = "Promise<...>" in #[napi]`)
        }
      }
    }
  }
  for (const name of list(root, 'packages/utils', (e) => e.isFile() && e.name.endsWith('.js'))) {
    const pkg = JSON.parse(read(root, 'packages/utils/package.json'))
    if (!(pkg.files ?? []).includes(name)) errors.push(`packages/utils/package.json: add ${name} to "files"`)
  }
  return errors
}

export function checkPythonPackages(root) {
  const errors = []
  for (const family of list(root, 'bindings/python', dirs)) {
    const dir = `bindings/python/${family}`
    const pyPackage = family === 'anyfiles' ? 'anyfiles' : `anyfiles_${family}`
    const pkgDir = `${dir}/python/${pyPackage}`
    for (const required of ['__init__.py', '_native.pyi', 'py.typed']) {
      if (!existsSync(join(root, pkgDir, required))) errors.push(`${pkgDir}/${required}: missing`)
    }
    const init = existsSync(join(root, pkgDir, '__init__.py')) ? read(root, `${pkgDir}/__init__.py`) : ''
    if (!pythonAll(init)) errors.push(`${pkgDir}/__init__.py: list the public names in __all__`)
    const lib = read(root, `${dir}/src/lib.rs`)
    if (!/#\[pymodule\(name\s*=\s*"_native"[^\]]*\]|#\[pymodule[^\]]*\]\s*(#\[[^\]]*\]\s*)*(pub\s+)?fn\s+_native\b/.test(lib)) {
      errors.push(`${dir}/src/lib.rs: name the #[pymodule] _native`)
    }
    for (const test of walk(root, `${dir}/tests`, (p) => p.endsWith('.py'))) {
      if (/\b_native\b/.test(read(root, test).replace(/#.*$/gm, ''))) errors.push(`${test}: import the public package, not _native`)
    }
    const pyproject = read(root, `${dir}/pyproject.toml`)
    if (!/requires-python\s*=\s*">=3\.10"/.test(pyproject)) errors.push(`${dir}/pyproject.toml: set requires-python = ">=3.10" (abi3-py310)`)
    const readme = `${dir}/README.md`
    if (existsSync(join(root, readme))) {
      for (const m of read(root, readme).matchAll(/\]\(([^)\s]+)\)/g)) {
        if (!/^(https?:|mailto:|#)/.test(m[1])) errors.push(`${readme}: use an absolute URL for ${m[1]}; PyPI does not resolve relative links`)
      }
    }
  }
  return errors
}

// The public functions of each family must exist in both languages, follow the
// asynchronous-by-default naming of Node.js, and appear in the API reference.
export function checkBindingApi(root, ts = loadTypeScript(root)) {
  const errors = []
  if (!ts) return ['typescript is not installed: run pnpm install']
  for (const family of list(root, 'bindings/node', dirs)) {
    const file = join(root, `bindings/node/${family}/index.d.ts`)
    const program = ts.createProgram([file], { noEmit: true, skipLibCheck: true, types: [] })
    const checker = program.getTypeChecker()
    const moduleSymbol = checker.getSymbolAtLocation(program.getSourceFile(file))
    const nodeFunctions = []
    for (const symbol of checker.getExportsOfModule(moduleSymbol)) {
      const target = symbol.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol
      if (!(target.flags & ts.SymbolFlags.Function)) continue
      const name = symbol.name
      nodeFunctions.push(name)
      const signatures = checker.getTypeOfSymbol(target).getCallSignatures()
      const promise = signatures.map((s) => /^Promise</.test(checker.typeToString(s.getReturnType())))
      if (name.endsWith('Sync') && promise.some(Boolean)) {
        errors.push(`bindings/node/${family}/index.d.ts: ${name} has the Sync suffix but returns a Promise`)
      }
      if (!name.endsWith('Sync') && !SYNC_WITHOUT_SUFFIX.has(name) && promise.some((p) => !p)) {
        errors.push(`bindings/node/${family}/index.d.ts: ${name} returns synchronously; name it ${name}Sync, and make ${name} return a Promise`)
      }
    }
    if (/__napi|NAPI_RS/.test(nodeFunctions.join(' '))) errors.push(`bindings/node/${family}/index.d.ts: do not export internal names of the loader`)

    const pyPackage = family === 'anyfiles' ? 'anyfiles' : `anyfiles_${family}`
    const pyAll = pythonAll(read(root, `bindings/python/${family}/python/${pyPackage}/__init__.py`)) ?? []
    const pyFunctions = new Set(pyAll.filter((n) => /^[a-z]/.test(n)))
    const expected = new Set(nodeFunctions.map((n) => camelToSnake(n.replace(/Sync$/, ''))))
    for (const name of expected) {
      if (!pyFunctions.has(name)) errors.push(`bindings/python/${family}: add ${name} (the Python form of the Node.js function), or remove it from Node.js; keep both bindings equivalent`)
    }
    for (const name of pyFunctions) {
      if (!expected.has(name)) errors.push(`bindings/node/${family}: add the Node.js form of ${name} (async and Sync), or remove it from Python; keep both bindings equivalent`)
    }

    const page = `apps/docs/docs/api/${family}.md`
    if (!existsSync(join(root, page))) {
      errors.push(`${page}: add the API page of the family`)
      continue
    }
    const topics = `apps/docs/docs/api/${family}`
    const topicPages = existsSync(join(root, topics))
      ? walk(root, topics, (path) => /\.mdx?$/.test(path))
      : []
    const doc = [page, ...topicPages].map((path) => read(root, path)).join('\n')
    // A function with only a Sync form is documented under its Sync name.
    const documented = (n) => (nodeFunctions.includes(n.replace(/Sync$/, '')) ? n.replace(/Sync$/, '') : n)
    const names = new Set([...nodeFunctions.map(documented), ...pyFunctions])
    for (const name of names) {
      if (!new RegExp(`\\b${name}\\b`).test(doc)) errors.push(`${page} and its topic pages: document ${name}`)
    }
  }
  return errors
}

export function checkFamilies(root) {
  const errors = []
  const families = [...discoverComponents(root).values()].filter((c) => c.kind === 'family').map((c) => c.name)
  const cargo = read(root, 'Cargo.toml')
  const lib = read(root, 'crates/anyfiles/src/lib.rs')
  const readme = read(root, 'README.md')
  const sidebar = read(root, 'apps/docs/rspress.config.ts')
  const apiIndex = read(root, 'apps/docs/docs/api/index.md')
  const intro = read(root, 'apps/docs/docs/guide/introduction.md')
  for (const family of families) {
    for (const lang of ['node', 'python']) {
      if (!cargo.includes(`"bindings/${lang}/${family}"`)) errors.push(`Cargo.toml: add "bindings/${lang}/${family}" to workspace.members`)
    }
    const npm = family === 'anyfiles' ? '@swc/anyfiles' : `@swc/anyfiles-${family}`
    if (!readme.includes(`\`${npm}\``)) errors.push(`README.md: add ${npm} to the package tables`)
    if (!sidebarLinks(sidebar).has(`/api/${family}`)) errors.push(`apps/docs/rspress.config.ts: add ${family} to the sidebar`)
    if (!apiIndex.includes(`${family}`)) errors.push(`apps/docs/docs/api/index.md: add the ${family} family`)
    if (!intro.includes(npm)) errors.push(`apps/docs/docs/guide/introduction.md: add ${npm}`)
    if (family === 'anyfiles') continue
    if (!existsSync(join(root, `crates/anyfiles/src/${family}.rs`))) errors.push(`crates/anyfiles/src/${family}.rs: add the detection module of the family`)
    const variant = family[0].toUpperCase() + family.slice(1)
    if (!new RegExp(`Self::${variant} => "${family}"`).test(lib)) errors.push(`crates/anyfiles/src/lib.rs: add Family::${variant} with as_str "${family}"`)
  }
  return errors
}

export function sidebarLinks(config) {
  return new Set([...config.matchAll(/link:\s*['"]([^'"]+)['"]/g)].map((m) => m[1]))
}

export function checkDocsSidebar(root) {
  const errors = []
  const sidebar = read(root, 'apps/docs/rspress.config.ts')
  const pages = walk(root, 'apps/docs/docs', (p) => /\.mdx?$/.test(p) && !p.includes('/public/'))
  for (const page of pages) {
    const link = page.replace(/^apps\/docs\/docs/, '').replace(/\.mdx?$/, '').replace(/\/index$/, '/')
    if (link === '/' || link === '/index') continue
    if (!sidebarLinks(sidebar).has(link)) {
      errors.push(`apps/docs/rspress.config.ts: add ${link} (${page}) to the sidebar`)
    }
  }
  return errors
}

export function checkLfs(root) {
  const errors = []
  const attributes = read(root, '.gitattributes')
  const patterns = [...attributes.matchAll(/^(\S+)\s+.*filter=lfs/gm)].map((m) => m[1])
  for (const pattern of patterns) {
    if (pattern !== pattern.toLowerCase()) errors.push(`.gitattributes: use a lowercase pattern: ${pattern}`)
    if (/^\*\.(ts|mts|cts)$/.test(pattern)) errors.push(`.gitattributes: ${pattern} matches TypeScript files; name an MPEG-TS sample *.m2ts`)
  }
  const extensions = new Set(patterns.filter((p) => /^\*\.[a-z0-9]+$/.test(p)).map((p) => p.slice(2)))
  const lfs = lfsFiles(root)
  if (!lfs) return errors
  for (const file of gitFiles(root)) {
    const ext = file.includes('.') ? file.slice(file.lastIndexOf('.') + 1) : ''
    if (ext && ext !== ext.toLowerCase() && extensions.has(ext.toLowerCase())) {
      errors.push(`${file}: use a lowercase file extension; the Git LFS patterns are case-sensitive`)
      continue
    }
    if (lfs.has(file)) continue
    const path = join(root, file)
    if (!existsSync(path) || !statSync(path).isFile()) continue
    const head = readFileSync(path).subarray(0, 8000)
    if (head.includes(0)) errors.push(`${file}: binary file outside Git LFS; add its extension to .gitattributes and add the file again`)
  }
  return errors
}

// The components that a changed file belongs to, for changesets. Returns null
// for a file that no published package contains.
export function componentsOfFile(file, families) {
  const allFamilies = families
  if (/(^|\/)(tests|__test__|benches|fixtures)\//.test(file) || /\.md$/.test(file) || /THIRD_PARTY/.test(file)) return null
  let m
  if ((m = /^bindings\/(node|python)\/([^/]+)\//.exec(file))) return [m[2]]
  if ((m = /^packages\/([^/]+)\//.exec(file))) return [m[1]]
  if ((m = /^crates\/anyfiles\/(src|Cargo\.toml)/.exec(file))) {
    const fam = /^crates\/anyfiles\/src\/([a-z]+)(\.rs|\/)/.exec(file)?.[1]
    if (fam && allFamilies.includes(fam)) return ['anyfiles', fam]
    // lib.rs holds the API of the anyfiles package. The shared modules
    // (source, macros, isobmff, riff) and the manifest affect every family.
    if (file === 'crates/anyfiles/src/lib.rs') return ['anyfiles']
    return allFamilies
  }
  if ((m = /^crates\/anyfiles_(malloc|napi)\/(src|Cargo\.toml|build\.rs)/.exec(file))) return allFamilies
  if ((m = /^crates\/anyfiles_([a-z]+)\/(src|Cargo\.toml|build\.rs)/.exec(file))) return [m[1]]
  return null
}

// Compare the parts of a crate manifest that can affect a release. Keep the
// full text when a multiline string could contain something that looks like
// a table header.
function releaseManifest(text) {
  if (/"""|'''/.test(text)) return text
  let releaseTable = true
  const lines = []
  for (const line of text.split(/\r?\n/)) {
    if (/^\s*\[/.test(line)) {
      releaseTable = !/^\s*(?:\[dev-dependencies\]|\[\[bench\]\])\s*(?:#.*)?$/.test(line)
    }
    if (releaseTable && line.trim()) lines.push(line)
  }
  return lines.join('\n')
}

export function checkChange(root, base) {
  const errors = []
  const git = (...args) => execFileSync('git', args, { cwd: root, encoding: 'utf8' })
  const mergeBase = git('merge-base', base, 'HEAD').trim()
  const diff = git('diff', '--name-status', '--find-renames', `${mergeBase}..HEAD`)
    .split('\n')
    .filter(Boolean)
    .map((line) => line.split('\t'))
  const families = [...discoverComponents(root).values()].filter((c) => c.kind === 'family').map((c) => c.name)

  const required = new Map()
  const covered = new Set()
  for (const [status, ...paths] of diff) {
    const file = paths[paths.length - 1]
    if (file.startsWith('.changeset/') && file !== '.changeset/README.md' && status !== 'D' && existsSync(join(root, file))) {
      const front = /^---\r?\n([\s\S]*?)\r?\n---/.exec(read(root, file))?.[1] ?? ''
      for (const m of front.matchAll(/^([a-z][a-z0-9-]*):/gm)) covered.add(m[1])
    }
    for (const path of paths) {
      if (status === 'M' && /^crates\/[^/]+\/Cargo\.toml$/.test(path)) {
        const manifestAt = (ref) => git('show', `${ref}:${path}`)
        if (releaseManifest(manifestAt(mergeBase)) === releaseManifest(manifestAt('HEAD'))) continue
      }
      for (const component of componentsOfFile(path, families) ?? []) {
        if (!required.has(component)) required.set(component, path)
      }
    }
    // A moved or deleted docs page needs a redirect.
    if ((status.startsWith('R') || status === 'D') && /^apps\/docs\/docs\/.*\.mdx?$/.test(paths[0])) {
      const old = paths[0].replace(/^apps\/docs\/docs/, '').replace(/\.mdx?$/, '')
      const redirects = existsSync(join(root, 'apps/docs/docs/public/_redirects')) ? read(root, 'apps/docs/docs/public/_redirects') : ''
      if (!redirects.split('\n').some((line) => line.trim().startsWith(`${old} `) || line.trim().startsWith(`${old}.html `))) {
        errors.push(`apps/docs/docs/public/_redirects: add a redirect from ${old} to the new URL`)
      }
    }
  }
  // A change that loosens the policy must be reviewed on its own, not hidden
  // in a feature: agents tend to add their new name to an allowlist.
  const policyFiles = diff
    .filter(([status]) => status === 'M')
    .map(([, file]) => file)
    .filter((f) => /^\.github\/scripts\/policy(\.test)?\.mjs$/.test(f))
  if (policyFiles.length > 0 && required.size > 0) {
    errors.push(`${policyFiles.join(', ')}: change the policy in its own pull request, not together with package code. Fix the code so that the policy passes`)
  }
  for (const [component, file] of required) {
    if (!covered.has(component)) {
      errors.push(`.changeset/: add a changeset that lists \`${component}\` (changed: ${file}). See .changeset/README.md`)
    }
  }
  return errors
}

export function checkToolchain(root) {
  const rustVersion = /^rust-version\s*=\s*"(\d+\.\d+)"/m.exec(read(root, 'Cargo.toml'))?.[1]
  const rustc = execFileSync('rustc', ['--version'], { cwd: root, encoding: 'utf8' })
  const m = /^rustc (\d+\.\d+)\.\d+-nightly/.exec(rustc)
  const channel = /channel\s*=\s*"([^"]+)"/.exec(read(root, 'rust-toolchain.toml'))?.[1] ?? ''
  const errors = []
  if (!/^nightly-\d{4}-\d{2}-\d{2}$/.test(channel)) errors.push(`rust-toolchain.toml: use a dated nightly, for example nightly-2026-10-08, not ${channel}`)
  if (!m || m[1] !== rustVersion) {
    errors.push(`Cargo.toml: set rust-version = "${m?.[1]}" to match the toolchain (${rustc.trim()})`)
  }
  return errors
}

export const CHECKS = {
  crates: checkCrates,
  dependencies: checkDependencies,
  'rust-sources': checkRustSources,
  'source-licenses': checkSourceLicenses,
  'port-notices': checkPortNotices,
  benchmarks: checkBenchmarks,
  'binding-crates': checkBindingCrates,
  'node-packages': checkNodePackages,
  'python-packages': checkPythonPackages,
  'binding-api': checkBindingApi,
  families: checkFamilies,
  'docs-sidebar': checkDocsSidebar,
  lfs: checkLfs,
}

export function runChecks(root = DEFAULT_ROOT, { base = null, toolchain = false, only = null } = {}) {
  const results = {}
  for (const [name, check] of Object.entries(CHECKS)) {
    if (!only || only.includes(name)) results[name] = check(root)
  }
  if (base) results.change = checkChange(root, base)
  if (toolchain) results.toolchain = checkToolchain(root)
  return results
}

// The base of the change: --base <ref>, else origin/main or main when HEAD
// is not on it. Returns null when there is no change to check.
function resolveBase(argv) {
  const baseIndex = argv.indexOf('--base')
  if (baseIndex >= 0) return argv[baseIndex + 1]
  if (argv.includes('--no-base')) return null
  const git = (...args) => {
    try {
      return execFileSync('git', args, { cwd: DEFAULT_ROOT, encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim()
    } catch {
      return null
    }
  }
  for (const ref of ['origin/main', 'main']) {
    const base = git('merge-base', ref, 'HEAD')
    if (base && base !== git('rev-parse', 'HEAD')) {
      console.log(`Checking the change since ${ref} (merge base ${base.slice(0, 10)}).`)
      return base
    }
  }
  console.log('HEAD is on main: no change to check. Commit on a branch, or pass --base <ref>.')
  return null
}

function main(argv) {
  const base = resolveBase(argv)
  const onlyIndex = argv.indexOf('--only')
  const only = onlyIndex >= 0 ? argv[onlyIndex + 1].split(',') : null
  const results = runChecks(DEFAULT_ROOT, { base, toolchain: argv.includes('--toolchain'), only })
  let failed = 0
  for (const [name, errors] of Object.entries(results)) {
    if (errors.length === 0) {
      console.log(`ok   ${name}`)
      continue
    }
    failed += errors.length
    console.log(`FAIL ${name}`)
    for (const error of errors) console.log(`  ${error}`)
  }
  if (failed > 0) {
    console.error(`\n${failed} policy violation(s).`)
    process.exit(1)
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2))
}


