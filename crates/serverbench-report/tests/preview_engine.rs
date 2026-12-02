use serde_json::{json, Value};
use serverbench_core::{
    documents::{StoredDocument, Validity},
    v2,
};
use serverbench_report::{read_document, ReadOutcome};
const FIXTURE: &[u8] =
    include_bytes!("../../../tests/fixtures/results/preview-engine-v2-incomplete.json");
fn fixture() -> Value {
    serde_json::from_slice(FIXTURE).unwrap()
}
fn read(value: &Value) -> serverbench_core::Result<ReadOutcome> {
    read_document(&serde_json::to_vec(value).unwrap())
}
#[test]
fn executing_preview_is_supported_unscored_and_distinct_from_historical_preview() {
    let result = read_document(FIXTURE).unwrap();
    let ReadOutcome::Supported(loaded) = result else {
        panic!("expected supported preview");
    };
    let StoredDocument::PreviewBenchmarkV2(doc) = &loaded.document else {
        panic!("expected preview");
    };
    assert_eq!(doc.protocol_id, v2::ENGINE_PROTOCOL);
    assert!(doc.scores.is_null());
    assert_eq!(doc.payload.phases[0].workload.algorithm_version, 2);
    assert!(serverbench_report::preview_console(doc)
        .contains("Uncalibrated; scores null; no CPU Index"));
    let mut old = fixture();
    old["protocol_id"] = json!(v2::CORE_PROTOCOL);
    old["payload"]["protocol"]["protocol_id"] = json!(v2::CORE_PROTOCOL);
    old["payload"]["protocol"]["window_policy"] = json!("worker-completion-1s-v1");
    assert!(read(&old).is_err());
}
#[test]
fn runtime_evidence_and_fixed_workload_identity_are_required() {
    for (pointer, value) in [
        ("/payload/phases/0/execution", Value::Null),
        ("/payload/phases/0/execution/pinned_cpu_ids", json!([1, 0])),
        (
            "/payload/phases/0/execution/resource_coverage_ns",
            json!("1"),
        ),
        ("/payload/phases/0/execution/window_coverage_ns", json!("1")),
        ("/payload/phases/0/execution/timer_probe_reads", json!(1)),
        ("/payload/phases/0/workload/working_set_bytes", json!("1")),
        ("/payload/phases/0/workload/algorithm_version", json!(1)),
        ("/scores", json!({"cpu_index":1000})),
    ] {
        let mut bad = fixture();
        *bad.pointer_mut(pointer).unwrap() = value;
        assert!(read(&bad).is_err(), "{pointer}");
    }
}
#[test]
fn allocation_changes_and_unreadable_post_snapshot_cannot_be_valid() {
    for after in [Value::Null, json!("3".repeat(64))] {
        let mut document = fixture();
        document["payload"]["phases"][0]["execution"]["allocation_after_sha256"] = after;
        assert!(read(&document).is_err());
        document["status"] = json!("invalid");
        document["reason_codes"] = json!(["allocation_changed"]);
        document["payload"]["phases"][0]["status"] = json!("invalid");
        document["payload"]["phases"][0]["reason_codes"] = json!(["allocation_changed"]);
        let ReadOutcome::Supported(result) = read(&document).unwrap() else {
            panic!("expected preserved invalid data");
        };
        let StoredDocument::PreviewBenchmarkV2(value) = result.document else {
            panic!("expected preview");
        };
        assert_eq!(value.status, Validity::Invalid);
    }
}

#[test]
fn cpu_clock_overshoot_is_preserved_and_flagged_without_clamping() {
    let mut document = fixture();
    let worker = &mut document["payload"]["phases"][0]["workers"][0];
    let raw = worker["finish_offset_ns"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap()
        + 6_000_000;
    worker["cpu_time_ns"] = json!(raw.to_string());
    assert!(read(&document).is_err());
    document["payload"]["phases"][0]["workers"][0]["cpu_time_state"] =
        json!("exceeds_wall_interval");
    let ReadOutcome::Supported(loaded) = read(&document).unwrap() else {
        panic!("expected preview");
    };
    let StoredDocument::PreviewBenchmarkV2(value) = loaded.document else {
        panic!("expected preview");
    };
    assert_eq!(
        value.payload.phases[0].workers[0].cpu_time_ns.unwrap().0,
        raw
    );
    assert!(serverbench_report::preview_console(&value)
        .contains("do not interpret them as utilization"));
    assert_eq!(value.payload.phases[0].status, Validity::Valid);
}
