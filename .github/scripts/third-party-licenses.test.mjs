import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { describe, it } from 'node:test'

import { FILE_NAME, bindings, render } from './third-party-licenses.mjs'

const root = resolve(import.meta.dirname, '../..')

const MIT = (holder) => `Copyright (c) ${holder}\r\n\r\nPermission is hereby granted, free of charge.  \r\n`

// The shape of `cargo about generate --format json`, with the fields that
// render() reads.
function about(licenses, crates) {
  const pkg = (name, version, license, repository) => ({ name, version, license, repository })
  return {
    crates: crates.map(([name, version, license, repository]) => ({ package: pkg(name, version, license, repository), license })),
    licenses: licenses.map(([id, name, text, users]) => ({
      id,
      name,
      text,
      used_by: users.map(([crate, version]) => ({ crate: { name: crate, version } })),
    })),
  }
}

describe('render', () => {
  const input = about(
    [
      ['MIT', 'MIT License', MIT('2020 B'), [['b', '1.0.0']]],
      ['IJG', 'Independent JPEG Group License', 'IJG terms ``` with a fence\n', [['b', '1.0.0']]],
      ['MIT', 'MIT License', MIT('2019 A'), [['a', '0.1.0']]],
    ],
    [
      ['b', '1.0.0', '(MIT OR Apache-2.0) AND IJG', 'https://example.com/b'],
      ['a', '0.1.0', 'MIT OR Apache-2.0', null],
    ],
  )

  it('lists the crates and the license texts in a stable order', () => {
    const text = render(input, { kind: 'node', name: '@swc/anyfiles-x' })
    assert.match(text, /platform packages of `@swc\/anyfiles-x`/)
    assert.match(text, /\| a \| 0\.1\.0 \| MIT OR Apache-2\.0 \| MIT \|\n\| \[b\]\(https:\/\/example\.com\/b\) \| 1\.0\.0 \| \(MIT OR Apache-2\.0\) AND IJG \| IJG AND MIT \|/)
    const order = ['### Independent JPEG Group License (IJG)', 'Used by a 0.1.0.', 'Used by b 1.0.0.\n\n```text\nCopyright (c) 2020 B']
    const positions = order.map((s) => text.indexOf(s))
    assert.ok(positions.every((p, i) => p >= 0 && (i === 0 || p > positions[i - 1])), positions.join(' '))
    assert.equal(render(structuredClone(input), { kind: 'node', name: '@swc/anyfiles-x' }), text)
  })

  it('keeps each text, with LF line ends and without trailing spaces', () => {
    const text = render(input, { kind: 'python', name: 'anyfiles-x' })
    assert.match(text, /wheels of `anyfiles-x`/)
    assert.match(text, /```text\nCopyright \(c\) 2019 A\n\nPermission is hereby granted, free of charge\.\n```/)
    assert.ok(!text.includes('\r'))
  })

  it('uses a longer fence than the backticks in a text', () => {
    assert.match(render(input, { kind: 'node', name: 'x' }), /\n````text\nIJG terms ``` with a fence\n````\n/)
  })

  it('gives the statement that the IJG license requires', () => {
    assert.match(render(input, { kind: 'node', name: 'x' }), /This software is based in part on the work of the Independent JPEG Group\./)
  })

  it('rejects a license text without a copyright notice', () => {
    const generic = about([['MIT', 'MIT License', 'Copyright (c) <year> <copyright holders>\n', [['a', '0.1.0']]]], [['a', '0.1.0', 'MIT', null]])
    assert.throws(() => render(generic, { kind: 'node', name: 'x' }), /a 0\.1\.0: the MIT text has no copyright notice/)
  })

  it('rejects a crate without a license text', () => {
    const missing = about([['MIT', 'MIT License', MIT('A'), [['a', '0.1.0']]]], [['a', '0.1.0', 'MIT', null], ['c', '2.0.0', 'MIT', null]])
    assert.throws(() => render(missing, { kind: 'node', name: 'x' }), /c 2\.0\.0: no license text/)
  })
})

describe('the committed files', () => {
  const list = bindings(root)

  it('cover every binding', () => {
    assert.equal(list.length, 16)
  })

  for (const { kind, dir, name } of list) {
    it(`${dir}/${FILE_NAME} belongs to ${name}`, () => {
      const file = join(root, dir, FILE_NAME)
      assert.ok(existsSync(file), `run node .github/scripts/third-party-licenses.mjs to write ${dir}/${FILE_NAME}`)
      const text = readFileSync(file, 'utf8')
      assert.ok(text.includes(kind === 'node' ? `platform packages of \`${name}\`` : `wheels of \`${name}\``))
      assert.match(text, /\| \[mimalloc\]\(https:\/\/github\.com\/microsoft\/mimalloc\) \| [\d.]+ \| MIT \| MIT \|/)
    })
  }
})
