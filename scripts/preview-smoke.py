#!/usr/bin/env python3
"""Functional native preview check, never a calibration or performance baseline."""
import hashlib
import json
import os
from pathlib import Path
import platform
import signal
import subprocess
import sys
import time

binary = Path(sys.argv[1]).resolve()
directory = Path(sys.argv[2]).resolve()
directory.mkdir(parents=True, exist_ok=True)
allowed = sorted(os.sched_getaffinity(0))[:2]


def pin_child():
    os.sched_setaffinity(0, allowed)


def args(path):
    return [str(binary), "benchmark", "--profile", "v2-preview", "--quick",
            "--sustained", "10s", "--quiet", "--label", "Synthetic smoke execution",
            "--output", str(path)]


def check(path, complete):
    value = json.loads(path.read_text())
    assert value["protocol_id"] == "cpu-v2-preview/core-v2"
    assert value["scores"] is None and value["score_status"] == "uncalibrated"
    assert value["build"]["binary_sha256"] == hashlib.sha256(binary.read_bytes()).hexdigest()
    assert value["build"]["dependency_lock_sha256"] == hashlib.sha256(Path("Cargo.lock").read_bytes()).hexdigest()
    phases = value["payload"]["phases"]
    if complete:
        assert value["status"] == "valid" and len(phases) == 12
    else:
        assert value["status"] == "incomplete" and "interrupted" in value["reason_codes"]
        assert phases and phases[0]["status"] == "valid"
    for phase in phases:
        units = int(phase["completed_units"])
        assert units == sum(int(w["completed_units"]) for w in phase["workers"])
        assert units == sum(int(w["completed_units"]) for w in phase["throughput_windows"]) + sum(map(int, phase["tail_units"]))
        for i, worker in enumerate(phase["workers"]):
            assert worker["cpu_id"] in allowed and worker["cpu_time_ns"] is not None
            assert int(worker["completed_units"]) == int(worker["completed_batches"]) * int(phase["workload"]["units_per_batch"])
            assert int(worker["completed_units"]) == sum(int(w["per_worker_units"][i]) for w in phase["throughput_windows"]) + int(phase["tail_units"][i])
        evidence = phase["execution"]
        assert int(evidence["window_coverage_ns"]) == len(phase["throughput_windows"]) * 10**9
        if phase["status"] == "valid":
            assert evidence["allocation_before_sha256"] == evidence["allocation_after_sha256"]
            assert int(evidence["window_coverage_ns"]) == int(phase["nominal_duration_ns"])
    # The Rust reader applies all semantic validation; preview comparison stays unscored.
    imported = subprocess.run([str(binary), "compare", str(path), str(path)], capture_output=True, text=True, timeout=30)
    assert imported.returncode == 0, imported.stderr
    assert "uncalibrated" in imported.stdout.lower()
    return value


complete_path = directory / "preview-complete.json"
partial_path = directory / "preview-interrupted.json"
assert not complete_path.exists() and not partial_path.exists(), "smoke destinations already exist"
result = subprocess.run(args(complete_path), capture_output=True, text=True, preexec_fn=pin_child, timeout=150)
assert result.returncode == 0, result.stderr
assert not result.stdout and not result.stderr, "quiet preview emitted routine output"
check(complete_path, True)

process = subprocess.Popen(args(partial_path), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, preexec_fn=pin_child)
try:
    deadline = time.monotonic() + 40
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise AssertionError(f"preview exited before cancellation: {process.communicate()}")
        if partial_path.exists():
            current = json.loads(partial_path.read_text())
            if current["payload"]["phases"]:
                break
        time.sleep(0.05)
    else:
        raise AssertionError("no completed phase checkpoint before cancellation")
    time.sleep(0.5)
    process.send_signal(signal.SIGINT)
    stdout, stderr = process.communicate(timeout=20)
    assert process.returncode == 130, stderr
    partial = check(partial_path, False)
    assert partial["payload"]["phases"][0]["status"] == "valid"
finally:
    if process.poll() is None:
        process.kill()
        process.communicate()

print(f"Preview completion, reader, exact counters, affinity and cancellation passed on {platform.machine()}; functional evidence only.")
