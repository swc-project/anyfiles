# Create archives

Write archive members to a buffer, a stream, or a file.

## Create an archive

Supply entries in the order they should appear in the archive. File and
directory paths, byte buffers, and member streams can supply the contents.
A directory path includes its descendants by default. The file writer stages
the result next to the destination and publishes it when encoding succeeds.

### Node.js

```js
import { createArchiveFile } from '@swc/anyfiles-archive'

await createArchiveFile('release.zip', [
  { name: 'dist', path: './dist' },
  { name: 'version.txt', data: Buffer.from('1.0') },
], { format: 'zip', reproducible: true })
```

Use `createArchive` to return a buffer or `createArchiveStream` for a Web
stream. Each has a synchronous form. `prepareArchive` accepts a fixed list
and returns its stored ZIP length when all member sizes are known.

### Python

```python
from anyfiles_archive import WriteEntry, create_archive_file

create_archive_file("release.zip", [
    WriteEntry("dist", path="./dist"),
    WriteEntry("version.txt", data=b"1.0"),
], format="zip", reproducible=True)
```

Use `create_archive` to return bytes or `create_archive_stream` for an
iterator of byte chunks. `prepare_archive` exposes its planned length as
`content_length` and its one-shot output through `stream()`.
