//! Incremental single-preview execution; historical single/repeat paths stay intact.
use crate::{process::Cancellation, single::RunOptions};
use serverbench_core::{
    documents::{Capability, DocumentType, MetricScope, ReasonCode, Validity},
    v2::{
        self, BenchmarkPayload, BuildPolicy, Counter, Document, ExecutionProtocol, Metadata,
        PhaseRole, ProtocolDurations, ScoreStatus,
    },
    Error, ProgressEvent, Result,
};
use serverbench_cpu::{
    v2::{
        engine::{self, Request},
        resources::{self, ResourcePlan},
    },
    workloads::Kind,
};
use serverbench_report::{binary_hash, save_json, timestamp};
use std::{
    collections::BTreeMap,
    path::Path,
    thread,
    time::{Duration, Instant},
};

pub fn build_policy() -> Result<BuildPolicy> {
    if env!("PREVIEW_APPROVED") != "1" {
        return Err(Error::new(2,"v2 preview requires the pinned generic release build; use cargo build --release --locked without profile/RUSTFLAGS overrides"));
    }
    let build = BuildPolicy {
        policy_id: v2::GENERIC_BUILD_POLICY.into(),
        compiler_version: env!("PREVIEW_COMPILER").into(),
        target: env!("PREVIEW_TARGET").into(),
        optimization_level: 3,
        lto: "thin".into(),
        codegen_units: 1,
        panic: "unwind".into(),
        target_cpu: "generic".into(),
        extra_target_features: Vec::new(),
        dependency_lock_sha256: env!("PREVIEW_LOCK_SHA256").into(),
        binary_sha256: Some(binary_hash()?),
        source_commit: None,
    };
    build.validate().map_err(|_| {
        Error::new(
            2,
            "v2 preview compiler/target does not match the pinned generic build policy",
        )
    })?;
    Ok(build)
}
pub fn protocol(options: &RunOptions) -> Result<ExecutionProtocol> {
    let mut durations = ProtocolDurations::for_mode(options.mode);
    if let Some(seconds) = options.sustained {
        if !(10..=86400).contains(&seconds) {
            return Err(Error::new(2, "preview sustained duration must be 10s–24h"));
        }
        durations.sustained_ns = Counter(seconds * resources::SECOND_NS);
    }
    let protocol = ExecutionProtocol {
        protocol_id: v2::ENGINE_PROTOCOL.into(),
        mode: options.mode,
        durations,
        timer_policy: "monotonic-completion-v1".into(),
        window_policy: "worker-completion-1s-v2".into(),
        placement_policy: "physical-first-v1".into(),
        instrumentation_mode: "throughput".into(),
        telemetry_policy: "standard-v1".into(),
    };
    protocol.validate()?;
    Ok(protocol)
}
fn schedule(protocol: &ExecutionProtocol) -> Vec<(PhaseRole, Kind, u64)> {
    let mut phases = vec![(
        PhaseRole::Warmup,
        Kind::Mixed,
        protocol.durations.warmup_ns.0,
    )];
    for role in [PhaseRole::Single, PhaseRole::Multi] {
        for kind in Kind::ALL {
            phases.push((role, kind, protocol.durations.workload_ns.0));
        }
    }
    phases.push((
        PhaseRole::Sustained,
        Kind::Mixed,
        protocol.durations.sustained_ns.0,
    ));
    phases
}
fn capability(value: serde_json::Value, scope: MetricScope) -> Capability<serde_json::Value> {
    Capability::Available {
        source: "preview-engine-v1".into(),
        scope,
        value,
    }
}
pub fn run(
    options: &RunOptions,
    output: &Path,
    cancel: &Cancellation,
    mut progress: impl FnMut(ProgressEvent<'_>) -> bool,
) -> Result<Document> {
    let protocol = protocol(options)?;
    let build = build_policy()?;
    let system = serverbench_system::current()?;
    let allocation = serverbench_system::allocation::current()?;
    let warnings = serverbench_system::preflight(&system, options.strict)?;
    let schedule = schedule(&protocol);
    // Reject the complete fixed plan up front, before an idle interval or worker.
    let mut retained = 0;
    for (role, _, duration) in &schedule {
        let workers = if *role == PhaseRole::Single {
            1
        } else {
            allocation.worker_count as usize
        };
        ResourcePlan::new(workers, *duration, retained, system.memory_headroom_bytes)?;
        retained += resources::output_bytes(workers, *duration)?;
    }
    let mut capabilities = BTreeMap::new();
    capabilities.insert(
        "allocation_plan".into(),
        capability(serde_json::to_value(&allocation)?, MetricScope::Process),
    );
    capabilities.insert(
        "warnings".into(),
        capability(
            serde_json::json!([warnings, allocation.warnings.clone()]),
            MetricScope::Process,
        ),
    );
    let mut document = Document {
        schema_version: 2,
        document_type: DocumentType::Benchmark,
        application_version: env!("CARGO_PKG_VERSION").into(),
        benchmark_schema_version: 2,
        benchmark_contract_id: v2::PREVIEW_CONTRACT.into(),
        protocol_id: v2::ENGINE_PROTOCOL.into(),
        score_model_id: None,
        score_status: ScoreStatus::Uncalibrated,
        status: Validity::Incomplete,
        reason_codes: vec![ReasonCode::IncompleteInterval],
        timestamp: timestamp(),
        build,
        allocation: allocation.execution_signature()?,
        metadata: Metadata {
            label: options.metadata.label.clone(),
            provider: options.metadata.provider.clone(),
            monthly_cost: options.metadata.monthly_cost,
            currency: options.metadata.currency.clone(),
            anonymous: true,
        },
        capabilities,
        payload: BenchmarkPayload {
            protocol,
            phases: Vec::new(),
        },
        scores: serde_json::Value::Null,
    };
    document.validate()?;
    save_json(output, &document, false)?;
    for warning in warnings.iter().chain(&allocation.warnings) {
        progress(ProgressEvent::Message(&format!("WARNING: {warning}")));
    }
    let cancelled = || cancel.is_cancelled();
    progress(ProgressEvent::Message(
        "Preview idle baseline (excluded from throughput)",
    ));
    let cpus: Vec<_> = allocation.allowed_ids.iter().map(|n| *n as usize).collect();
    let mut sampler = serverbench_metrics::Sampler::new(Path::new("/"), &cpus, &[]);
    let idle_start = Instant::now();
    let idle_ns = document.payload.protocol.durations.idle_ns.0;
    let mut next = resources::SECOND_NS;
    let mut idle = Vec::new();
    while engine::nanos(idle_start.elapsed()) < idle_ns && !cancelled() {
        let elapsed = engine::nanos(idle_start.elapsed());
        if elapsed >= next {
            let sample = sampler.sample(elapsed as f64 / 1e9, None);
            progress(ProgressEvent::Sample {
                phase: "Preview idle baseline",
                duration_seconds: idle_ns as f64 / 1e9,
                sample: &sample,
            });
            idle.push(sample.cpu_utilization_percent);
            next = elapsed + resources::SECOND_NS;
        }
        thread::sleep(Duration::from_millis(20));
    }
    document.capabilities.insert(
        "idle_cpu_percent".into(),
        capability(serde_json::json!(idle), MetricScope::AllowedCpuSet),
    );
    let observed: Vec<_> = idle.into_iter().flatten().collect();
    if options.strict
        && !observed.is_empty()
        && serverbench_core::statistics(&observed).average > 20.
    {
        document.status = Validity::Invalid;
        document.reason_codes = vec![ReasonCode::InsufficientResources];
        document.validate()?;
        save_json(output, &document, true)?;
        return Err(Error::new(
            5,
            "strict preview preflight failed: idle CPU utilization exceeds 20%; partial JSON saved",
        ));
    }
    retained = 0;
    for (index, (role, kind, duration_ns)) in schedule.into_iter().enumerate() {
        if cancelled() {
            document.reason_codes = vec![ReasonCode::Interrupted];
            break;
        }
        let before = match serverbench_system::allocation::current() {
            Ok(value) => value,
            Err(error) => {
                fail(&mut document, ReasonCode::AllocationChanged, &error.message);
                break;
            }
        };
        if before.changed_since(&allocation)? {
            fail(
                &mut document,
                ReasonCode::AllocationChanged,
                "allocation changed before phase",
            );
            break;
        }
        let phase_id = format!(
            "preview-{index:02}-{}-{}",
            match role {
                PhaseRole::Warmup => "warmup",
                PhaseRole::Single => "single",
                PhaseRole::Multi => "multi",
                PhaseRole::Sustained => "sustained",
            },
            kind.name()
        );
        progress(ProgressEvent::Message(&phase_id));
        let headroom = serverbench_system::current()?.memory_headroom_bytes;
        let request = Request {
            root: Path::new("/"),
            allocation: &before,
            role,
            phase_id: &phase_id,
            kind,
            duration_ns,
            retained_bytes: retained,
            headroom_bytes: headroom,
        };
        let mut phase = match engine::measure(&request, &cancelled, &mut progress) {
            Ok(phase) => phase,
            Err(error) => {
                if cancelled() || error.code == 130 {
                    document.status = Validity::Incomplete;
                    document.reason_codes = vec![ReasonCode::Interrupted];
                } else {
                    fail(
                        &mut document,
                        if error.code == 5 {
                            ReasonCode::InsufficientResources
                        } else {
                            ReasonCode::WorkerFailed
                        },
                        &error.message,
                    );
                }
                break;
            }
        };
        match serverbench_system::allocation::current() {
            Ok(after) => {
                phase.execution.as_mut().unwrap().allocation_after_sha256 =
                    Some(after.signature()?);
                if after.changed_since(&before)? {
                    phase.status = Validity::Invalid;
                    phase.reason_codes.push(ReasonCode::AllocationChanged);
                }
            }
            Err(_) => {
                phase.execution.as_mut().unwrap().allocation_after_sha256 = None;
                phase.status = Validity::Invalid;
                phase.reason_codes.push(ReasonCode::AllocationChanged);
            }
        }
        retained += resources::output_bytes(phase.workers.len(), duration_ns)?;
        let status = phase.status;
        let reasons = phase.reason_codes.clone();
        document.payload.phases.push(phase);
        if status != Validity::Valid {
            document.status = status;
            document.reason_codes = reasons;
        }
        document.validate()?;
        save_json(output, &document, true)?;
        if status != Validity::Valid {
            break;
        }
    }
    if document.payload.phases.len() == 12
        && document
            .payload
            .phases
            .iter()
            .all(|p| p.status == Validity::Valid)
        && document.status != Validity::Invalid
        && !cancelled()
    {
        document.status = Validity::Valid;
        document.reason_codes.clear();
    } else if cancelled() && document.status != Validity::Invalid {
        document.status = Validity::Incomplete;
        document.reason_codes = vec![ReasonCode::Interrupted];
    }
    document.validate()?;
    save_json(output, &document, true)?;
    Ok(document)
}
fn fail(document: &mut Document, reason: ReasonCode, message: &str) {
    document.status = Validity::Invalid;
    document.reason_codes = vec![reason];
    document.capabilities.insert(
        "last_failure".into(),
        capability(serde_json::json!(message), MetricScope::Process),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_protocol_is_opt_in_bounded_and_fixed_order() {
        let mut options = RunOptions {
            mode: serverbench_core::Mode::Quick,
            sustained: None,
            strict: false,
            metadata: serverbench_core::Metadata::default(),
        };
        let protocol = protocol(&options).unwrap();
        assert_eq!(protocol.protocol_id, v2::ENGINE_PROTOCOL);
        assert_eq!(schedule(&protocol).len(), 12);
        assert_eq!(
            schedule(&protocol).iter().map(|(_, _, d)| *d).sum::<u64>()
                + protocol.durations.idle_ns.0,
            80_000_000_000
        );
        for duration in [0, 1, 9, 86401, u64::MAX] {
            options.sustained = Some(duration);
            assert!(super::protocol(&options).is_err());
        }
        options.sustained = Some(86400);
        super::protocol(&options).unwrap();
        if cfg!(debug_assertions) {
            assert!(build_policy().is_err());
        }
    }
}
