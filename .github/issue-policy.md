<!-- Agents read this file before they file an issue. AGENTS.md points here. -->
# Issue policy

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

