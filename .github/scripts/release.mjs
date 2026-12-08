// Changeset validation, per-component version bumping, and publish planning.
//
// Commands:
//   node .github/scripts/release.mjs check
//   node .github/scripts/release.mjs prepare [--check-remote-tags] [--commit-message-file <path>]
//   node .github/scripts/release.mjs plan-publish [--dry-run]
//
// Components are discovered from the repository layout:
// - Format families: directories in bindings/node/<family> and
//   bindings/python/<family>, plus their crate in crates/anyfiles (for
//   `anyfiles`) or crates/anyfiles_<family>.
// - Plain JavaScript packages: directories in packages/<name> (such as `utils`).
//
// Each pending changeset is a Markdown file in `.changeset/` (other than
// `README.md`) with YAML frontmatter mapping component names to `major`,
// `minor`, or `patch`, followed by a non-empty summary.

import { execFileSync } from 'node:child_process'
import { appendFileSync, existsSync, readFileSync, readdirSync, unlinkSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { pathToFileURL } from 'node:url'

export const COMPONENT_NAME_RE = /^[a-z][a-z0-9-]*$/
export const SEMVER_RE = /^(\d+)\.(\d+)\.(\d+)$/
export const TAG_RE = /^([a-z][a-z0-9-]*)@v(\d+\.\d+\.\d+)$/
export const BUMP_RANK = Object.freeze({ patch: 1, minor: 2, major: 3 })
export const RELEASE_TAG_TRAILER = 'Release-Tag'

const DEFAULT_ROOT = resolve(import.meta.dirname, '..', '..')

function escapeRegExp(text) {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

function listSubdirectories(dir) {
  if (!existsSync(dir)) {
    return []
  }
  return readdirSync(dir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort()
}

export function discoverComponents(root = DEFAULT_ROOT) {
  const nodeFamilies = listSubdirectories(join(root, 'bindings', 'node'))
  const pythonFamilies = listSubdirectories(join(root, 'bindings', 'python'))
  const nodeSet = new Set(nodeFamilies)
  const pythonSet = new Set(pythonFamilies)

  for (const name of nodeFamilies) {
    if (!pythonSet.has(name)) {
      throw new Error(`bindings/node/${name} has no matching bindings/python/${name}`)
    }
  }
  for (const name of pythonFamilies) {
    if (!nodeSet.has(name)) {
      throw new Error(`bindings/python/${name} has no matching bindings/node/${name}`)
    }
  }

  const components = new Map()
  for (const name of nodeFamilies) {
    if (!COMPONENT_NAME_RE.test(name)) {
      throw new Error(`Invalid family component name: ${name}`)
    }
    const crateRel = name === 'anyfiles' ? 'crates/anyfiles' : `crates/anyfiles_${name}`
    const crateDir = existsSync(join(root, crateRel, 'Cargo.toml')) ? crateRel : null
    components.set(name, {
      name,
      kind: 'family',
      nodeBindingDir: `bindings/node/${name}`,
      pythonBindingDir: `bindings/python/${name}`,
      crateDir,
    })
  }

  const jsPackages = listSubdirectories(join(root, 'packages'))
  for (const name of jsPackages) {
    if (!COMPONENT_NAME_RE.test(name)) {
      throw new Error(`Invalid package component name: ${name}`)
    }
    if (components.has(name)) {
      throw new Error(`Component name collision between bindings and packages: ${name}`)
    }
    components.set(name, {
      name,
      kind: 'js-package',
      packageDir: `packages/${name}`,
    })
  }

  return components
}

export function parsePackageJsonVersion(text, file) {
  const pkg = JSON.parse(text)
  if (typeof pkg.version !== 'string' || !SEMVER_RE.test(pkg.version)) {
    throw new Error(`${file}: expected a MAJOR.MINOR.PATCH version, found ${JSON.stringify(pkg.version)}`)
  }
  return pkg.version
}

export function parseCargoPackageVersion(text, file) {
  const match = /^\[package\]\r?\n(?:(?!\[)[^\n]*\n)*?version = "(\d+\.\d+\.\d+)"\r?$/m.exec(text)
  if (!match) {
    throw new Error(`${file}: expected an explicit version = "MAJOR.MINOR.PATCH" in [package]`)
  }
  return match[1]
}

export function readComponentVersion(root, component, readText = (rel) => readFileSync(join(root, rel), 'utf8')) {
  if (component.kind === 'js-package') {
    const file = `${component.packageDir}/package.json`
    return parsePackageJsonVersion(readText(file), file)
  }

  const nodePkgFile = `${component.nodeBindingDir}/package.json`
  const nodeCargoFile = `${component.nodeBindingDir}/Cargo.toml`
  const pythonCargoFile = `${component.pythonBindingDir}/Cargo.toml`

  const versions = [
    [nodePkgFile, parsePackageJsonVersion(readText(nodePkgFile), nodePkgFile)],
    [nodeCargoFile, parseCargoPackageVersion(readText(nodeCargoFile), nodeCargoFile)],
    [pythonCargoFile, parseCargoPackageVersion(readText(pythonCargoFile), pythonCargoFile)],
  ]
  if (component.crateDir) {
    const crateCargoFile = `${component.crateDir}/Cargo.toml`
    versions.push([crateCargoFile, parseCargoPackageVersion(readText(crateCargoFile), crateCargoFile)])
  }

  const expected = versions[0][1]
  for (const [file, version] of versions.slice(1)) {
    if (version !== expected) {
      throw new Error(
        `Component '${component.name}' has mismatched versions: ${versions[0][0]} has ${expected}, ${file} has ${version}`,
      )
    }
  }

  const bindingJsFile = `${component.nodeBindingDir}/binding.js`
  const bindingJs = readText(bindingJsFile)
  const checkMatches = [...bindingJs.matchAll(/bindingPackageVersion !== '([^']+)'/g)]
  if (checkMatches.length === 0) {
    throw new Error(`${bindingJsFile}: expected at least 1 bindingPackageVersion check`)
  }
  for (const match of checkMatches) {
    if (match[1] !== expected) {
      throw new Error(`${bindingJsFile}: expected version check '${expected}', found '${match[1]}'`)
    }
  }
  const expectedMsgMatches = [...bindingJs.matchAll(/expected (\d+\.\d+\.\d+) but/g)]
  if (expectedMsgMatches.length === 0) {
    throw new Error(`${bindingJsFile}: expected at least 1 version mismatch message`)
  }
  for (const match of expectedMsgMatches) {
    if (match[1] !== expected) {
      throw new Error(`${bindingJsFile}: expected mismatch message for ${expected}, found ${match[1]}`)
    }
  }

  return expected
}

export function bumpSemver(version, bump) {
  const match = SEMVER_RE.exec(version)
  if (!match) {
    throw new Error(`Invalid semver version: ${version}`)
  }
  const [major, minor, patch] = match.slice(1).map(Number)
  switch (bump) {
    case 'major':
      return `${major + 1}.0.0`
    case 'minor':
      return `${major}.${minor + 1}.0`
    case 'patch':
      return `${major}.${minor}.${patch + 1}`
    default:
      throw new Error(`Invalid bump type: ${bump}`)
  }
}

export function parseChangeset(file, rawContent, validComponents) {
  const content = rawContent.replace(/^\uFEFF/, '').replace(/\r\n/g, '\n')
  if (!content.startsWith('---\n')) {
    throw new Error(`${file}: changeset must start with '---' YAML frontmatter`)
  }

  const endIndex = content.indexOf('\n---', 3)
  if (endIndex === -1) {
    throw new Error(`${file}: missing closing '---' for YAML frontmatter`)
  }
  const afterDelimiter = content.slice(endIndex + 4)
  if (afterDelimiter.length > 0 && !afterDelimiter.startsWith('\n')) {
    throw new Error(`${file}: closing '---' must be on its own line`)
  }

  const frontmatter = endIndex === 3 ? '' : content.slice(4, endIndex)
  const body = afterDelimiter.trim()
  const bumps = new Map()
  const validList = [...validComponents.keys()].sort().join(', ')

  for (const rawLine of frontmatter.split('\n')) {
    const line = rawLine.trim()
    if (!line || line.startsWith('#')) {
      continue
    }
    const match = /^(?:'([^']+)'|"([^"]+)"|([^:\s]+))\s*:\s*(?:'([^']+)'|"([^"]+)"|([^\s#]+))\s*(?:#.*)?$/.exec(line)
    if (!match) {
      throw new Error(`${file}: invalid frontmatter line: ${JSON.stringify(rawLine)}`)
    }
    const component = match[1] ?? match[2] ?? match[3]
    const bump = match[4] ?? match[5] ?? match[6]
    if (!validComponents.has(component)) {
      throw new Error(`${file}: unknown component '${component}' (valid components: ${validList})`)
    }
    if (!Object.hasOwn(BUMP_RANK, bump)) {
      throw new Error(`${file}: invalid bump '${bump}' for '${component}' (expected major, minor, or patch)`)
    }
    if (bumps.has(component)) {
      throw new Error(`${file}: duplicate component '${component}' in frontmatter`)
    }
    bumps.set(component, bump)
  }

  if (bumps.size === 0) {
    throw new Error(`${file}: frontmatter must list at least one component`)
  }
  if (!body) {
    throw new Error(`${file}: changeset must include a non-empty summary after the frontmatter`)
  }

  return { file, bumps, summary: body }
}

export function readChangesets(root, components) {
  const dir = join(root, '.changeset')
  if (!existsSync(dir)) {
    return []
  }

  const entries = readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))
  const changesets = []

  for (const entry of entries) {
    if (entry.name === 'README.md') {
      continue
    }
    const relPath = `.changeset/${entry.name}`
    if (!entry.isFile()) {
      throw new Error(`${relPath}: unexpected non-file entry in .changeset/`)
    }
    if (!entry.name.endsWith('.md')) {
      throw new Error(`${relPath}: changeset files must have a .md extension`)
    }
    const content = readFileSync(join(dir, entry.name), 'utf8')
    changesets.push(parseChangeset(relPath, content, components))
  }

  return changesets
}

export function planRelease(root = DEFAULT_ROOT) {
  const components = discoverComponents(root)
  const currentVersions = new Map()
  for (const [name, component] of components) {
    currentVersions.set(name, readComponentVersion(root, component))
  }

  const changesets = readChangesets(root, components)
  const highestBump = new Map()

  for (const changeset of changesets) {
    for (const [component, bump] of changeset.bumps) {
      const prev = highestBump.get(component)
      if (!prev || BUMP_RANK[bump] > BUMP_RANK[prev]) {
        highestBump.set(component, bump)
      }
    }
  }

  const releases = [...highestBump.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([name, bump]) => {
      const component = components.get(name)
      const previous = currentVersions.get(name)
      const version = bumpSemver(previous, bump)
      return {
        component: name,
        kind: component.kind,
        previous,
        version,
        bump,
        tag: `${name}@v${version}`,
      }
    })

  return { components, currentVersions, changesets, releases }
}

function replaceInFile(root, relPath, replacements) {
  const fullPath = join(root, relPath)
  let text = readFileSync(fullPath, 'utf8')
  for (const [pattern, replacement, count] of replacements) {
    const global = new RegExp(pattern.source, pattern.flags.replace('g', '') + 'g')
    const matches = text.match(global)?.length ?? 0
    if (count === undefined ? matches === 0 : matches !== count) {
      throw new Error(`${relPath}: expected ${count ?? 'at least 1'} match(es) of ${pattern}, found ${matches}`)
    }
    text = text.replace(pattern, replacement)
  }
  writeFileSync(fullPath, text)
}

function updateCargoPackageVersion(root, relPath, previous, version) {
  const old = escapeRegExp(previous)
  replaceInFile(root, relPath, [
    [new RegExp(`^(\\[package\\]\\r?\\n(?:(?!\\[)[^\\n]*\\n)*?version = ")${old}(")`, 'm'), `$1${version}$2`, 1],
  ])
}

function updatePackageJsonVersion(root, relPath, previous, version) {
  const old = escapeRegExp(previous)
  replaceInFile(root, relPath, [
    [new RegExp(`^(  "version": ")${old}(")`, 'm'), `$1${version}$2`, 1],
  ])
}

export function applyRelease(root, plan) {
  const updatedFiles = []
  for (const release of plan.releases) {
    const component = plan.components.get(release.component)
    const old = escapeRegExp(release.previous)

    if (component.kind === 'js-package') {
      const pkgFile = `${component.packageDir}/package.json`
      updatePackageJsonVersion(root, pkgFile, release.previous, release.version)
      updatedFiles.push(pkgFile)
      continue
    }

    const nodePkgFile = `${component.nodeBindingDir}/package.json`
    const bindingJsFile = `${component.nodeBindingDir}/binding.js`
    const nodeCargoFile = `${component.nodeBindingDir}/Cargo.toml`
    const pythonCargoFile = `${component.pythonBindingDir}/Cargo.toml`

    updatePackageJsonVersion(root, nodePkgFile, release.previous, release.version)
    replaceInFile(root, bindingJsFile, [
      [new RegExp(`bindingPackageVersion !== '${old}'`, 'g'), `bindingPackageVersion !== '${release.version}'`],
      [new RegExp(`expected ${old} but`, 'g'), `expected ${release.version} but`],
    ])
    const remainingBindingJs = readFileSync(join(root, bindingJsFile), 'utf8')
    if (
      remainingBindingJs.includes(`bindingPackageVersion !== '${release.previous}'`) ||
      remainingBindingJs.includes(`expected ${release.previous} but`)
    ) {
      throw new Error(`${bindingJsFile}: the old version ${release.previous} remains`)
    }

    updateCargoPackageVersion(root, nodeCargoFile, release.previous, release.version)
    updateCargoPackageVersion(root, pythonCargoFile, release.previous, release.version)
    updatedFiles.push(nodePkgFile, bindingJsFile, nodeCargoFile, pythonCargoFile)

    if (component.crateDir) {
      const crateCargoFile = `${component.crateDir}/Cargo.toml`
      updateCargoPackageVersion(root, crateCargoFile, release.previous, release.version)
      updatedFiles.push(crateCargoFile)
    }
  }

  for (const changeset of plan.changesets) {
    unlinkSync(join(root, changeset.file))
  }

  return updatedFiles
}

export function formatCommitMessage(releases) {
  if (releases.length === 0) {
    throw new Error('Cannot format a release commit message with no releases')
  }
  const tags = releases.map((r) => r.tag)
  const listSubject = `chore: release ${tags.join(', ')}`
  const subject = listSubject.length <= 72 ? listSubject : `chore: release ${tags.length} components`
  const listLines = releases.map((r) => `- ${r.tag} (${r.previous} -> ${r.version}, ${r.bump})`)
  const trailerLines = tags.map((tag) => `${RELEASE_TAG_TRAILER}: ${tag}`)

  return [
    subject,
    '',
    'Release components from changesets:',
    ...listLines,
    '',
    'The Release workflow made this commit.',
    '',
    ...trailerLines,
    '',
  ].join('\n')
}

export function parseReleaseTagTrailers(commitMessage) {
  const normalized = commitMessage.replace(/\r\n/g, '\n').trim()
  if (!normalized) {
    return []
  }
  const paragraphs = normalized.split(/\n{2,}/)
  const lastParagraph = paragraphs.at(-1) ?? ''
  const tags = []
  const seen = new Set()

  for (const rawLine of lastParagraph.split('\n')) {
    const match = new RegExp(`^${RELEASE_TAG_TRAILER}:\\s*(\\S+)\\s*$`).exec(rawLine)
    if (!match) {
      continue
    }
    const tag = match[1]
    const parsed = TAG_RE.exec(tag)
    if (!parsed) {
      throw new Error(`Invalid ${RELEASE_TAG_TRAILER} trailer value: ${tag}`)
    }
    const [, component, version] = parsed
    if (seen.has(component)) {
      throw new Error(`Duplicate ${RELEASE_TAG_TRAILER} trailer for component '${component}'`)
    }
    seen.add(component)
    tags.push({ component, version, tag })
  }

  return tags
}

function runGit(root, args, { allowAuth = false } = {}) {
  const fullArgs = []
  if (allowAuth && process.env.GIT_AUTH_TOKEN) {
    const auth = Buffer.from(`x-access-token:${process.env.GIT_AUTH_TOKEN}`).toString('base64')
    fullArgs.push('-c', `http.https://github.com/.extraheader=AUTHORIZATION: basic ${auth}`)
  }
  fullArgs.push(...args)
  return execFileSync('git', fullArgs, {
    cwd: root,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  })
}

export function getRemoteTags(root, remote = 'origin') {
  const output = runGit(root, ['ls-remote', '--tags', remote], { allowAuth: true })
  const tags = new Map()
  const peeled = new Map()

  for (const rawLine of output.split('\n')) {
    const line = rawLine.trim()
    if (!line) {
      continue
    }
    const [sha, ref] = line.split(/\s+/)
    if (!ref?.startsWith('refs/tags/')) {
      continue
    }
    const name = ref.slice('refs/tags/'.length)
    if (name.endsWith('^{}')) {
      peeled.set(name.slice(0, -3), sha)
    } else {
      tags.set(name, sha)
    }
  }

  for (const [name, sha] of peeled) {
    tags.set(name, sha)
  }

  return tags
}

export function findLatestReleaseCommit(root) {
  const output = runGit(root, [
    'log',
    '--first-parent',
    '--extended-regexp',
    `--grep=^${RELEASE_TAG_TRAILER}:[[:space:]]*[a-z][a-z0-9-]*@v[0-9]+\\.[0-9]+\\.[0-9]+[[:space:]]*$`,
    '--format=%H%x1f%B%x1e',
  ])
  for (const record of output.split('\x1e')) {
    const trimmed = record.trim()
    if (!trimmed) {
      continue
    }
    const sepIndex = trimmed.indexOf('\x1f')
    if (sepIndex === -1) {
      continue
    }
    const sha = trimmed.slice(0, sepIndex).trim()
    const message = trimmed.slice(sepIndex + 1)
    const tags = parseReleaseTagTrailers(message)
    if (tags.length > 0) {
      return { sha, tags }
    }
  }
  return null
}

function readFileAtCommit(root, sha, relPath) {
  return runGit(root, ['show', `${sha}:${relPath}`])
}

export function verifyReleaseCommitVersions(root, sha, releaseTags, components) {
  const readText = (relPath) => readFileAtCommit(root, sha, relPath)
  for (const entry of releaseTags) {
    const component = components.get(entry.component)
    if (!component) {
      throw new Error(`Release commit ${sha} references unknown component '${entry.component}'`)
    }
    const actualVersion = readComponentVersion(root, component, readText)
    if (actualVersion !== entry.version) {
      throw new Error(
        `Release commit ${sha} lists ${entry.tag}, but manifests for '${entry.component}' are at version ${actualVersion}`,
      )
    }
  }
}

export function planPublish(root = DEFAULT_ROOT, { dryRun = false, remote = 'origin' } = {}) {
  const components = discoverComponents(root)

  if (dryRun) {
    for (const [, component] of components) {
      readComponentVersion(root, component)
    }
    const jsPackages = [...components.values()]
      .filter((c) => c.kind === 'js-package')
      .map((c) => c.name)
      .sort()
    const families = [...components.values()]
      .filter((c) => c.kind === 'family')
      .map((c) => c.name)
      .sort()
    return {
      publish: false,
      reason: 'dry-run',
      checkoutRef: '',
      releaseSha: '',
      jsPackages,
      nodeBindings: families,
      pythonBindings: families,
      hasJsPackages: jsPackages.length > 0,
      hasNodeBindings: families.length > 0,
      hasNode: jsPackages.length > 0 || families.length > 0,
      hasPython: families.length > 0,
      tags: [],
    }
  }

  const releaseCommit = findLatestReleaseCommit(root)
  if (!releaseCommit) {
    return {
      publish: false,
      reason: 'no-release-commit',
      checkoutRef: '',
      releaseSha: '',
      jsPackages: [],
      nodeBindings: [],
      pythonBindings: [],
      hasJsPackages: false,
      hasNodeBindings: false,
      hasNode: false,
      hasPython: false,
      tags: [],
    }
  }

  const remoteTags = getRemoteTags(root, remote)
  const untagged = []
  for (const entry of releaseCommit.tags) {
    const existingSha = remoteTags.get(entry.tag)
    if (!existingSha) {
      untagged.push(entry)
    } else if (existingSha !== releaseCommit.sha) {
      throw new Error(
        `Tag ${entry.tag} already exists on ${remote} at ${existingSha}, expected release commit ${releaseCommit.sha}`,
      )
    }
  }

  if (untagged.length === 0) {
    return {
      publish: false,
      reason: 'already-tagged',
      checkoutRef: '',
      releaseSha: releaseCommit.sha,
      jsPackages: [],
      nodeBindings: [],
      pythonBindings: [],
      hasJsPackages: false,
      hasNodeBindings: false,
      hasNode: false,
      hasPython: false,
      tags: releaseCommit.tags.map((t) => t.tag),
    }
  }

  verifyReleaseCommitVersions(root, releaseCommit.sha, releaseCommit.tags, components)

  const jsPackages = []
  const nodeBindings = []
  const pythonBindings = []

  for (const entry of releaseCommit.tags) {
    const component = components.get(entry.component)
    if (component.kind === 'js-package') {
      jsPackages.push(component.name)
    } else {
      nodeBindings.push(component.name)
      pythonBindings.push(component.name)
    }
  }

  jsPackages.sort()
  nodeBindings.sort()
  pythonBindings.sort()

  return {
    publish: true,
    reason: 'pending-release',
    checkoutRef: releaseCommit.sha,
    releaseSha: releaseCommit.sha,
    jsPackages,
    nodeBindings,
    pythonBindings,
    hasJsPackages: jsPackages.length > 0,
    hasNodeBindings: nodeBindings.length > 0,
    hasNode: jsPackages.length > 0 || nodeBindings.length > 0,
    hasPython: pythonBindings.length > 0,
    tags: releaseCommit.tags.map((t) => t.tag),
  }
}

export function checkNoPendingUntaggedRelease(root, remote = 'origin') {
  const releaseCommit = findLatestReleaseCommit(root)
  if (!releaseCommit) {
    return
  }
  const remoteTags = getRemoteTags(root, remote)
  const missing = releaseCommit.tags.filter((t) => !remoteTags.has(t.tag)).map((t) => t.tag)
  if (missing.length > 0) {
    throw new Error(
      `Release commit ${releaseCommit.sha} still has untagged releases (${missing.join(', ')}). ` +
        'Run the Publish workflow on main to finish publishing it before creating a new release.',
    )
  }
}

function writeGithubOutput(entries) {
  if (!process.env.GITHUB_OUTPUT) {
    return
  }
  const lines = Object.entries(entries).map(([key, value]) => `${key}=${value}`)
  appendFileSync(process.env.GITHUB_OUTPUT, lines.join('\n') + '\n')
}

function writeStepSummary(markdown) {
  if (!process.env.GITHUB_STEP_SUMMARY) {
    return
  }
  appendFileSync(process.env.GITHUB_STEP_SUMMARY, markdown.trimEnd() + '\n')
}

function parseArgs(argv) {
  const command = argv[0]
  const flags = {
    checkRemoteTags: false,
    dryRun: false,
    commitMessageFile: null,
  }
  for (let i = 1; i < argv.length; i++) {
    const arg = argv[i]
    if (arg === '--check-remote-tags') {
      flags.checkRemoteTags = true
    } else if (arg === '--dry-run') {
      flags.dryRun = true
    } else if (arg === '--commit-message-file') {
      flags.commitMessageFile = argv[++i]
      if (!flags.commitMessageFile) {
        throw new Error('--commit-message-file requires a path')
      }
    } else {
      throw new Error(`Unknown argument: ${arg}`)
    }
  }
  return { command, flags }
}

function main() {
  const { command, flags } = parseArgs(process.argv.slice(2))

  if (command === 'check') {
    const plan = planRelease(DEFAULT_ROOT)
    console.log(`Validated ${plan.components.size} components and ${plan.changesets.length} changeset(s).`)
    if (plan.releases.length === 0) {
      console.log('No pending changesets.')
    } else {
      for (const r of plan.releases) {
        console.log(`- ${r.tag} (${r.previous} -> ${r.version}, ${r.bump})`)
      }
    }
    return
  }

  if (command === 'prepare') {
    const plan = planRelease(DEFAULT_ROOT)
    if (plan.releases.length === 0) {
      console.log('No pending changesets. Nothing to release.')
      writeGithubOutput({
        has_releases: 'false',
        needs_cargo_update: 'false',
        tags: '',
        components: '',
      })
      writeStepSummary('No pending changesets. Nothing was released.')
      return
    }

    if (flags.checkRemoteTags) {
      checkNoPendingUntaggedRelease(DEFAULT_ROOT)
      const remoteTags = getRemoteTags(DEFAULT_ROOT)
      for (const r of plan.releases) {
        if (remoteTags.has(r.tag)) {
          throw new Error(`The tag ${r.tag} already exists on origin`)
        }
      }
    }

    const updatedFiles = applyRelease(DEFAULT_ROOT, plan)
    const commitMessage = formatCommitMessage(plan.releases)
    if (flags.commitMessageFile) {
      writeFileSync(flags.commitMessageFile, commitMessage)
    }

    const needsCargoUpdate = plan.releases.some((r) => r.kind === 'family')
    const tags = plan.releases.map((r) => r.tag)
    const componentNames = plan.releases.map((r) => r.component)

    console.log(`Prepared release for ${plan.releases.length} component(s):`)
    for (const r of plan.releases) {
      console.log(`- ${r.tag} (${r.previous} -> ${r.version}, ${r.bump})`)
    }
    console.log(`Updated ${updatedFiles.length} manifest file(s) and removed ${plan.changesets.length} changeset(s).`)

    writeGithubOutput({
      has_releases: 'true',
      needs_cargo_update: String(needsCargoUpdate),
      tags: tags.join(' '),
      components: componentNames.join(' '),
    })
    writeStepSummary(
      [
        '## Planned release',
        '',
        ...plan.releases.map((r) => `- \`${r.tag}\` (${r.previous} -> ${r.version}, ${r.bump})`),
      ].join('\n'),
    )
    return
  }

  if (command === 'plan-publish') {
    const plan = planPublish(DEFAULT_ROOT, { dryRun: flags.dryRun })
    writeGithubOutput({
      publish: String(plan.publish),
      checkout_ref: plan.checkoutRef,
      release_sha: plan.releaseSha,
      js_packages: plan.jsPackages.join(' '),
      node_bindings: plan.nodeBindings.join(' '),
      python_bindings: plan.pythonBindings.join(' '),
      has_js_packages: String(plan.hasJsPackages),
      has_node_bindings: String(plan.hasNodeBindings),
      has_node: String(plan.hasNode),
      has_python: String(plan.hasPython),
      tags: plan.tags.join(' '),
    })

    if (plan.reason === 'dry-run') {
      console.log(
        `Dry-run publish plan: js=[${plan.jsPackages.join(', ')}] node=[${plan.nodeBindings.join(', ')}] python=[${plan.pythonBindings.join(', ')}]`,
      )
      writeStepSummary('Dry run: building and packing all components without publishing or tagging.')
    } else if (plan.reason === 'no-release-commit') {
      console.log('No release commit found on main. Nothing to publish.')
      writeStepSummary('No release commit found on `main`. Nothing was published.')
    } else if (plan.reason === 'already-tagged') {
      console.log(`Release commit ${plan.releaseSha} is already tagged (${plan.tags.join(', ')}). Nothing to publish.`)
      writeStepSummary(
        `Release commit \`${plan.releaseSha}\` is already tagged (${plan.tags.map((t) => `\`${t}\``).join(', ')}). Nothing was published.`,
      )
    } else {
      console.log(`Publishing release commit ${plan.releaseSha}: ${plan.tags.join(', ')}`)
      writeStepSummary(
        [
          `## Publishing release \`${plan.releaseSha.slice(0, 7)}\``,
          '',
          ...plan.tags.map((t) => `- \`${t}\``),
        ].join('\n'),
      )
    }
    return
  }

  console.error(
    'Usage:\n' +
      '  node .github/scripts/release.mjs check\n' +
      '  node .github/scripts/release.mjs prepare [--check-remote-tags] [--commit-message-file <path>]\n' +
      '  node .github/scripts/release.mjs plan-publish [--dry-run]',
  )
  process.exit(1)
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    main()
  } catch (error) {
    console.error(`Error: ${error.message}`)
    process.exit(1)
  }
}
