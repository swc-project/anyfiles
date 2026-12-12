# Read and extract archive members

Open an archive, scan its entries, or extract members to a directory.

## Read archive members

Open a ZIP, tar, or tar.gz file to list its members, read a member, or verify
the archive. Entries appear in archive order. A name selects the last member
with that name. An index selects one occurrence. ZIP supports stored and
DEFLATE data. A member stream accepts a half-open byte range and can finish
after the archive reader closes.

Use `entry(key)` to get metadata without reading the member. `has(key)`
returns false for a missing name or index. `entry` raises `ENTRY_NOT_FOUND`
instead. `findAll(name)` (`find_all` in Python) returns all matching entries
in archive order. `iterEntries()` (`iter_entries` in Python) converts one
metadata record at a time from the native index. Keep the reader open while
iterating. Local Node.js readers also provide `entrySync`, `hasSync`,
`findAllSync`, and `iterEntriesSync`.

### Node.js

```js
import { openArchive } from '@swc/anyfiles-archive'

const archive = await openArchive('release.tar.gz')
try {
  const entries = await archive.entries()
  for (const entry of entries) console.log(entry.name, entry.size)
  const manifest = await archive.read('package.json')
  await archive.verify()
} finally {
  await archive.close()
}
```

Use `openArchiveSync`, `entriesSync`, `readSync`, `verifySync`, and
`closeSync` for synchronous access. Both open functions accept a path,
file URL, or byte array. The asynchronous function also accepts an async
iterable of byte chunks and remote objects with a bigint `size` and an async
`readAt(offset, length)` method. Both functions can borrow a Node.js file
handle and preserve its position. Readers opened on async range sources
expose asynchronous operations.

### Python

```python
from anyfiles_archive import open_archive

with open_archive("release.tar.gz") as archive:
    for entry in archive.entries():
        print(entry.name, entry.size)
    manifest = archive.read("package.json")
    archive.verify()
```

Python accepts paths, bytes, binary files, byte iterables, and objects with
a byte size and a positional `read_at(offset, length)` method. Keep borrowed
file and range sources available until their last member stream closes.
Nonseekable streams use temporary storage. Opening a tar.gz file also needs
temporary space for the expanded tar.

## Scan entries in archive order

Use a cursor to process one member at a time. ZIP reads its directory on
demand and exposes the total entry count. A nonseekable ZIP input needs
temporary storage. For tar and tar.gz, a cursor can yield the first member
before the transport reaches EOF. The count is unknown for these formats.

### Node.js

```js
import { scanArchive } from '@swc/anyfiles-archive'

const cursor = await scanArchive(source)
for await (const entry of cursor) {
  if (entry.name === 'manifest.json' && entry.kind === 'file') {
    console.log(await new Response(await entry.stream()).json())
    break
  }
}
```

A synchronous cursor returned by `scanArchiveSync` exposes the current
member through `entry.chunksSync()`. Advancing the cursor expires that stream.
Breaking either loop closes the cursor.

### Python

```python
import json
from anyfiles_archive import scan_archive

with scan_archive(source) as cursor:
    for entry in cursor:
        if entry.name == "manifest.json" and entry.kind == "file":
            with entry.stream() as member:
                print(json.load(member))
            break
```

On an indexed Node.js reader, `reader.chunksSync(key, { start: 1n, end: 4n })`
reads bytes 1 through 3, just like `await reader.stream(key, options)`.
Keep the reader open until iteration starts. Use `for...of` so that a `break`
closes the member. Remote `readAt` sources support only the async method.

## Extract to a directory

Use direct extraction for a one-pass tar or tar.gz input. ZIP requires its
central directory, so a nonseekable ZIP source uses temporary storage.
Use an indexed reader to select members by name or index. The reader resolves
all selections before writing, processes each selected index once in archive
order, and accepts an empty selection. Direct extraction does not accept
`entries`: a one-pass scan cannot tell if another entry with the same name
will appear later. To filter during a scan, return `false` from `mapEntry`
(`False` from `map_entry`) for each unwanted entry. This tests every duplicate,
whereas an indexed name selects only the last match.

### Node.js

```js
import { extractArchive, openArchive } from '@swc/anyfiles-archive'

await extractArchive('release.tar.gz', 'staging', { stripComponents: 1 })

const archive = await openArchive('release.zip')
try {
  await archive.extract('manifests', { entries: ['package.json'], ifExists: 'replace' })
} finally {
  await archive.close()
}
```

Use `extractArchiveSync` or the indexed reader's `extractSync` for synchronous
sources. An asynchronous transform receives a Web stream and returns a stream
or async iterable of bytes. Synchronous transforms take and return iterables.

### Python

```python
from anyfiles_archive import extract_archive, open_archive

extract_archive("release.tar.gz", "staging", strip_components=1)

with open_archive("release.zip") as archive:
    archive.extract("manifests", entries=["package.json"], if_exists="replace")
```

A Python transform receives the entry and a borrowed binary stream. Return
a readable binary object or an iterable of byte chunks.

### Extraction results

Pass a fresh `ExtractionReport` as `report` to direct or indexed extraction.
The extractor updates it in place, so you can inspect it even after an error.

```js
import { ExtractionReport, extractArchive } from '@swc/anyfiles-archive'

const report = new ExtractionReport()
try {
  await extractArchive('release.zip', 'out', { report, ifExists: 'skip' })
} finally {
  console.log(report.written, report.skipped, report.failed, report.bytesWritten)
}
```

```python
from anyfiles_archive import ExtractionReport, extract_archive

report = ExtractionReport()
try:
    extract_archive("release.zip", "out", report=report, if_exists="skip")
finally:
    print(report.written, report.skipped, report.failed, report.bytes_written)
```

Each list holds zero-based archive indexes, not names. `written` includes
published files and accepted directories. `skipped` includes filters, stripped
names, skipped links, and files kept by the collision policy. `deferred` lists
links queued for finalization, not confirmed publications. `failed` records the
current member on failure. Errors before selection or during finalization may
have no member. Extraction still stops on the first error. The byte count is
for published files after transformation. Unselected indexes do not count.

### Destination and publication

The caller controls the destination directory tree for the entire call,
including callbacks and deferred link creation. Choose a trusted destination
path and prevent other writers from moving or replacing directories or
installing links in the tree during extraction. An existing directory is a
valid destination. Missing directories are created.

The archive itself can be untrusted. Extraction checks original and mapped
names before stripping components. It rejects absolute paths, parent
traversal, ambiguous path spellings, special files, and writes through
symlinks or Windows reparse points. Windows requires the native Node.js
binding for extraction so it can inspect reparse points. On filesystems such
as FAT or exFAT, use the native binding for exclusive publication. WASI needs
hard-link support to publish a new file with the `error` or `skip` policy.

| Node.js | Python | Behavior |
| --- | --- | --- |
| `mapEntry` | `map_entry` | Return an object with a new `name` or `mode`, an empty object to keep the entry, or false to skip it. |
| `stripComponents` | `strip_components` | Remove leading components from the mapped name. An empty result skips the entry. |
| `ifExists` | `if_exists` | Existing directories merge. For a regular file, `error` is the default. Choose `replace`, `skip`, or `keep-newer`. The last policy keeps the existing file if it is strictly newer or the member lacks a modification time. |
| `links` | `links` | `reject` is the default. Choose `skip` to omit links. With `safe`, links must resolve to selected, confined targets. A symlink can target an implied directory. A hardlink requires a regular file. |
| `permissions` | `permissions` | On POSIX, `archive` restores ordinary permission bits, `default` uses process defaults, and `executable` preserves executable intent subject to the umask. A mapped mode overrides the policy. Windows uses filesystem permissions inherited from the destination. |
| `preserveMtime` | `preserve_mtime` | Restore modification times when available. Defaults to true. Directory metadata is applied after children. |
| `transform` | `transform` | Replace the contents of each selected regular file. The extractor reads the original to EOF and applies byte limits to both the input contents and the transformed output. |

Each regular file is staged and published after its contents pass validation.
If the call fails, previously published files can remain. For example, a gzip
trailer error can arrive after several tar members have been published.
