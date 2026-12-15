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
  }
}

// Writes a wheel or an sdist with the given license files, from the files of
// the repository, and returns the path. `override` replaces the content of the
// last license file.
const BUILD = `
import io, sys, tarfile, zipfile
from pathlib import Path
out, kind, name, files, override = sys.argv[1:6]
root = Path(sys.argv[6])
files = [f for f in files.split(",") if f]
sources = {"LICENSE": root / "LICENSE", "THIRD_PARTY_NOTICES.md": root / "crates" / name.replace("-", "_") / "THIRD_PARTY_NOTICES.md"}
metadata = "Metadata-Version: 2.4\\nName: %s\\nVersion: 0.1.0\\nLicense-Expression: Apache-2.0\\n" % name
metadata += "".join("License-File: %s\\n" % f for f in files)
content = {f: sources[f].read_bytes() for f in files}
if override:
    content[files[-1]] = override.encode()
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

function check(kind, name, files, override = '') {
  const dir = mkdtempSync(join(process.env.RUNNER_TEMP ?? tmpdir(), 'python-licenses-'))
  try {
    const build = spawnSync('python3', ['-I', '-c', BUILD, dir, kind, name, files.join(','), override, root], { encoding: 'utf8' })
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
    const notices = existsSync(join(root, 'crates', name.replace('-', '_'), 'THIRD_PARTY_NOTICES.md'))
    const files = notices ? ['LICENSE', 'THIRD_PARTY_NOTICES.md'] : ['LICENSE']
    for (const kind of ['wheel', 'sdist']) {
      test(`accepts the ${kind} of ${name} with ${files.join(' and ')}`, () => {
        const result = check(kind, name, files)
        assert.ok(result.ok, result.stderr)
      })
      test(`rejects the ${kind} of ${name} without ${files.at(-1)}`, () => {
        assert.match(check(kind, name, files.slice(0, -1)).stderr, new RegExp(`missing License-File: ${files.at(-1)}`))
      })
      test(`rejects the ${kind} of ${name} with a changed ${files.at(-1)}`, () => {
        assert.match(check(kind, name, files, 'changed\n').stderr, new RegExp(`packaged ${files.at(-1)} differs`))
      })
    }
  }
})
