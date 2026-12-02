use serverbench_core::{documents::Validity, v2::Document};
use std::fmt::Write;
pub fn console(document: &Document) -> String {
    let label = document
        .metadata
        .label
        .as_deref()
        .unwrap_or("Unlabelled server");
    let mut out = format!("ServerBench CPU v2 preview — {}\nProtocol: {}\nStatus: {}\nUncalibrated; scores null; no CPU Index\nPlanned CPUs: {:?}\n",
        super::display_text(label),document.protocol_id, match document.status { Validity::Valid=>"complete",Validity::Incomplete=>"incomplete",Validity::Invalid=>"invalid",Validity::Unavailable=>"unavailable" },document.allocation.selected_cpu_ids);
    for phase in &document.payload.phases {
        let _ = writeln!(
            out,
            "{}: {:.1} {} | {} workers | {:.3}s actual | {} full windows | {:?}",
            phase.phase_id,
            phase.total_throughput,
            phase.workload.unit,
            phase.workers.len(),
            phase.elapsed_ns.0 as f64 / 1e9,
            phase.throughput_windows.len(),
            phase.status
        );
    }
    if !document.reason_codes.is_empty() {
        let _ = writeln!(out, "Reasons: {:?}", document.reason_codes);
    }
    if document.payload.phases.iter().any(|p| {
        p.workers.iter().any(|w| {
            w.cpu_time_state == Some(serverbench_core::v2::CpuTimeState::ExceedsWallInterval)
        })
    }) {
        out.push_str("WARNING: A worker CPU-time clock exceeded its wall interval. Raw deltas are retained and flagged; do not interpret them as utilization.\n");
    }
    out.push_str("Raw throughput describes this preview protocol; compare v1 and v2 as separate experiments.\n");
    out
}
