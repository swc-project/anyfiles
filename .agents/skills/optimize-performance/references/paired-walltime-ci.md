# Paired Wall-Time CI Reference

Read this before dispatching, auditing, or extending the paired wall-time measurement in `.github/workflows/paired-walltime.yml`.
The implementation is `.github/scripts/paired-walltime.mjs`; usage is in
[benchmarks/README.md](../../../../benchmarks/README.md#paired-wall-time-comparison).

## Existing measurement boundary

- The targets are the divan `[[bench]]` targets of the workspace packages, which the script finds with `cargo metadata`: today `archive`, `audio`, `detect`, `font`, `image`, and `pdf` (`crates/*/benches/<target>.rs`). The script builds them with `cargo bench --locked --no-run`, which uses the release profile settings (LTO, one codegen unit). It measures cases present in both builds. Check `head_only` and `base_only`; a successful run can still omit required cases.
- A case ID is the path that divan filters by: the target, the benchmark name, and the argument, for example `image::image/decode_bytes::Png` or `font::font/convert_collection`.
- The `targets` input selects the targets to build and measure. The default, `affected`, keeps only the targets whose package, or a workspace package that it uses, contains a file changed between base and head. A used package is a normal or build dependency of the target's package, a dev-dependency of the target's package (for example `anyfiles_malloc`), or a normal or build dependency of these. Changes to Markdown files and to `crates/*/tests/` are ignored, as in `.github/scripts/benchmark-changes.mjs`. A change to `Cargo.toml`, `Cargo.lock`, the Rust toolchain file, `.cargo/`, the workflow, or the script selects all targets. Use `all` or a comma-separated list to measure other targets. `skipped_targets` in `results.json` lists the targets that did not run.
- Each round runs each benchmark function, with all its arguments, once with each binary in the same job. Odd rounds run base first; even rounds run head first. Each recorded value is divan's median time per iteration in nanoseconds, not process startup time or the workflow duration.
- Defaults are 6 rounds and divan options `--min-time 0.3` with the default sample count (100). `rounds` must be a positive even integer. The script also reads `PAIRED_WALLTIME_MIN_TIME`, `PAIRED_WALLTIME_SAMPLE_COUNT`, and `PAIRED_WALLTIME_MAX_TIME`, but the existing workflow exposes none of them as dispatch inputs.
- The workflow is dispatch-only and is used by this skill. It does not run for pushes or pull requests, and it does not use CodSpeed. A matrix runs one job per architecture: `ubuntu-24.04` (x86_64) and `ubuntu-24.04-arm` (arm64). Each job checks out and builds base and head once in the same Cargo target directory, then runs both on that runner in alternating rounds, so base and head share the runner noise. Never compare a time from one job with a time from another, and never compare architectures. Hosted runners can differ across jobs; every artifact records the CPU and runner information of its job.
- The driver script comes from the dispatch revision; the job copies it outside the checkout before switching revisions. Both builds use head's Rust toolchain (`RUSTUP_TOOLCHAIN`). Benchmark definitions, inputs, manifests, Cargo configuration, and features still come from each measured revision: inspect them for identical workloads and settings.
- The artifact contains raw round estimates and a rendered summary. It does not include statistical confidence intervals, raw divan samples, flamegraphs, or allocation profiles. Use optional diagnostic tools separately when needed.

## Base and head comparison

The workflow must exist on the default branch for manual dispatch. If dispatch is unavailable, report the blocker; do not create experiment PRs to trigger measurement.

Push task-owned branches, resolve comparison refs to immutable SHAs, and dispatch:

```bash
gh workflow run paired-walltime.yml --ref <workflow-branch> \
  -f base=<base-sha> -f head=<head-sha> -f rounds=6
```

- The inputs are `base` and `head` (both required), `targets` (`affected`, `all`, or a comma-separated list; default `affected`), and `rounds` (positive even integer; default 6). `head` is the measured head, not the dispatch revision. Keep the workflow branch at a recorded fixed revision across comparable runs. One dispatch starts both architecture jobs.
- Run standalone (attempt versus parent), marginal (integration plus attempt versus integration), and cumulative (integration plus attempt versus frozen trunk) comparisons. Reuse a run only when both base and head SHAs match exactly.
- Record dispatch time and workflow revision. Identify the matching task-owned run by event, dispatch SHA, time, and run ID:

```bash
gh run list --workflow paired-walltime.yml --event workflow_dispatch \
  --branch <workflow-branch> --json databaseId,headSha,createdAt,status,url
```

- Follow the environment's supported run-wait mechanism for that run ID. Ignore cancelled or superseded runs. Download each run into a separate directory:

```bash
gh run download <run-id> --name paired-walltime-x86_64 --dir <x86_64-artifact-directory>
gh run download <run-id> --name paired-walltime-arm64 --dir <arm64-artifact-directory>
```

- An architecture job can fail while the other succeeds. Treat the missing architecture as a measurement failure and retry it once if the cause is transient. The step summary of each job shows the same rendered Markdown.
- Verify full `base_sha` and `head_sha`, `environment.arch`, rounds, divan options, and benchmark identities in each `results.json`. The Actions run's `headSha` is the dispatch revision, which need not be the measured head. If concurrent dispatches are possible, inspect artifact identities; never choose the latest run by list order.
- Retain both architectures' `results.json` and `summary.md`, run URL, workflow/script revision, build settings, and any measured-to-published SHA mapping. Missing or failed baselines are measurement failures, not regressions.
- Pull requests and pushes never start this workflow. A CodSpeed result of the Benchmark workflow does not substitute for an attempt's exact-SHA comparison.

## Read results and account for noise

For `schema_version: 1`, `results.json` contains:

- `base_sha`, `head_sha`, and `environment` (`arch`, CPU model, topology, caches, SIMD flags, OS/kernel, runner image/name, and Rust version);
- `rounds`, `divan` (`sample_count`, `min_time`, and `max_time`; `null` means the divan default), and `threshold` (currently `0.02`);
- `targets` and `skipped_targets`;
- `benchmarks`, each with `target`, `id`, and aligned `base` and `head` arrays of per-round nanosecond estimates;
- `head_only` and `base_only` lists of unmatched benchmark functions or case IDs.

Validate the schema and require every frozen target and related `(target, id)` pair to have the expected number of finite positive estimates. Compare the same cases and operations in both revisions. New, removed, renamed, skipped, or failed cases do not establish an improvement.

For each case, calculate `head[r] / base[r]` per round. The summary's change is the median paired ratio minus one. Its displayed base/head times are separate medians, so their ratio need not equal the reported change. A case appears as faster or slower only when all rounds agree on direction and the absolute median change is at least 2%. Omitted cases still need inspection for the skill's portfolio and regression rules.

Cases that take a few nanoseconds, for example most `detect` cases, are the noisiest. Do not accept an attempt on the evidence of such cases alone; confirm the effect with a repeat run or with slower related cases.

Use the per-round portfolio calculations and acceptance rules in `SKILL.md`. Preserve pairing when aggregating. The agreement rule and observed range are noise checks, not confidence intervals. Retain both original and repeat runs; do not repeat until a favorable result appears. If noise, CPU differences, or disagreement between architectures leave the effect unresolved, report it as inconclusive.

## Temporary harness branches

Use temporary plumbing only when the existing suite does not cover the requested operation or cannot compare base and head. Keep it on task-owned branches without PRs.

- Create a harness branch from frozen trunk. Commit only benchmark definitions, inputs, required manifests, and workflow/script changes. Record all temporary paths and manifest hunks. This harness-only revision supplies the cumulative baseline and independent attempt parent for measurement.
- Reuse the paired workflow's same-job, alternating-order design. A new divan `[[bench]]` target is measured automatically; add cases to an existing target when that is enough. For a binding boundary, add a paired elapsed-time harness that exercises the public Node.js or Python operation with consistent runtime settings and runs in both architecture jobs. Verify that the base API supports the identical workload before changing production code.
- Keep setup outside the measured operation unless it belongs to the requested boundary. Prevent elimination of Rust inputs/results with `divan::black_box`. Keep case identities and inputs stable. Do not compare changed workloads under the same ID.
- Push the task-owned harness branch and dispatch the workflow there. Keep the driver revision fixed across that set of comparisons. If measurement settings or plumbing must change, document why and remeasure all affected comparisons with matching plumbing.
- Create attempts from the harness baseline or a measured dependency. Keep a measured integration branch containing the same harness and accepted optimizations. Every baseline and head must contain identical plumbing; never bootstrap optimized production code onto a baseline.
- On acceptance, create a publication branch from trunk or the dependency's publication branch. Transfer only the accepted production commit. Verify one optimization commit relative to its parent, identical production diffs, correctness, and no temporary harness ancestry or hunks. If transfer changes production code, remeasure before publication.
- Preserve measured/published SHA mappings and CI evidence. Delete only task-owned temporary branches after finishing; retain accepted publication branches. Verify no temporary changes or commits entered any published branch.

## Failures and reporting

Fix build, harness, parsing, and artifact failures before interpreting results. Retry a clearly transient Actions failure once. Treat repeated failures, missing runner access, missing permissions, or non-comparable workloads as measurement blockers.

Keep performance reporting non-blocking; do not add failing regression limits. Keep workflow token permissions minimal, do not execute untrusted code with `pull_request_target`, and use the job summaries and artifacts. Manual dispatch produces a summary and one artifact per architecture without creating an experiment PR.
