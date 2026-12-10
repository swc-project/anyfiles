---
name: optimize-performance
description: "Optimize the execution time of the anyfiles Rust crates and bindings with paired wall-time measurements on GitHub-hosted x86_64 and arm64 runners. Measure provisional changes without PRs, publish each accepted optimization in its own draft PR with the `Codspeed` label as soon as it is confirmed, and stack only dependent changes. Use for execution-time optimization, regression investigation, and temporary benchmark harnesses. Use only when a human explicitly invokes $optimize-performance or /optimize-performance."
argument-hint: "[crate, operation, or benchmark names]"
disable-model-invocation: true
---

# Optimize Performance

Act as a performance engineer. Measure provisional changes with paired wall-time runs in GitHub Actions on both architectures without creating pull requests, compare each attempt only with its parent in the same jobs, publish each accepted optimization as one commit in its own draft pull request with the `Codspeed` label as soon as its speedup is confirmed, and continue while a safe evidence-supported hypothesis remains.

## Obey the non-negotiable boundaries

- Publish every independent accepted optimization as its own pull request based directly on the repository trunk (`main`), so that it can be reviewed and merged separately. Do not stack independent optimizations.
- Stack an accepted optimization only when it depends on another unmerged accepted optimization from this task. A dependency exists when the optimization does not apply cleanly to trunk, does not compile or stay correct without the other change, or meets the acceptance thresholds only on top of the other change. Shared files, a shared hot path, or the order of discovery alone are not dependencies. When the dependency has merged, base the optimization on trunk instead.
- Use `gh stack` for all creation, layer addition, pushes, submission, synchronization, rebasing, and restructuring of dependent stacks. Use `gh pr create --draft --base <trunk>` only for independent optimizations.
- Put the `Codspeed` label on every pull request that this skill creates, independent or stacked. If the repository does not have the label, create it once with `gh label create Codspeed` before you create the first pull request.
- Do not verify accepted optimizations together. Each comparison against its parent is the only performance evidence for its pull request. Do not make an integration branch, a combined or cumulative wall-time run, or a combined correctness check of several accepted optimizations.
- Do not inspect, adopt, reuse, modify, rebase, wait for, or otherwise interact with unrelated pull requests or their branches.
- Keep exactly one focused optimization commit in every accepted branch relative to its parent: trunk for an independent optimization or the dependency branch for a stacked layer. Keep exactly one accepted optimization in the corresponding pull request diff. Put the changeset that `pnpm policy` requires for a changed package in the same commit.
- Keep every result identical. Several families give the same results as another library, for example pixelmatch, imagehash, image-q, colorthief, or Pillow, and their tests compare with those results. Do not change an output byte, a returned value, an error, or the public Node.js, Python, or Rust API, unless the user explicitly allows that change.
- Obey the license rules in `AGENTS.md`. Do not read, port, or copy code from a project under a copyleft license to make a path faster. Record a permissive port in the `THIRD_PARTY_NOTICES.md` files of the family.
- Prefer optimizing an existing shared helper at its original definition, for example the shared modules of `crates/anyfiles` (`source`, `isobmff`, `riff`) or `crates/anyfiles_image/src/simd.rs`. Do not copy its functionality into a caller crate or shadow it with a local implementation to optimize it.
- Default to target-independent production changes. Write vector code with the existing portable `fearless_simd` layer (`crates/anyfiles_image/src/simd.rs`), which keeps one source path for every target, including WebAssembly. Unless the user explicitly requests optimization for a named architecture, do not introduce or expand architecture-specific code paths or build configuration, including `cfg(target_arch = ...)`, `cfg!(target_arch = ...)`, `CARGO_CFG_TARGET_ARCH`, `std::arch` or `core::arch` intrinsics, inline assembly, `#[target_feature]`, new runtime CPU-feature detection, or architecture-specific `RUSTFLAGS`, `target-cpu`, or `target-feature` settings. A change to the architecture-gated arms of the `dispatch!` macro or to another existing `target_arch` branch expands architecture-specific code.
- Measure on both architectures. The paired wall-time workflow runs every benchmark on an x86_64 runner and on an arm64 runner. Never use the result of one architecture as permission to specialize production code for it, and never let a win on one architecture hide a regression on the other. The workflow does not measure the WebAssembly builds; keep them building and correct.
- When the user explicitly requests a named-architecture optimization, first confirm that the paired run of that architecture executes the optimized path. If it does not, stop before editing and report the measurement blocker. Scope every performance claim to the measured architecture, retain a correct portable fallback and compatibility with supported targets (including `wasm32-wasip1-threads`), run available cross-target correctness checks, and report every target that was not validated.
- Check staged and committed path lists and inspect the staged diff before every publication. Abandon any hypothesis that changes a result or the public API without the user's permission. Unless the user explicitly requested a named architecture, also abandon any hypothesis that violates the architecture-portability guard instead of asking for permission to retain it.
- Never push the default branch.

## Enforce the measurement contract

- Use the paired wall-time results of `.github/workflows/paired-walltime.yml` with exact base/head SHAs as the source of truth for execution-time comparisons. On each architecture, both revisions run on the same runner in the same job.
- The Benchmark workflow (`.github/workflows/benchmark.yml`) runs CodSpeed CPU simulation on pull requests that change crates, including the draft PRs of this skill. Its report is secondary evidence. It cannot establish a speedup or override a wall-time regression. Never create a pull request only to start it.
- Never support a performance claim with local benchmark output. Use local runs only to check correctness or that a harness starts successfully.
- Compare only results of the same architecture (`paired-walltime-<arch>` artifacts), the same benchmark identities, and the same job. Never compare or pool an x86_64 result with an arm64 result, or a time from one job with a time from another. Hosted runners can use different CPUs across jobs; inspect the recorded environment of every job.
- Default to elapsed time. CodSpeed simulation results, instruction counts, `perf` profiles, flamegraphs, and allocation profiles can explain a hypothesis, but cannot establish a speedup or override a wall-time regression.
- Keep new CI reporting-only for performance changes. Do not add regression limits that fail CI. Preserve existing repository limits unless the user authorizes changing them.
- Read all measurements in each `results.json`, including cases omitted from `summary.md`. The summary reports a change only when every round agrees on its direction and the median paired change is at least 2%. Its `unchanged` label does not prove equivalence or absence of regressions.
- Stop and ask for help instead of substituting uncontrolled measurements when GitHub authentication, permissions, runner availability on either architecture, or a valid base/head comparison cannot be established.

## Inspect before changing anything

1. Identify the code and benchmark cases to optimize. Ask only if neither the request nor the repository reveals a usable target.
2. Identify the requested workload and measurement boundary. Use elapsed time when the request says "faster" or "optimize."
3. Read `AGENTS.md` and the other repository instructions, and inspect only the worktree, trunk, remotes, branches and stacks owned by this task, and existing user changes. Preserve unrelated work without investigating unrelated pull requests.
4. Search manifests, the divan benchmarks in `crates/*/benches`, GitHub workflows, the paired wall-time script, and relevant profiling tools. Prefer `rg` and `git grep`.
5. Confirm GitHub authentication, runner access on both architectures, the `workflow_dispatch` trigger of `paired-walltime.yml` on trunk, and the installed `gh stack` commands. Never substitute another stacked-pull-request tool for dependent stacks.
6. Record the trunk SHA that each attempt starts from. Record the benchmark identities, base revision, workflow/script revision, Rust toolchain, divan version and options, rounds, build features, and for each job the architecture, runner image, and CPU from the artifact `environment`. Keep the workload and settings invariant.

## Establish a valid CI harness

Read [the paired wall-time CI reference](references/paired-walltime-ci.md) before dispatching or changing the harness. Reuse the existing workflow and harness when they cover the target. Its suite measures every divan `[[bench]]` target of the workspace (today `archive`, `audio`, `detect`, `font`, `image`, and `pdf`) on both architectures; `targets` selects them and defaults to `affected`. It does not measure the Node.js or Python bindings.

- Check that the frozen target and related cases exercise the changed code. For uncovered code, add the smallest representative workload on temporary PR-free measurement branches. Extend the paired script only as needed; do not substitute instruction counts for elapsed time.
- Keep setup and teardown outside the measured operation unless they are part of the requested boundary. Protect inputs and results with `divan::black_box`. Follow the benchmark rules of `pnpm policy`: names start with the family, the benchmark uses `anyfiles_malloc`, and the benchmark makes its inputs in code.
- Ensure both revisions use identical benchmark definitions, inputs, toolchain, features, and divan options. The workflow preserves its driver script, but builds benchmark source from each revision; equal case names alone do not establish comparable work.
- If base lacks the harness, bootstrap only benchmark plumbing that exercises unchanged base code. If the required API does not exist on base, stop and report the non-comparable workload.
- Retain raw per-round times, the summary, run URL, and environment of each architecture. Keep optional profile evidence separate from acceptance measurements.

For the Node.js packages (`bindings/node/*`, `crates/anyfiles_napi`, `packages/utils`) and the Python packages (`bindings/python/*`), measure the public entry point with the same inputs, runtime version, flags, release build, warm-up policy, and operation boundary on base and head. A Rust-only comparison does not measure argument conversion, the N-API or PyO3 boundary, thread-pool scheduling, or the release of the GIL. The scripts in `benchmarks/node` and `benchmarks/python` compare with other packages and are diagnostic only. Establish a paired elapsed-time binding harness that runs on both architectures in Actions before accepting a binding optimization; report a measurement blocker if this is unavailable.

When temporary CI is required, follow the [temporary harness procedure](references/paired-walltime-ci.md#temporary-harness-branches). Never create pull requests for measurement branches. Publish only accepted optimization commits on branches based on trunk or their dependency. Record measured/published SHA mappings and verify matching production diffs before publication.

## Run the optimization loop

### 1. Analyze the current result

- Rank the cases with the base times of a paired run of the current trunk on each architecture, for example a run with trunk as both base and head, or an earlier comparison whose base is that trunk SHA. Analyze the frozen target and related cases. Do not invent filter inputs.
- Rank cases by frequency-weighted elapsed time. Inspect the measured paths for repeated work, avoidable allocations, poor locality, expensive conversions, or unnecessary calls. Use available diagnostic profiles to locate costs when useful; they only explain a result.
- Before creating or measuring a provisional attempt, record and freeze the comparable target portfolio, related cases, user-designated or workload-critical protected cases, and case frequencies. Use trustworthy documented production frequencies when available; otherwise assign and disclose an equal frequency of one to every case. Do not change these classifications or weights after seeing provisional results without disclosing the reason and obtaining user approval.
- Select one hypothesis supported by the measured workload and code inspection or available profiles. Before selecting a helper optimization, locate its original definition and callers across crates. Prefer changing that shared implementation and include affected callers in the related benchmark cases before freezing the comparison portfolio.
- Reject a hypothesis that requires new or expanded architecture-specific production code or build settings unless the user explicitly requested optimization for that named architecture. Do not infer such a request from a profile or from the result of one runner.

### 2. Create one provisional attempt

- Do not keep an integration branch that combines accepted optimizations, and do not measure accepted optimizations together.
- Create each attempt as a plain branch from the current trunk SHA, which is its parent. Use an accepted, unmerged optimization branch as the parent only when the attempt depends on it. If the attempt depends on several accepted optimizations in different pull requests, do not combine them; wait until all but one have merged, or ask the user. When using a temporary harness, create attempts on the measurement branches.
- Read and understand the affected path before editing it. Reject the hypothesis immediately if it changes a result or the public API without the user's permission.
- Keep the patch small enough that its benchmark effect is attributable to one idea.
- Run narrow correctness tests first, then the checks that `AGENTS.md` requires: `pnpm policy`, `pnpm lint`, and the tests of the changed crates and packages, for example `cargo test -p anyfiles_image`, `pnpm turbo run test --filter=@swc/anyfiles-image`, and `--filter=@swc/anyfiles-image-python`. For shared helper changes, check the impact on other callers, run their relevant correctness checks, and apply the paired wall-time comparison and acceptance criteria to the target and related cases.
- Stage only intended files and verify that no result or public API changed and no shared helper was duplicated or shadowed. Inspect both the staged diff and each affected function or module's enclosing configuration, inherited `cfg` or `target_feature` attributes, and relevant existing Cargo configuration, build scripts, and compiler flags for `target_arch`, `CARGO_CFG_TARGET_ARCH`, `std::arch`, `core::arch`, runtime feature-detection macros, assembly, architecture-specific flags, or equivalents. Treat a change inside an existing architecture-gated scope as expanding that implementation. Accept it only under the explicit named-architecture exception, then create one provisional optimization commit.

### 3. Push and measure without a pull request

- Push only the task-owned attempt branches with `git push <remote> <branch>`. Do not create a pull request for a provisional attempt or a temporary harness.
- Dispatch `paired-walltime.yml` with exact `base` and `head` SHAs, the frozen positive even `rounds` count (default 6), and `targets`. One dispatch measures both architectures in separate jobs. Run one comparison for each attempt: the attempt against its parent. Do not run marginal or cumulative comparisons of the attempt together with other accepted optimizations. Reuse a run only when its base and head SHAs are identical to those of the comparison. Use the same workflow and script revision for an attempt and its repeat run, including harness-only counterparts when temporary plumbing is required.
- Follow the [dispatch procedure](references/paired-walltime-ci.md#base-and-head-comparison). Wait only for matching task-owned workflow runs. Match event, dispatch revision, run ID, and artifact `base_sha`, `head_sha`, rounds, divan options, architecture, and benchmark identities; do not use the latest run without checking its identity. Ignore cancelled or superseded runs.
- Download or inspect the `paired-walltime-x86_64` and `paired-walltime-arm64` artifacts (`results.json` and `summary.md`). Treat new, removed, renamed, or failed benchmark cases as non-comparable until explained.
- Record the run URL, base/head SHAs, architecture, benchmark identities, exact metrics, summary schema version, and artifact names.

### 4. Compare and decide

- Compare, per architecture, the attempt against its parent. This comparison alone decides acceptance and supports the published PR; do not re-verify the combined effect of accepted optimizations. Require it to satisfy the portfolio and per-case thresholds below on both architectures; never use earlier wins to justify a newly harmful attempt.
- If an attempt based on trunk fails the thresholds but timing and code evidence show that it depends on an accepted optimization, rebase it onto that optimization's branch and measure it again before you classify it as dependent.
- For case `i` and round `r`, use `q[i,r] = head[i,r] / base[i,r]`. Report its change as `median(q[i,*]) - 1`, as the renderer does. Also report the separate base/head median times and the range of paired ratios; the ratio of medians is not the paired median ratio.
- Compute the primary target portfolio ratio in each round as `P[r] = sum(frequency[i] * head[i,r]) / sum(frequency[i] * base[i,r])`. Use `median(P)` as the score and `1 - median(P)` as improvement. Also report the median per-round frequency-weighted absolute time delta, the equal-weight geometric mean of per-case paired median ratios as a secondary statistic, and the distribution of individual changes. Compute all of this separately for each architecture and never mix absolute times from different jobs.
- Require correctness checks to pass. Accept automatically when, on each architecture, the primary portfolio improves in every round, its median improvement is at least 2%, and every individual target and related median regression is below 1%.
- Also accept an isolated non-protected median regression of at least 1% but below 3% when, on each architecture, the primary portfolio improves in every round by a median of at least 5%, no individual median regression reaches 3%, the regression is not repeated across a related workload family, and code or profile evidence explains the tradeoff.
- Do not automatically accept a protected-case median regression of 1% or more or any individual median regression of 3% or more on either architecture. Resolve measurement noise first; for a repeatable tradeoff, keep the attempt, report it, and ask the user to decide.
- Apply the same portfolio reasoning to related cases. Inspect their raw times even when the summary omits them. Do not discard a large target improvement solely because a non-representative case outside the target portfolio has a sub-1% regression.
- Reject a repeatable portfolio slowdown or broad regressions that make the overall effect negative on either architecture. An improvement below 2% is eligible only when the code is equally simple or simpler, a matching repeat run confirms improvement in every round of the comparison on each architecture, and no individual median regression reaches 1% in either run. Report it as a small measured effect below the summary's reporting threshold.
- Re-run each affected exact-SHA comparison once when rounds disagree, a result is near a decision threshold, the two architectures disagree in direction, or timing and diagnostic evidence conflict. Retain both runs and their environments. Do not select favorable rounds, drop outliers after seeing results, pool times from different runners, or treat the 2% reporting rule as a confidence interval. If the repeat remains inconclusive, do not accept the attempt; report the uncertainty and move to another supported hypothesis or finish with the measurement limitation.
- After you create its PR, report an improvement of 5% or more as an intermediate result with exact base/head times, paired percentages and ranges per architecture, the run link, the PR link, and the supporting code or profile evidence before continuing.
- For every accepted tradeoff, report the portfolio score against the parent, secondary geometric means, frequency-weighted absolute time changes, individual regressions, protected-case status, round consistency, and repeat-run evidence when required, on each architecture.
- Publish each accepted optimization as a draft PR as soon as its comparison, and a required repeat run, meets the acceptance criteria. Do not wait for the measurements of other attempts, for other repeat runs, or for the end of the task. Do not collect accepted optimizations to publish them later or together, and never put two optimizations in one PR. While other attempts are still being measured, create the PR first and then return to them:
  - For an independent optimization, push its single-commit branch based on trunk and run `gh pr create --draft --base <trunk> --head <accepted-branch> --label Codspeed`.
  - For a dependent optimization, run `gh stack add <accepted-branch>` when the dependency is already the top of a task-owned stack. Otherwise adopt the dependency and the new branch with `gh stack init --base <trunk> <dependency-branch> <accepted-branch>`. Then run `gh stack submit --auto`, which reuses the existing dependency PR and creates a draft PR for the new layer. Add the label to the new PR with `gh pr edit <new-pr> --add-label Codspeed`.
  - Verify with `gh pr view <pr> --json labels` that the new PR has the `Codspeed` label.
  - If temporary plumbing was used, first transfer only the accepted optimization commit to the publication branch and verify its production diff and correctness there. Never publish provisional, rejected, or harness commits.
- Include the comparison run links, exact metrics, and measured/published SHA mappings in the PR description; for a stacked PR, also name the dependency PR and the reason for the dependency. Attach the created PR to the chat. Keep each accepted branch unchanged.
- After an attempt is conclusively rejected, delete only its task-owned local and remote experiment branches with `git branch -D <attempt-branch>` and `git push <remote> --delete <attempt-branch>`. There is no rejected PR to close. Do not drop an ambiguous tradeoff while awaiting the user's decision, and do not retain a revert commit in an accepted pull request.
- After two failed hypotheses for the same hot path, move to the next evidence-supported target without treating the failures as a reason to finish.

Repeat with fresh measurements and optional profiles from the latest trunk, because the hot path can move after each merged optimization. Do not repeat the hypothesis of an accepted optimization whose PR has not merged yet.

## Handle failures explicitly

- Fix deterministic build, benchmark, or upload failures before interpreting performance.
- Retry a clearly transient Actions failure once. If it repeats, report the evidence and ask for help.
- Treat missing GitHub permissions, unavailable runners on either architecture, and invalid base/head workloads as blockers to measurement.
- Never use `pull_request_target` to run untrusted pull request code.

## Remove temporary CI before finishing

If this task created temporary CI:

1. Verify each published branch has exactly one optimization commit relative to its parent. Verify that the diff of every published branch against trunk contains none of the recorded temporary files or manifest hunks, no changed result or public API, and no duplicated or shadowed shared helper. No temporary harness commit may be reachable from a published branch.
2. Preserve CI run URLs, artifacts, and the mapping from measured SHAs to published commits.
3. Delete the task-owned local and remote measurement, harness, and rejected attempt branches. Do not delete accepted publication branches. No harness or rejected PR should have been created.
4. Verify that each independent PR targets trunk. For each dependent stack, run `gh stack sync --prune` and verify that its bottom PR targets trunk and each later PR targets its dependency. Run normal correctness CI on every published PR.

Do not finish while temporary remote branches remain or any temporary CI change or commit is included in an accepted PR.

## Finish and report

Finish only when the user is satisfied, no safe evidence-supported bottleneck remains, measurement or permissions are blocked, correctness cannot be preserved, or further work requires an unapproved architectural change. Do not finish because an improvement is small, a numeric performance target was reached or missed, several attempts failed, or returns appear to diminish.

Report:

- every accepted optimization, its single-commit pull request with the `Codspeed` label, and why it affects the measured hot path;
- exact before/after times, paired percentages, round ranges, and environments for each architecture, from the associated Actions runs;
- benchmark names, base/head SHAs, run links, and supporting code analysis and any optional profile evidence;
- correctness checks and any required repeat wall-time comparisons;
- for explicitly requested architecture-specific work, the named and measured architecture, its Actions run and exact base/head metrics, the portable fallback, target-scoped claims, the result on the other architecture, cross-target checks, and validation gaps;
- rejected attempts, remaining tradeoffs, and promising next targets;
- which PRs are independent, the order of each dependent stack with the reason for each dependency, and proof that temporary CI changes, commits, and branches were cleaned up and no temporary PR was created.
