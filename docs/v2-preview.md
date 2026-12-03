# CPU v2 execution preview (PR 3)

Merged into main on 3 December 2026 for **application 0.1.4, unreleased**. Main
includes PR 2's allocation planner. The published 0.1.2 binary does not
provide this engine. V1 remains the default benchmark and retains its original
workloads, result format, worker policy, reference and score arithmetic.

## Build and run on Linux or WSL

Use the repository's pinned Rust 1.85.1 toolchain and generic release profile:

```bash
cargo build --release --locked -p serverbench-cli
./target/release/serverbench info --profile v2-preview
./target/release/serverbench benchmark --profile v2-preview --quick \
  --label "Server A preview" --output results/server-a-preview.json
```

Quick mode has 80 seconds of nominal phases, full 495 seconds, extended 1800
seconds, plus preparation and completion tails. For a shorter functional check:

```bash
./target/release/serverbench benchmark --profile v2-preview --quick \
  --sustained 10s --no-progress --label "Server A preview" \
  --output results/server-a-preview-short.json
```

This has 60 seconds of nominal phases. `--sustained` accepts 10 seconds through
24 hours; other durations follow the selected fixed mode. No phase may exceed
24 hours. Existing destinations are refused. `--no-progress` keeps phase
transitions; `--quiet` suppresses routine console output while saving JSON.
The compact-default console request remains a separate planned follow-up.

In WSL, store results on the Linux filesystem, for example
`--output "$HOME/serverbench-results/preview.json"`. The local Windows-mounted
drive run hit the smoke harness timeout while retaining completed checkpoints;
the native Linux filesystem run passed. Checkpoint I/O is outside worker timings
and may add substantial wall time on a slow filesystem.

The preview rejects debug builds, unknown compilers/targets, altered release
profiles, explicit `CARGO_PROFILE_RELEASE_*` overrides and nonempty encoded Rust
flags. It records the actual target, pinned compiler, lockfile SHA-256 and binary
SHA-256. A local dirty build does not claim an exact source commit. Build policy
is provenance, not a signature authenticating the executable.

`--repeat` greater than 1 is rejected for this profile: historical repeat bundles
contain v1 children. Use separate preview files until preview series support is
explicitly introduced. Survey continues to execute v1. Omitting `--profile`
continues to execute v1.

## What is measured

The executing identity is `cpu-v2-preview/core-v2`, under the uncalibrated
`cpu-v2-preview-1` contract. The earlier reader-only `core-v1` identity remains
supported and unchanged. Core-v2 has algorithm version 2,
`prepared-known-answer-v1` verification and `worker-completion-1s-v2` windows.
It is a separate experiment from both CPU v1 and the historical preview fixture.

Phase order is idle baseline, mixed warm-up, all five single-worker workloads,
all five multi-worker workloads, then mixed sustained work. Warm-up has its own
role and raw counts, distinct from the measurement phases. The five workload families
retain the fixed integer, software SHA-256, 64-KiB corpus and 256-record known
answers; compression uses a reset prepared codec and fixed bounded output.
The data diagnostic intentionally still measures JSON allocation, transformation,
sorting, indexing and serialization. This is not a new calibrated workload suite.

Every worker pins to its planned CPU and verifies its affinity before preparing
and touching private input, codec/output state and counter arrays. All workers
report readiness before a shared start gate opens. No governor, priority, NUMA
memory policy, host affinity or cgroup configuration is changed. Placement uses
the [PR-2 allocation policy](allocation-preview.md), including exact quota
ceilings and conservative topology fallback.

Workers keep private one-second completion buckets. Each successful batch uses
one post-batch monotonic timestamp for both its bucket and the next deadline
decision. A completion at exactly 1 second enters `[1s,2s)`; a completion at or
after the nominal phase deadline enters the tail. Zero-completion windows stay
zero. An interrupted final partial window is folded into the explicit tail.
Full-window units plus tail units equal verified worker totals exactly.

Only full-second transitions and final completion publish approximate live
counts to padded atomics. The sampler and display queue never reconstruct the
authoritative work history. Worker start/finish offsets and phase-boundary
thread CPU times are retained. Actual elapsed throughput uses the latest worker
finish, including batch completion tails, rather than delayed terminal output.

## Resources, telemetry and failure handling

The resource plan includes private counters, prepared work/scratch bounds,
2-MiB worker stacks, retained earlier phase output and a 64-MiB reserve. Per-worker
prepared working/scratch budget is 8 MiB; this is a conservative budget, not an
exact resident-set or cache-size measurement. Retained document buffers are
bounded at 256 MiB. Plans that do not fit known headroom fail before workers;
the engine never silently reduces workers, durations or datasets.

Large corpus/output/window/result buffers use fallible reservation and are
prepared before timed execution. The pinned codec's fixed internal constructors
and the 256-record JSON operations use bounded library allocations; those APIs
do not expose a fully fallible allocator. The budget and reserve reduce exposure
to resource exhaustion, but cannot guarantee recovery if the OS kills the process
or aborts an allocator after an unrelated workload consumes memory.

Resource samples have their own actual intervals and scopes. CPU utilization,
steal and representative first-allowed-CPU frequency use `allowed_cpu_set`;
memory totals/used bytes and available CPU temperature use `system_visible`.
Missing observations remain absent/null. System-visible means guest-visible in
a VM and does not establish physical host utilization or sensor values.

Execution evidence records full-window coverage, resource coverage, collection
wall duration, collector-thread CPU time, raw clock-probe cost/resolution and
dropped enabled display updates. Sampling/drain costs can extend past worker
finish; retained resource intervals must fit the measured phase. Collector CPU
time excludes the separate asynchronous terminal writer. Clock overhead is not
subtracted from measurements. This instrumentation still needs empirical overhead
review; these observations do not identify contention causes.

An initial validatable incomplete document is saved before idle/measurement, and
the file is atomically updated after each phase. On SIGINT/SIGTERM, workers finish
their current batch, are joined, and completed verified work is saved. The CLI
exits 130 for interruption. Checksum failure or a worker panic preserves preceding
verified counts and marks the phase/document invalid. Pre/post allocation changes
or an unreadable post-phase allocation also invalidate the run. Preparation/resource
failure retains earlier phase checkpoints. A forced kill can lose the current
phase, while the last fully written checkpoint remains readable.

Worker CPU-time readings have an explicit `cpu_time_state`: `available`,
`unavailable` or `exceeds_wall_interval`. The local WSL smoke observed a raw
CPU-time delta slightly above its wall interval. Such readings remain stored
unchanged and flagged; they must not be interpreted as utilization. They do not
invalidate independently verified throughput counts. Worker wall boundaries
bracket the CPU-time probes with extra phase-boundary clock reads, while batch
accounting still uses one post-batch timestamp. The historical core-v1 CPU-time
validation is unchanged.

## Reading and interpreting results

```bash
./target/release/serverbench compare results/server-a-preview.json results/server-b-preview.json
```

The reader validates core-v2 evidence, units, worker/window/tail sums, timing,
placement and phase order. Preview comparisons identify provenance/compatibility
and remain unscored. The completion console lists raw throughput per phase.
`score_status` is always `uncalibrated`, `score_model_id` and `scores` are null.
There is **no v2 CPU Index** or normalized v1/v2 score difference. Advanced raw
comparison reports, scaling studies and calibration belong to later milestones.

## Validation gate

Tests cover fake-clock boundaries, zero windows, late starts and tails, counter
overflow, cancellation, checksum/panic retention, thread preparation failures,
memory rejection and delayed/blocked observer output. Historical v1 and core-v1
reader/scorer fixtures remain regression evidence. A separate
[engine schema](../schemas/benchmark-engine-v2.schema.json) and synthetic fixture
preserve the historical preview schema.

`scripts/preview-smoke.py BINARY OUTPUT_DIRECTORY` runs a quiet 60-second
nominal preview on at most two allowed CPUs, validates it with the Rust reader,
then interrupts a second run after a completed phase. It verifies exact counters,
CPU placement, binary/lockfile provenance and persisted partial status. The CI
build workflow adds native `ubuntu-24.04` and `ubuntu-24.04-arm` jobs and retains
their JSON artifacts. These runner labels are documented by
[GitHub](https://docs.github.com/en/actions/reference/runners/github-hosted-runners).

Local WSL evidence and native CI jobs are functional checks, not calibration.
Native x86_64/ARM64 worker-accounting and completion/cancellation CI steps passed
in [run 46970602328](https://github.com/elroy910/ServerBenchmark/actions/runs/46970602328),
verified on 3 December. Controlled overhead measurements, quota interventions
and calibration remain external lab requirements. See [STATUS.md](../STATUS.md)
for the evidence actually collected and merge/release state.
