# AGENTS.md: Rust crates

- In `detect`, put a specific signature before a general signature that can
  also match it. When a format needs more leading bytes, update
  `detect_prefix_len` and the doc comment of `detect`.
- In `anyfiles`, put a detection helper at the crate level only when more
  than one family uses it. Otherwise keep it in a private submodule of the
  family module.
- A new format also goes in the "Formats detected today" column of
  `README.md`, and in the hand-written format types of the bindings
  (`index.d.ts`, `__init__.pyi`) when the family has them.
- Benchmarks: make the inputs outside the measured closure, check once that
  each input gives the expected result, and do not rename a benchmark
  without a reason. CodSpeed compares the results by name.
- When you change the toolchain, check the report of the `Binary size`
  workflow: the release builds compile the standard library with the
  settings in `.github/release-build.env`.
