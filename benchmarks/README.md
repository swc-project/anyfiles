# Comparison benchmarks

These scripts compare the bindings with the packages that the migration
guides replace. The **Performance** section of each guide shows their
results. The Rust benchmarks in `crates/*/benches` are different: they
measure the crates only, and CodSpeed runs them in CI.

| Script                            | Compares                                 | Results go to                                                                                                    |
| --------------------------------- | ---------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| `node/adm-zip.mjs`                | adm-zip                                  | [Migrate from adm-zip](../apps/docs/docs/guide/node/migrate-from-adm-zip.mdx)                                     |
| `node/archiver.mjs`               | archiver 8                               | [Migrate from archiver](../apps/docs/docs/guide/node/migrate-from-archiver.mdx)                                   |
| `node/colorthief.mjs`             | colorthief 3                             | [Migrate from colorthief](../apps/docs/docs/guide/node/migrate-from-colorthief.mdx)                               |
| `node/gifenc.mjs`                 | gifenc                                   | [Migrate from gifenc](../apps/docs/docs/guide/node/migrate-from-gifenc.mdx)                                       |
| `node/image-q.mjs`                | image-q                                  | [Migrate from image-q](../apps/docs/docs/guide/node/migrate-from-image-q.mdx)                                     |
| `node/jpeg-js.mjs`                | jpeg-js                                  | [Migrate from jpeg-js](../apps/docs/docs/guide/node/migrate-from-jpeg-js.mdx)                                     |
| `node/music-metadata.mjs`         | music-metadata                           | [Migrate from music-metadata](../apps/docs/docs/guide/node/migrate-from-music-metadata.mdx)                       |
| `node/node-vibrant.mjs`           | node-vibrant 4                           | [Migrate from node-vibrant](../apps/docs/docs/guide/node/migrate-from-node-vibrant.mdx)                           |
| `node/pdf-lib.mjs`                | pdf-lib and pdf-merger-js                | [Migrate from pdf-lib](../apps/docs/docs/guide/node/migrate-from-pdf-lib.mdx), [Migrate from pdf-merger-js](../apps/docs/docs/guide/node/migrate-from-pdf-merger-js.mdx) |
| `node/pngjs-pixelmatch.mjs`       | pngjs and pixelmatch                     | [Migrate from pngjs and pixelmatch](../apps/docs/docs/guide/node/migrate-from-pngjs-and-pixelmatch.mdx)           |
| `node/ssim-js.mjs`                | ssim.js 5 and 3                          | [Migrate from ssim.js](../apps/docs/docs/guide/node/migrate-from-ssim-js.mdx)                                     |
| `node/subset-font.mjs`            | subset-font                              | [Migrate from subset-font](../apps/docs/docs/guide/node/migrate-from-subset-font.mdx)                             |
| `node/tar.mjs`                    | tar (node-tar) 8                         | [Migrate from node-tar](../apps/docs/docs/guide/node/migrate-from-tar.mdx)                                        |
| `python/bench_archive.py`         | zipfile, tarfile, and shutil             | [Migrate from zipfile and tarfile](../apps/docs/docs/guide/python/migrate-from-zipfile-and-tarfile.mdx)  |
| `python/bench_colorgram_extcolors.py` | colorgram.py and extcolors          | [Migrate from colorgram.py and extcolors](../apps/docs/docs/guide/python/migrate-from-colorgram-and-extcolors.mdx) |
| `python/bench_colorthief.py`      | colorthief (PyPI)                        | [Migrate from colorthief (Python)](../apps/docs/docs/guide/python/migrate-from-colorthief.mdx)                    |
| `python/bench_fonttools.py`       | fontTools (subset, WOFF2, instancer)     | [Migrate from fontTools](../apps/docs/docs/guide/python/migrate-from-fonttools.mdx)                               |
| `python/bench_imagehash.py`       | imagehash and Pillow                     | [Migrate from imagehash](../apps/docs/docs/guide/python/migrate-from-imagehash.mdx), the image README             |
| `python/bench_pdf.py`             | pypdf and PyMuPDF                        | [Migrate from pypdf](../apps/docs/docs/guide/python/migrate-from-pypdf.mdx), [Migrate from PyMuPDF](../apps/docs/docs/guide/python/migrate-from-pymupdf.mdx) |
| `python/bench_pixelmatch.py`      | pixelmatch-py, Pillow, and pypng         | [Migrate from pixelmatch-py](../apps/docs/docs/guide/python/migrate-from-pixelmatch-py.mdx), the image README     |
| `python/bench_quantize.py`        | Pillow quantize and imagequant           | [Migrate from Pillow quantize](../apps/docs/docs/guide/python/migrate-from-pillow-quantize.mdx), [Migrate from imagequant](../apps/docs/docs/guide/python/migrate-from-imagequant.mdx) |
| `python/bench_scikit_image.py`    | the SSIM of scikit-image                 | [Migrate SSIM from scikit-image](../apps/docs/docs/guide/python/migrate-from-scikit-image.mdx), the image README  |
| `python/bench_tinytag.py`         | tinytag and mutagen                      | [Migrate from tinytag](../apps/docs/docs/guide/python/migrate-from-tinytag.mdx), [Migrate from mutagen](../apps/docs/docs/guide/python/migrate-from-mutagen.mdx), the audio README |

"The image README" is `bindings/python/image/README.md`, and "the audio
README" is `bindings/python/audio/README.md`.

## Run the benchmarks

You need Node.js 22 or later, pnpm, uv, and a Rust toolchain. To prepare
the audio inputs, install the `ffmpeg` command with the libmp3lame, libopus,
and libvorbis encoders. To prepare only the other inputs, pass `--skip-audio`
to `prepare_inputs.py`. Run the commands from the repository root.

1. Make the input files. The script downloads a photo, fonts, and npm
   tarballs and checks the SHA-256 of each download. It generates the audio
   and PDF files locally, creates images with Pillow, and creates archives
   with Python. The files go to `benchmarks/inputs`, which Git ignores.

   ```sh
   uv run --project benchmarks/python python benchmarks/python/prepare_inputs.py
   ```

   To prepare only the PDF inputs, run this command.

   ```sh
   uv run --project benchmarks/python python benchmarks/python/prepare_pdf_inputs.py
   ```

2. Run the Node.js benchmarks. Build the native modules with the release
   profile first: a debug build is much slower.

   ```sh
   pnpm install
   pnpm turbo run build --filter=@swc/anyfiles-image --filter=@swc/anyfiles-audio --filter=@swc/anyfiles-pdf --filter=@swc/anyfiles-font --filter=@swc/anyfiles-archive
   pnpm --filter @swc/anyfiles-benchmarks run adm-zip
   pnpm --filter @swc/anyfiles-benchmarks run archiver
   pnpm --filter @swc/anyfiles-benchmarks run colorthief
   pnpm --filter @swc/anyfiles-benchmarks run gifenc
   pnpm --filter @swc/anyfiles-benchmarks run image-q
   pnpm --filter @swc/anyfiles-benchmarks run jpeg-js
   pnpm --filter @swc/anyfiles-benchmarks run music-metadata
   pnpm --filter @swc/anyfiles-benchmarks run node-vibrant
   pnpm --filter @swc/anyfiles-benchmarks run pdf-lib
   pnpm --filter @swc/anyfiles-benchmarks run pngjs-pixelmatch
   pnpm --filter @swc/anyfiles-benchmarks run ssim-js
   pnpm --filter @swc/anyfiles-benchmarks run subset-font
   pnpm --filter @swc/anyfiles-benchmarks run tar
   ```

3. Run the Python benchmarks. uv builds `anyfiles-image`,
   `anyfiles-audio`, `anyfiles-pdf`, `anyfiles-font`, and
   `anyfiles-archive` from the local source as release wheels.

   ```sh
   cd benchmarks/python
   uv run python bench_archive.py
   uv run python bench_colorgram_extcolors.py
   uv run python bench_colorthief.py
   uv run python bench_fonttools.py
   uv run python bench_imagehash.py
   uv run python bench_pdf.py
   uv run python bench_pixelmatch.py
   uv run python bench_quantize.py
   uv run python bench_scikit_image.py
   uv run python bench_tinytag.py
   ```

Each script prints its results as Markdown tables. Close other programs and
run one script at a time.

## Method

- `measure` in `node/measure.mjs` and `python/measure.py` uses the same
  method. One run of a case calls its function for at least 0.5 s and at
  least 5 times, after 2 calls that are not measured, and takes the median
  time of one call. The cases of a group run in turns, 5 times. The result is
  the median of the 5 runs. pixelmatch-py takes more than a second for each
  call, so it has 3 runs of at least 3 calls. The thread pool group of
  `bench_pdf.py` has 3 runs of at least 3 calls for the same reason. So do
  the groups of `image-q.mjs`, `bench_colorthief.py`, and
  `bench_colorgram_extcolors.py`.
- `measureAsync` in `node/measure.mjs` uses the same method for functions
  that return a promise. It waits for each call before the next call.
- The audio scripts read each of the 10 generated files 50 times per run
  and give the mean time for each file. The result is the median of 5 runs.
- "One thread" is the time with `RAYON_NUM_THREADS=1`. The thread pool reads
  this variable only when it starts, so the script runs itself again in a
  new process for these cases.
- Each extraction call writes into a new, empty directory under the
  temporary directory (`TMPDIR`). `tar.mjs` and `bench_archive.py` remove
  the directory after each call and do not count the time of the removal.
  `adm-zip.mjs` removes the directories after each run of a case, and a
  run of an extraction case takes at least 0.3 s.
- Each script checks the results first, for example that the diff counts are
  the same, so that a benchmark does not measure an error path.

## Inputs

| File                                         | Source                                                              | Used by                         |
| -------------------------------------------- | ------------------------------------------------------------------- | ------------------------------- |
| `photo-*.jpg`, `photo-1920x1080.png`         | [San Juan Valley](https://commons.wikimedia.org/wiki/File:San_Juan_Valley.jpg) by Wilfredo Rodríguez (CC0), scaled and cropped | jpeg-js, imagehash, colorthief, node-vibrant, image-q, gifenc, colorgram.py, extcolors, Pillow quantize, imagequant |
| `astronaut-1920x1080*.png`                   | The astronaut photo of `skimage.data` (public domain), enlarged, and a copy at JPEG quality 30 | ssim.js, scikit-image           |
| `screenshot-a.png`, `screenshot-b.png`       | A synthetic screenshot with text and boxes, and a changed copy      | pngjs and pixelmatch, pixelmatch-py |
| `audio-tones-v1/*`                           | A generated 440 Hz tone in 10 files. Three contain a generated PNG cover. | music-metadata, tinytag, mutagen |
| `pdf/synthetic-book.pdf`, `pdf/synthetic-paper.pdf` | Generated text and grayscale images (Apache-2.0). The book has 501 pages and 123 outline items. The paper has 14 pages. | pdf-lib, pdf-merger-js, pypdf, PyMuPDF |
| `font/Inter.ttf`, `font/NotoSansKR.ttf`      | The variable fonts Inter 4 and Noto Sans KR of [google/fonts](https://github.com/google/fonts) (OFL-1.1) | subset-font, fontTools |
| `archive/lodash.*`, `archive/typescript.*`   | The npm tarballs of lodash 4.17.21 (MIT, 1054 files, 1.4 MB) and typescript 5.9.3 (Apache-2.0, 132 files, 24 MB), the same files without gzip, as ZIP files that zipfile wrote, and extracted | adm-zip, archiver, node-tar, zipfile, tarfile |

### Historical PDF measurements

The PDF migration guides report measurements on two earlier inputs. The
current generator preserves their page counts and the book's outline count.
The page contents and PDF structures differ. Compare timings from runs on
the same files.

- Scott Chacon and Ben Straub license *Pro Git*, second edition, under
  CC BY-NC-SA 3.0. See the [license for release 2.1.450](https://github.com/progit/progit2/blob/2.1.450/LICENSE.asc).
- *Trace-based Just-in-Time Type Specialization for Dynamic Languages*
  carries a 2009 ACM notice on page 1. It permits personal or classroom
  copies that retain the notice and full citation on the first page and
  are made and distributed without profit or commercial advantage.
  Other copying, republication, posting on servers, or redistribution to
  lists requires prior specific permission and/or a fee. See [page 1 of the benchmark copy](https://github.com/mozilla/pdf.js/blob/b2e1cb14d05866fd5a59d0b06bac549b76d82e50/test/pdfs/tracemonkey.pdf)
  and the [ACM publication record](https://doi.org/10.1145/1542476.1542528).

For a historical comparison, use local copies only if the terms or separate
permission cover your use. The [earlier benchmark scripts](https://github.com/swc-project/anyfiles/tree/12e32c9347b7e40de0765fd76964b5d6fa12472e/benchmarks)
read `progit.pdf` and `tracemonkey.pdf` from `benchmarks/inputs/pdf/`.
Keep those copies out of commits and packages.

### Audio inputs and published results

Both audio scripts read the files listed in [audio-tones-v1.json](./audio-tones-v1.json).
The preparation script encodes one second of a synthesized tone with FFmpeg.
It uses fixed text tags and makes the cover from seeded random pixels. When
you compare runs, use the same prepared files. Encoder versions can change
the output bytes.

The published audio tables and charts used 22 files from the music-metadata
13.0.5 test suite. The upstream MIT license covers the software and its
documentation. We could not verify permission to reuse all the recordings
and embedded pictures. The current scripts use only the generated files,
even if the old `inputs/audio` directory is present. [Upstream license](https://github.com/Borewit/music-metadata/blob/54ad863513c843fe829c44ca684955ba70af50a9/LICENSE.txt)

## Paired wall-time comparison

The [Paired Wall Time workflow](../.github/workflows/paired-walltime.yml)
compares the wall time of a `base` and a `head` revision with the Rust
benchmarks in `crates/*/benches`, without CodSpeed. It runs only by manual
dispatch, for the `optimize-performance` skill. Each architecture builds both
revisions on one GitHub-hosted runner (`ubuntu-24.04` for x86_64,
`ubuntu-24.04-arm` for arm64) and runs them in alternating rounds, so both
see the same runner noise. By default it measures only the benchmark targets
that depend on a changed file:

```sh
gh workflow run paired-walltime.yml -f base=<base-sha> -f head=<head-sha>
```

The job summary and the `paired-walltime-<arch>` artifact contain the
results. Add `-f targets=all` or `-f targets=image,pdf` to change the
targets, or `-f rounds=<even number>` to change the number of rounds. The
workflow must be on the default branch before it can be dispatched.
`.github/scripts/paired-walltime.mjs` does the work; its header describes how
to run it locally.

## Dependencies

- `node` is a private package of the pnpm workspace. It uses the local
  `@swc/anyfiles-image`, `@swc/anyfiles-audio`, `@swc/anyfiles-pdf`,
  `@swc/anyfiles-font`, and `@swc/anyfiles-archive` through `workspace:*`.
- `python` is a uv project with its own `uv.lock`. It is not a member of the
  uv workspace in the repository root, so its dependencies do not change
  the lock file of the bindings. It needs Python 3.12 or later, because the
  current versions of NumPy and SciPy need it.

The versions of the compared packages are pinned. When you update one,
update the versions that the guide names, and run the script again.
