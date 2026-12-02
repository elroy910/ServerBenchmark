# Project status — start here

**Last reviewed: 2 December 2026.** This is the project handover page: what is implemented, what reached `main`, what users can download, and what comes next. It is a dated snapshot, not a live GitHub feed.

## Current position

- **Published release:** [v0.1.2](https://github.com/elroy910/ServerBenchmark/releases/tag/v0.1.2), released 29 October 2026 with all 13 assets; [Latest release](https://github.com/elroy910/ServerBenchmark/releases/latest).
- **Released source:** [`ba58e37`](https://github.com/elroy910/ServerBenchmark/commit/ba58e3753553f57b94e360c204a3f6f4ff800aa8) on `main`.
- **Implemented and pushed:** PR 2 — allocation/topology discovery and CPU selection, on [`codex/pr2-allocation-planning`](https://github.com/elroy910/ServerBenchmark/tree/codex/pr2-allocation-planning), implementation commit [`b418a18`](https://github.com/elroy910/ServerBenchmark/commit/b418a18). Application source version is **0.1.3, unreleased**; this branch has not been merged into `main`.
- **PR-3 feature source:** [`codex/pr3-v2-engine`](https://github.com/elroy910/ServerBenchmark/tree/codex/pr3-v2-engine), based on the PR-2 branch, adds the opt-in executing v2 preview for **0.1.4, unreleased**, implementation commit [`a75ef35`](https://github.com/elroy910/ServerBenchmark/commit/a75ef35). It has not been merged into `main`. Native ARM64 execution evidence remains pending before wider preview use.
- **Released milestones:** PR 0 and PR 1. These are roadmap milestone names; GitHub pull-request numbers may differ.
- **Next work:** review/integrate PR 2 and PR 3, verify native smoke CI including ARM64, then PR 4 — scaling study.
- **Separate pending request:** compact progress by default, detailed live statistics with `--verbose`.
- **Benchmark contract:** CPU v1 remains `cpu-v1-experimental-1`, benchmark version 0.1.0, schema 1. Application releases and benchmark versions are separate.

## Delivery tracker

“Implemented” means working code and relevant checks exist. “In main” means merged/pushed. “Released” means a published downloadable release contains the feature. A plan or a successful local build alone does not establish all three.

| Milestone | Scope | Implemented | In main | First released |
|---|---|---|---|---|
| PR 0 | Document dispatch, preview contracts, fingerprints and v1 regression protection | Yes | Yes | v0.1.2 |
| PR 1 | Fresh-process repeats, result bundles, cohorts and optional conditional intervals | Yes | Yes | v0.1.2 |
| CLI follow-up | Compact progress; `--verbose` selects detailed live stats | No — planned | No | — |
| PR 2 | Allocation/topology discovery, physical-first CPU selection, explicit limit availability | Yes — pushed feature branch | No | — |
| PR 3 | Separate v2 engine and authoritative worker/window accounting | Yes — feature branch; native ARM64 evidence pending | No | — |
| PR 4 | Scaling study | No — planned | No | — |
| PR 5 | Scoped contention telemetry and evidence | No — planned | No | — |
| PR 6 | Degradation analysis, comparison model and offline HTML reports | No — planned | No | — |
| PR 7 | FP64 and fixed working-set diagnostics | No — planned | No | — |
| PR 8 | Fixed-batch latency diagnostic | No — planned | No | — |
| PR 9 | External calibration, reference and promotion | No — planned | No | — |

Implementation tasks, dependencies and acceptance criteria live in the [ordered backlog](docs/plans/implementation-backlog.md). Keep this table short; retain the detailed design there.

## What works today

- Single CPU v1 benchmarks, live statistics, JSON export, labels, compatible comparisons and scheduled surveys.
- `benchmark --repeat N --repeat-pause D`, with original child results and incremental series manifests. `--repeat 1` preserves the single-result behavior.
- Failure/cancellation handling, duplicate detection, descriptive run statistics and allocation/protocol cohorts.
- `compare ... --uncertainty independent-runs` for explicitly conditional inference with sufficient distinct runs. Three runs do not provide a finite two-sided 95% median interval.
- `--no-progress` already hides repeated live-statistic lines while retaining phase messages and final results. Currently `--verbose` adds hashes; compact-by-default output is still planned.
- **PR-2 branch only:** `info --profile v2-preview [--json] [--probe-affinity]` inspects exact visible CPU quota bounds, CPU masks, topology and planned placement. The optional temporary-thread probe verifies allowed affinity without changing the caller. There are no timed v2 workers yet. Read the [allocation preview guide](docs/allocation-preview.md).
- **PR-3 branch:** `benchmark --profile v2-preview` executes the separate `cpu-v2-preview/core-v2` protocol with prepared/pinned workers, private completion windows/tails, thread CPU times and scoped telemetry. Incremental checkpoints preserve completed data on interruption/failure; allocation changes invalidate results. The pinned generic release build is required, and scores remain null. Preview repeats and survey integration remain outside this milestone. Read the [execution preview guide](docs/v2-preview.md).

See [installation and basic use](README.md), the [repeat guide](docs/repeated-runs.md) and [implemented storage contracts](docs/result-contracts.md).

## Verification and limits

For local PR 3: **111 Rust tests**, formatting, Clippy (`-D warnings`), historical/new JSON Schema checks and release-script checks passed. Coverage includes T12–T15: exact fake-clock windows/tails, zero windows, late starts, counter failure, pinned/private preparation, cancellation/checksum/panic retention, memory rejection and observer/output delays. The v1 workload/reference/scorer and historical core-v1 regressions passed unchanged.

A pinned generic release build completed a quiet 60-second-nominal preview on two allowed WSL x86_64 CPUs, then handled SIGINT in a second run with prior phases and partial work readable by the Rust reader. Functional evidence is retained locally in ignored `results/pr3-native-linux-smoke/`; it is not calibration or an overhead baseline. Raw worker CPU-time readings above their wall interval were observed and are preserved with `exceeds_wall_interval` state; they are not utilization. Earlier failed checkpoints remain under ignored results directories. The Windows-mounted-drive smoke hit its 150-second harness timeout; the native Linux filesystem run passed. Use Linux result storage in WSL.

The new CI matrix is configured to perform these functional checks on native x86_64 and ARM64. Its execution results have not yet been verified for PR 3; verify ARM64 evidence before wider preview use. Controlled observer-cost, quota and multi-machine calibration remain outstanding.

For local PR 2: **92 Rust tests**, formatting, Clippy (`-D warnings`), existing JSON Schema checks and release-script checks passed in WSL/on the local checkout. Synthetic proc/sys fixtures and runtime CLI/affinity checks cover T09–T11, including exact rational boundaries above 2^53, SMT2/SMT4 and sparse/restricted masks, v1/v2/hybrid cgroups, namespace/availability distinctions, conservative topology fallback and phase-allocation signature APIs. V1 golden-score/reference and floor-policy regressions passed. CLI tests exercised real plan JSON, plain-text/quiet output, profile argument rejection and per-selected-CPU thread pinning. This is functional evidence, not calibration or an actual v2 throughput run.

The public latest-release metadata and asset count were rechecked on 2 December 2026: it remains **v0.1.2 with 13 assets**. Remote `main` remains `647003c`; PR 2 remains on its pushed branch at `4351a41`. The earlier checksum/executable verification below was performed on 29 October; it does not establish a published 0.1.3 or 0.1.4 release.

For v0.1.2: 72 Rust tests, formatting, Clippy, JSON Schema checks and release-script checks passed. A release-build three-run quick smoke test passed on one WSL CPU, with 10-second sustained phases and 1-second pauses. These were functional checks, not performance calibration.

GitHub [CI](https://github.com/elroy910/ServerBenchmark/actions/runs/40917480619) and the [release workflow](https://github.com/elroy910/ServerBenchmark/actions/runs/40917480929) passed. All four Linux targets built; all executable/archive checksums were verified. The public x86_64 download reported 0.1.2 and passed integrity/workload validation in WSL.

PR 3 supplies an executing, unscored preview with its own protocol/schema while preserving the original read-only core-v1 format. Native ARM64 execution evidence and controlled bare-metal/VM/shared-VPS calibration remain outstanding. Native x86_64/ARM64 CI smoke jobs are configured but are not evidence of successful execution until their runs are verified. No calibrated v2 score exists. The CPU baseline remains experimental; follow the [external validation checklist](docs/validation.md).

## Returning after a break

1. Read this page and its review date.
2. Check your checkout and installed executable:

   ```bash
   git status --short
   git log -5 --oneline
   ./serverbench --version
   ```

3. Compare the checkout with GitHub when needed (`git fetch origin --tags`), and check [Latest release](https://github.com/elroy910/ServerBenchmark/releases/latest). Fetching does not merge changes or update the executable.
4. Read the next milestone's section in the [backlog](docs/plans/implementation-backlog.md), then start a feature branch.

Example handover prompt: “Read STATUS.md, review PR 2/PR 3 and their native smoke evidence, then implement PR 4 from the backlog on a feature branch. Preserve the v1 contract and keep v2 unscored. Leave publishing to me.”

## Keeping this page current

- At feature completion: update the milestone, behavior, verification evidence and review date. Record local implementation separately from merge/release status.
- At merge: record the verified `main` commit and update “In main”.
- At release: verify the published tag/assets, record the first release containing each completed milestone, and refresh the release/check links.
- Put release history in [CHANGELOG.md](CHANGELOG.md), usage in README/guides, and detailed future work in the backlog. Do not mark calibration complete from CI or fixture tests.
