# Font

Inspect, convert, and subset fonts for web delivery, or identify a format from its leading bytes.

| Language | Package              | Module               |
| -------- | -------------------- | -------------------- |
| Node.js  | `@swc/anyfiles-font` | `@swc/anyfiles-font` |
| Python   | `anyfiles-font`      | `anyfiles_font`      |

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
def detect(data: bytes) -> DetectedFormat | None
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
response. The function reads only the leading bytes that
[`detectPrefixLenSync`](#detectprefixlensync) asks for.

### Node.js

```ts
function detectStream(
  stream: ReadableStream<Uint8Array> | AsyncIterable<Uint8Array>,
): Promise<{ result: DetectedFormat | null; stream: ReadableStream<Uint8Array> }>
```

```js
import { createReadStream } from 'node:fs'
import { detectStream } from '@swc/anyfiles-font'

const { result, stream } = await detectStream(createReadStream('Inter.woff2'))
// result => { format: 'woff2', mimeType: 'font/woff2' }
// stream gives all of the bytes of Inter.woff2.
```

The function reads chunks until it has the bytes that `detectPrefixLenSync` asks
for, or until the input ends. Then it calls `detect`. The returned `stream`
gives all of the bytes of the input, including the bytes that the function
read, so use the returned stream and not the input stream. The input can be a
web `ReadableStream` or an async iterable, for example a Node.js `Readable`.
Each chunk must be a `Uint8Array`, for example a `Buffer`. When the returned
stream ends or is canceled, the function releases its lock on an input
`ReadableStream`.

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
def detect_prefix_len(data: bytes) -> int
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

## Web font processing

Use these operations with TrueType, OpenType, TTC, WOFF, and WOFF2 files.
EOT supports format detection. Each processing operation accepts a local
path, bytes, or a snapshot created by the package. Node.js also accepts file
URLs. A snapshot holds the original bytes and can serve multiple requests
after the source file or buffer changes.

| Operation | Node.js | Python |
| --- | --- | --- |
| Open a snapshot | `openFont` | `open_font` |
| List faces in collection order | `listFontFaces` | `list_font_faces` |
| Read names, metrics, axes, palettes and layout | `readFontInfo` | `read_font_info` |
| Read inclusive Unicode ranges and variation sequences | `readFontCoverage` | `read_font_coverage` |
| Look up nominal glyph IDs, names and advances | `readFontGlyphs` | `read_font_glyphs` |
| Repackage a font or extract a collection member | `convertFont` | `convert_font` |
| Build a standalone subset | `subsetFont` | `subset_font` |

Each Node.js operation returns a promise. Append `Sync` to run it on the
calling thread. Python runs the native font operation with the GIL released.
Conversion and subsetting return a Node.js `Buffer` or Python `bytes`.

### Node.js

```js
import { writeFile } from 'node:fs/promises'
import {
  openFont, listFontFaces, readFontInfo, readFontCoverage, readFontGlyphs,
  convertFont, subsetFont,
} from '@swc/anyfiles-font'

const font = await openFont('NotoSansCJK.ttc')
const faces = await listFontFaces(font, { language: 'ko' })
const face = faces.find(f => f.postscriptName === 'NotoSansCJKkr-Regular')?.index
if (face === undefined) throw new Error('Korean face missing')
const info = await readFontInfo(font, { face, language: 'ko' })
const coverage = await readFontCoverage(font, { face })
const glyphs = await readFontGlyphs(font, { face, text: '한글' })
await writeFile('full.otf', await convertFont(font, { face, format: 'sfnt' }))
await writeFile('subset.woff2', await subsetFont(font, { face, text: '한글', format: 'woff2' }))
```

### Python

```python
from pathlib import Path
import anyfiles_font as fonts

font = fonts.open_font("NotoSansCJK.ttc")
faces = fonts.list_font_faces(font, language="ko")
face = next(f.index for f in faces if f.postscript_name == "NotoSansCJKkr-Regular")
info = fonts.read_font_info(font, face=face, language="ko")
coverage = fonts.read_font_coverage(font, face=face)
glyphs = fonts.read_font_glyphs(font, face=face, text="한글")
Path("full.otf").write_bytes(fonts.convert_font(font, face=face, format="sfnt"))
Path("subset.woff2").write_bytes(fonts.subset_font(font, face=face, text="한글", format="woff2"))
```

### Face and character selection

Metadata, coverage, glyph reads and subsets default to face zero. Select a face
by its zero-based index or exact PostScript name. Conversion preserves a whole
collection when you omit the face. Use `sfnt` or `woff2` to package all faces.
Choose a face for WOFF1. SFNT output preserves the outline format.

Use `language` for display names. Raw name records retain their platform,
encoding, language and name IDs. Metrics and glyph advances use design units.
Use `includePalettes` (`include_palettes`) to read packed RGBA colors and labels.
Use `featureScript` and `featureLanguage` (`feature_script` and `feature_language`)
to select the layout feature summary.

Coverage uses the preferred Unicode cmap by default. Use `cmap="harfbuzz"` for
Windows symbol mappings or `"legacy"` for a Macintosh fallback. Glyph queries
with text return one result per scalar in input order. Set `resolveVariations`
(`resolve_variations`) to resolve a base and selector together. Omit text to
enumerate the original glyphs, including unmapped ones.

### Subset options

Supply text, inclusive Unicode ranges, original glyph IDs, or glyph names.
Multiple selectors take their union. Select all glyphs with `allGlyphs`
(`all_glyphs`) for instancing. An explicit empty selector produces the minimal
subset. Missing characters are ignored by default. Unknown glyph IDs and names
raise an error. Use `missingUnicode` and `missingGlyph` (`missing_unicode` and
`missing_glyph`) to set either policy to `ignore` or `error`.

The output defaults to the source wrapper. Set `format` to `sfnt`, `woff`, or
`woff2` to choose another. Use `features` and `scripts` to restrict the layout
tables. An empty list removes all features or scripts. Use `axes` to pin an
axis to a number or restrict its range with `min`, `default`, and `max`.
Coordinates clamp to the source axis bounds. Pin every axis to emit a static font.

The retention options cover glyph IDs, glyph names, hinting, the missing glyph's
outline, layout closure, Unicode mirroring, variation sequences and naming
records. Use `dropTables` (`drop_tables`) to explicitly discard an optional
table that the subsetter cannot remap.

The following options have the same meaning in both bindings.

| Node.js | Python | Default behavior |
| --- | --- | --- |
| `retainGlyphIds` | `retain_glyph_ids` | Compact the retained glyph IDs. |
| `retainGlyphNames` | `retain_glyph_names` | Omit optional glyph names. |
| `notdefOutline` | `notdef_outline` | Keep glyph zero with an empty outline. |
| `hinting` | `hinting` | Keep hinting instructions. |
| `layoutClosure` | `layout_closure` | Include glyphs reachable through retained substitutions. |
| `bidiClosure` | `bidi_closure` | Include available mirrored characters. |
| `allVariationSequences` | `all_variation_sequences` | A text subset retains a variation sequence when it selects the base and selector. |
| `nameIds` | `name_ids` | Keep IDs 0–6, 13, 14 and required references. |
| `nameLanguageIds` | `name_language_ids` | Accept names in every source language. |
| `legacyNames` | `legacy_names` | Accept both Unicode and legacy naming records. |
| `updateInstanceNames` | `update_instance_names` | Keep source-style names. Enable this to update names from STAT after instancing. |
| `downgradeCff2` | `downgrade_cff2` | Keep CFF2 outlines. Enable this to write CFF1 when all axes are pinned. |

### Errors

Node.js rejects an asynchronous call or throws from its synchronous form.
Font errors have the codes `ERR_FONT_PARSE`, `ERR_FONT_FACE`,
`ERR_FONT_UNSUPPORTED`, and `ERR_FONT_LIMIT`. Python exposes
`FontParseError`, `FontFaceError`, `UnsupportedFontError`, and `FontLimitError`
under the common `FontError` base. File errors include the source path.

## Migration guides

The guides map the API of other packages to this API and list the
differences in the results:

- Node.js: [Migrate from subset-font](../guide/node/migrate-from-subset-font).
- Python: [Migrate from fontTools](../guide/python/migrate-from-fonttools).
