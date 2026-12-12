# Font

Inspect, convert, and subset fonts for web delivery, or identify a format from its leading bytes.

| Language | Package              | Module               |
| -------- | -------------------- | -------------------- |
| Node.js  | `@swc/anyfiles-font` | `@swc/anyfiles-font` |
| Python   | `anyfiles-font`      | `anyfiles_font`      |

## Reference pages

- [Font inspection and conversion](/api/font/processing)

## Supported formats

| Identifier | MIME type                       | Format                                           |
| ---------- | ------------------------------- | ------------------------------------------------ |
| `ttf`      | `font/ttf`                      | OpenType or TrueType font with TrueType outlines |
| `otf`      | `font/otf`                      | OpenType font with CFF outlines                  |
| `ttc`      | `font/collection`               | TrueType or OpenType font collection             |
| `woff`     | `font/woff`                     | Web Open Font Format 1.0                         |
| `woff2`    | `font/woff2`                    | Web Open Font Format 2.0                         |
| `eot`      | `application/vnd.ms-fontobject` | Embedded OpenType                                |

## `detect`

Identifies the font format of `data` from its leading bytes. Returns `null` in
Node.js and `None` in Python when the format is not recognized.

### Node.js

```ts
function detect(data: Uint8Array): Promise<DetectedFormat | null>
function detectSync(data: Uint8Array): DetectedFormat | null
```

```js
import { readFile } from 'node:fs/promises'
import { detect } from '@swc/anyfiles-font'

await detect(await readFile('Inter.woff2'))
// => { format: 'woff2', mimeType: 'font/woff2' }
```

`detect` detects the format on the libuv thread pool. It copies only the
leading bytes that [`detectPrefixLenSync`](#detectprefixlensync) asks for, so
you can change `data` after the call. `detectSync` blocks the event loop.

### Python

```python
def detect(data: bytes | bytearray | memoryview) -> DetectedFormat | None
```

```python
from pathlib import Path

import anyfiles_font

anyfiles_font.detect(Path("Inter.woff2").read_bytes())
# => DetectedFormat(format='woff2', mime_type='font/woff2')
```

## `detectFile`

Identifies the font format of the file at `path`. The function reads only the
leading bytes that [`detectPrefixLenSync`](#detectprefixlensync) asks for, not the whole
file. The result is the same as the result of `detect` on the bytes of the
file. Returns `null` in Node.js and `None` in Python when the format is not
recognized.

### Node.js

```ts
function detectFile(path: string | URL): Promise<DetectedFormat | null>
function detectFileSync(path: string | URL): DetectedFormat | null
```

```js
import { detectFile } from '@swc/anyfiles-font'

await detectFile('Inter.woff2')
// => { format: 'woff2', mimeType: 'font/woff2' }
```

`detectFile` reads the file and detects the format on the libuv thread pool.
`detectFileSync` blocks the event loop. A `URL` must use the `file:` scheme.

When the file cannot be read, `detectFile` rejects, and `detectFileSync`
throws, an `Error` with these properties:

- `code`: the Node.js errno name, for example `ENOENT`, `EACCES`, or `EISDIR`,
  or `ERR_IO` for an error that has no errno name.
- `path`: the path of the file.

### Python

```python
def detect_file(path: str | os.PathLike[str]) -> DetectedFormat | None
```

```python
import anyfiles_font

anyfiles_font.detect_file("Inter.woff2")
# => DetectedFormat(format='woff2', mime_type='font/woff2')
```

The function releases the GIL while it reads the file. When the file cannot be
read, it raises the `OSError` subclass of the error, as `open` does, for
example `FileNotFoundError`, `PermissionError`, or `IsADirectoryError`. The
`filename` attribute of the exception is `path`.

## `detectStream`

Identifies the font format of a stream, for example an upload or an HTTP
response. By default, the detector checks the leading bytes that
[`detectPrefixLenSync`](#detectprefixlensync) asks for.

### Node.js

```ts
function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
  options?: import('@swc/anyfiles-utils').StreamDetectionOptions | null,
): Promise<{ complete: boolean; result: DetectedFormat | null; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { detectStream } from '@swc/anyfiles-font'

const { result, stream } = await detectStream(createReadStream('Inter.woff2'))
// result => { format: 'woff2', mimeType: 'font/woff2' }
// stream gives all of the bytes of Inter.woff2.
```

In prefix mode, detection stops when the requested prefix is available or
the input ends. A larger last chunk does not change the detection result.
Use the returned `stream` to replay all input bytes. Consume or cancel it
to release the lock on an input Web stream.

`complete` is true only if detection reached the end of the input. For
[complete mode](/api/#streams), pass `{ mode: 'complete', maxInputBytes }`
to buffer the entire input up to the specified byte limit.

### Python

```python
def detect_stream(f: BinaryIO) -> DetectedFormat | None
```

```python
import anyfiles_font

with open("Inter.woff2", "rb") as f:
    anyfiles_font.detect_stream(f)
    # => DetectedFormat(format='woff2', mime_type='font/woff2')
    # f.tell() is the same as before the call.
```

`f` must be a seekable binary file object. The function records `f.tell()`,
reads the bytes that `detect_prefix_len` asks for, and seeks back to the
recorded position. When `f.seekable()` is false, the function raises
`io.UnsupportedOperation`. For such an object, read a prefix with
`detect_prefix_len` and call `detect`:

```python
data = b""
while len(data) < anyfiles_font.detect_prefix_len(data):
    chunk = f.read(anyfiles_font.detect_prefix_len(data) - len(data))
    if not chunk:
        break
    data += chunk
anyfiles_font.detect(data)
```

## `detectPrefixLenSync`

Returns the number of leading bytes that `detect` needs to give its final
result for `data`, the bytes read so far. The value is always 64 bytes. The
other families have a function with the same name whose value can grow, so the
stream and file functions of all families work the same way.

`detectFile` and `detectStream` read the bytes that this function asks for.
Use it to read a prefix yourself.

### Node.js

```ts
function detectPrefixLenSync(data: Uint8Array): number
```

### Python

```python
def detect_prefix_len(data: bytes | bytearray | memoryview) -> int
```

## `DetectedFormat`

A format identified by `detect`.

| Node.js    | Python      | Type     | Description                                                         |
| ---------- | ----------- | -------- | ------------------------------------------------------------------- |
| `format`   | `format`    | `string` | The stable lowercase identifier of the format, for example `"ttf"`. |
| `mimeType` | `mime_type` | `string` | The most common MIME type of the format.                            |

In Python, `DetectedFormat` is a final class with read-only properties, and the
type of each property is `str`.

## `supportedFormats`

Returns the identifier of each format that `detect` can return.

### Node.js

```ts
function supportedFormats(): string[]
```

```js
import { supportedFormats } from '@swc/anyfiles-font'

supportedFormats()
// => ['ttf', 'otf', 'ttc', 'woff', 'woff2', 'eot']
```

### Python

```python
def supported_formats() -> list[str]
```

```python
import anyfiles_font

anyfiles_font.supported_formats()
# => ['ttf', 'otf', 'ttc', 'woff', 'woff2', 'eot']
```

## Migration guides

The guides map the API of other packages to this API and list the
differences in the results:

- Node.js: [Migrate from subset-font](../guide/node/migrate-from-subset-font).
- Python: [Migrate from fontTools](../guide/python/migrate-from-fonttools).
