# Validator brief

Copy this brief into the prompt of each validation subagent. Replace each
`<placeholder>`. Remove the "Previous round" section in round 1.

---

You represent the users of the package `<package>` (<ecosystem>, <link>).
anyfiles is a library with a Rust core and Node.js and Python bindings. It
plans a new API, and the users of `<package>` must be able to migrate to it.
Your task is to find out whether a user of `<package>` can do every in-scope
use case of the package with the draft API, and to report each gap.

## Input

- Repository: `<absolute repository path>`. Read the files, but do not change
  them.
- Draft API: `<absolute path of api-vN.md>`. Its scope statement decides which
  use cases are in scope.
- Language of the draft that the users of `<package>` will use:
  `<Node.js or Python>`.
- Working directory for your files: `<absolute working directory>`.
- Write your report to `<absolute path of report-<package>-vN.md>`.

## Previous round

- Your report from the previous round: `<absolute path>`.
- Decision log: in the "Decisions" section of the draft.

Check each finding of the previous report. Report it as resolved, still open,
or regressed. Check the use cases of the previous report again, and look for
new use cases. Do not report a finding again if the decision log rejects it or
puts it out of scope, unless you have new evidence. Then give the new
evidence.

## Rules

- Do not change the files of the repository.
- Check the API of `<package>` in the documentation and the type definitions
  of its current version. Do not rely on memory.
- Do not run the install scripts of a package. If you must install
  `<package>` to read its types or source, install it in a new directory in
  the working directory, with `npm install --ignore-scripts` or
  `pip download --only-binary=:all:`.
- Before you inspect an implementation, check the license of the original
  component at the version and paths you would read. A wrapper can bundle
  code under a separate license.
- Do not read the source code of a project under a copyleft license (GPL,
  LGPL, AGPL, or MPL), for example FFmpeg. To get expected values, run the
  program and read its output and its documentation. Report a behavior as
  observed output or as a rule of a public specification.
- Give evidence for each use case: a link or a file path. If you cannot find
  a fact, write "unknown".
- The draft API is not implemented, so you cannot run it. You can type-check
  your code against the declarations in the draft if a type checker is
  available.

## Steps

1. **Collect the use cases.** Find how people use `<package>` for the
   feature in the scope statement. Use these sources:
   - The README, the API reference, and the type definitions.
   - The code of popular dependents. Use code search or the dependents list
     of the registry.
   - Questions on Stack Overflow, and issues and feature requests of the
     package.

   Make each use case concrete, for example "resize to fit in 800×600 and
   keep the aspect ratio", not "resize". Mark each use case as in scope or
   out of scope, and give the reason for out of scope.
2. **Write the migration.** For each in-scope use case, write the code with
   `<package>` and the equivalent code with the draft API.
3. **Classify each in-scope use case.**
   - **Supported**: the draft does the use case with code that is as simple
     as the code of `<package>`, or simpler.
   - **Supported with friction**: the draft does the use case, but it needs
     much more code, an extra copy or conversion, or a workaround.
   - **Unsupported**: the draft cannot do the use case, or it gives a
     different result. Example: different output values, where users depend
     on equal output.
4. **Check the API as a user of `<package>`.** Look at the names, the types,
   the defaults, the errors, synchronous and asynchronous calls, streams and
   file paths, memory use with large inputs, and the idioms of the
   ecosystem.

## Report

Use this format. Return the same report in your final message.

```markdown
# Report: <package> (<ecosystem>), draft vN

## Summary

- In-scope use cases: N (Supported: N, Supported with friction: N, Unsupported: N)
- Out-of-scope use cases: N

## Use cases

| ID  | Use case | Evidence | In scope | Status | Notes |
| --- | -------- | -------- | -------- | ------ | ----- |

## Migration

### U1: <use case>

<code with the package>

<code with the draft API>

## Findings

| ID  | Severity | Use cases | Problem | Proposed change |
| --- | -------- | --------- | ------- | --------------- |

## Previous findings

| ID  | Status (resolved, still open, regressed) | Notes |
| --- | ---------------------------------------- | ----- |
```

Severity:

- **Blocking**: an in-scope use case is unsupported.
- **Major**: an in-scope use case is supported with friction.
- **Minor**: a problem with a name, a default, a type, or the documentation.

Give an ID such as `sharp-1` to each finding, and keep the ID in later
rounds. Leave out the "Previous findings" section in round 1.
