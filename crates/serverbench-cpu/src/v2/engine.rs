use super::{
    counters::{Counters, LiveCounter},
    resources::{self, ResourcePlan, SECOND_NS},
    workload::{self, Batch, Prepared},
};
use crate::workloads::Kind;
use serverbench_core::{
    allocation::AllocationPlan,
    documents::{MetricScope, ReasonCode, Validity},
    v2::{
        Counter, CpuTimeState, Phase, PhaseExecution, PhaseRole, ResourceSample, ThroughputWindow,
        WorkerResult,
    },
    Error, ProgressEvent, Result,
};
use serverbench_metrics::Sampler;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

pub trait Clock {
    fn now_ns(&mut self) -> u64;
}
struct WallClock(Instant);
impl Clock for WallClock {
    fn now_ns(&mut self) -> u64 {
        nanos(self.0.elapsed())
    }
}
pub fn nanos(duration: Duration) -> u64 {
    duration.as_nanos().min(u64::MAX as u128) as u64
}

#[cfg(target_os = "linux")]
pub fn thread_cpu_ns() -> Option<u64> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: time is writable; the clock observes only the calling thread.
    if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) } != 0 {
        return None;
    }
    u64::try_from(time.tv_sec)
        .ok()?
        .checked_mul(SECOND_NS)?
        .checked_add(u64::try_from(time.tv_nsec).ok()?)
}
#[cfg(not(target_os = "linux"))]
pub fn thread_cpu_ns() -> Option<u64> {
    None
}

pub struct TimedWork {
    pub counters: Counters,
    pub start_ns: u64,
    pub finish_ns: u64,
    pub status: Validity,
    pub reason: Option<ReasonCode>,
}
/// No sampling, output or shared throughput increment occurs in this loop.
/// The one post-batch timestamp supplies both bucket selection and deadline.
pub fn work_loop(
    work: &mut impl Batch,
    mut counters: Counters,
    clock: &mut impl Clock,
    duration_ns: u64,
    cancel: &(impl Fn() -> bool + Sync),
    failed: &AtomicBool,
    live: &LiveCounter,
) -> TimedWork {
    let start_ns = clock.now_ns();
    let mut finish_ns = start_ns;
    let mut status = Validity::Valid;
    let mut reason = None;
    while finish_ns < duration_ns {
        if cancel() || failed.load(Ordering::Relaxed) {
            status = Validity::Incomplete;
            reason = Some(ReasonCode::Interrupted);
            break;
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work.execute()));
        let completed_ns = clock.now_ns();
        let monotonic = completed_ns >= finish_ns;
        finish_ns = completed_ns.max(finish_ns);
        let result = match result {
            Ok(result) => result,
            Err(_) => Err(Error::new(1, "preview worker panicked")),
        };
        let failure = match result {
            Err(error) => Some(if error.code == 4 {
                ReasonCode::ChecksumFailed
            } else {
                ReasonCode::WorkerFailed
            }),
            Ok(()) if !monotonic => Some(ReasonCode::WorkerFailed),
            Ok(()) => counters
                .record(completed_ns, live)
                .err()
                .map(|_| ReasonCode::WorkerFailed),
        };
        if let Some(failure) = failure {
            status = Validity::Invalid;
            reason = Some(failure);
            failed.store(true, Ordering::Relaxed);
            break;
        }
    }
    if status == Validity::Valid && counters.batches == 0 {
        status = Validity::Invalid;
        reason = Some(ReasonCode::WorkerFailed);
        failed.store(true, Ordering::Relaxed);
    }
    live.units.store(counters.units, Ordering::Relaxed);
    TimedWork {
        counters,
        start_ns,
        finish_ns,
        status,
        reason,
    }
}

#[derive(Default)]
struct StartState {
    origin: Option<Instant>,
    aborted: bool,
}
#[derive(Default)]
struct Gate {
    state: Mutex<StartState>,
    changed: Condvar,
}
impl Gate {
    fn wait(&self) -> Option<Instant> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while state.origin.is_none() && !state.aborted {
            state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        if state.aborted {
            None
        } else {
            state.origin
        }
    }
    fn release(&self, origin: Instant) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).origin = Some(origin);
        self.changed.notify_all();
    }
    fn abort(&self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).aborted = true;
        self.changed.notify_all();
    }
}
struct AbortOnDrop<'a>(&'a Gate, &'a AtomicBool);
impl Drop for AbortOnDrop<'_> {
    fn drop(&mut self) {
        self.1.store(true, Ordering::Relaxed);
        self.0.abort();
    }
}
struct Finished<'a>(&'a AtomicUsize);
impl Drop for Finished<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Release);
    }
}

pub struct Request<'a> {
    pub root: &'a Path,
    pub allocation: &'a AllocationPlan,
    pub role: PhaseRole,
    pub phase_id: &'a str,
    pub kind: Kind,
    pub duration_ns: u64,
    pub retained_bytes: u64,
    pub headroom_bytes: Option<u64>,
}
pub fn measure(
    request: &Request<'_>,
    cancel: &(impl Fn() -> bool + Sync),
    progress: &mut impl FnMut(ProgressEvent<'_>) -> bool,
) -> Result<Phase> {
    measure_with(request, cancel, progress, &|_| Prepared::new(request.kind))
}

/// Injectable batch preparation is used for deterministic lifecycle/observer tests.
/// Production always uses the fixed Prepared adapter and the same resource plan.
pub fn measure_with<B: Batch + Send>(
    request: &Request<'_>,
    cancel: &(impl Fn() -> bool + Sync),
    progress: &mut impl FnMut(ProgressEvent<'_>) -> bool,
    prepare: &(impl Fn(u32) -> Result<B> + Sync),
) -> Result<Phase> {
    request.allocation.execution_signature()?;
    let count = if request.role == PhaseRole::Single {
        1
    } else {
        request.allocation.worker_count as usize
    };
    let cpus = &request.allocation.selected_cpu_ids[..count];
    let plan = ResourcePlan::new(
        count,
        request.duration_ns,
        request.retained_bytes,
        request.headroom_bytes,
    )?;
    let (resolution, probe_ns, probe_reads) = timer_probe()?;
    // Reserve/touch the complete result and observer buffers before any worker
    // is released. Cancellation only truncates these buffers; it never reallocates.
    let mut windows = resources::buffer(plan.windows)?;
    for index in 0..plan.windows {
        windows.push(ThroughputWindow {
            start_ns: Counter(index as u64 * SECOND_NS),
            end_ns: Counter((index as u64 + 1) * SECOND_NS),
            per_worker_units: resources::zeros(count)?,
            completed_units: Counter(0),
        });
    }
    let mut tails = resources::buffer(count)?;
    let mut workers = resources::buffer(count)?;
    let mut reasons = resources::buffer(8)?;
    let mut samples = resources::buffer((plan.windows + 1) * 2)?;
    let mut outcomes = resources::buffer(count)?;
    let mut live = Vec::new();
    live.try_reserve_exact(count)
        .map_err(|_| resources::resource_error())?;
    for _ in 0..count {
        live.push(LiveCounter::default());
    }
    let gate = Gate::default();
    let failed = AtomicBool::new(false);
    let finished = AtomicUsize::new(0);
    let (ready_tx, ready_rx) = mpsc::channel();
    let (outcomes, samples, collection_ns, observer_cpu, dropped) =
        thread::scope(|scope| -> Result<_> {
            let _abort = AbortOnDrop(&gate, &failed);
            let mut handles = Vec::new();
            handles
                .try_reserve_exact(count)
                .map_err(|_| resources::resource_error())?;
            for (ordinal, cpu) in cpus.iter().copied().enumerate() {
                let (gate, failed, finished, live) = (&gate, &failed, &finished, &live[ordinal]);
                let ready_tx = ready_tx.clone();
                handles.push(
                    thread::Builder::new()
                        .name("preview-worker".into())
                        .stack_size(resources::STACK_BYTES)
                        .spawn_scoped(scope, move || -> Result<_> {
                            let _finished = Finished(finished);
                            let prepared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                                || -> Result<_> {
                                    if !serverbench_system::pin(cpu as usize)
                                        || serverbench_system::affinity()? != [cpu as usize]
                                    {
                                        return Err(Error::new(
                                            4,
                                            "required preview worker pin verification failed",
                                        ));
                                    }
                                    let batch = prepare(cpu)?;
                                    let counters =
                                        Counters::new(plan.windows, request.kind.units())?;
                                    Ok((batch, counters))
                                },
                            ))
                            .unwrap_or_else(|_| {
                                Err(Error::new(5, "preview worker preparation failed"))
                            });
                            let _ = ready_tx.send(
                                prepared
                                    .as_ref()
                                    .map(|_| ())
                                    .map_err(|e| Error::new(e.code, e.message.clone())),
                            );
                            let (mut work, counters) = prepared?;
                            let origin = gate
                                .wait()
                                .ok_or_else(|| Error::new(5, "preview start aborted"))?;
                            let wall_start = nanos(origin.elapsed());
                            let cpu_start = thread_cpu_ns();
                            let mut timed = work_loop(
                                &mut work,
                                counters,
                                &mut WallClock(origin),
                                request.duration_ns,
                                cancel,
                                failed,
                                live,
                            );
                            let cpu_time = cpu_start
                                .zip(thread_cpu_ns())
                                .and_then(|(a, b)| b.checked_sub(a));
                            // CPU-time reads bracket the worker loop. Record the
                            // actual finish after the final CPU read, outside the
                            // per-batch loop, so its accounting interval is inside
                            // the phase wall boundary rather than beyond it.
                            timed.finish_ns = nanos(origin.elapsed()).max(timed.finish_ns);
                            timed.start_ns = wall_start;
                            Ok((timed, cpu_time))
                        })
                        .map_err(|_| Error::new(5, "cannot create preview worker"))?,
                );
            }
            drop(ready_tx);
            for _ in 0..count {
                loop {
                    if cancel() {
                        return Err(Error::new(130, "preview cancelled during preparation"));
                    }
                    match ready_rx.recv_timeout(Duration::from_millis(20)) {
                        Ok(result) => {
                            result?;
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(_) => {
                            return Err(Error::new(5, "preview worker readiness channel failed"))
                        }
                    }
                }
            }
            // Every pinned worker has prepared/touched its private state before release.
            let origin = Instant::now();
            gate.release(origin);
            let observer_start = thread_cpu_ns();
            let sampler_cpus: Vec<_> = request
                .allocation
                .allowed_ids
                .iter()
                .map(|n| *n as usize)
                .collect();
            let collection_start = Instant::now();
            let mut sampler = Sampler::new(request.root, &sampler_cpus, &[]);
            let mut previous = nanos(origin.elapsed());
            let mut next = SECOND_NS;
            let mut collection_ns = nanos(collection_start.elapsed());
            let mut dropped = 0u64;
            while finished.load(Ordering::Acquire) < count {
                let elapsed = nanos(origin.elapsed());
                if elapsed >= next && samples.len() / 2 <= plan.windows {
                    let begin = Instant::now();
                    let approx = live
                        .iter()
                        .map(|c| c.units.load(Ordering::Relaxed) as f64)
                        .sum::<f64>()
                        / (elapsed as f64 / 1e9);
                    let sample = sampler.sample(elapsed as f64 / 1e9, Some(approx));
                    let end = nanos(origin.elapsed());
                    collection_ns = collection_ns.saturating_add(nanos(begin.elapsed()));
                    if end > previous {
                        samples.push(ResourceSample {
                            start_ns: Counter(previous),
                            end_ns: Counter(end),
                            scope: MetricScope::AllowedCpuSet,
                            cpu_utilization_percent: sample.cpu_utilization_percent,
                            steal_percent: sample.steal_percent,
                            counters: BTreeMap::new(),
                            temperature_celsius: None,
                            frequency_mhz: sample.frequency_mhz,
                        });
                        let mut counters = BTreeMap::new();
                        if let Some(memory) = &sample.memory {
                            counters.insert(
                                "memory_total_bytes".into(),
                                Counter(memory.host_total_bytes),
                            );
                            counters.insert(
                                "memory_used_bytes".into(),
                                Counter(memory.host_used_bytes),
                            );
                        }
                        samples.push(ResourceSample {
                            start_ns: Counter(previous),
                            end_ns: Counter(end),
                            scope: MetricScope::SystemVisible,
                            cpu_utilization_percent: None,
                            steal_percent: None,
                            counters,
                            temperature_celsius: sample.cpu_temperature_celsius,
                            frequency_mhz: None,
                        });
                    }
                    previous = end;
                    next = end.saturating_add(SECOND_NS);
                    if !progress(ProgressEvent::Sample {
                        phase: request.phase_id,
                        duration_seconds: request.duration_ns as f64 / 1e9,
                        sample: &sample,
                    }) {
                        dropped += 1;
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
            let observer_cpu = observer_start
                .zip(thread_cpu_ns())
                .and_then(|(a, b)| b.checked_sub(a));
            for handle in handles {
                outcomes.push(
                    handle
                        .join()
                        .map_err(|_| Error::new(1, "preview worker thread failed"))??,
                );
            }
            Ok((outcomes, samples, collection_ns, observer_cpu, dropped))
        })?;
    let elapsed = outcomes
        .iter()
        .map(|(o, _)| o.finish_ns)
        .max()
        .unwrap_or(0)
        .max(1);
    let window_count = (elapsed.min(request.duration_ns) / SECOND_NS) as usize;
    windows.truncate(window_count);
    let mut total_batches = 0u64;
    let mut total_units = 0u64;
    for (index, window) in windows.iter_mut().enumerate() {
        for (value, (outcome, _)) in window.per_worker_units.iter_mut().zip(&outcomes) {
            *value = Counter(outcome.counters.windows[index]);
        }
        window.completed_units = Counter(
            window
                .per_worker_units
                .iter()
                .try_fold(0u64, |sum, n| checked(sum, n.0))?,
        );
    }
    let mut status = Validity::Valid;
    for (ordinal, (o, cpu_time)) in outcomes.into_iter().enumerate() {
        let tail = o.counters.windows[window_count..]
            .iter()
            .try_fold(o.counters.tail, |sum, n| checked(sum, *n))?;
        tails.push(Counter(tail));
        total_units = checked(total_units, o.counters.units)?;
        total_batches = checked(total_batches, o.counters.batches)?;
        if o.status == Validity::Invalid {
            status = Validity::Invalid;
        } else if o.status != Validity::Valid && status != Validity::Invalid {
            status = Validity::Incomplete;
        }
        if let Some(reason) = o.reason {
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        }
        workers.push(WorkerResult {
            ordinal: ordinal as u32,
            cpu_id: cpus[ordinal],
            status: o.status,
            completed_batches: Counter(o.counters.batches),
            completed_units: Counter(o.counters.units),
            cpu_time_ns: cpu_time.map(Counter),
            cpu_time_state: Some(CpuTimeState::classify(cpu_time, o.finish_ns - o.start_ns)),
            start_offset_ns: Counter(o.start_ns),
            finish_offset_ns: Counter(o.finish_ns),
        });
    }
    let mut samples = samples;
    samples.retain(|s| s.end_ns.0 <= elapsed);
    let coverage = samples
        .iter()
        .filter(|s| s.scope == MetricScope::AllowedCpuSet)
        .try_fold(0u64, |sum, s| checked(sum, s.end_ns.0 - s.start_ns.0))?;
    let signature = request.allocation.signature()?;
    Ok(Phase {
        phase_id: request.phase_id.into(),
        role: request.role,
        status,
        checksums_valid: !reasons.contains(&ReasonCode::ChecksumFailed),
        reason_codes: reasons,
        workload: workload::identity(request.kind),
        nominal_duration_ns: Counter(request.duration_ns),
        elapsed_ns: Counter(elapsed),
        completed_batches: Counter(total_batches),
        completed_units: Counter(total_units),
        total_throughput: total_units as f64 / (elapsed as f64 / 1e9),
        workers,
        throughput_windows: windows,
        tail_units: tails,
        resource_samples: samples,
        execution: Some(PhaseExecution {
            allocation_before_sha256: signature.clone(),
            allocation_after_sha256: Some(signature),
            pinned_cpu_ids: cpus.to_vec(),
            window_coverage_ns: Counter(window_count as u64 * SECOND_NS),
            resource_coverage_ns: Counter(coverage),
            collection_wall_ns: Counter(collection_ns),
            observer_cpu_time_ns: observer_cpu.map(Counter),
            timer_resolution_ns: Counter(resolution),
            timer_probe_ns: Counter(probe_ns),
            timer_probe_reads: probe_reads,
            resource_plan_bytes: Counter(plan.required_bytes),
            dropped_progress_updates: Counter(dropped),
        }),
    })
}
fn checked(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b)
        .ok_or_else(|| Error::new(4, "preview count overflow"))
}
pub fn timer_probe() -> Result<(u64, u64, u32)> {
    #[cfg(target_os = "linux")]
    {
        let mut resolution = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: valid output pointer and a read-only monotonic clock query.
        if unsafe { libc::clock_getres(libc::CLOCK_MONOTONIC, &mut resolution) } != 0 {
            return Err(Error::new(5, "monotonic clock resolution unavailable"));
        }
        let value = (resolution.tv_sec as u64)
            .checked_mul(SECOND_NS)
            .and_then(|n| n.checked_add(resolution.tv_nsec as u64))
            .filter(|n| *n > 0)
            .ok_or_else(|| Error::new(5, "invalid monotonic clock resolution"))?;
        let start = Instant::now();
        for _ in 0..128 {
            std::hint::black_box(Instant::now());
        }
        Ok((value, nanos(start.elapsed()), 128))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(Error::new(3, "preview requires Linux"))
    }
}
