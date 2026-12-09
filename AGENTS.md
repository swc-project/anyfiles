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

Before you file an issue, read `.github/issue-policy.md`.
