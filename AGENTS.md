# AGENTS.md

Instructions for coding agents that work in this repository. Read
[README.md](README.md) for the project overview, the package names, and the
Turborepo task table.

More specific instructions are in the `AGENTS.md` file of each directory.
Read the file of each directory that you change:

- [`crates/AGENTS.md`](crates/AGENTS.md): the Rust crates.
- [`bindings/AGENTS.md`](bindings/AGENTS.md): rules for both bindings.
- [`bindings/node/AGENTS.md`](bindings/node/AGENTS.md): the Node.js bindings.
- [`bindings/python/AGENTS.md`](bindings/python/AGENTS.md): the Python
  bindings.

## Project summary

anyfiles processes the file formats of the web. The core is Rust. Each format
family (image, audio, video, font, archive, pdf, office) has:

- A Rust crate in `crates/anyfiles_<family>` for processing, for example
  decoding. Today the image and audio crates have code.
- A module in the `anyfiles` crate (`crates/anyfiles/src/<family>.rs`) that
  detects the formats of the family.
- A Node.js binding (napi-rs) in `bindings/node/<family>`, published as
  `@swc/anyfiles-<family>`.
- A Python binding (PyO3 and maturin) in `bindings/python/<family>`, published
  as `anyfiles-<family>`.

The `anyfiles` package detects the format of a file of any family. It has
the same layers: the crate `crates/anyfiles`, the Node.js binding
`bindings/node/anyfiles` (`@swc/anyfiles`), and the Python binding
`bindings/python/anyfiles` (`anyfiles` on PyPI and in imports, private
Turborepo package `@swc/anyfiles-python`). The
bindings of each family also use the crate `anyfiles` for `detect`.

`packages/utils` is the plain JavaScript package `@swc/anyfiles-utils`. It
holds the helpers and types that every Node.js binding shares. It has no
native code.

The repository is a Turborepo monorepo on a pnpm workspace. The Rust crates
are one Cargo workspace, and the Python packages are one uv workspace.

## Commands

Run the commands from the repository root. Install the workspace first with
`pnpm install`.

| Purpose                       | Command                                                   |
| ----------------------------- | --------------------------------------------------------- |
| All tests (Rust and bindings) | `pnpm test`                                               |
| rustfmt and clippy            | `pnpm lint`                                               |
| Format Rust code              | `cargo fmt --all`                                         |
| Tests of one Rust crate       | `cargo test -p anyfiles_image --locked`                   |
| Tests of one Node.js package  | `pnpm turbo run test --filter=@swc/anyfiles-image`        |
| Tests of one Python package   | `pnpm turbo run test --filter=@swc/anyfiles-image-python` |
| Tests of all Node.js packages | `pnpm turbo run test --filter='./bindings/node/*'`        |
| Tests of all Python packages  | `pnpm turbo run test --filter='./bindings/python/*'`      |
| Build the documentation site  | `pnpm turbo run build --filter=@swc/anyfiles-docs`        |
| Benchmarks of one Rust crate  | `cargo bench -p anyfiles_image --locked`                  |

- Clippy runs with `-D warnings`. A warning fails CI.
- Cargo commands in CI use `--locked`. If you change a dependency, commit the
  updated `Cargo.lock`, `pnpm-lock.yaml`, or `uv.lock`.
- Every binding task lists `crates/**` as a Turborepo input. A change to a
  Rust crate makes Turborepo run the binding tasks again.

Before you commit a change, run the checks that apply to it:

- Rust change: `pnpm lint` and `cargo test --workspace --locked`.
- Binding change: also run the tests of the changed Node.js and Python
  packages.
- Documentation site change (`apps/docs`): build the site. The build fails
  on a dead link.

## Documentation site

`apps/docs` is the documentation site, built with Rspress. When you change
the public API of a binding, update the page of its family in
`apps/docs/docs/api`. Keep the Node.js and Python sections of each page
equivalent.

The guide has a separate section for each language. Put a page for Node.js
in `apps/docs/docs/guide/node` and a page for Python in
`apps/docs/docs/guide/python`. Put a page for both languages, for example
the introduction, in `apps/docs/docs/guide`. Add each new page to the sidebar
in `apps/docs/rspress.config.ts`. When you move a page, add a redirect from
the old URL to `apps/docs/docs/public/_redirects`.

The **Performance** section of a migration guide shows the results of a
script in `benchmarks/`. When you add or change a measurement, change the
script and run it again. Do not put numbers from a script that is not in the
repository into a guide. See [`benchmarks/README.md`](benchmarks/README.md).

Cloudflare Pages (project `anyformat`) deploys the site to
<https://anyfiles.swc.rs>. A redirect rule of the `swc.rs` zone sends
<https://anyformat.swc.rs>, the old domain, to the same path on the new
domain. Pages builds `main` for production and other
branches for previews. The build settings are in the Cloudflare dashboard,
not in this repository:

- Build command: `pnpm install --frozen-lockfile --filter @swc/anyfiles-docs && pnpm --filter @swc/anyfiles-docs build`
- Build output directory: `apps/docs/dist`
- Environment variables: `NODE_VERSION=24`, `PNPM_VERSION=12.18.0`, and
  `SKIP_DEPENDENCY_INSTALL=1`. Without `SKIP_DEPENDENCY_INSTALL`, Pages
  finds the root `pyproject.toml` and tries to install the repository with
  pip, which fails.

If you change `packageManager` in `package.json`, also change
`PNPM_VERSION` in the Cloudflare dashboard.

## Add a format family

Copy the structure of an existing family, for example image. Then:

1. Add the binding crates to `members` and the family crate to
   `[workspace.dependencies]` in the root `Cargo.toml`. The `crates/*` glob
   already includes the family crate. Set an explicit initial `version` (for
   example `"0.1.0"`) in `bindings/node/<family>/package.json`,
   `bindings/node/<family>/Cargo.toml`, `bindings/python/<family>/Cargo.toml`,
   and `crates/anyfiles_<family>/Cargo.toml` instead of
   `version.workspace = true`, so the family can be versioned independently.
2. Use the package names `@swc/anyfiles-<family>` (Node.js),
   `@swc/anyfiles-<family>-python` (private Turborepo package), and
   `anyfiles-<family>` (PyPI).
3. Run `pnpm install` and `uv lock`, and commit the lock files.
4. Add the family to the tables in `README.md`. Add a detection module for
   the family to `crates/anyfiles`, and add a `Family` variant, a `Format`
   variant, the detection order, and its samples to the cross-family test in
   `crates/anyfiles/src/lib.rs`.
5. Add a page for the family in `apps/docs/docs/api`, and add the family to
   the sidebar in `apps/docs/rspress.config.ts` and the tables in
   `apps/docs/docs/guide/introduction.md` and `apps/docs/docs/api/index.md`.
   Add the family to the home page. The home page shows what the family
   processes, not the formats that `detect` identifies. When the family
   only detects formats, write `Coming soon.` as its details.

The pnpm workspace (`pnpm-workspace.yaml`) and the uv workspace
(`pyproject.toml`) use globs, so they need no change.

## Binary files

Git LFS stores binary sample files, for example test fixtures.
`.gitattributes` lists the file extensions of each format family.

- Before you add a binary file, make sure that `.gitattributes` has its
  extension. If it does not, add the extension to the section of its family.
  Run `git lfs ls-files` to check that Git LFS stores the file.
- Use lowercase file extensions. The patterns are case-sensitive on Linux.
- Do not add `*.ts`, `*.mts`, or `*.cts`: these are TypeScript files. Name an
  MPEG-TS sample `*.m2ts`.
- If a test reads a sample file and gets a small text file that starts with
  `version https://git-lfs.github.com/spec/v1`, run `git lfs pull`.

## Style

- Formatting follows `.editorconfig`: 4 spaces for Rust, Python, and TOML,
  and 2 spaces for other files. Use LF line endings.
- Write comments and documentation in English. Use short, direct sentences.

## Issues

- File issues that an agent finds by static analysis of source code, by QA,
  from review-bot comments, or by a similar automated method in
  [swc-project/anyfiles-issues](https://github.com/swc-project/anyfiles-issues).
  Do not file them in this repository.
- Do not file issues that are not worth fixing in real-world use. Skip these
  cases:
  - The input is contrived: a file that no encoder, editor, or other tool
    writes, and that no attacker gains from, such as a valid file with
    unusual but harmless field values.
  - The change has no user-visible effect: test harnesses, CI scripts,
    benchmarks, example code, internal APIs with no known caller,
    documentation wording, or duplicates of an existing issue.
- Always file a panic, a crash, a hang, or unbounded memory use for a
  malformed or malicious file. The packages read untrusted files, for example
  uploads.
- Add a label for each format family that the issue affects: `detect`,
  `image`, `audio`, `video`, `font`, `archive`, `pdf`, or `office`. When the
  problem is only in the packages of one language, also add
  `related: Node.js binding` or `related: Python binding`.
- Set the `Priority` and `Effort` GitHub issue fields on each issue in
  anyfiles-issues. Do not use labels for them. Set them with the
  `setIssueFieldValue` GraphQL mutation. Get the field and option IDs from
  the `issueFields` of the `swc-project` organization.
- Choose `Priority` by how much the bug is likely to affect real users:
  - `Urgent`: common files crash or are rejected, a malicious file causes a
    panic, a hang, or unbounded memory use, or the output is corrupt.
  - `High`: wrong results for files that users commonly process, for example
    a wrong detected format, wrong metadata, or a result that differs from
    the package that the API replaces.
  - `Medium`: wrong behavior for less common but realistic files or options.
  - `Low`: rare input, or a problem that users are unlikely to notice.
- Choose `Effort` by the estimated size of the fix: `Low` for a local
  change, `Medium` for a change across several functions or modules, and
  `High` for a design change or a large rewrite.

## Commits and pull requests

- Use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/)
  for commit messages and PR titles, for example `fix(ci): ...` or
  `refactor: ...`.
- Keep one logical change in each commit.
- When an AI model writes or changes the content of a commit, end the
  commit message with one `Co-Authored-By:` Git trailer for each such model.
  This applies to every AI agent and harness, for example Claude Code,
  Codex, and Antigravity. Give the exact model name and version that ran,
  not only the product or harness name, and the no-reply email address of
  the model provider: `noreply@anthropic.com` for Anthropic, `noreply@openai.com` for
  OpenAI, and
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

- Add a changeset file in `.changeset/<short-kebab-name>.md` for every pull
  request that changes published package code, behavior, performance,
  dependencies, or package metadata (anything under `crates/`, `bindings/`,
  or `packages/` that should be released to users):
  - Skip a changeset for changes that do not affect published packages:
    documentation (`apps/docs`, `README.md`, `AGENTS.md`), CI and workflows,
    benchmarks, or test-only changes.
  - Do not bump package versions manually in a pull request. The `Release`
    workflow computes the next version of each component from `.changeset/*.md`
    and commits the version updates.
  - Use YAML frontmatter that lists every affected component and its bump
    level (`major`, `minor`, or `patch`), followed by a short user-facing
    summary:

    ```markdown
    ---
    image: minor
    ---

    Add SIMD-accelerated palette search.
    ```

  - Valid component names are the format families (`anyfiles`, `archive`,
    `audio`, `font`, `image`, `office`, `pdf`, `video`) and plain JavaScript
    packages in `packages/` (`utils`). Each format family entry bumps and
    releases both its Node.js and Python packages together.
  - When a change to shared code affects multiple components, list every
    affected component in the changeset. For example, changing
    `crates/anyfiles/src/image.rs` affects `image` and `anyfiles`; changing
    `crates/anyfiles_malloc` or `crates/anyfiles_napi` affects all eight
    format families; changing `packages/utils` for a binding fix affects
    `utils` and every binding family that needs the updated version.
  - Choose the bump level per component:
    - `patch`: bug fixes, performance improvements, and dependency updates
      that keep the public API compatible.
    - `minor`: new public functions, formats, options, or backward-compatible
      additions. While a component is on `0.x`, also use `minor` for breaking
      API changes unless promoting the component to `1.0.0`.
    - `major`: breaking changes for `1.0.0` and later, or promoting a `0.x`
      component to `1.0.0`.
  - Run `node .github/scripts/release.mjs check` to validate changesets and
    manifest version consistency. CI runs this check on every pull request.
- CI (`.github/workflows/CI.yml`) runs the Rust checks on Linux, the Node.js
  and Python tests on Linux, macOS, and Windows, the Node.js WebAssembly
  tests on Linux, the docs build, and the changeset check. For a pull
  request, the `Changes` job runs `.github/scripts/ci-changes.mjs`, which
  uses `cargo mono changed` to select the jobs and packages that the change
  affects. The other jobs skip the packages that the change does not affect.
  A push to `main` tests everything. When you add a file that more than one
  package reads, for example a shared lock file or configuration file, add
  it to the script. The `CI Done` job fails when the `Changes` job does not
  succeed, or when a job fails or is cancelled. A skipped job does not fail
  it.
- The `Benchmark` workflow (`.github/workflows/benchmark.yml`) runs the Rust
  benchmarks on CodSpeed for each push to `main` and for each pull request
  that changes Rust code. For a pull request, its `Changes` job runs
  `.github/scripts/benchmark-changes.mjs`, which uses `cargo mono changed` to
  select the crates whose benchmarks the change can affect. A push to `main`
  runs every benchmark. CodSpeed comments on the pull request with the
  performance change.
- The `Binary size` workflow (`.github/workflows/binary-size.yml`) builds the
  native module of each binding package and the WebAssembly module of each
  Node.js package for the base branch and for the pull request. It comments on the pull request with the packages whose size
  changed, and does not list the packages with no change. It runs only when
  a pull request changes Rust code or package metadata.
