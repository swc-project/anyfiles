# anyfiles

High-performance processing for the file formats of the web, written in Rust
and published for Node.js and Python.

anyfiles was named anyformat before. Earlier releases are on npm as
`@swc/anyformat` and `@swc/anyformat-<family>`, and on PyPI as
`anyformat-core` and `anyformat-<family>`.

## Format families

| Family  | npm package             | PyPI package       | Formats detected today                                         |
| ------- | ----------------------- | ------------------ | -------------------------------------------------------------- |
| Image   | `@swc/anyfiles-image`   | `anyfiles-image`   | PNG, JPEG, GIF, WebP, AVIF, HEIC, JPEG XL, TIFF, BMP, ICO, QOI |
| Audio   | `@swc/anyfiles-audio`   | `anyfiles-audio`   | MP3, AAC (ADTS), M4A, FLAC, WAV, AIFF, Opus, Ogg, MIDI, AMR    |
| Video   | `@swc/anyfiles-video`   | `anyfiles-video`   | MP4, MOV, 3GP, WebM, Matroska, AVI, FLV, MPEG-TS, MPEG-PS      |
| Font    | `@swc/anyfiles-font`    | `anyfiles-font`    | TTF, OTF, TTC, WOFF, WOFF2, EOT                                |
| Archive | `@swc/anyfiles-archive` | `anyfiles-archive` | ZIP, tar, gzip, bzip2, XZ, Zstandard, LZ4, 7z, RAR             |
| PDF     | `@swc/anyfiles-pdf`     | `anyfiles-pdf`     | PDF (header version)                                           |
| Office  | `@swc/anyfiles-office`  | `anyfiles-office`  | DOCX, XLSX, PPTX, ODT, ODS, ODP, CFB (DOC/XLS/PPT), RTF        |

To identify a file of any family, for example an upload, use the `anyfiles`
package. Its `detect` tries every family in the order image, video, audio,
font, archive, PDF, office, and returns the family, the format, the MIME type,
and the usual file extensions. See the [API reference](https://anyfiles.swc.rs/api/anyfiles).

| Package    | npm package     | PyPI package | Rust crate        |
| ---------- | --------------- | ------------ | ----------------- |
| Any format | `@swc/anyfiles` | `anyfiles`   | `crates/anyfiles` |

The `anyfiles` crate (`crates/anyfiles`) detects the formats of every family
from the leading bytes of a file. The packages of each family use it for
`detect`. Decoding, encoding, and conversion are added per family, in the
crate of the family (`crates/anyfiles_<family>`).

Detection does not imply support for every operation. Pass the installed
family module and a format ID to `formatCapabilitiesSync` in Node.js or
`format_capabilities` in Python. For example, the image package reads metadata
from PNG, JPEG, GIF, WebP, and QOI, but decodes pixels only from PNG and JPEG.

The [archive packages](https://anyfiles.swc.rs/api/archive) read, create, and
extract ZIP, tar, and tar.gz. Look up a member by name or index, read a byte
range, or use `ExtractionReport` to track the results of extraction.

The [Office packages](https://anyfiles.swc.rs/api/office#xlsx-processing)
inspect, scan, edit, and write XLSX workbooks. For large inputs, scan a path
or spool a stream to disk. Workbook output streams buffer the complete ZIP.

The [video packages](https://anyfiles.swc.rs/api/video#readvideoinfo) read
movie duration, track codecs, and display dimensions from MP4, MOV, and 3GP
headers without decoding frames.

The image family also decodes and encodes PNG and JPEG, compares images
pixel by pixel with the same results as pixelmatch 8.0.0, 7.2.0, 6.0.0, or
5.3.0, calculates the structural similarity (SSIM) of images, resizes and
crops images, computes perceptual hashes with the same results as
imagehash 4.3.2, and extracts color palettes and swatches and reduces the
colors of images with the same results as image-q, colorthief, node-vibrant,
gifenc, Pillow, colorgram.py, and extcolors. It replaces pngjs, jpeg-js,
pixelmatch, image-q, colorthief, node-vibrant, and gifenc in Node.js and
pixelmatch-py, imagehash, colorthief, colorgram.py, and extcolors in Python.
See the [image API reference](https://anyfiles.swc.rs/api/image),
[Migrate from pngjs and pixelmatch](https://anyfiles.swc.rs/guide/node/migrate-from-pngjs-and-pixelmatch),
[Migrate from jpeg-js](https://anyfiles.swc.rs/guide/node/migrate-from-jpeg-js),
[Migrate from pixelmatch-py](https://anyfiles.swc.rs/guide/python/migrate-from-pixelmatch-py),
and [Migrate from imagehash](https://anyfiles.swc.rs/guide/python/migrate-from-imagehash).

The audio family also reads the codec, the duration, the sample rate, the
channels, the bitrate, the tags, and the pictures of MP3, M4A, FLAC, WAV,
AIFF, Ogg Vorbis, Opus, and Ogg FLAC files without decoding the audio. It
can load one picture by index and read ADTS AAC, AMR, and MIDI properties. It
replaces pure-Python tag readers such as tinytag, and it releases the GIL, so
Python threads read files in parallel. See the [audio API reference](https://anyfiles.swc.rs/api/audio),
[Migrate from music-metadata](https://anyfiles.swc.rs/guide/node/migrate-from-music-metadata),
[Migrate from tinytag](https://anyfiles.swc.rs/guide/python/migrate-from-tinytag),
and [Migrate from mutagen](https://anyfiles.swc.rs/guide/python/migrate-from-mutagen).

The font family reads metadata, plans Unicode coverage across fallback fonts,
extracts collection faces, and produces SFNT, WOFF, and WOFF2 subsets. You can
choose the WOFF2 compression quality. See the [font API reference](https://anyfiles.swc.rs/api/font).

The PDF family also merges, splits, selects, removes, reorders, duplicates,
and rotates PDF pages. It reads document properties and page geometry.
Use `selectPageRanges` or `select_page_ranges` for one-based page numbers.
The package keeps outlines, links, page labels, and form fields for the
copied pages. It also opens encrypted files. It replaces the
page operations of pdf-lib in Node.js and of pypdf in Python, and it releases
the GIL, so Python threads process files in parallel. See the
[PDF API reference](https://anyfiles.swc.rs/api/pdf),
[Migrate from pdf-lib](https://anyfiles.swc.rs/guide/node/migrate-from-pdf-lib),
[Migrate from pdf-merger-js](https://anyfiles.swc.rs/guide/node/migrate-from-pdf-merger-js),
[Migrate from pypdf](https://anyfiles.swc.rs/guide/python/migrate-from-pypdf),
and [Migrate from PyMuPDF](https://anyfiles.swc.rs/guide/python/migrate-from-pymupdf).

The Rust crates are not published to crates.io yet.

## Repository layout

```text
apps/
  docs/               Documentation site (Rspress), @swc/anyfiles-docs
crates/
  anyfiles/          Format detection of every family
  anyfiles_<family>/ One crate per format family, for processing
  anyfiles_malloc/   Global memory allocator (mimalloc) of the bindings and
                      benchmarks
  anyfiles_napi/     Shared Rust helpers of the Node.js bindings
bindings/
  node/<family>/      napi-rs binding, published as @swc/anyfiles-<family>
  node/anyfiles/     napi-rs binding, published as @swc/anyfiles
  python/<family>/    PyO3 binding, published as anyfiles-<family>
  python/anyfiles/   PyO3 binding, published as anyfiles
packages/
  utils/              Shared JavaScript helpers and types of the Node.js
                      bindings, published as @swc/anyfiles-utils
```

## Usage

### Node.js

```js
import { detectFile } from '@swc/anyfiles-image'

// Reads only the leading bytes of the file.
await detectFile('photo.avif')
// => { format: 'avif', mimeType: 'image/avif' }
```

Detect a file of any family:

```js
import { detectFile } from '@swc/anyfiles'

await detectFile('upload.bin')
// => { family: 'video', format: 'mp4', mimeType: 'video/mp4', extensions: ['mp4', 'm4v'] }
```

Merge two PDF files, off the main thread:

```js
import { writeFile } from 'node:fs/promises'
import { mergePdfs } from '@swc/anyfiles-pdf'

await writeFile('merged.pdf', await mergePdfs(['a.pdf', 'b.pdf']))
```

Compare two screenshots and write a diff image, off the main thread:

```js
import { readFile, writeFile } from 'node:fs/promises'
import { compareImages } from '@swc/anyfiles-image'

const result = await compareImages(
  await readFile('expected.png'),
  await readFile('actual.png'),
  { threshold: 0.1, diff: { format: 'png' } },
)
if (result.diffPixels > 0) await writeFile('diff.png', result.diffEncoded)
```

### Python

```python
from pathlib import Path

import anyfiles
import anyfiles_image
import anyfiles_pdf

# Reads only the leading bytes of the file.
anyfiles_image.detect_file("photo.avif")
# => DetectedFormat(format='avif', mime_type='image/avif')

anyfiles.detect_file("upload.bin")
# => DetectedFile(family='video', format='mp4', mime_type='video/mp4', extensions=('mp4', 'm4v'))

result = anyfiles_image.compare_images(
    Path("expected.png").read_bytes(),
    Path("actual.png").read_bytes(),
    threshold=0.1,
    diff=anyfiles_image.PngEncodeOptions(),
)
if result.diff_pixels > 0 and result.diff_encoded is not None:
    Path("diff.png").write_bytes(result.diff_encoded)

Path("merged.pdf").write_bytes(anyfiles_pdf.merge_pdfs(["a.pdf", "b.pdf"]))

```

## Documentation

The documentation site is in `apps/docs`. It uses
[Rspress](https://rspress.rs).

```sh
pnpm --filter @swc/anyfiles-docs dev     # start a development server
pnpm --filter @swc/anyfiles-docs build   # build the site into apps/docs/dist
```

Cloudflare Pages builds the site from `main` and serves it at
<https://anyfiles.swc.rs>.

## Development

The repository is a [Turborepo](https://turborepo.dev) monorepo on a pnpm
workspace. Each Node.js and Python binding is a workspace package, so Turborepo
orders, runs, and caches the tasks of every language. The Python packages have
a private `package.json` only to define their Turborepo tasks; it is not
published to npm.

Requirements:

- Rust nightly-2026-10-08 (1.101.0-nightly), which `rust-toolchain.toml` selects
- Node.js 18 or later and pnpm
- uv, for the Python bindings
- [Git LFS](https://git-lfs.com), for the binary sample files

Run `git lfs install` once before you clone. If you cloned without Git LFS,
run `git lfs pull` to replace the pointer files with the sample files.
`.gitattributes` lists the file extensions that Git LFS stores.

```sh
pnpm install

pnpm test          # Rust tests and the tests of every binding
pnpm lint          # rustfmt and clippy
pnpm build         # release builds of every binding and the docs site
pnpm build:debug   # debug builds of the Node.js bindings
```

Use `turbo` filters to work on a subset:

```sh
pnpm turbo run test --filter=@swc/anyfiles-image          # one Node.js package
pnpm turbo run test --filter='./bindings/python/*'          # all Python packages
```

| Task          | Node.js package           | Python package                      | Root (`//`)                 |
| ------------- | ------------------------- | ----------------------------------- | --------------------------- |
| `build`       | `napi build --release`    | `uv build --wheel` into `dist/`     |                             |
| `build:debug` | `napi build`              |                                     |                             |
| `test`        | `node --test`             | `uv run pytest` (builds the module) |                             |
| `test:rust`   |                           |                                     | `cargo test --workspace`    |
| `lint:rust`   |                           |                                     | `cargo clippy --workspace`  |
| `fmt:check`   |                           |                                     | `cargo fmt --check`         |

Every binding task lists `crates/**` as an input, so a change to a Rust crate
invalidates the cached results of the bindings. `turbo.json` uses the loose
environment mode, because Cargo, rustup, MSVC, and uv need many platform
environment variables. Variables that change build output are listed in
`globalEnv` so that they are part of the cache key.

Each Node.js binding has two layers. `napi build` generates `binding.js` and
`binding.d.ts`, which load the native addon. Commit them when the binding API
changes. The hand-written `index.js` and `index.d.ts` are the public entry
point of the package: they select the exports of the generated binding that
are the public API. When you add a binding function, also export it from
`index.js` and `index.d.ts`.

Each Python binding has the same two layers. The native extension module is
the private `anyfiles_<family>._native` module, and its hand-written type stub
is `python/anyfiles_<family>/_native.pyi`. The hand-written
`python/anyfiles_<family>/__init__.py` is the public API of the package. When
you add a binding function, update the type stub and export the function from
`__init__.py`.

`.cargo/config.toml` lets plain Cargo commands build the Python binding crates
without a Python interpreter. maturin replaces that configuration when it
builds wheels.

Each binding has a `THIRD_PARTY_LICENSES.md` file: the licenses and copyright
notices of the Rust crates in its native module. The npm platform packages and
the Python wheels and sdists ship it. When a change adds or updates a Rust
dependency, run `node .github/scripts/third-party-licenses.mjs` and commit the
files. The script needs cargo-about 0.9.3
(`cargo install cargo-about --version 0.9.3 --locked --features cli`) and the
configuration in `about.toml`. CI fails when a file is not up to date.

### Benchmarks

The Rust crates `anyfiles`, `anyfiles_archive`, `anyfiles_audio`,
`anyfiles_font`, `anyfiles_image`, and `anyfiles_pdf` have benchmarks in
their `benches` directories. They use
[Divan](https://github.com/nvzqz/divan) through the CodSpeed compatibility
layer `codspeed-divan-compat`. The benchmarks prepare inputs at startup.
The font benchmarks repackage sample fonts from a Cargo dependency. The
benchmarks run without the Git LFS samples.

The name of each benchmark starts with its family and a slash, for example
`image/decode_bytes` or `pdf/merge_two`, because CodSpeed shows the
benchmarks of all crates in one list. Set the name with
`#[divan::bench(name = "image/decode_bytes")]`. The `anyfiles` crate is not
one family, so its benchmarks start with `misc/`, for example
`misc/detect`.

```sh
cargo bench -p anyfiles_image                              # all benchmarks of one crate
cargo bench -p anyfiles_image -- --test                    # run each benchmark once
cargo bench -p anyfiles_image --bench image -- image/hash  # only the hash benchmarks
```

The `Benchmark` workflow (`.github/workflows/benchmark.yml`) runs the
benchmarks on [CodSpeed](https://codspeed.io) for each push to `main` and for
each pull request that changes Rust code. A pull request runs only the
benchmarks of the changed crates and the crates that depend on them. CodSpeed
reports the performance change on the pull request.

`benchmarks/` has the comparison benchmarks. They compare the Node.js and
Python bindings with the packages that the migration guides replace, for
example jpeg-js and pixelmatch-py. The **Performance** section of each guide
shows their results. CI does not run them. See
[`benchmarks/README.md`](benchmarks/README.md).

## Release

The [Publish workflow](.github/workflows/publish.yml) builds and publishes the
packages. npm and PyPI trust this workflow (trusted publishing with OIDC), so
the repository stores no registry token.

- npm: each family has a main package and one package for each platform, for
  example `@swc/anyfiles-image-linux-x64-gnu`. The WebAssembly build is the
  platform package with the `-wasm32-wasi` suffix, for example
  `@swc/anyfiles-image-wasm32-wasi`. `napi create-npm-dirs` makes
  the platform packages in the workflow, and the main package lists them in
  `optionalDependencies`. The plain JavaScript packages in `packages/`, for
  example `@swc/anyfiles-utils`, are published before the bindings.
- PyPI: each family has an sdist and, for each platform, an abi3 wheel and a
  wheel for each free-threaded CPython (3.14t and 3.15t). abi3 does not
  support free-threaded builds.

The release builds compile the standard library from source without its
`backtrace` feature, which makes each native module about 200 KiB smaller.
[`.github/release-build.env`](.github/release-build.env) holds the settings.
The Publish and Binary size workflows read this file. Panics still unwind,
so a panic in a binding is still a JavaScript error or a Python
`PanicException`.

To release, run the [Release workflow](.github/workflows/release.yml) on
`main` from the Actions tab with no options. Each pull request that changes a
published component adds a changeset file in [`.changeset/`](.changeset/README.md)
listing the affected components (`anyfiles`, `archive`, `audio`, `font`,
`image`, `office`, `pdf`, `video`, or `utils`) and their bump levels (`major`,
`minor`, or `patch`). The Release workflow:

1. Runs [`.github/scripts/release.mjs`](.github/scripts/release.mjs). The
   script reads `.changeset/*.md`, selects the highest bump (`major` > `minor`
   > `patch`) for each affected component, updates only those components'
   manifests (`bindings/node/<family>/package.json`, `binding.js`,
   `bindings/node/<family>/Cargo.toml`, `bindings/python/<family>/Cargo.toml`,
   `crates/anyfiles[_<family>]/Cargo.toml`, and `packages/<name>/package.json`),
   and removes the consumed changeset files. When any Rust manifest changes,
   `cargo update --workspace` updates `Cargo.lock`.
2. Creates one release commit on `main` (with `Release-Tag: <component>@v<version>`
   trailers) and pushes it without tags. If `main` changed after the run
   started, the push fails and nothing is published. Run the Release workflow
   again.
3. Runs the Publish workflow on `main`. The Publish workflow inspects the
   release commit, builds and publishes only the components in that commit,
   and skips versions that are already published. Only after all required
   publish jobs succeed does it push the `<component>@v<version>` tags onto
   the release commit. If Publish fails, run Publish again on `main`; do not
   run the Release workflow again before the pending release commit is tagged.

The Release and Publish workflows push the release commit and tags with a
token of the GitHub App in the `BOT_APP_CLIENT_ID` variable and the
`BOT_APP_PRIVATE_KEY` secret. The app must be a bypass actor of the rulesets
that protect `main`.

A pull request that changes the Publish workflow or the package manifests
runs the same builds and packs all components, without publishing or tagging.
A pull request that changes `.changeset/`, the Release workflow, or the
release script runs the release script unit tests and dry-runs pending
changesets in the checkout, without pushing or publishing.

## License

Apache-2.0. See [LICENSE](LICENSE).

### Patent grant and format support

Under section 3, each contributor grants a worldwide, royalty-free patent
license to make, have made, use, offer to sell, sell, import, and otherwise
transfer the work. The grant covers only claims the contributor can license
that their contribution necessarily infringes, either alone or in combination
with the work to which they submitted it. Patent claims that only a third
party can license fall outside this grant.

If you file patent litigation against any entity alleging that the work or an
incorporated contribution constitutes direct or contributory patent
infringement, the patent licenses granted to you under Apache-2.0 for that
work terminate on the filing date. This includes cross-claims and counterclaims.

When adding or using a feature, identify the operation and the dependencies
that implement it. Consult the relevant specification and published patent
disclosures. Whether a claim applies depends on the implementation, the
intended use, and the countries where you use or distribute the software.

- **Detection and metadata.** The detector recognizes AVIF brands in the
  `ftyp` box. The audio package can read MP3 tags without decoding audio
  samples.
- **Image codecs.** The image package decodes PNG and JPEG files into pixels
  and encodes pixels in both formats. See the [PNG specification](https://www.w3.org/TR/png-3/)
  and [JPEG standard (ITU-T T.81)](https://www.itu.int/rec/T-REC-T.81/en).
- **WOFF2 fonts.** The detector checks the `wOF2` signature. The font package
  also decompresses font data and can write subsets with Brotli compression.
  See the [WOFF2 specification](https://www.w3.org/TR/WOFF2/) and the
  [W3C Web Fonts Working Group patent disclosures](https://www.w3.org/groups/wg/webfonts/ipr/).
- **Image comparison.** The image package calculates structural similarity
  (SSIM) from the luma of two images. For encoded inputs, it first decodes
  the pixels. See the [authors' description of SSIM](https://ece.uwaterloo.ca/~z70wang/research/ssim/).
