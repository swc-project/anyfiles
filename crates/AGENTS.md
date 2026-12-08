# AGENTS.md: Rust crates

Instructions for the crates in `crates/`. Also read the
[root `AGENTS.md`](../AGENTS.md).

## Crates

- `anyfiles` holds all format detection. Each family has a public module,
  for example `anyfiles::image`, with its format enum and its `detect`
  function. The PDF module also has `detect_version`. Each family module
  also has `detect_prefix_len` and the file and source variants of its
  functions, for example `detect_file`. The crate-level `detect` tries every
  family, and it also has `detect_prefix_len` and the file and source
  variants. The public module `source` holds the random-access inputs
  (`ByteSource`). Private modules hold the shared helpers: the
  `define_formats!` macro (`macros`), ISO BMFF (`isobmff`), RIFF (`riff`), and
  the checked byte readers in `lib.rs`.
- `anyfiles_<family>` holds the processing code of one family, for example
  decoding and encoding. It does not detect formats. Today
  `anyfiles_image` and `anyfiles_audio` have code; the other family crates
  are empty. A family crate that needs the format enum depends on
  `anyfiles`.
- `anyfiles_malloc` sets [mimalloc](https://github.com/microsoft/mimalloc)
  v3 as the global allocator. It is not a format family. Each binding crate
  and each benchmark file links it with `use anyfiles_malloc as _;`. A
  library crate does not depend on it, except as a dev-dependency for its
  benchmarks. On WebAssembly, the crate does
  nothing, and the default allocator of Rust stays. `MIMALLOC_DEFINES` in
  `.cargo/config.toml` sets the build options of the C code of mimalloc.
  The global allocator is a wrapper that calls `mimalloc::MiMalloc` from
  functions that are not inlined. Without it, LTO copies the size checks of
  `MiMalloc` into each allocation and each free. The `GlobalAlloc` impl of the
  wrapper is the only code that allows `unsafe_code`.
- `anyfiles_napi` holds the Rust helpers that every Node.js binding shares,
  for example the panic handling. It is not a format family. It depends on
  napi, so it sets `test = false` like the binding crates: a test binary
  cannot link without Node.js. Test it through the tests of the Node.js
  packages. See [`../bindings/node/AGENTS.md`](../bindings/node/AGENTS.md).

## Rules

- Every crate uses `std` and sets `#![deny(unsafe_code)]`. Keep the
  attribute. Do not add `#![no_std]` to a crate. The only exception is the
  `GlobalAlloc` impl in `anyfiles_malloc`, which has
  `#[allow(unsafe_code)]` because the trait is unsafe.
- Use the workspace settings. A new crate sets `edition`, `license`,
  `repository`, and `rust-version` with `.workspace = true`, and sets
  `publish = false`. Format family crates (`anyfiles` and
  `anyfiles_<family>`) and binding crates set an explicit `version = "..."`
  that the Release workflow updates per family from changesets; internal
  helper crates (`anyfiles_malloc`, `anyfiles_napi`) keep
  `version.workspace = true`. Add new dependencies to
  `[workspace.dependencies]` in the root `Cargo.toml`, and refer to them with
  `{ workspace = true }`.
- Keep the code compatible with the `rust-version` in the root `Cargo.toml`
  (1.101). `rust-toolchain.toml` selects the nightly toolchain
  `nightly-2026-10-08` (Rust 1.101.0-nightly). When you change the toolchain,
  use a dated nightly, and also change `rust-version` to the minor release of
  that nightly.
- The release builds of the bindings compile the standard library from
  source with the settings in `.github/release-build.env`. When you change
  the toolchain, check the report of the `Binary size` workflow.
- Parsing code must not panic on any input. Use the checked readers of
  `anyfiles` (`read_u32_be`, `read_u32_le`, `read_u16_le`, `read_fourcc`) or
  `slice::get`. Do not index a slice with an offset that
  comes from the input.
- When code needs SIMD, use
  [`fearless_simd`](https://crates.io/crates/fearless_simd). Do not use
  `core::arch` intrinsics, the unstable `std::simd`, or a different SIMD crate.
  `fearless_simd` detects the CPU features at runtime on x86 and x86-64 and
  selects SSE2, SSE4.2, AVX2, or AVX-512. Get the level with `Level::new()`,
  and run the SIMD code with `dispatch!`. On AArch64 it uses NEON. On
  WebAssembly it cannot detect features at runtime: it uses SIMD only when
  the build enables the `simd128` target feature. `.cargo/config.toml`
  enables `simd128` for all `wasm32` targets. Add `fearless_simd` to
  `[workspace.dependencies]` like other dependencies.
- In `anyfiles`, put a detection helper at the crate level only when more
  than one family needs it. Keep a family-specific helper in a private
  submodule of the family module, for example `anyfiles/src/office/zip.rs`.
- Write a doc comment for each public item.
- Put unit tests in a `#[cfg(test)] mod tests` block at the end of the file.
- Each family module of `anyfiles` has a `#[cfg(test)]` function
  `detect_cases` with a detection sample of each format. The `detects_formats`
  test of the module and the cross-family test in `lib.rs` use it. The
  cross-family test checks that the `detect` of only one family matches each
  sample. `tests/families.rs` reads every file in a `fixtures` directory and
  checks that no file matches more than one family.
- Formatting follows `rustfmt.toml` (edition 2024). Run `cargo fmt --all`.

## Benchmarks

`anyfiles`, `anyfiles_image`, `anyfiles_audio`, and `anyfiles_pdf` have
benchmarks in `benches/`. CodSpeed runs them in CI
(`.github/workflows/benchmark.yml`).

- Use the `divan` workspace dependency. It is the CodSpeed compatibility
  layer `codspeed-divan-compat`, so `#[divan::bench]` works on CodSpeed and
  with `cargo bench`. Do not add Criterion or another benchmark framework.
- Put `use anyfiles_malloc as _;` in each benchmark file, and add
  `anyfiles_malloc` to the `[dev-dependencies]` of the crate. The benchmarks
  then use the same allocator as the bindings.
- Declare each benchmark file in `[[bench]]` of the crate with
  `harness = false`, and add a new benchmarked crate to `matrix.crate` in
  `.github/workflows/benchmark.yml`.
- Make the inputs in the benchmark, for example synthetic images or audio
  files. Do not read the Git LFS fixtures: the benchmark job does not fetch
  them.
- Make the inputs outside the measured closure, for example in a
  `LazyLock`. Check once that each input gives the expected result, so that
  a benchmark does not measure an error path.
- Do not rename a benchmark or its arguments without a reason. CodSpeed
  compares the results by name.
- Run `cargo bench -p <crate> --locked -- --test` to run each benchmark
  once. Clippy checks the benchmarks with `--all-targets`.

## Format enums

Each family module of `anyfiles` defines its format enum with
`define_formats!`.
Each variant has a stable lowercase identifier, a MIME type, and a list of
the usual file extensions without a dot. Put the most common extension first.

- The bindings expose the identifier to JavaScript and Python. Do not change
  or remove an identifier after it is published.
- The macro makes the enum `#[non_exhaustive]`, so a new variant is not a
  breaking change in Rust.

## Add a format to a family

1. Add a variant to the `define_formats!` block of the family module in
   `crates/anyfiles/src`, with its identifier, MIME type, and file
   extensions.
2. Add the detection logic to `detect`. The checks run in order, so put a
   specific signature before a general signature that can also match it. If
   the new format needs more leading bytes than the doc comment of `detect`
   states, update that doc comment and `detect_prefix_len`. The file and
   stream functions read only the bytes that `detect_prefix_len` asks for.
3. Add a positive case to `detect_cases` of the family module. Add a
   negative case to `rejects_unknown_data` when other data can have the same
   signature.
4. Update the "Formats detected today" column in the root `README.md`.

The bindings read the new identifier through `ALL`, `as_str`, and
`mime_type`, so they usually need no change.
