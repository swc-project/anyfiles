# AGENTS.md

anyfiles processes the file formats of the web. The Rust crates in `crates/`
do the work: `anyfiles` detects the format of every family, and
`anyfiles_<family>` processes one family. Each family has a Node.js package
(napi-rs, `bindings/node/<family>`) and a Python package (PyO3,
`bindings/python/<family>`). See `README.md` for the layout and the commands.

## Checks

Run these before you commit. Their messages say what to fix:

- `pnpm policy`: the repository rules (`.github/scripts/policy.mjs`). On a
  branch, it also checks the changeset and the docs redirects of the change
  since `main`. Fix the code, not the policy.
- `pnpm lint`: rustfmt and clippy.
- The tests of what you changed, for example `cargo test -p anyfiles` or
  `pnpm turbo run test --filter=@swc/anyfiles-image` (Node.js) and
  `--filter=@swc/anyfiles-image-python` (Python).

When a rule can be checked by a script, add it to the policy, a lint, or a
test, not to this file.

## Licenses

anyfiles is licensed under Apache-2.0, and its packages ship compiled
binaries. Code that you port into it must allow that.

- Before you read an implementation for a port, trace the files you need
  to their original upstream project. A wrapper can bundle or translate a
  component with a different license. For each component you plan to port,
  check the license files, notices, and file headers that apply to those
  paths at the exact upstream release or commit.
- Do not read, port, or copy code, tables, or strings from a project under a
  copyleft license (GPL, LGPL, AGPL, or MPL), for example FFmpeg,
  libimagequant, mutagen, MuPDF, or Poppler. To give the same results as
  such a project, implement from public specifications, and compare with the
  output of the program, not with its source.
- For a permissive port (for example MIT, BSD, or Apache-2.0), record the
  upstream URL, release or commit, and ported file paths in the family
  crate's `THIRD_PARTY_NOTICES.md`. Preserve the applicable license text,
  copyright notices, and required attributions from the original component
  and any wrapper code you port. Ship the same file in the family's
  Node.js and Python packages.
- If you are not sure about the license of a source, stop and ask the
  human.

`pnpm policy` (`source-licenses`) rejects references to the sources of
known copyleft projects. It cannot find every port, so these rules still
apply when the check passes.

## Issues

Before you file an issue, read `.github/issue-policy.md`.
