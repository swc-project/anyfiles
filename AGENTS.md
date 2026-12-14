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

## Changesets

`pnpm policy` tells you which components need a changeset. See
`.changeset/README.md` for the format. Select the bump level from the
effect on the public API: the Node.js and Python packages. The Rust crates
are not published.

For a component with a version below 1.0.0:

- `minor`: a change that is not compatible. For example, the change removes
  or renames an export, a function, a parameter, an option, a field, or a
  type, changes a signature or the shape of a result, or makes valid input
  an error.
- `patch`: all other changes, for example bug fixes, new features, and
  performance improvements. A new limit that prevents memory exhaustion or a
  very long run time is also a `patch`, even when it rejects a large input
  that worked before.
- Do not use `major`. It releases 1.0.0. Use it only when a maintainer tells
  you to.

For a component at 1.0.0 or later, use `major` for a change that is not
compatible, `minor` for a new feature, and `patch` for a bug fix.

Write the summary for users of the packages. Name the functions, options,
and fields that the change applies to. Name each new error, new limit, and
new field.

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
