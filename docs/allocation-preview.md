# Allocation preview (PR 2)

Implemented on the PR-2 feature branch for **application 0.1.3 (unreleased)**.
The public 0.1.2 executable does not have these options. This is a read-only
execution plan for the future v2 runner. It performs no timed benchmark and
produces no CPU Index. The default v1 benchmark, worker policy, result JSON,
reference and score arithmetic remain unchanged.

PR 3 now provides the separate [v2 execution preview](v2-preview.md) in 0.1.4
source. The allocation inspector itself remains a read-only plan.

## Inspect a server

Build the feature branch on Linux or WSL with the pinned Rust toolchain:

```bash
cargo build --release --locked -p serverbench-cli
./target/release/serverbench info --profile v2-preview
./target/release/serverbench info --profile v2-preview --json > allocation.json
./target/release/serverbench info --profile v2-preview --probe-affinity
```

The optional probe pins a disposable thread to each selected CPU and verifies
its affinity. It leaves the calling thread's affinity and host configuration
unchanged. Failure exits with code 5; a successful probe exits 0. In JSON mode,
stdout contains only the plan. `actual_worker_cpu_ids` remains null: these probe
threads are not timed benchmark workers. No root privileges or runtime tools
are needed. `--quiet` suppresses routine output, including JSON, as with v1 info.

`info` and `info --profile v1 --json` retain the existing system report/format.
On the PR-2 branch, `--profile` is an **info-only** option. The PR-3 branch adds
`benchmark --profile v2-preview` with its own execution identity; see that guide
for release-build requirements and validation limits.

## What the plan means

Separate observations record `/proc/cpuinfo` logical IDs, process affinity,
effective cpuset, online IDs, and their allowed intersection. Missing masks are
explicitly unavailable, unreadable or malformed; planning uses the remaining
known masks and always respects process affinity. An observed empty effective
intersection aborts before workers can be created.

For a finite visible quota, capacity is the minimum of the allowed CPU count
and every known visible ancestor quota/period. The preview worker count is
`min(allowed_count, max(1, ceil(capacity)))`. Comparison and ceiling use integer
rationals with u128 cross-products. Decimal strings preserve exact quota and
period counters above 2^53; the floating-point capacity is display context only.

| Allowed CPUs | Visible quota | Preview workers | Visible capacity |
|---:|---:|---:|---:|
| 8 | 0.5 | 1 | 0.5 |
| 8 | 1.5 | 2 | 1.5 |
| 8 | 4 | 4 | 4 |
| 2 | 4 | 2 | 2 |

V1 continues to use its original floor policy: a 1.5-CPU quota has one worker.
This preview does not rewrite or reinterpret existing v1 results.

CPU and memory limits have distinct finite, confirmed unlimited, unavailable,
unreadable and malformed states. Each controller resolves its own v1/v2 mount
and process membership, including split and hybrid hierarchies. Visible scope
ordinal 0 is the process leaf; larger ordinals are ancestors. Exported plans
contain no cgroup paths or process identifiers.

`max` in v2 and `-1` for the v1 CPU quota establish unlimited **at that scope**.
The real visible v2 hierarchy root has no CPU/memory limit file; its absent
root limit is represented as unlimited only when the mount/membership layout
supports that root interpretation. An absent limit at a namespace boundary
remains unavailable. V1's architecture-dependent large memory sentinel is
retained as a numeric ceiling rather than guessed to be unlimited. Empty
configured v1 cpusets inherit the known parent; an empty effective mask is
literal. Raw per-scope observations remain in JSON.

A known finite ancestor bound remains a useful ceiling even when another
scope is unreadable. The plan retains the error and marks the visible hierarchy
incomplete; it cannot assert that this is the tightest real bound. With no
known finite bound, capacity uses the allowed CPU count while retaining the
unknown limit state. An unlimited visible hierarchy is never proof of unlimited
host resources. `hidden_ancestry_possible` stays true because unprivileged
discovery cannot prove visibility of the host's entire hierarchy.

In a VM, topology and capacity are labelled **guest-visible**. Guest cgroups do
not establish host-side VM scheduling, limits or physical-core ownership.
Otherwise the perspective is process-visible with physical host unverified.
A CPU-equivalent quota is a ceiling, not a reservation.

## Placement and topology

The `physical-first-v1` policy validates reciprocal core sibling lists and
consistent package/die/core/node IDs. It uses `core_cpus_list`, falling back to
`thread_siblings_list` only when the first interface is absent. Groups are
restricted to allowed IDs and sorted by exposed node/package/die/core/lowest
CPU ID. Selection takes one representative per group, then additional SMT
siblings in rounds. A restricted set may contain only one allowed sibling.

Negative/sentinel IDs, missing required topology, nonreciprocal masks, or
contradictory/default core IDs trigger ascending-ID fallback with confidence
`unknown`. Optional die/node/capacity observations may remain unknown. Exposed
topology is not proof of physical host layout. No frequency-based core guessing,
adaptive fastest-core search, NUMA policy change or privileged tuning occurs.

Raw `cpu_capacity` classes and cache level/type/size/sharing are context only.
Cache observations do not determine placement, change a workload's buffer size,
or establish that a workload isolates a particular cache level.

## Preparing the next engine

The core allocation model exposes `signature()` and `changed_since()` for
phase-boundary checks and future preview repeat cohorts. JSON includes
`allocation_signature_sha256`. The versioned, domain-separated SHA-256 covers
observable CPU masks, exact scoped quota configuration/availability, topology,
capacity, placement and ownership policy. Labels, warnings, caches, changing
load, frequency, temperature and memory consumption do not enter the identity.
`execution_signature()` bridges to PR 0's existing preview allocation contract.

PR 3 uses these APIs to take before/after snapshots, create and verify workers,
allocate private state after pinning, and invalidate changed phases. PR 1's
historical v1 cohort identity and comparison behavior remain
unchanged. The plan JSON is an `info` diagnostic, not a schema 2 benchmark or
repeat document; it cannot be passed to `compare` as benchmark evidence.

## Validation and remaining evidence

Synthetic proc/sys fixture tests cover exact quota boundaries and ancestor
minima, sparse IDs above 1023, SMT2/SMT4, restricted siblings, sockets/NUMA,
ARM-style absent die topology, heterogeneous capacity observations, sentinel
and contradictory topology, v1/v2/hybrid mounts, escaped paths, hidden ancestry,
empty masks, availability states, and changing allocation signatures. A runtime
thread probe verifies allowed placement and unchanged caller affinity. Legacy
regression tests pin the old worker policy and historical scores.

These establish functional behavior. Native ARM64/exposed heterogeneous-core
hardware and the controlled delegated 1.5-CPU quota experiment remain external
lab work. No benchmark calibration is established by fixtures, WSL or CI.

Interface references: [Linux CPU topology](https://docs.kernel.org/admin-guide/cputopology.html),
[cgroup v2](https://docs.kernel.org/admin-guide/cgroup-v2.html), and
[CFS bandwidth control](https://docs.kernel.org/scheduler/sched-bwc.html).
