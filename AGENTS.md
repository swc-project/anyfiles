# AGENTS.md

anyfiles processes the file formats of the web. The Rust crates in `crates/`
do the work: `anyfiles` detects the format of every family, and
`anyfiles_<family>` processes one family. Each family has a Node.js package
(napi-rs, `bindings/node/<family>`) and a Python package (PyO3,
`bindings/python/<family>`). See `README.md` for the layout and the commands.

## Checks

Run these before you commit. Their messages say what to fix:

- `pnpm policy`: the repository rules (`.github/scripts/policy.mjs`). Add
  `--base main` to also check the changeset and the docs redirects of your
  change.
- `pnpm lint`: rustfmt and clippy.
- The tests of what you changed, for example `cargo test -p anyfiles` or
  `pnpm turbo run test --filter=@swc/anyfiles-image` (Node.js) and
  `--filter=@swc/anyfiles-image-python` (Python).

When a rule can be checked by a script, add it to the policy, a lint, or a
test, not to this file.

## Judgment rules

No check covers these:

- Code that reads a file must not panic, hang, or allocate without limit on
  any input. The files are untrusted, for example uploads.
- Choose the changeset bump: `patch` for fixes and performance, `minor` for
  new API, and also `minor` for a breaking change while a component is on
  `0.x`.
- The numbers in a migration guide come from a script in `benchmarks/`.
  Change the script and run it again; do not write numbers by hand.
- Use Conventional Commits for commit messages and pull request titles.
- Before you file an issue, read `.github/issue-policy.md`.
