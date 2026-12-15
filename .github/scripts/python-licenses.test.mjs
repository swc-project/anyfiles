// Each Python build needs its own license file relative to pyproject.toml, and
// check-python-licenses.py must find the license files in the built packages.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { describe, test } from 'node:test'

const root = resolve(import.meta.dirname, '../..')
const bindings = join(root, 'bindings/python')
const license = readFileSync(join(root, 'LICENSE'))

for (const entry of readdirSync(bindings, { withFileTypes: true })) {
  if (entry.isDirectory()) {
    test(`${entry.name} ships a copy of the repository LICENSE`, () => {
      assert.deepEqual(readFileSync(join(bindings, entry.name, 'LICENSE')), license)
    })
    test(`${entry.name} lists THIRD_PARTY_LICENSES.md in license-files`, () => {
      const pyproject = readFileSync(join(bindings, entry.name, 'pyproject.toml'), 'utf8')
      assert.match(/^license-files\s*=\s*\[([^\]]*)\]/m.exec(pyproject)?.[1] ?? '', /"THIRD_PARTY_LICENSES\.md"/)
    })
  }
}

// Writes a wheel or an sdist with the given license files, from the files of
// the repository, and returns the path. The content of the license file named
// `changed` is replaced.
const BUILD = `
import io, sys, tarfile, zipfile
from pathlib import Path
out, kind, name, files, changed = sys.argv[1:6]
root = Path(sys.argv[6])
files = [f for f in files.split(",") if f]
sources = {
    "LICENSE": root / "LICENSE",
    "THIRD_PARTY_NOTICES.md": root / "crates" / name.replace("-", "_") / "THIRD_PARTY_NOTICES.md",
    "THIRD_PARTY_LICENSES.md": root / "bindings" / "python" / name.removeprefix("anyfiles-") / "THIRD_PARTY_LICENSES.md",
}
metadata = "Metadata-Version: 2.4\\nName: %s\\nVersion: 0.1.0\\nLicense-Expression: Apache-2.0\\n" % name
metadata += "".join("License-File: %s\\n" % f for f in files)
content = {f: sources[f].read_bytes() for f in files}
if changed:
    content[changed] = b"changed\\n"
dist = name.replace("-", "_")
if kind == "wheel":
    path = Path(out) / ("%s-0.1.0-py3-none-any.whl" % dist)
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("%s-0.1.0.dist-info/METADATA" % dist, metadata)
        for f, data in content.items():
            z.writestr("%s-0.1.0.dist-info/licenses/%s" % (dist, f), data)
else:
    path = Path(out) / ("%s-0.1.0.tar.gz" % dist)
    with tarfile.open(path, "w:gz") as t:
        for f, data in [("PKG-INFO", metadata.encode()), *content.items()]:
            info = tarfile.TarInfo("%s-0.1.0/%s" % (dist, f))
            info.size = len(data)
            t.addfile(info, io.BytesIO(data))
print(path)
`

function check(kind, name, files, changed = '') {
  const dir = mkdtempSync(join(process.env.RUNNER_TEMP ?? tmpdir(), 'python-licenses-'))
  try {
    const build = spawnSync('python3', ['-I', '-c', BUILD, dir, kind, name, files.join(','), changed, root], { encoding: 'utf8' })
    assert.equal(build.status, 0, build.stderr)
    const run = spawnSync('python3', ['-I', join(root, '.github/scripts/check-python-licenses.py'), build.stdout.trim()], { encoding: 'utf8' })
    return { ok: run.status === 0, stderr: run.stderr }
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

describe('check-python-licenses.py', () => {
  const families = readdirSync(bindings, { withFileTypes: true }).filter((e) => e.isDirectory()).map((e) => e.name)
  for (const family of families) {
    const name = family === 'anyfiles' ? 'anyfiles' : `anyfiles-${family}`
    const files = ['LICENSE', 'THIRD_PARTY_LICENSES.md']
    if (existsSync(join(root, 'crates', name.replace('-', '_'), 'THIRD_PARTY_NOTICES.md'))) files.push('THIRD_PARTY_NOTICES.md')
    for (const kind of ['wheel', 'sdist']) {
      test(`accepts the ${kind} of ${name} with ${files.join(', ')}`, () => {
        const result = check(kind, name, files)
        assert.ok(result.ok, result.stderr)
      })
      for (const file of files) {
        test(`rejects the ${kind} of ${name} without ${file}`, () => {
          assert.match(check(kind, name, files.filter((f) => f !== file)).stderr, new RegExp(`missing License-File: ${file}`))
        })
        test(`rejects the ${kind} of ${name} with a changed ${file}`, () => {
          assert.match(check(kind, name, files, file).stderr, new RegExp(`packaged ${file} differs`))
        })
      }
    }
  }
})
