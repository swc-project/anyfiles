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

Install only the families that you use. Each package contains one native module
and has no runtime dependencies. Where no native module can load, the Node.js
packages can use a [WebAssembly build](./node/webassembly).

To identify a file that can be of any family, for example a file that a user
uploads, install [`@swc/anyfiles`](../api/anyfiles) (`anyfiles` on PyPI).
Its `detect` function tries the detection of every family and returns the
family, the format, the MIME type, and the usual file extensions.

| Package                       | npm package     | PyPI package |
| ----------------------------- | --------------- | ------------ |
| [Any format](../api/anyfiles) | `@swc/anyfiles` | `anyfiles`   |

## What a package does today

Each family starts with format detection. The `detect` function reads the
leading bytes of a file and returns the format and its MIME type. It does not
use the file name or the file extension.

The image family also decodes and encodes PNG and JPEG files, compares two
images pixel by pixel with the same results as pixelmatch, calculates the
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
pictures of audio files without decoding the audio. It replaces the read
functions of music-metadata in Node.js, and tinytag and mutagen in Python.
See the migration guides:

- Node.js: [Migrate from music-metadata](./node/migrate-from-music-metadata).
- Python: [Migrate from tinytag](./python/migrate-from-tinytag) and
  [Migrate from mutagen](./python/migrate-from-mutagen).

The video family also reads the container metadata and the stream metadata
of MP4, MOV, 3GP, WebM, Matroska, AVI, FLV, MPEG-TS, and MPEG-PS files
without decoding the media data: the duration, the codecs, the dimensions,
the rotation, the frame rates, the color and HDR metadata, the audio
channels, the languages, the tags, and the chapters. The values follow
ffprobe. It replaces the metadata reads of fluent-ffmpeg, @remotion/media-parser,
mp4box, and mediainfo.js in Node.js, and of ffmpeg-python, PyAV, and
pymediainfo in Python. See [`readVideoInfo`](/api/video/reading#readvideoinfo) and
the migration guides:

- Node.js: [Migrate from fluent-ffmpeg](./node/migrate-from-fluent-ffmpeg),
  [Migrate from @remotion/media-parser](./node/migrate-from-remotion-media-parser),
  [Migrate from mp4box](./node/migrate-from-mp4box), and
  [Migrate from mediainfo.js](./node/migrate-from-mediainfo-js).
- Python: [Migrate from ffmpeg-python](./python/migrate-from-ffmpeg-python),
  [Migrate from PyAV](./python/migrate-from-pyav), and
  [Migrate from pymediainfo](./python/migrate-from-pymediainfo).

The PDF family also merges, splits, selects, removes, reorders, duplicates,
and rotates the pages of PDF files, and reads the page count, the page
boxes, and the page rotations. It keeps the outlines, links, page labels,
and form fields of the copied pages, and it opens encrypted files. It
replaces the page operations of pdf-lib in Node.js and of pypdf in Python.
See [Page functions](/api/pdf/page-operations#page-functions) and the migration guides:

- Node.js: [Migrate from pdf-lib](./node/migrate-from-pdf-lib) and
  [Migrate from pdf-merger-js](./node/migrate-from-pdf-merger-js).
- Python: [Migrate from pypdf](./python/migrate-from-pypdf) and
  [Migrate from PyMuPDF](./python/migrate-from-pymupdf).

The font family also reads the names, metrics, variation axes, and
Unicode coverage of fonts, extracts the faces of font collections, converts
between TrueType, WOFF, and WOFF2, and makes subsets for web delivery. It
replaces subset-font in Node.js, and the subsetter and the WOFF2 conversion
of fontTools in Python. See the migration guides:

- Node.js: [Migrate from subset-font](./node/migrate-from-subset-font).
- Python: [Migrate from fontTools](./python/migrate-from-fonttools).

The archive family also lists, reads, creates, and extracts ZIP, tar, and
tar.gz files. Extraction rejects unsafe member paths and links. It replaces
adm-zip, archiver, and node-tar in Node.js, and zipfile and tarfile in
Python. See the migration guides:

- Node.js: [Migrate from adm-zip](./node/migrate-from-adm-zip),
  [Migrate from archiver](./node/migrate-from-archiver), and
  [Migrate from node-tar](./node/migrate-from-tar).
- Python:
  [Migrate from zipfile and tarfile](./python/migrate-from-zipfile-and-tarfile).

Decoding, encoding, and conversion will be added to the other families.

## One API for Node.js and Python

The Node.js package and the Python package of a family have the same functions
and options. Each language uses its own naming style:

| Node.js              | Python                |
| -------------------- | --------------------- |
| `supportedFormats()` | `supported_formats()` |
| `mimeType`           | `mime_type`           |
| `null`               | `None`                |

## Status

Each format family is versioned independently. The packages are in `0.x`, so
the API can change before version 1.0. The Rust crates are not published to
crates.io yet.

## Next steps

- [Getting started with Node.js](./node/getting-started)
- [Getting started with Python](./python/getting-started)
