// Measures and compares the size of the native modules of the binding
// packages. The "Binary size" workflow (.github/workflows/binary-size.yml)
// uses this script.
//
//   node binary-size.mjs select <base-ref>
//     Writes the affected binding crates to GITHUB_OUTPUT as `crates`.
//     An empty value selects no crates. `*` selects every binding crate.
//     cargo-changes.mjs finds the affected crates. A change to the root
//     Cargo.toml or Cargo.lock selects only the crates that use the changed
//     dependencies.
//   node binary-size.mjs measure <out.json> [<crate> ...]
//     Builds the release cdylib of each selected binding crate (all by default) with
//     Cargo, and writes the size of each library to <out.json>. For each
//     Node.js package that has the wasm32-wasip1-threads target, it also
//     builds the WebAssembly module with `napi build` and writes its size.
//     The WebAssembly build needs the installed workspace (`pnpm install`).
//     When the checkout has .github/release-build.env, the builds use its
//     environment, as the Publish workflow does.
//
//   node binary-size.mjs report <base.json> <head.json> <out.md>
//     Compares two measurements and writes a Markdown report to <out.md>.
//     The report lists only the packages whose size changed. When
//     GITHUB_OUTPUT is set, the script also writes `changed=true` or
//     `changed=false` to it. BASE_SHA and HEAD_SHA, when set, name the
//     compared commits in the report.
//
// The script runs with the Node.js of the runner, so it uses only the
// standard library and cargo-changes.mjs. The workflow copies both files out
// of the checkout before it checks out the base branch.

import { execFileSync } from 'node:child_process'
import { appendFileSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, relative, resolve, sep } from 'node:path'
import { pathToFileURL } from 'node:url'

import { affectedPackages, changedPackages, readChanges, workspacePackages } from './cargo-changes.mjs'

// The first line of the report. The workflow finds its earlier comment on a
// pull request by this text.
const MARKER = '<!-- anyfiles-binary-size -->'

// The WebAssembly target of the Node.js packages. napi-rs publishes its module
// in the `<package>-wasm32-wasi` package.
const WASI_TARGET = 'wasm32-wasip1-threads'
const WASI_PLATFORM = 'wasm32-wasi'

const BINDINGS = [
  { dir: 'node', label: 'Node.js' },
  { dir: 'python', label: 'Python' },
]

const SHARED_BUILD_FILES = new Set([
  '.gitattributes',
  '.github/release-build.env',
  '.github/scripts/binary-size.mjs',
  '.github/scripts/cargo-changes.mjs',
  '.github/workflows/binary-size.yml',
  '.npmrc',
  '.pnpmfile.cjs',
  'package.json',
  'pnpm-lock.yaml',
  'pnpm-workspace.yaml',
  'rust-toolchain.toml',
])

// The manifest of a binding crate. A change to it can add, remove, or rename
// a binding crate.
const BINDING_MANIFEST_RE = /^bindings\/[^/]+\/[^/]+\/Cargo\.toml$/

// Changed files that cannot change the size of a module.
const IGNORED = [/(^|\/)AGENTS\.md$/, /^crates\/[^/]+\/(benches|tests)\//]

const isBindingDir = (dir) => BINDINGS.some((binding) => new RegExp(`^bindings/${binding.dir}/[^/]+$`).test(dir))

/**
 * Selects the binding crates to measure.
 *
 * @param {object} input
 * @param {string[]} input.files Changed file paths, relative to the root.
 * @param {object[]} input.packages The workspace packages, from
 *   `workspacePackages` in cargo-changes.mjs.
 * @param {{ base: string, head: string }} [input.manifest] The root
 *   `Cargo.toml`, when it changed.
 * @param {{ base: string, head: string }} [input.lock] `Cargo.lock`, when it
 *   changed.
 * @param {(message: string) => void} [input.log]
 * @returns {string} The space-separated binding crates, or `*` for all.
 */
export function selectBindings({ files, packages, manifest, lock, log = () => {} }) {
  // Measure both complete workspaces when a binding crate can exist on only
  // one side of the comparison or have a different name.
  const shared = files.find(
    (file) => SHARED_BUILD_FILES.has(file) || file.startsWith('.cargo/') || BINDING_MANIFEST_RE.test(file),
  )
  if (shared) {
    log(`Every binding crate is affected by ${shared}`)
    return '*'
  }
  const relevant = files.filter((file) => !IGNORED.some((pattern) => pattern.test(file)))
  const result = changedPackages({ files: relevant, packages, manifest, lock })
  if (result.all) {
    log(`Every binding crate is affected: ${result.all}`)
    return '*'
  }
  const affected = affectedPackages(packages, result.changed, result.devChanged)
  const crates = packages
    .filter((pkg) => isBindingDir(pkg.dir) && affected.has(pkg.name))
    .map((pkg) => pkg.name)
    .sort()
  for (const crate of crates) log(`${crate}: affected by ${affected.get(crate)}`)
  return crates.join(' ')
}

function libraryFileName(crate) {
  switch (process.platform) {
    case 'win32':
      return `${crate}.dll`
    case 'darwin':
      return `lib${crate}.dylib`
    default:
      return `lib${crate}.so`
  }
}

function readPackageJson(packageDir) {
  return JSON.parse(readFileSync(join(packageDir, 'package.json'), 'utf8'))
}

// Returns the name under which the package is published: the npm name for
// Node.js and the PyPI name for Python.
function publishedName(binding, packageDir) {
  if (binding.dir === 'node') {
    return readPackageJson(packageDir).name
  }
  const pyproject = readFileSync(join(packageDir, 'pyproject.toml'), 'utf8')
  const project = pyproject.split(/^\[project\]\s*$/m)[1]
  const match = project && /^name\s*=\s*"([^"]+)"/m.exec(project)
  if (!match) {
    throw new Error(`No [project] name in ${join(packageDir, 'pyproject.toml')}`)
  }
  return match[1]
}

// Returns the variables of .github/release-build.env, or an empty object when
// the checkout does not have the file. The base branch of a pull request can
// have another file than the head, so the script reads it from each checkout.
function readReleaseEnv(root) {
  let text
  try {
    text = readFileSync(join(root, '.github', 'release-build.env'), 'utf8')
  } catch (error) {
    if (error.code === 'ENOENT') return {}
    throw error
  }
  const env = {}
  for (const line of text.split(/\r?\n/)) {
    if (line === '' || line.startsWith('#')) continue
    const index = line.indexOf('=')
    if (index <= 0) throw new Error(`Invalid line in release-build.env: ${line}`)
    env[line.slice(0, index)] = line.slice(index + 1)
  }
  return env
}

// Returns the target triple of the host.
function hostTarget() {
  const output = execFileSync('rustc', ['-vV'], { encoding: 'utf8' })
  const match = /^host: (\S+)$/m.exec(output)
  if (!match) throw new Error('No host in the output of rustc -vV')
  return match[1]
}

function bindingPackages(workspaceRoot, manifests) {
  const packages = []
  for (const pkg of manifests) {
    const packageDir = resolve(workspaceRoot, pkg.manifest_path, '..')
    const parts = relative(workspaceRoot, packageDir).split(sep)
    const binding = BINDINGS.find((b) => parts.length === 3 && parts[0] === 'bindings' && parts[1] === b.dir)
    if (!binding) continue
    packages.push({ crate: pkg.name, binding, packageDir })
  }
  return packages.sort((a, b) => a.crate.localeCompare(b.crate))
}

function select(base) {
  const crates = selectBindings({ ...readChanges(base), packages: workspacePackages(), log: console.log })
  console.log(`Binding crates to measure: ${crates || '(none)'}`)
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `crates=${crates}\n`)
}

function measure(outFile, crates) {
  const metadata = JSON.parse(
    execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1', '--locked'], {
      encoding: 'utf8',
      maxBuffer: 64 * 1024 * 1024,
    }),
  )
  const packages = bindingPackages(metadata.workspace_root, metadata.packages)
  const selected = crates.length === 0 ? packages : packages.filter(({ crate }) => crates.includes(crate))
  if (crates.length > 0 && selected.length !== crates.length) {
    throw new Error(`Unknown binding crate in: ${crates.join(' ')}`)
  }

  // build-std needs an explicit target. Cargo puts the output of a build
  // with --target in target/<triple>/release.
  const host = hostTarget()
  const env = { ...process.env, ...readReleaseEnv(metadata.workspace_root) }

  const results = []
  for (const { crate, binding, packageDir } of selected) {
    // Build each crate alone, as the release builds do, so that Cargo does
    // not unify the features of other packages into it.
    console.log(`::group::cargo build --release --target ${host} -p ${crate}`)
    execFileSync('cargo', ['build', '--release', '--locked', '--target', host, '-p', crate], {
      stdio: 'inherit',
      env,
    })
    console.log('::endgroup::')
    const file = join(metadata.target_directory, host, 'release', libraryFileName(crate))
    const size = statSync(file).size
    console.log(`${crate}: ${size} bytes`)
    results.push({ id: crate, binding: binding.label, package: publishedName(binding, packageDir), size })

    if (binding.dir === 'node') {
      const wasm = measureWasm(packageDir, env)
      if (wasm) {
        console.log(`${crate} (${WASI_TARGET}): ${wasm.size} bytes`)
        results.push({ id: `${crate}:${WASI_TARGET}`, binding: binding.label, ...wasm })
      }
    }
  }
  writeFileSync(outFile, `${JSON.stringify(results, null, 2)}\n`)
}

// Builds the WebAssembly module of a Node.js package in release mode, as the
// Publish workflow does. Returns undefined when the package does not have the
// WebAssembly target. The build writes to a temporary directory, so it does
// not change the files of the package.
function measureWasm(packageDir, env) {
  const packageJson = readPackageJson(packageDir)
  const napi = packageJson.napi ?? {}
  if (!napi.targets?.includes(WASI_TARGET)) return undefined
  const outDir = mkdtempSync(join(tmpdir(), 'binary-size-'))
  try {
    console.log(`::group::napi build --release --target ${WASI_TARGET} (${packageJson.name})`)
    execFileSync(
      'pnpm',
      ['exec', 'napi', 'build', '--platform', '--release', '--target', WASI_TARGET, '--output-dir', outDir],
      { cwd: packageDir, stdio: 'inherit', env },
    )
    console.log('::endgroup::')
    const size = statSync(join(outDir, `${napi.binaryName}.${WASI_PLATFORM}.wasm`)).size
    return { package: `${packageJson.name}-${WASI_PLATFORM}`, size }
  } finally {
    rmSync(outDir, { recursive: true, force: true })
  }
}

function formatSize(bytes) {
  const abs = Math.abs(bytes)
  if (abs >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`
  if (abs >= 1024) return `${(bytes / 1024).toFixed(1)} KiB`
  return `${bytes} B`
}

function formatChange(base, head) {
  const diff = head - base
  const sign = diff > 0 ? '+' : '-'
  const percent = ((Math.abs(diff) / base) * 100).toFixed(2)
  return `${sign}${formatSize(Math.abs(diff))} (${sign}${percent}%)`
}

function shortSha(name) {
  const sha = process.env[name]
  return sha ? `\`${sha.slice(0, 7)}\`` : undefined
}

function report(baseFile, headFile, outFile) {
  const base = new Map(JSON.parse(readFileSync(baseFile, 'utf8')).map((r) => [r.id, r]))
  const head = new Map(JSON.parse(readFileSync(headFile, 'utf8')).map((r) => [r.id, r]))

  const rows = []
  for (const id of new Set([...base.keys(), ...head.keys()])) {
    const b = base.get(id)
    const h = head.get(id)
    if (b && h && b.size === h.size) continue
    const info = h ?? b
    rows.push({
      package: info.package,
      binding: info.binding,
      base: b ? formatSize(b.size) : '-',
      head: h ? formatSize(h.size) : '-',
      change: !b ? 'New' : !h ? 'Removed' : formatChange(b.size, h.size),
    })
  }
  rows.sort((x, y) => x.package.localeCompare(y.package) || x.binding.localeCompare(y.binding))

  const baseSha = shortSha('BASE_SHA')
  const headSha = shortSha('HEAD_SHA')
  const commits = baseSha && headSha ? ` Base: ${baseSha}. Head: ${headSha}.` : ''
  const lines = [
    MARKER,
    '## Binary size',
    '',
    'Size of the native module of each package, built in release mode for ' +
      `\`x86_64-unknown-linux-gnu\`, and of the WebAssembly module of each ` +
      `Node.js package, built for \`${WASI_TARGET}\`.${commits}`,
    '',
  ]
  if (rows.length === 0) {
    lines.push('No package changed in size.')
  } else {
    lines.push('Only the packages that changed in size are listed.', '')
    lines.push('| Package | Binding | Base | Head | Change |')
    lines.push('| ------- | ------- | ---: | ---: | -----: |')
    for (const r of rows) {
      lines.push(`| \`${r.package}\` | ${r.binding} | ${r.base} | ${r.head} | ${r.change} |`)
    }
  }
  writeFileSync(outFile, `${lines.join('\n')}\n`)

  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, `changed=${rows.length > 0}\n`)
  }
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [command, ...args] = process.argv.slice(2)
  if (command === 'select' && args.length === 1) {
    select(args[0])
  } else if (command === 'measure' && args.length >= 1) {
    measure(args[0], args.slice(1))
  } else if (command === 'report' && args.length === 3) {
    report(args[0], args[1], args[2])
  } else {
    console.error('Usage: binary-size.mjs select <base-ref>')
    console.error('       binary-size.mjs measure <out.json> [<crate> ...]')
    console.error('       binary-size.mjs report <base.json> <head.json> <out.md>')
    process.exitCode = 2
  }
}
