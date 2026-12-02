use serverbench_core::{
    documents::{ReasonCode, Validity},
    v2::PhaseRole,
    Error,
};
use serverbench_cpu::{
    v2::{
        counters::{Counters, LiveCounter},
        engine::{self, Clock, Request},
        resources::{ResourcePlan, MAX_PHASE_NS, SECOND_NS},
        workload::Batch,
    },
    workloads::Kind,
};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

struct FakeClock<'a> {
    values: std::iter::Copied<std::slice::Iter<'a, u64>>,
    reads: usize,
}
impl<'a> FakeClock<'a> {
    fn new(values: &'a [u64]) -> Self {
        Self {
            values: values.iter().copied(),
            reads: 0,
        }
    }
}
impl Clock for FakeClock<'_> {
    fn now_ns(&mut self) -> u64 {
        self.reads += 1;
        self.values.next().expect("unexpected extra clock read")
    }
}
struct FakeBatch {
    count: usize,
    fail: Option<usize>,
    panic: bool,
}
impl Batch for FakeBatch {
    fn execute(&mut self) -> serverbench_core::Result<()> {
        self.count += 1;
        if self.fail == Some(self.count) {
            if self.panic {
                panic!("synthetic failure");
            }
            return Err(Error::new(4, "synthetic checksum failure"));
        }
        Ok(())
    }
}
#[test]
fn completion_boundaries_zero_windows_and_tail_are_exact() {
    let mut clock = FakeClock::new(&[0, 100, SECOND_NS, 3 * SECOND_NS]);
    let mut batch = FakeBatch {
        count: 0,
        fail: None,
        panic: false,
    };
    let live = LiveCounter::default();
    let result = engine::work_loop(
        &mut batch,
        Counters::new(3, 10).unwrap(),
        &mut clock,
        3 * SECOND_NS,
        &|| false,
        &AtomicBool::new(false),
        &live,
    );
    assert_eq!(clock.reads, batch.count + 1);
    assert_eq!(result.counters.windows, [10, 10, 0]);
    assert_eq!(result.counters.tail, 10);
    assert_eq!(result.counters.units, 30);
    assert_eq!(result.counters.batches, 3);
    assert_eq!(result.status, Validity::Valid);
    assert_eq!(live.units.load(Ordering::Relaxed), 30);
}
#[test]
fn delayed_start_and_long_batch_do_not_invent_full_window_work() {
    let mut clock = FakeClock::new(&[2 * SECOND_NS, 5 * SECOND_NS]);
    let mut batch = FakeBatch {
        count: 0,
        fail: None,
        panic: false,
    };
    let result = engine::work_loop(
        &mut batch,
        Counters::new(4, 7).unwrap(),
        &mut clock,
        4 * SECOND_NS,
        &|| false,
        &AtomicBool::new(false),
        &LiveCounter::default(),
    );
    assert_eq!(result.counters.windows, [0, 0, 0, 0]);
    assert_eq!(result.counters.tail, 7);
    assert_eq!(result.start_ns, 2 * SECOND_NS);
    assert_eq!(result.finish_ns, 5 * SECOND_NS);
}
#[test]
fn checksum_failure_and_panic_retain_preceding_verified_batches() {
    for panic in [false, true] {
        let mut clock = FakeClock::new(&[0, 100, 200, 300]);
        let mut batch = FakeBatch {
            count: 0,
            fail: Some(3),
            panic,
        };
        let failed = AtomicBool::new(false);
        let result = engine::work_loop(
            &mut batch,
            Counters::new(1, 11).unwrap(),
            &mut clock,
            SECOND_NS,
            &|| false,
            &failed,
            &LiveCounter::default(),
        );
        assert_eq!(result.counters.units, 22);
        assert_eq!(result.counters.batches, 2);
        assert_eq!(result.status, Validity::Invalid);
        assert!(failed.load(Ordering::Relaxed));
        assert_eq!(
            result.reason,
            Some(if panic {
                ReasonCode::WorkerFailed
            } else {
                ReasonCode::ChecksumFailed
            })
        );
        assert_eq!(clock.reads, 4);
    }
}
#[test]
fn pre_cancelled_and_never_started_workers_are_not_valid() {
    let mut batch = FakeBatch {
        count: 0,
        fail: None,
        panic: false,
    };
    let result = engine::work_loop(
        &mut batch,
        Counters::new(1, 1).unwrap(),
        &mut FakeClock::new(&[50]),
        SECOND_NS,
        &|| true,
        &AtomicBool::new(false),
        &LiveCounter::default(),
    );
    assert_eq!(result.status, Validity::Incomplete);
    assert_eq!(result.counters.batches, 0);
    let result = engine::work_loop(
        &mut batch,
        Counters::new(1, 1).unwrap(),
        &mut FakeClock::new(&[2 * SECOND_NS]),
        SECOND_NS,
        &|| false,
        &AtomicBool::new(false),
        &LiveCounter::default(),
    );
    assert_eq!(result.status, Validity::Invalid);
    assert_eq!(result.counters.batches, 0);
}
#[test]
fn counter_failure_does_not_partly_increment_a_batch() {
    let mut counters = Counters::new(1, u64::MAX).unwrap();
    let live = LiveCounter::default();
    counters.record(1, &live).unwrap();
    assert!(counters.record(2, &live).is_err());
    assert_eq!(counters.units, u64::MAX);
    assert_eq!(counters.windows, [u64::MAX]);
    assert_eq!(counters.batches, 1);
    assert!(counters.record(0, &live).is_err());
    assert_eq!(std::mem::align_of::<LiveCounter>(), 128);
}
#[test]
fn backwards_clock_does_not_become_a_checksum_failure_or_fabricate_work() {
    let mut batch = FakeBatch {
        count: 0,
        fail: None,
        panic: false,
    };
    let result = engine::work_loop(
        &mut batch,
        Counters::new(1, 1).unwrap(),
        &mut FakeClock::new(&[100, 50]),
        SECOND_NS,
        &|| false,
        &AtomicBool::new(false),
        &LiveCounter::default(),
    );
    assert_eq!(result.reason, Some(ReasonCode::WorkerFailed));
    assert_eq!(result.counters.units, 0);
    assert_eq!(result.start_ns, result.finish_ns);
}
#[test]
fn fixed_memory_and_duration_bounds_reject_before_execution() {
    for duration in [0, SECOND_NS - 1, MAX_PHASE_NS + SECOND_NS, u64::MAX] {
        assert!(ResourcePlan::new(1, duration, 0, Some(u64::MAX)).is_err());
    }
    assert!(ResourcePlan::new(0, SECOND_NS, 0, Some(u64::MAX)).is_err());
    assert!(ResourcePlan::new(1, SECOND_NS, 0, None).is_err());
    assert!(ResourcePlan::new(1, SECOND_NS, 0, Some(1024)).is_err());
    assert!(ResourcePlan::new(1, SECOND_NS, u64::MAX, Some(u64::MAX)).is_err());
    assert!(ResourcePlan::new(1024, MAX_PHASE_NS, 0, Some(u64::MAX)).is_err());
    let p = ResourcePlan::new(2, MAX_PHASE_NS, 0, Some(u64::MAX)).unwrap();
    assert_eq!(p.workers, 2);
    assert_eq!(p.windows, 86400);
    assert!(ResourcePlan::new(2, MAX_PHASE_NS, 0, Some(p.required_bytes - 1)).is_err());
    ResourcePlan::new(2, MAX_PHASE_NS, 0, Some(p.required_bytes)).unwrap();
}

struct SleepBatch {
    count: Arc<AtomicUsize>,
    fail_after: Option<usize>,
}
impl Batch for SleepBatch {
    fn execute(&mut self) -> serverbench_core::Result<()> {
        std::thread::sleep(Duration::from_millis(7));
        let n = self.count.fetch_add(1, Ordering::Relaxed) + 1;
        if self.fail_after.is_some_and(|max| n >= max) {
            Err(Error::new(4, "synthetic checksum failure"))
        } else {
            Ok(())
        }
    }
}
#[cfg(target_os = "linux")]
fn runtime_plan() -> serverbench_core::allocation::AllocationPlan {
    serverbench_system::allocation::current().unwrap()
}
#[test]
#[cfg(target_os = "linux")]
fn delayed_observer_and_dropped_output_do_not_lose_worker_windows() {
    let plan = runtime_plan();
    let original = serverbench_system::affinity().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let request = Request {
        root: std::path::Path::new("/"),
        allocation: &plan,
        role: PhaseRole::Single,
        phase_id: "synthetic-delay",
        kind: Kind::Integer,
        duration_ns: 2 * SECOND_NS,
        retained_bytes: 0,
        headroom_bytes: Some(u64::MAX),
    };
    let mut updates = 0;
    let phase = engine::measure_with(
        &request,
        &|| false,
        &mut |_| {
            updates += 1;
            std::thread::sleep(Duration::from_millis(1400));
            false
        },
        &|_| {
            Ok(SleepBatch {
                count: calls.clone(),
                fail_after: None,
            })
        },
    )
    .unwrap();
    assert!(updates >= 1);
    assert_eq!(phase.status, Validity::Valid);
    assert_eq!(phase.throughput_windows.len(), 2);
    assert_eq!(phase.elapsed_ns, phase.workers[0].finish_offset_ns);
    assert_eq!(
        phase.completed_batches.0,
        calls.load(Ordering::Relaxed) as u64
    );
    assert_eq!(
        phase
            .throughput_windows
            .iter()
            .map(|w| w.completed_units.0)
            .sum::<u64>()
            + phase.tail_units[0].0,
        phase.completed_units.0
    );
    assert_eq!(
        phase.execution.as_ref().unwrap().dropped_progress_updates.0,
        updates
    );
    assert!(phase
        .resource_samples
        .iter()
        .all(|s| s.end_ns <= phase.elapsed_ns));
    assert_eq!(serverbench_system::affinity().unwrap(), original);
}
#[test]
#[cfg(target_os = "linux")]
fn runtime_cancellation_retains_partial_window_as_tail_and_reaps_workers() {
    let plan = runtime_plan();
    let calls = Arc::new(AtomicUsize::new(0));
    let request = Request {
        root: std::path::Path::new("/"),
        allocation: &plan,
        role: PhaseRole::Single,
        phase_id: "synthetic-cancel",
        kind: Kind::Integer,
        duration_ns: 4 * SECOND_NS,
        retained_bytes: 0,
        headroom_bytes: Some(u64::MAX),
    };
    let phase = engine::measure_with(
        &request,
        &|| calls.load(Ordering::Relaxed) >= 5,
        &mut |_| true,
        &|_| {
            Ok(SleepBatch {
                count: calls.clone(),
                fail_after: None,
            })
        },
    )
    .unwrap();
    assert_eq!(phase.status, Validity::Incomplete);
    assert_eq!(phase.completed_batches.0, 5);
    assert!(phase.throughput_windows.is_empty());
    assert_eq!(phase.tail_units[0], phase.completed_units);
    let done = calls.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(done, calls.load(Ordering::Relaxed));
}
#[test]
#[cfg(target_os = "linux")]
fn preparation_failure_releases_other_workers_and_resource_rejection_precedes_preparation() {
    let plan = runtime_plan();
    let prepared = AtomicUsize::new(0);
    let mut request = Request {
        root: std::path::Path::new("/"),
        allocation: &plan,
        role: PhaseRole::Multi,
        phase_id: "synthetic-prepare",
        kind: Kind::Integer,
        duration_ns: SECOND_NS,
        retained_bytes: 0,
        headroom_bytes: Some(1),
    };
    let prepare = |_: u32| -> serverbench_core::Result<SleepBatch> {
        prepared.fetch_add(1, Ordering::Relaxed);
        Err(Error::new(5, "synthetic preparation failure"))
    };
    assert!(engine::measure_with(&request, &|| false, &mut |_| true, &prepare).is_err());
    assert_eq!(prepared.load(Ordering::Relaxed), 0);
    request.headroom_bytes = Some(u64::MAX);
    let start = Instant::now();
    assert!(engine::measure_with(&request, &|| false, &mut |_| true, &prepare).is_err());
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(prepared.load(Ordering::Relaxed) > 0);
}

#[test]
#[cfg(target_os = "linux")]
fn busy_worker_cpu_clock_has_recorded_wall_boundaries() {
    let plan = runtime_plan();
    let request = Request {
        root: std::path::Path::new("/"),
        allocation: &plan,
        role: PhaseRole::Single,
        phase_id: "synthetic-busy-clock",
        kind: Kind::Mixed,
        duration_ns: SECOND_NS,
        retained_bytes: 0,
        headroom_bytes: Some(u64::MAX),
    };
    let phase = engine::measure(&request, &|| false, &mut |_| true).unwrap();
    assert_eq!(phase.status, Validity::Valid);
    assert!(phase.completed_units.0 > 0);
    for worker in &phase.workers {
        use serverbench_core::v2::CpuTimeState;
        let wall = worker.finish_offset_ns.0 - worker.start_offset_ns.0;
        match (worker.cpu_time_ns, worker.cpu_time_state) {
            (None, Some(CpuTimeState::Unavailable)) => {}
            (Some(cpu), Some(CpuTimeState::Available)) => assert!(cpu.0 <= wall),
            (Some(cpu), Some(CpuTimeState::ExceedsWallInterval)) => assert!(cpu.0 > wall),
            other => panic!("CPU clock availability contradicts observed readings: {other:?}"),
        }
    }
}
