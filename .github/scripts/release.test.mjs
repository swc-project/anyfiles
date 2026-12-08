import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { describe, it } from 'node:test'

import {
  applyRelease,
  bumpSemver,
  checkNoPendingUntaggedRelease,
  discoverComponents,
  formatCommitMessage,
  parseChangeset,
  parseReleaseTagTrailers,
  planPublish,
  planRelease,
} from './release.mjs'

function writeFixtureFile(root, relPath, content) {
  const fullPath = join(root, relPath)
  mkdirSync(join(fullPath, '..'), { recursive: true })
  writeFileSync(fullPath, content)
}

function createFixtureWorkspace({ families = ['anyfiles', 'audio', 'image'], utilsVersion = '0.2.1' } = {}) {
  const root = mkdtempSync(join(tmpdir(), 'anyfiles-release-test-'))
  for (const family of families) {
    const version = '0.2.4'
    writeFixtureFile(
      root,
      `bindings/node/${family}/package.json`,
      JSON.stringify({ name: family === 'anyfiles' ? '@swc/anyfiles' : `@swc/anyfiles-${family}`, version }, null, 2) +
        '\n',
    )
    writeFixtureFile(
      root,
      `bindings/node/${family}/binding.js`,
      [
        `if (bindingPackageVersion !== '${version}') {`,
        `  throw new Error(\`Native binding package version mismatch, expected ${version} but got \${bindingPackageVersion}\`)`,
        '}',
        '',
      ].join('\n'),
    )
    writeFixtureFile(
      root,
      `bindings/node/${family}/Cargo.toml`,
      `[package]\nname = "anyfiles_${family}_node"\nversion = "${version}"\n`,
    )
    writeFixtureFile(
      root,
      `bindings/python/${family}/Cargo.toml`,
      `[package]\nname = "anyfiles_${family}_python"\nversion = "${version}"\n`,
    )
    const crateDir = family === 'anyfiles' ? 'crates/anyfiles' : `crates/anyfiles_${family}`
    writeFixtureFile(
      root,
      `${crateDir}/Cargo.toml`,
      `[package]\nname = "${family === 'anyfiles' ? 'anyfiles' : `anyfiles_${family}`}"\nversion = "${version}"\n`,
    )
  }

  writeFixtureFile(
    root,
    'packages/utils/package.json',
    JSON.stringify({ name: '@swc/anyfiles-utils', version: utilsVersion }, null, 2) + '\n',
  )
  writeFixtureFile(root, '.changeset/README.md', '# Changesets\n')
  return root
}

function git(cwd, args) {
  return execFileSync('git', args, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim()
}

function initGitWithOrigin(root) {
  const bareOrigin = mkdtempSync(join(tmpdir(), 'anyfiles-release-origin-'))
  git(bareOrigin, ['init', '--bare', '-b', 'main'])
  git(root, ['init', '-b', 'main'])
  git(root, ['config', 'user.name', 'Test User'])
  git(root, ['config', 'user.email', 'test@example.com'])
  git(root, ['remote', 'add', 'origin', bareOrigin])
  git(root, ['add', '-A'])
  git(root, ['commit', '-m', 'chore: initial fixture'])
  git(root, ['push', '-u', 'origin', 'main'])
  return bareOrigin
}

describe('bumpSemver', () => {
  it('calculates major, minor, and patch bumps', () => {
    assert.equal(bumpSemver('0.2.4', 'patch'), '0.2.5')
    assert.equal(bumpSemver('0.2.4', 'minor'), '0.3.0')
    assert.equal(bumpSemver('0.2.4', 'major'), '1.0.0')
  })
})

describe('parseChangeset', () => {
  const validComponents = new Map([
    ['anyfiles', { name: 'anyfiles' }],
    ['audio', { name: 'audio' }],
    ['image', { name: 'image' }],
    ['utils', { name: 'utils' }],
  ])

  it('parses valid frontmatter with comments, quotes, and CRLF', () => {
    const parsed = parseChangeset(
      '.changeset/test.md',
      '---\r\n# comment\r\nimage: minor\r\n"audio": \'patch\'\r\n---\r\n\r\nImprove image and audio.\r\n',
      validComponents,
    )
    assert.deepEqual([...parsed.bumps.entries()], [
      ['image', 'minor'],
      ['audio', 'patch'],
    ])
    assert.equal(parsed.summary, 'Improve image and audio.')
  })

  it('rejects unknown components, bad bump levels, duplicates, and empty bodies', () => {
    assert.throws(
      () => parseChangeset('.changeset/bad.md', '---\nimages: patch\n---\n\nFix bug.\n', validComponents),
      /unknown component 'images'/,
    )
    assert.throws(
      () => parseChangeset('.changeset/bad.md', '---\nimage: feature\n---\n\nAdd thing.\n', validComponents),
      /invalid bump 'feature'/,
    )
    assert.throws(
      () =>
        parseChangeset('.changeset/bad.md', '---\nimage: patch\nimage: minor\n---\n\nDuplicate.\n', validComponents),
      /duplicate component 'image'/,
    )
    assert.throws(
      () => parseChangeset('.changeset/bad.md', '---\nimage: patch\n---\n\n   \n', validComponents),
      /non-empty summary/,
    )
    assert.throws(
      () => parseChangeset('.changeset/bad.md', '---\n---\n\nNo components.\n', validComponents),
      /at least one component/,
    )
  })
})

describe('planRelease and applyRelease', () => {
  it('aggregates highest bump per component and updates only changed components', () => {
    const root = createFixtureWorkspace()
    try {
      writeFixtureFile(root, '.changeset/one.md', '---\nimage: patch\naudio: patch\n---\n\nFix bugs.\n')
      writeFixtureFile(root, '.changeset/two.md', '---\nimage: minor\nutils: patch\n---\n\nAdd image feature.\n')

      const plan = planRelease(root)
      assert.deepEqual(
        plan.releases.map((r) => [r.component, r.bump, r.tag]),
        [
          ['audio', 'patch', 'audio@v0.2.5'],
          ['image', 'minor', 'image@v0.3.0'],
          ['utils', 'patch', 'utils@v0.2.2'],
        ],
      )

      applyRelease(root, plan)

      // Changed family `image` updated across all manifests and binding.js.
      assert.equal(JSON.parse(readFileSync(join(root, 'bindings/node/image/package.json'), 'utf8')).version, '0.3.0')
      assert.match(readFileSync(join(root, 'bindings/node/image/binding.js'), 'utf8'), /!== '0\.3\.0'/)
      assert.match(readFileSync(join(root, 'bindings/node/image/Cargo.toml'), 'utf8'), /version = "0\.3\.0"/)
      assert.match(readFileSync(join(root, 'bindings/python/image/Cargo.toml'), 'utf8'), /version = "0\.3\.0"/)
      assert.match(readFileSync(join(root, 'crates/anyfiles_image/Cargo.toml'), 'utf8'), /version = "0\.3\.0"/)

      // Changed JS package `utils` updated.
      assert.equal(JSON.parse(readFileSync(join(root, 'packages/utils/package.json'), 'utf8')).version, '0.2.2')

      // Unchanged family `anyfiles` untouched.
      assert.equal(JSON.parse(readFileSync(join(root, 'bindings/node/anyfiles/package.json'), 'utf8')).version, '0.2.4')
      assert.match(readFileSync(join(root, 'bindings/python/anyfiles/Cargo.toml'), 'utf8'), /version = "0\.2\.4"/)
      assert.match(readFileSync(join(root, 'crates/anyfiles/Cargo.toml'), 'utf8'), /version = "0\.2\.4"/)

      // Consumed changesets removed, README preserved.
      assert.equal(existsSync(join(root, '.changeset/one.md')), false)
      assert.equal(existsSync(join(root, '.changeset/two.md')), false)
      assert.equal(existsSync(join(root, '.changeset/README.md')), true)

      // Subsequent check validates cleanly with 0 pending changesets.
      const nextPlan = planRelease(root)
      assert.equal(nextPlan.releases.length, 0)
    } finally {
      rmSync(root, { recursive: true, force: true })
    }
  })

  it('formats commit messages with Release-Tag trailers that round-trip', () => {
    const releases = [
      { component: 'audio', kind: 'family', previous: '0.2.4', version: '0.2.5', bump: 'patch', tag: 'audio@v0.2.5' },
      { component: 'image', kind: 'family', previous: '0.2.4', version: '0.3.0', bump: 'minor', tag: 'image@v0.3.0' },
    ]
    const message = formatCommitMessage(releases)
    assert.match(message, /^chore: release audio@v0\.2\.5, image@v0\.3\.0\n/)
    const parsed = parseReleaseTagTrailers(message)
    assert.deepEqual(parsed, [
      { component: 'audio', version: '0.2.5', tag: 'audio@v0.2.5' },
      { component: 'image', version: '0.3.0', tag: 'image@v0.3.0' },
    ])
  })
})

describe('planPublish and tag lifecycle', () => {
  it('plans only changed components from the latest untagged release commit even after newer commits', () => {
    const root = createFixtureWorkspace()
    let bareOrigin
    try {
      bareOrigin = initGitWithOrigin(root)

      writeFixtureFile(root, '.changeset/img.md', '---\nimage: minor\n---\n\nNew image API.\n')
      git(root, ['add', '-A'])
      git(root, ['commit', '-m', 'feat(image): add feature'])

      const relPlan = planRelease(root)
      applyRelease(root, relPlan)
      const commitMsg = formatCommitMessage(relPlan.releases)
      git(root, ['add', '-A'])
      git(root, ['commit', '-m', commitMsg])
      const releaseSha = git(root, ['rev-parse', 'HEAD'])
      git(root, ['push', 'origin', 'main'])

      // A newer unrelated commit lands on main before Publish runs.
      writeFixtureFile(root, 'README.md', '# Docs update\n')
      git(root, ['add', 'README.md'])
      git(root, ['commit', '-m', 'docs: update readme'])
      git(root, ['push', 'origin', 'main'])

      // Preparing another release before the first one is tagged must fail.
      assert.throws(() => checkNoPendingUntaggedRelease(root), /still has untagged releases \(image@v0\.3\.0\)/)

      // planPublish finds the release commit and selects ONLY `image`.
      const pubPlan = planPublish(root)
      assert.equal(pubPlan.publish, true)
      assert.equal(pubPlan.releaseSha, releaseSha)
      assert.equal(pubPlan.checkoutRef, releaseSha)
      assert.deepEqual(pubPlan.jsPackages, [])
      assert.deepEqual(pubPlan.nodeBindings, ['image'])
      assert.deepEqual(pubPlan.pythonBindings, ['image'])
      assert.equal(pubPlan.hasNode, true)
      assert.equal(pubPlan.hasPython, true)
      assert.deepEqual(pubPlan.tags, ['image@v0.3.0'])

      // Once the tag is pushed onto releaseSha, planPublish sees nothing left to publish.
      git(root, ['tag', 'image@v0.3.0', releaseSha])
      git(root, ['push', 'origin', 'refs/tags/image@v0.3.0'])

      const afterTag = planPublish(root)
      assert.equal(afterTag.publish, false)
      assert.equal(afterTag.reason, 'already-tagged')
      assert.doesNotThrow(() => checkNoPendingUntaggedRelease(root))
    } finally {
      rmSync(root, { recursive: true, force: true })
      if (bareOrigin) {
        rmSync(bareOrigin, { recursive: true, force: true })
      }
    }
  })

  it('handles utils-only releases without scheduling native or Python builds', () => {
    const root = createFixtureWorkspace()
    let bareOrigin
    try {
      bareOrigin = initGitWithOrigin(root)

      writeFixtureFile(root, '.changeset/utils-fix.md', '---\nutils: patch\n---\n\nFix helper.\n')
      git(root, ['add', '-A'])
      git(root, ['commit', '-m', 'fix(utils): helper'])

      const relPlan = planRelease(root)
      applyRelease(root, relPlan)
      git(root, ['add', '-A'])
      git(root, ['commit', '-m', formatCommitMessage(relPlan.releases)])
      const releaseSha = git(root, ['rev-parse', 'HEAD'])
      git(root, ['push', 'origin', 'main'])

      const pubPlan = planPublish(root)
      assert.equal(pubPlan.publish, true)
      assert.equal(pubPlan.releaseSha, releaseSha)
      assert.deepEqual(pubPlan.jsPackages, ['utils'])
      assert.deepEqual(pubPlan.nodeBindings, [])
      assert.deepEqual(pubPlan.pythonBindings, [])
      assert.equal(pubPlan.hasJsPackages, true)
      assert.equal(pubPlan.hasNodeBindings, false)
      assert.equal(pubPlan.hasNode, true)
      assert.equal(pubPlan.hasPython, false)
      assert.deepEqual(pubPlan.tags, ['utils@v0.2.2'])
    } finally {
      rmSync(root, { recursive: true, force: true })
      if (bareOrigin) {
        rmSync(bareOrigin, { recursive: true, force: true })
      }
    }
  })

  it('finds a pending release commit beyond 50 newer first-parent commits', () => {
    const root = createFixtureWorkspace()
    let bareOrigin
    try {
      bareOrigin = initGitWithOrigin(root)

      writeFixtureFile(root, '.changeset/audio-fix.md', '---\naudio: patch\n---\n\nFix audio.\n')
      git(root, ['add', '-A'])
      git(root, ['commit', '-m', 'fix(audio): parser'])

      const relPlan = planRelease(root)
      applyRelease(root, relPlan)
      git(root, ['add', '-A'])
      git(root, ['commit', '-m', formatCommitMessage(relPlan.releases)])
      const releaseSha = git(root, ['rev-parse', 'HEAD'])

      for (let i = 1; i <= 55; i++) {
        git(root, ['commit', '--allow-empty', '-m', `chore: follow-up commit ${i}`])
      }
      git(root, ['push', 'origin', 'main'])

      assert.throws(() => checkNoPendingUntaggedRelease(root), /still has untagged releases \(audio@v0\.2\.5\)/)

      const pubPlan = planPublish(root)
      assert.equal(pubPlan.publish, true)
      assert.equal(pubPlan.releaseSha, releaseSha)
      assert.deepEqual(pubPlan.nodeBindings, ['audio'])
      assert.deepEqual(pubPlan.pythonBindings, ['audio'])
      assert.deepEqual(pubPlan.tags, ['audio@v0.2.5'])
    } finally {
      rmSync(root, { recursive: true, force: true })
      if (bareOrigin) {
        rmSync(bareOrigin, { recursive: true, force: true })
      }
    }
  })

  it('discovers all repository components cleanly', () => {
    const components = discoverComponents()
    assert.deepEqual(
      [...components.keys()].sort(),
      ['anyfiles', 'archive', 'audio', 'font', 'image', 'office', 'pdf', 'utils', 'video'],
    )
  })
})
