---
name: design-binding-api
description: "Design the public Node.js and Python API of a new anyfiles binding feature, or a large change to one. Validate each draft with one independent subagent for each major npm or PyPI package that the feature replaces, fix the gaps that the subagents report, and repeat until every in-scope use case of every package is supported. Use only when a human explicitly invokes $design-binding-api or /design-binding-api."
argument-hint: "[feature, family, or package names]"
disable-model-invocation: true
---

# Design Binding API

Design the public API of a binding feature so that the users of every major
package in the Node.js and Python ecosystems can migrate to anyfiles. The
design is complete only when each of these users can do every in-scope use
case of their package with the new API.

Each package gets its own independent subagent. The subagent represents the
users of that package: it collects the real use cases of the package and
tries to write each one with the draft API. You repeat this loop until no
subagent finds a gap:

1. Design the API.
2. Validate the draft with one subagent for each package.
3. Read the reports and fix the design.

Start only when a human invokes this skill directly. Do not start it from
another skill, an agent, or an automation.

This skill produces a design. Do not change the code of the repository while
you design. If the task also includes the implementation, start it only after
the human approves the final design.

## 1. Define the scope

Find the feature, the family, and the ecosystems from the request. By
default, design for both Node.js and Python, because the two bindings of a
family expose the same API. `pnpm policy` checks that both bindings export
the same functions.

Write a scope statement of one short paragraph. Say what the feature does,
which inputs and outputs it has, and what it does not do. The scope statement
decides which use cases are in scope, so make it specific. Example: "Resize
and crop decoded RGBA images. Encoding, color management, and animation are
out of scope."

If the request does not make the scope clear, ask the human before you
continue. A scope that is too wide makes the loop never end. A scope that is
too narrow hides real gaps.

## 2. Learn the current API and its conventions

Read these files. Do not rely on memory.

- `AGENTS.md` and `.github/scripts/policy.mjs`: the repository rules. The
  policy checks the Node.js and Python names, the `Sync` suffix, the
  exports, and the API docs of each binding.
- `apps/docs/docs/api/<family>.md`: the documented public API of the family.
- `bindings/node/<family>/index.d.ts`, and
  `bindings/python/<family>/python/anyfiles_<family>/__init__.py` and
  `_native.pyi`: the public names and types.
- `packages/utils`: the shared Node.js helpers for file paths and streams.
- `apps/docs/docs/guide/node/` and `apps/docs/docs/guide/python/`: the
  migration guides, which show how anyfiles maps the API of other packages.
- `crates/anyfiles_<family>/src`: what the Rust code can do today.

Write down the conventions that the new API must follow. Examples: the
asynchronous default and the `Sync` suffix in Node.js, `camelCase` and
`snake_case` names, `null` and `None`, options objects and keyword-only
arguments, error codes and exception classes, the input types (`Uint8Array`,
`Buffer`, `bytes`, file paths, and streams), and the types that the family
already has. Reuse an existing type when it fits.

## 3. Select the packages

For each ecosystem in scope, list the packages that do the feature today and
whose users would migrate to anyfiles. Select:

- The packages with the most users. Collect weekly npm downloads or monthly
  PyPI downloads, and note the date.
- Packages with a different API style, even with fewer users. Examples: a
  streaming API, a command-line wrapper, or a package that a framework uses
  internally.
- The packages that the human names.

Usually 3 to 6 packages for each ecosystem are enough. For a large package
that does many things, for example `sharp` or `Pillow`, include only the part
of the package that is in scope.

```sh
# npm weekly downloads
curl -s https://api.npmjs.org/downloads/point/last-week/<pkg>
# npm metadata
npm view <pkg> version description repository.url types --json
# PyPI monthly downloads
curl -s https://pypistats.org/api/packages/<pkg>/recent
# PyPI metadata
curl -s https://pypi.org/pypi/<pkg>/json
```

Tell the human which packages you selected and why, then continue. Each
package costs one subagent in each round.

## 4. Write the draft

Make a working directory outside version control. In a T3 Code worktree, use
`.t3-tmp/design-binding-api/<feature>/` at the repository root. Otherwise,
use the system temporary directory. Write each draft to a new file:
`api-v1.md`, `api-v2.md`, and so on. Do not overwrite an older draft, because
the subagents of a round must read the same text.

Each draft has these sections:

1. **Scope**: the scope statement from step 1.
2. **Node.js API**: the TypeScript declarations, as they will appear in
   `index.d.ts`, with doc comments.
3. **Python API**: the type stubs, as they will appear in `_native.pyi`, with
   docstrings, and the names that `__init__.py` adds.
4. **Equivalence**: a table that maps each Node.js name to its Python name.
5. **Behavior**: errors, limits, defaults, threading, buffer ownership, and
   edge cases, for example empty input or a corrupt file.
6. **Examples**: short examples of the main use cases in both languages.
7. **Decisions**: the decision log from step 6. It is empty in `api-v1.md`.

Rules for the design:

- Design one API that serves the users of all the selected packages. Do not
  copy the API of one package.
- Keep the Node.js API and the Python API equivalent. Use the naming style of
  each language.
- Follow the conventions from step 2. If a use case needs an exception to a
  convention, write the reason in the decision log.
- Prefer a small set of functions that combine well to many special-purpose
  functions.
- Make the API possible to implement in Rust with the crates that the family
  can use. If a part needs a new crate, write it down. If it needs a port,
  identify the original upstream release or commit and files. Check their
  licenses as described in `AGENTS.md`, including any bundled components.
- Write each behavior rule from a public specification or from the observed
  output of a program. Do not write a rule as a port of the source of a
  project under a copyleft license (GPL, LGPL, AGPL, or MPL), for example
  "as `avformat_find_stream_info` of FFmpeg". See the Licenses section of
  `AGENTS.md`.

## 5. Validate the draft with subagents

Start one new subagent for each selected package. Start all the subagents of
a round at the same time, and wait until all of them finish.

- Use a new subagent with an empty context, not a fork of your own context.
  The subagent must judge the draft without your reasons for it.
- Give each subagent the brief in
  [references/validator-brief.md](references/validator-brief.md). Fill in
  each placeholder. Use absolute paths.
- Use the subagent tool of your harness, for example `Agent` in Claude Code
  or `spawn_agent` in Codex. Use the default model unless the human asks for
  another model.
- Each subagent writes its report to the working directory and returns the
  same report in its final message.

## 6. Triage the reports

Read every report. Make one decision for each finding, and add it to the
decision log:

| ID  | Round | Package | Finding | Decision | Reason |
| --- | ----- | ------- | ------- | -------- | ------ |

Use one of these decisions:

- **Accept**: change the API in the next draft.
- **Reject**: keep the API, and give the reason. Examples: the use case is
  already supported and the subagent missed it, or the proposed change breaks
  a convention and the use case has another good solution. Do not reject a
  gap only because it is hard to implement.
- **Out of scope**: the use case is outside the scope statement. Give the
  reason. The human must confirm each of these decisions in step 8.

When two packages need different behavior, look first for one design that
supports both, for example an option. If no such design exists, select one
behavior, write the reason, and tell the human.

Check the claims of a report before you act on them. If a report says that
the draft cannot do something, find the part of the draft that it is about.

## 7. Revise and repeat

If you accepted a change to the API, write the next draft with the change and
the updated decision log. Then do step 5 again for **every** package, not only
for the packages that reported gaps. A change for one package can break the
use cases of another package.

In a new round, also give each subagent the path of its package's report from
the previous round and the decision log. The subagent checks that its old
findings are resolved, checks its old use cases again, and looks for new use
cases. It does not report a rejected or out-of-scope finding again unless it
has new evidence.

Stop the loop when a round has no finding that you accept as a change to the
API. At that point, every in-scope use case of every package must be
**Supported**. A use case that stays **Supported with friction** needs a
reason in the decision log.

If the loop does not stop after 5 rounds, stop it. Report the open findings
and the conflicts to the human, and ask for a decision.

## 8. Report the result

Write the report in the language of the human's request. Include:

1. The final API in Node.js and Python, or the path of the final draft and a
   summary of it.
2. A coverage table: for each package, the number of in-scope use cases and
   the number of supported use cases, and the number of out-of-scope use
   cases.
3. The out-of-scope use cases, with reasons. Ask the human to confirm them.
4. The important decisions, including each conflict between packages and each
   exception to a convention.
5. The number of rounds, and the paths of the drafts and reports.

Then ask the human to approve the design. After approval, implement it in
the Rust crate and in both bindings, update `apps/docs/docs/api/<family>.md`,
and run `pnpm policy`.
The before-and-after code in the reports is a good start for a migration guide
in `apps/docs/docs/guide/node/` and `apps/docs/docs/guide/python/`.
