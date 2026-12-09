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

## Commits

When an AI model writes or changes the content of a commit, end the
commit message with one `Co-Authored-By:` Git trailer for each such model.
This applies to every AI agent and harness, for example Claude Code,
Codex, and Antigravity. Give the exact model name and version that ran,
not only the product or harness name, and the no-reply email address of
the model provider: `noreply@anthropic.com` for Anthropic,
`noreply@openai.com` for OpenAI, and
`176961590+gemini-code-assist[bot]@users.noreply.github.com` for Google.
Google has no official no-reply address, so use the GitHub address of the
`gemini-code-assist[bot]` account. An OpenAI model that runs in Codex adds
`(Codex)` after the model name, and a Google model that runs in
Antigravity adds `(Antigravity)`. For example:

- `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`
- `Co-Authored-By: GPT-6.2 Sol (Codex) <noreply@openai.com>`
- `Co-Authored-By: Gemini 4 Neon (Antigravity) <176961590+gemini-code-assist[bot]@users.noreply.github.com>`

Add a trailer only for a model that wrote or changed the commit content,
not for a model that only reviewed or read the change. When a session
changes models, add a trailer for each model that contributed. Put the
trailers together with the other trailers in the last paragraph of the
commit message. Do not put the email address in backticks: GitHub reads
the trailer address as written. A human who amends, rebases, or squashes
AI-written commits keeps their trailers.

Before you file an issue, read `.github/issue-policy.md`.
