use std::process::Command;
fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_serverbench"))
}
#[test]
fn help_and_invalid_parameters() {
    assert!(cli().arg("--help").output().unwrap().status.success());
    assert_eq!(
        cli()
            .args(["benchmark", "--quick", "--full"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        cli()
            .args(["benchmark", "--monthly-cost", "-1"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(2)
    );
}
#[cfg(target_os = "linux")]
#[test]
fn info_is_machine_readable_and_anonymous() {
    let output = cli().args(["info", "--json"]).output().unwrap();
    assert!(output.status.success());
    let v: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(v["cpu"]["usable_cpus"].as_u64().unwrap() > 0);
    assert!(v.get("hostname").is_none());
    assert!(v.get("machine_id").is_none());
}
#[cfg(target_os = "linux")]
#[test]
fn allocation_preview_is_explicit_unscored_and_separate_from_v1() {
    let output = cli()
        .args([
            "info",
            "--profile",
            "v2-preview",
            "--json",
            "--probe-affinity",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let plan: serverbench_core::allocation::AllocationPlan =
        serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(plan.profile, "v2-preview");
    assert!(plan.worker_count > 0);
    assert!(plan
        .selected_cpu_ids
        .iter()
        .all(|id| plan.allowed_ids.contains(id)));
    assert_eq!(plan.actual_worker_cpu_ids, None);
    let text = cli()
        .args(["info", "--profile", "v2-preview"])
        .output()
        .unwrap();
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("planning only; no v2 benchmark or CPU Index"));
    assert!(text.contains("host-side VM"));
    assert!(!text.contains("Some("));
    let quiet = cli()
        .args(["--quiet", "info", "--profile", "v2-preview", "--json"])
        .output()
        .unwrap();
    assert!(quiet.status.success());
    assert!(quiet.stdout.is_empty());
    let original = cli()
        .args(["info", "--profile", "v1", "--json"])
        .output()
        .unwrap();
    assert!(original.status.success());
    let original: serde_json::Value = serde_json::from_slice(&original.stdout).unwrap();
    assert!(original.get("cpu").is_some());
    assert!(original.get("protocol").is_none());
    for args in [
        vec!["info", "--probe-affinity"],
        vec!["info", "--profile", "v2"],
        vec!["benchmark", "--profile", "v2-preview"],
    ] {
        assert_eq!(cli().args(args).output().unwrap().status.code(), Some(2));
    }
}
#[test]
fn missing_result_fails() {
    assert_eq!(
        cli()
            .args(["compare", "nonexistent-a.json", "nonexistent-b.json"])
            .output()
            .unwrap()
            .status
            .code(),
        Some(1)
    );
}

#[test]
fn repeat_options_are_checked_before_starting_work() {
    for args in [
        vec!["benchmark", "--repeat", "0"],
        vec!["benchmark", "--repeat", "101"],
        vec!["benchmark", "--repeat", "1", "--repeat-pause", "1s"],
        vec!["benchmark", "--continue-on-error"],
        vec!["benchmark", "--repeat", "2", "--repeat-pause", "0s"],
    ] {
        let result = cli().args(&args).output().unwrap();
        assert_eq!(result.status.code(), Some(2), "{args:?}");
    }
    let help = cli().args(["benchmark", "--help"]).output().unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("--repeat"));
    assert!(help.contains("--continue-on-error"));
    let version = cli().arg("--version").output().unwrap();
    assert!(String::from_utf8(version.stdout)
        .unwrap()
        .contains(env!("CARGO_PKG_VERSION")));
}
#[test]
fn conditional_comparison_on_single_runs_reports_insufficient_repeats() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/results");
    let output = cli()
        .arg("compare")
        .arg(root.join("legacy-v1-stable.json"))
        .arg(root.join("legacy-v1-variable.json"))
        .args(["--uncertainty", "independent-runs"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("insufficient_repeats"));
    assert!(text.contains("cannot verify these assumptions"));
}

#[test]
fn preview_arguments_reject_unsupported_series_and_out_of_contract_durations() {
    for args in [
        vec!["benchmark", "--profile", "v2-preview", "--repeat", "2"],
        vec!["benchmark", "--profile", "v2-preview", "--sustained", "25h"],
        vec!["benchmark", "--profile", "v2-preview", "--sustained", "1s"],
        vec!["benchmark", "--profile", "unknown"],
    ] {
        let output = cli().args(&args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
    if cfg!(debug_assertions) {
        let output = cli()
            .args(["benchmark", "--profile", "v2-preview", "--quick"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("pinned generic release build"));
    }
}
