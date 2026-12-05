# AGENTS.md: Rust crates

Instructions for the crates in `crates/`. Also read the
[root `AGENTS.md`](../AGENTS.md).

## Crates

- `anyformat_core` holds helpers that more than one family uses: the
  `define_formats!` macro, the checked byte readers, ISO BMFF (`isobmff`), and
  RIFF (`riff`).
- `anyformat` detects the format of a file of any family. It calls the
  detection code of each family crate and adds no format logic of its own.
  Its tests include `src/detect_cases.rs` of each family and read every file
  in a `fixtures` directory, and check that no sample matches more than one
  family.
- `anyformat_<family>` implements one format family. Today each family
  detects formats from the leading bytes of a file with `detect`. The PDF
  family also has `detect_version`, which reads the version in the header.
- `anyformat_image` puts everything except `detect` and `ImageFormat` behind
  the default `processing` feature. The workspace dependency turns off the
  default features, so a crate that needs decoding, encoding, comparison, or
  transforms enables `processing`. Code outside `detect` needs
  `#[cfg(feature = "processing")]`. `pnpm lint` also runs clippy on the crate
  without the feature.

## Rules

- Every crate uses `std` and sets `#![deny(unsafe_code)]`. Keep the
  attribute. Do not add `#![no_std]` to a crate.
- Use the workspace settings. A new crate sets `edition`, `license`,
  `repository`, `rust-version`, and `version` with `.workspace = true`, and
  sets `publish = false`. Add new dependencies to `[workspace.dependencies]` in
  the root `Cargo.toml`, and refer to them with `{ workspace = true }`.
- Keep the code compatible with the `rust-version` in the root `Cargo.toml`
  (1.88). `rust-toolchain.toml` selects the latest stable release, so a newer
  language feature can compile locally and still break the MSRV.
- Parsing code must not panic on any input. Use the checked readers of
  `anyformat_core` (`read_u32_be`, `read_u32_le`, `read_u16_le`,
  `read_fourcc`) or `slice::get`. Do not index a slice with an offset that
  comes from the input.
- When code needs SIMD, use
  [`swc_next_simd`](https://crates.io/crates/swc_next_simd). Do not use
  `core::arch` intrinsics, the unstable `std::simd`, or a different SIMD crate.
  `swc_next_simd` follows the `std::simd` API on stable Rust, so the code can
  change to `std::simd` when portable SIMD becomes stable. Add it to
  `[workspace.dependencies]` like other dependencies.
- Put a helper in `anyformat_core` only when more than one family needs it.
  Keep a family-specific helper in a private module of the family crate, for
  example `anyformat_office/src/zip.rs`.
- Write a doc comment for each public item.
- Put unit tests in a `#[cfg(test)] mod tests` block at the end of the file.
- Each family keeps its detection samples in `src/detect_cases.rs`. The
  `detects_formats` test of the family and the tests of the `anyformat` crate
  include this file with `include!`, so the file uses only the format type of
  the family and no `use` declarations. `cargo fmt` does not format an included
  file: run `rustfmt --edition 2024` on it.
- Formatting follows `rustfmt.toml` (edition 2024). Run `cargo fmt --all`.

## Format enums

Each family defines its format enum with `anyformat_core::define_formats!`.
Each variant has a stable lowercase identifier, a MIME type, and a list of
the usual file extensions without a dot. Put the most common extension first.

- The bindings expose the identifier to JavaScript and Python. Do not change
  or remove an identifier after it is published.
- The macro makes the enum `#[non_exhaustive]`, so a new variant is not a
  breaking change in Rust.

## Add a format to a family

1. Add a variant to the `define_formats!` block of the family crate, with
   its identifier, MIME type, and file extensions.
2. Add the detection logic to `detect`. The checks run in order, so put a
   specific signature before a general signature that can also match it. If
   the new format needs more leading bytes than the doc comment of `detect`
   states, update that doc comment.
3. Add a positive case to `src/detect_cases.rs` of the family crate. Add a
   negative case to `rejects_unknown_data` when other data can have the same
   signature.
4. Update the "Formats detected today" column in the root `README.md`.

The bindings read the new identifier through `ALL`, `as_str`, and
`mime_type`, so they usually need no change.
