# Project status — start here

**Last reviewed: 3 December 2026.** This is the project handover page: what is implemented, what reached `main`, what users can download, and what comes next. It is a dated snapshot, not a live GitHub feed.

## Current position

- **Published release:** [v0.1.2](https://github.com/elroy910/ServerBenchmark/releases/tag/v0.1.2), released 29 October 2026 with all 13 assets; [Latest release](https://github.com/elroy910/ServerBenchmark/releases/latest).
- **Released source:** [`ba58e37`](https://github.com/elroy910/ServerBenchmark/commit/ba58e3753553f57b94e360c204a3f6f4ff800aa8) on `main`.
- **Merged into main:** PR 2 — allocation/topology discovery and CPU selection, merge commit [`e1ecd0d`](https://github.com/elroy910/ServerBenchmark/commit/e1ecd0d57fc01b6a44198d209d800030bda18fef), implementation [`b418a18`](https://github.com/elroy910/ServerBenchmark/commit/b418a18). Main application source is **0.1.3, unreleased**; merging does not publish binaries.
- **Separate feature branch:** PR 3's executing, unscored v2 engine is implemented on [`codex/pr3-v2-engine`](https://github.com/elroy910/ServerBenchmark/tree/codex/pr3-v2-engine), implementation [`a75ef35`](https://github.com/elroy910/ServerBenchmark/commit/a75ef35), branch tip `862ca24` when last fetched. Its 0.1.4 source is not merged into main or released. Review that branch and its native CI evidence before integrating it.
- **Released milestones:** PR 0 and PR 1. These are roadmap milestone names; GitHub pull-request numbers may differ.
- **Next work:** review/integrate the PR-3 branch and verify its native CI evidence, then PR 4 — scaling study.
- **Separate pending request:** compact progress by default, detailed live statistics with `--verbose`.
- **Benchmark contract:** CPU v1 remains `cpu-v1-experimental-1`, benchmark version 0.1.0, schema 1. Application releases and benchmark versions are separate.

## Delivery tracker

“Implemented” means working code and relevant checks exist. “In main” means merged/pushed. “Released” means a published downloadable release contains the feature. A plan or a successful local build alone does not establish all three.

| Milestone | Scope | Implemented | In main | First released |
|---|---|---|---|---|
| PR 0 | Document dispatch, preview contracts, fingerprints and v1 regression protection | Yes | Yes | v0.1.2 |
| PR 1 | Fresh-process repeats, result bundles, cohorts and optional conditional intervals | Yes | Yes | v0.1.2 |
| CLI follow-up | Compact progress; `--verbose` selects detailed live stats | No — planned | No | — |
| PR 2 | Allocation/topology discovery, physical-first CPU selection, explicit limit availability | Yes | Yes — e1ecd0d | — |
| PR 3 | Separate v2 engine and authoritative worker/window accounting | Yes — separate feature branch | No | — |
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
- **Main source (0.1.3, unreleased):** `info --profile v2-preview [--json] [--probe-affinity]` inspects exact visible CPU quota bounds, CPU masks, topology and planned placement. The optional temporary-thread probe verifies allowed affinity without changing the caller. Main does not yet execute v2 workers. Read the [allocation preview guide](docs/allocation-preview.md).

See [installation and basic use](README.md), the [repeat guide](docs/repeated-runs.md) and [implemented storage contracts](docs/result-contracts.md).

## Verification and limits

PR-2 branch [CI](https://github.com/elroy910/ServerBenchmark/actions/runs/46514236039) passed and was verified before the 3 December merge. The merge required no conflict resolution; runtime/build inputs match the tested branch tip `4351a41`. Follow-up merge documentation records main/release state separately. The PR-3 engine remains outside this merge.

For local PR 2: **92 Rust tests**, formatting, Clippy (`-D warnings`), existing JSON Schema checks and release-script checks passed in WSL/on the local checkout. Synthetic proc/sys fixtures and runtime CLI/affinity checks cover T09–T11, including exact rational boundaries above 2^53, SMT2/SMT4 and sparse/restricted masks, v1/v2/hybrid cgroups, namespace/availability distinctions, conservative topology fallback and phase-allocation signature APIs. V1 golden-score/reference and floor-policy regressions passed. CLI tests exercised real plan JSON, plain-text/quiet output, profile argument rejection and per-selected-CPU thread pinning. This is functional evidence, not calibration or an actual v2 throughput run.

The public latest-release metadata and asset count were rechecked on 3 December 2026: it remains **v0.1.2 with 13 assets**. The earlier checksum/executable verification below was performed for that release on 29 October; it does not establish a published 0.1.3 release.

For v0.1.2: 72 Rust tests, formatting, Clippy, JSON Schema checks and release-script checks passed. A release-build three-run quick smoke test passed on one WSL CPU, with 10-second sustained phases and 1-second pauses. These were functional checks, not performance calibration.

GitHub [CI](https://github.com/elroy910/ServerBenchmark/actions/runs/40917480619) and the [release workflow](https://github.com/elroy910/ServerBenchmark/actions/runs/40917480929) passed. All four Linux targets built; all executable/archive checksums were verified. The public x86_64 download reported 0.1.2 and passed integrity/workload validation in WSL.

Main includes the preview reader and allocation planner. The executing v2 engine is on the separate PR-3 feature branch; no calibrated v2 score exists. Native evidence for that branch must be reviewed separately. Controlled bare-metal/VM/shared-VPS calibration remains outstanding. The CPU baseline remains experimental; follow the [external validation checklist](docs/validation.md).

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

Example handover prompt: “Read STATUS.md, review the PR-3 feature branch and its native CI evidence, then prepare its integration. Preserve the v1 contract and keep v2 unscored. Leave publishing to me.”

## Keeping this page current

- At feature completion: update the milestone, behavior, verification evidence and review date. Record local implementation separately from merge/release status.
- At merge: record the verified `main` commit and update “In main”.
- At release: verify the published tag/assets, record the first release containing each completed milestone, and refresh the release/check links.
- Put release history in [CHANGELOG.md](CHANGELOG.md), usage in README/guides, and detailed future work in the backlog. Do not mark calibration complete from CI or fixture tests.
