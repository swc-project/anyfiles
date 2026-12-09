---
name: find-next-task
description: "Survey the Node.js and Python ecosystems for file-format packages that are slow or hard to install because of their dependencies, and rank them as candidate features for anyfiles. Use only when a human explicitly invokes $find-next-task or /find-next-task."
argument-hint: "[family, ecosystem, or package names]"
disable-model-invocation: true
---

# Find Next Task

Find the next feature to add to anyfiles. Look for npm and PyPI packages that
process file formats of the web and have one of these problems:

- **Slow**: the package does the work in pure JavaScript or pure Python, for
  example a pixel loop, a parser, or a codec. A Rust implementation can be
  much faster.
- **Hard to install**: the package needs a native toolchain or a system
  library. Examples: `node-gyp`, a `postinstall` script that downloads a
  binary, libvips, cairo, FFmpeg, Poppler, Ghostscript, ImageMagick,
  LibreOffice, or a Python package that has only an sdist for common
  platforms.

anyfiles ships prebuilt native modules and WebAssembly modules with no system
dependencies. A package with either problem is a good replacement target.

Start only when a human invokes this skill directly. Do not start it from
another skill, an agent, or an automation.

This skill only researches and reports. Do not change code, create issues, or
open pull requests. If the human selects a candidate, they can ask for the
next step, for example `$write-prd` or `$add-issue`.

## Scope

- If the human names a family (image, audio, video, font, archive, pdf,
  office), an ecosystem (Node.js or Python), or packages, limit the survey to
  them.
- Otherwise, survey both ecosystems and all families. A candidate can also
  start a new family, for example SVG. Mark such a candidate as a
  new family.
- Write the report in the language of the human's request.

## 1. Learn what anyfiles already does

Read these files in the repository. Do not rely on memory.

- `README.md`: the families and the features of each family.
- `apps/docs/docs/api/*.md`: the public API of each binding.
- `apps/docs/docs/guide/node/` and `apps/docs/docs/guide/python/`: the
  migration guides. Each guide names a package that anyfiles already
  replaces.
- `crates/anyfiles_<family>/Cargo.toml`: the Rust dependencies that each
  family uses today.

Then list the open issues and pull requests, so that you do not suggest work
that is already planned:

```sh
gh issue list --state open --limit 200
gh pr list --state open --limit 200
```

Exclude a package that anyfiles already replaces. If an open issue already
covers a candidate, keep the candidate only if you add new evidence, and link
the issue.

## 2. Collect candidates

Use web search and the registry APIs. Look for packages in these areas, and
in other areas that you find:

- Image: decode, encode, resize, convert, optimize, compare, metadata (EXIF,
  ICC), thumbnails, blurhash, color quantization, SVG rasterization.
- Audio: decode, transcode, metadata tags, waveform, duration, loudness.
- Video: probe, metadata, thumbnails, container remux.
- Font: subset, convert (WOFF, WOFF2), metadata, glyph rendering.
- PDF: text extraction, rendering to images, merge, split, metadata.
- Office: read and write DOCX, XLSX, PPTX, ODF, and text extraction.

Good sources:

- Packages that depend on `node-gyp`, `prebuild-install`, `node-pre-gyp`,
  `@mapbox/node-pre-gyp`, or a `postinstall` download script.
- Packages that shell out to a system binary, for example `ffmpeg`,
  `pdftoppm`, `gs`, `convert`, or `soffice`.
- Python packages that need `apt install` or `brew install` steps in their
  README, or that have no wheels for some platforms.
- GitHub issues about install failures, for example "node-gyp rebuild
  failed", "Could not find libvips", "Failed building wheel", or problems on
  Alpine, Windows, ARM, Lambda, or serverless platforms.
- Issues and benchmarks about speed, for example "slow", "blocks the event
  loop", or "out of memory".

For speed and size, prefer the public registries to installing the package.

```sh
# npm metadata: install scripts, native build flags, size, dependencies
npm view <pkg> scripts gypfile dependencies optionalDependencies dist.unpackedSize --json
# npm weekly downloads
curl -s https://api.npmjs.org/downloads/point/last-week/<pkg>
# PyPI files of the latest release: check the wheel tags and sizes
curl -s https://pypi.org/pypi/<pkg>/json
# PyPI downloads of the last month
curl -s https://pypistats.org/api/packages/<pkg>/recent
```

Do not run the install scripts of a candidate package. If you must install a
package to measure it, use a new empty directory in `.t3-tmp/` of the
repository root (or the system temporary directory outside a T3 Code
worktree), use `npm install --ignore-scripts` or
`pip download --only-binary=:all:`, and delete the directory at the end.

If subagents are available, you can survey the families in parallel. Give
each subagent the scope, the exclusions from step 1, and the evidence that
step 3 requires.

## 3. Check each candidate

For each candidate, collect evidence. Do not guess. If you cannot find a
fact, write "unknown".

- **Demand**: weekly npm downloads or monthly PyPI downloads, and the
  important dependents.
- **Problem**: why the package is slow or hard to install. Link the evidence,
  for example an install script, a system dependency in the README, a wheel
  list, an issue, or a benchmark.
- **Rust feasibility**: the pure Rust crates that can do the work, for example
  `image`, `resvg`, `symphonia`, `lopdf`, or `calamine`. Check that each
  crate is maintained and has a compatible license (anyfiles uses
  Apache-2.0). If you propose a port, identify the original upstream
  release or commit and the files you would port. Check their licenses
  under the Licenses section of `AGENTS.md`, including components bundled
  in a wrapper. Note any part that needs C code or a system library. Such a
  part removes the install benefit. When the candidate must give the same
  results as a program under a copyleft license (GPL, LGPL, AGPL, or MPL),
  for example ffprobe of FFmpeg, note that the implementation must come
  from public specifications and the program's output, not from its source.
- **API surface**: the functions that a migration needs. Note the behavior
  that is hard to match exactly, for example output that must be equal byte
  for byte.
- **Fit**: the family that gets the feature, or a new family. Note the
  features of anyfiles that the candidate can reuse.
- **Size**: small (days), medium (one to two weeks), or large (more).

## 4. Rank and report

Rank the candidates by value for anyfiles users:

1. High demand and a severe problem.
2. Pure Rust implementation with no system dependency.
3. Small scope, or a first step that is useful alone.
4. Fit with an existing family and reuse of existing code.

Report the top 5 to 10 candidates. For each candidate, give:

- The package name, the ecosystem, and a link to the package.
- One sentence about what anyfiles would add.
- The demand numbers and the date when you collected them.
- The problem, with links to the evidence.
- The Rust crates, the size, and the main risks.

After the list, add a short section with the candidates that you rejected
and why, for example "needs FFmpeg", "already planned in #55", or "low
demand". End with the one candidate that you recommend first, and say why.
