# Font inspection and conversion

Inspect font faces and glyphs, convert font containers, and subset fonts.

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

### Check embedding permissions

A snapshot reports its input `format` and `faceCount` (`face_count` in
Python). Metadata, coverage, glyph reads, and subsetting default to face 0.
Conversion keeps all faces by default. Set `collection: true` in Node.js or
`collection=True` in Python to make this explicit. Set it to false to extract
face 0, or pass `face` instead to select another member. WOFF1 output requires
a single face.

For WOFF2 output, conversion and subsetting accept `woff2Quality`
(`woff2_quality` in Python), an integer from 0 to 11. Lower levels favor
speed, higher levels favor size. The default for new encodings is 8.
Converting a whole WOFF2 collection to WOFF2 reuses the input bytes unless
you request an explicit level. Other output formats reject the option.

Before you subset a font or serve it with CSS `@font-face`, check the license
that came with the input font. The Apache-2.0 license covers anyfiles. Each
input font has its own license, which determines whether you may modify it
and distribute it as a web font.

Read the `fsType` field of the input face's OpenType `OS/2` table. In a
collection, select the same face you intend to embed. These examples read
the default face (index 0).

| API | Read the raw flags | Result if the table is absent |
| --- | --- | --- |
| Rust (`anyfiles_font`) | `FontFile::open(path)?.info(&FontInfoOptions::default())?.embedding_flags` | `None` (`Option<u16>`) |
| Node.js | `(await readFontInfo('Inter.ttf')).embeddingFlags` | `null` |
| Python (`import anyfiles_font as fonts`) | `fonts.read_font_info("Inter.ttf").embedding_flags` | `None` |

When the field is present, read the usage permissions and the additional
restrictions separately.

- If `fsType & 0x000F` equals `0x0002`, the font specifies restricted license
  embedding. Obtain explicit permission from the rights holder before you
  modify, embed, or distribute the font.
- A usage value of zero means installable embedding. The other defined values
  are preview and print (`0x0004`) and editable embedding (`0x0008`). These
  describe document embedding. Check the font license for web distribution
  even when the usage value is zero.
- In `OS/2` version 2 or later, if `fsType & 0x0100` is nonzero, skip
  subsetting before embedding. Check the other restrictions and the font
  license before embedding the full font. In those versions, the
  `0x0200` bit restricts embedding to bitmaps in the font.

A successful conversion or subset does not establish permission to publish
the result. See the
[OpenType specification for `fsType` and version differences](https://learn.microsoft.com/en-us/typography/opentype/spec/os2#fstype).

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

Font metadata reports the outline type as `glyf`, `cff`, or `cff2`. When
the face has no outline tables, such as a bitmap-only face, `outline` is
`null` in Node.js and `None` in Python.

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

Use `planFontCoverage(font, { text })` or `plan_font_coverage(font, text=text)`
before you build a subset. Pass the returned `ranges` to the subset operation.
Use `unicodeRange` (`unicode_range`) as the CSS `unicode-range` value. If no
characters match, the value is `null` (`None`): skip this face, not just the
CSS descriptor. `missingCodePoints` (`missing_code_points`) lists each missing
scalar once in ascending order. Pass `fallbackText` (`fallback_text`) to the
next face to check unmatched characters in input order, including repeats.
This checks nominal mappings only. It does not shape text, group combining
marks, or resolve variation selectors. Do not use the sample as rendered text.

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
records. Subsetting always removes `DSIG`, `LTSH`, `JSTF`, and `EBSC`. Use
`dropTables` (`drop_tables`) to discard another optional table that the
subsetter cannot remap.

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
