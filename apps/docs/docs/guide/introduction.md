# Introduction

anyfiles processes the file formats of the web. The core is written in Rust,
and each format family is published as a package for Node.js and for Python.

:::info
anyfiles was named anyformat before. Earlier releases are on npm as
`@swc/anyformat` and `@swc/anyformat-<family>`, and on PyPI as
`anyformat-core` and `anyformat-<family>`.
:::

## Format families

| Family                    | npm package             | PyPI package       |
| ------------------------- | ----------------------- | ------------------ |
| [Image](../api/image)     | `@swc/anyfiles-image`   | `anyfiles-image`   |
| [Audio](../api/audio)     | `@swc/anyfiles-audio`   | `anyfiles-audio`   |
| [Video](../api/video)     | `@swc/anyfiles-video`   | `anyfiles-video`   |
| [Font](../api/font)       | `@swc/anyfiles-font`    | `anyfiles-font`    |
| [Archive](../api/archive) | `@swc/anyfiles-archive` | `anyfiles-archive` |
| [PDF](../api/pdf)         | `@swc/anyfiles-pdf`     | `anyfiles-pdf`     |
| [Office](../api/office)   | `@swc/anyfiles-office`  | `anyfiles-office`  |

Install only the families that you use. Each family has its own native module.
If no native module can load, the Node.js packages can use a [WebAssembly build](./node/webassembly).

To identify a file that can be of any family, for example a file that a user
uploads, install [`@swc/anyfiles`](../api/anyfiles) (`anyfiles` on PyPI).
Its `detect` function tries the detection of every family and returns the
family, the format, the MIME type, and the usual file extensions.

| Package                       | npm package     | PyPI package |
| ----------------------------- | --------------- | ------------ |
| [Any format](../api/anyfiles) | `@swc/anyfiles` | `anyfiles`   |

## Choose a processing operation

Detection tells you the format, not which operations a package supports.
For example, the image package can read WebP dimensions but cannot decode
WebP pixels. Pass the installed family module and the format ID to
[`formatCapabilitiesSync` or `format_capabilities`](../api/anyfiles#formatcapabilitiessync-and-format_capabilities)
to check before you process a file.

Each family starts with format detection. The `detect` function reads the
leading bytes of a file and returns the format and its MIME type. It does not
use the file name or the file extension.

The image family reads metadata for PNG, JPEG, GIF, WebP, and QOI. It decodes
and encodes PNG and JPEG files, compares two images pixel by pixel with the same results as pixelmatch, calculates the
structural similarity (SSIM) of two images, resizes and crops images, and
computes perceptual hashes with the same results as imagehash. It extracts
color palettes and swatches and reduces the colors of images. It replaces
pngjs, jpeg-js, pixelmatch, ssim.js, image-q, colorthief, node-vibrant, and
the quantizer of gifenc in Node.js, and pixelmatch-py, imagehash, the SSIM of
scikit-image, Pillow `quantize`, colorthief, colorgram.py, extcolors, and
imagequant in Python. See the migration guides:

- Node.js:
  [Migrate from pngjs and pixelmatch](./node/migrate-from-pngjs-and-pixelmatch),
  [Migrate from jpeg-js](./node/migrate-from-jpeg-js),
  [Migrate from ssim.js](./node/migrate-from-ssim-js),
  [Migrate from image-q](./node/migrate-from-image-q),
  [Migrate from colorthief](./node/migrate-from-colorthief),
  [Migrate from node-vibrant](./node/migrate-from-node-vibrant), and
  [Migrate from gifenc](./node/migrate-from-gifenc).
- Python: [Migrate from pixelmatch-py](./python/migrate-from-pixelmatch-py),
  [Migrate SSIM from scikit-image](./python/migrate-from-scikit-image),
  [Migrate from imagehash](./python/migrate-from-imagehash),
  [Migrate from Pillow quantize](./python/migrate-from-pillow-quantize),
  [Migrate from colorthief](./python/migrate-from-colorthief),
  [Migrate from colorgram.py and extcolors](./python/migrate-from-colorgram-and-extcolors),
  and [Migrate from imagequant](./python/migrate-from-imagequant).

The audio family also reads the stream properties, the tags, and the
pictures of audio files without decoding the audio. You can load a single
picture by index. The reader also handles ADTS AAC, AMR, and MIDI timing.
It replaces the read functions of music-metadata in Node.js, and tinytag
and mutagen in Python.
See the migration guides:

- Node.js: [Migrate from music-metadata](./node/migrate-from-music-metadata).
- Python: [Migrate from tinytag](./python/migrate-from-tinytag) and
  [Migrate from mutagen](./python/migrate-from-mutagen).

The [video family](../api/video#readvideoinfo) reads movie and track headers
from MP4, MOV, and 3GP files. It can report duration and display dimensions
without decoding frames. The other video formats support detection only.

The PDF family also merges, splits, selects, removes, reorders, duplicates,
and rotates PDF pages. It accepts one-based page range text and reads
document properties, page counts, page boxes, and rotations. It keeps
the outlines, links, page labels, and form fields of the copied pages, and
it opens encrypted files. It
replaces the page operations of pdf-lib in Node.js and of pypdf in Python.
See [Page functions](/api/pdf/page-operations#page-functions) and the migration guides:

- Node.js: [Migrate from pdf-lib](./node/migrate-from-pdf-lib) and
  [Migrate from pdf-merger-js](./node/migrate-from-pdf-merger-js).
- Python: [Migrate from pypdf](./python/migrate-from-pypdf) and
  [Migrate from PyMuPDF](./python/migrate-from-pymupdf).

The font family also reads the names, metrics, variation axes, and
Unicode coverage of fonts, extracts the faces of font collections, converts
between SFNT, WOFF, and WOFF2, and makes subsets for web delivery. You can
plan coverage across fallback fonts and choose the WOFF2 quality. It
replaces subset-font in Node.js, and the subsetter and the WOFF2 conversion
of fontTools in Python. See the migration guides:

- Node.js: [Migrate from subset-font](./node/migrate-from-subset-font).
- Python: [Migrate from fontTools](./python/migrate-from-fonttools).

The archive family also lists, reads, creates, and extracts ZIP, tar, and
tar.gz files. An indexed reader can find a member by name or index without
listing every entry. Extraction can report individual outcomes. It replaces
adm-zip, archiver, and node-tar in Node.js, and zipfile and tarfile in
Python. See the migration guides:

- Node.js: [Migrate from adm-zip](./node/migrate-from-adm-zip),
  [Migrate from archiver](./node/migrate-from-archiver), and
  [Migrate from node-tar](./node/migrate-from-tar).
- Python:
  [Migrate from zipfile and tarfile](./python/migrate-from-zipfile-and-tarfile).

The [Office family](../api/office#xlsx-processing) identifies eight document
formats. For XLSX, inspect the workbook to list its tabs, scan rows or records
in batches, or open an editable workbook and save a new snapshot. A scan can
spool the input to disk. Output streams buffer the finished ZIP in memory.

## One API for Node.js and Python

The two bindings use different naming styles. See each family reference for
the input types and options available in each language:

| Node.js              | Python                |
| -------------------- | --------------------- |
| `supportedFormats()` | `supported_formats()` |
| `mimeType`           | `mime_type`           |
| `null`               | `None`                |

## Status

Each format family is versioned independently. The Rust crates are not
published to crates.io yet.

## Next steps

- [Getting started with Node.js](./node/getting-started)
- [Getting started with Python](./python/getting-started)
