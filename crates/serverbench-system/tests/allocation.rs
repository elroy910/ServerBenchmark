use serverbench_core::{
    allocation::{AllocationPlan, Limit, Observation, Ratio},
    v2::Counter,
};
use serverbench_system::allocation::{discover, parse_quota};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new(v1: bool) -> Self {
        let path = std::env::temp_dir().join(format!(
            "serverbench-allocation-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let f = Self(path);
        let text = if v1 {
            include_str!("../../../tests/fixtures/allocation/v1-split.json")
        } else {
            include_str!("../../../tests/fixtures/allocation/v2-sparse-smt.json")
        };
        let values: serde_json::Value = serde_json::from_str(text).unwrap();
        for (path, text) in values.as_object().unwrap() {
            f.put(path, text.as_str().unwrap());
        }
        f
    }
    fn put(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn remove(&self, path: &str) {
        fs::remove_file(self.0.join(path)).unwrap();
    }
    fn plan(&self) -> AllocationPlan {
        discover(&self.0, vec![1032, 8, 2, 0, 2], Some(true)).unwrap()
    }
    fn quota(&self, leaf: &str, parent: &str) {
        self.put("sys/fs/cgroup/tenant/job/cpu.max", leaf);
        self.put("sys/fs/cgroup/tenant/cpu.max", parent);
    }
    fn core(&self, cpu: u32, siblings: &str, package: i32, core: u32) {
        let base = format!("sys/devices/system/cpu/cpu{cpu}/topology");
        self.put(&format!("{base}/core_cpus_list"), siblings);
        self.put(&format!("{base}/physical_package_id"), &package.to_string());
        self.put(&format!("{base}/core_id"), &core.to_string());
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn sparse_smt_parent_bound_and_context() {
    let f = Fixture::new(false);
    let p = f.plan();
    assert_eq!(p.process_affinity_ids, [0, 2, 8, 1032]);
    assert_eq!(p.allowed_ids, [0, 2, 8, 1032]);
    assert_eq!(p.worker_count, 2);
    assert_eq!(p.capacity.display_value(), 1.5);
    assert_eq!(p.selected_cpu_ids, [0, 2]);
    assert_eq!(p.topology.placement_order, [0, 2, 8, 1032]);
    assert_eq!(p.topology.confidence, "exposed");
    assert_eq!(p.topology.cpus[1].capacity_class, Observation::Known(512));
    assert_eq!(
        p.visible_memory_limit,
        Observation::Known(Limit::Limited(Counter(4294967296)))
    );
    assert_eq!(
        p.caches.known().unwrap()[0].size_bytes,
        Observation::Known(Counter(65536))
    );
    assert!(p.cpu_limits.visible_hierarchy_complete);
    assert!(p.cpu_limits.hidden_ancestry_possible);
    assert_eq!(p.perspective, "guest-visible");
    assert_eq!(p.actual_worker_cpu_ids, None);
    assert_eq!(p.signature().unwrap(), p.allocation_signature_sha256);
    let execution = p.execution_signature().unwrap();
    execution.validate().unwrap();
    assert_eq!(execution.worker_count, 2);
    assert!(!execution.visibility_complete);
    let json = serde_json::to_string(&p).unwrap();
    assert!(!json.contains("tenant"));
    assert!(!json.contains("/sys/"));
    let decoded: AllocationPlan = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, p);
    assert_eq!(decoded.signature().unwrap(), p.signature().unwrap());
}

#[test]
fn quota_ceiling_is_exact_at_large_near_integer_boundaries() {
    let f = Fixture::new(false);
    for (q, capacity, workers) in [
        ("50000 100000", 0.5, 1),
        ("100000 100000", 1., 1),
        ("150000 100000", 1.5, 2),
        ("400000 100000", 4., 4),
        ("800000 100000", 4., 4),
        ("9007199254740993 9007199254740992", 1., 2),
        ("18446744073709551615 18446744073709551614", 1., 2),
    ] {
        f.quota(q, "max 100000");
        let p = f.plan();
        assert_eq!(p.visible_capacity_cpu_equivalents, capacity, "{q}");
        assert_eq!(p.worker_count, workers, "{q}");
    }
    assert!(Ratio::new(u64::MAX - 1, u64::MAX)
        .unwrap()
        .less_than(Ratio::new(u64::MAX, u64::MAX - 1).unwrap()));
    assert_eq!(Ratio::new(u64::MAX, 1).unwrap().ceiling(), u64::MAX);
    assert!(Ratio::new(0, 1).is_err());
    assert!(Ratio::new(1, 0).is_err());
    for text in [
        "max 0",
        "1 0",
        "0 1",
        "-2 1",
        "1 2 extra",
        "NaN 1",
        "1.5 1",
        "1",
    ] {
        assert_eq!(parse_quota(text, 2), None, "{text}");
    }
}

#[test]
fn limit_availability_and_unlimited_are_distinct() {
    let f = Fixture::new(false);
    f.quota("max 100000", "max 100000");
    assert_eq!(f.plan().visible_quota, Observation::Known(Limit::Unlimited));
    f.remove("sys/fs/cgroup/tenant/job/cpu.max");
    assert_eq!(f.plan().visible_quota, Observation::Unavailable);
    f.put("sys/fs/cgroup/tenant/job/cpu.max", "broken");
    assert_eq!(f.plan().visible_quota, Observation::Malformed);
    f.remove("sys/fs/cgroup/tenant/job/cpu.max");
    fs::create_dir(f.0.join("sys/fs/cgroup/tenant/job/cpu.max")).unwrap();
    assert_eq!(f.plan().visible_quota, Observation::Unreadable);
    // Unknown leaf does not erase the known finite parent ceiling.
    f.put("sys/fs/cgroup/tenant/cpu.max", "50000 100000");
    let p = f.plan();
    assert_eq!(p.worker_count, 1);
    assert_eq!(p.capacity.display_value(), 0.5);
    assert!(!p.cpu_limits.visible_hierarchy_complete);
    assert_eq!(p.cpu_limits.scopes[0].observation, Observation::Unreadable);
    f.put("sys/fs/cgroup/tenant/job/memory.max", "broken");
    f.put("sys/fs/cgroup/tenant/memory.max", "max");
    assert_eq!(f.plan().visible_memory_limit, Observation::Malformed);
}

#[test]
fn masks_intersect_and_empty_means_no_workers() {
    let f = Fixture::new(false);
    f.quota("max 100000", "max 100000");
    f.put("sys/fs/cgroup/tenant/job/cpuset.cpus.effective", "8,1032");
    let p = f.plan();
    assert_eq!(p.selected_cpu_ids, [8, 1032]);
    assert_eq!(p.topology.core_groups, [vec![8], vec![1032]]);
    f.put("sys/devices/system/cpu/online", "1032");
    assert_eq!(f.plan().selected_cpu_ids, [1032]);
    f.put("sys/devices/system/cpu/online", "0");
    assert!(discover(&f.0, vec![0, 2, 8, 1032], None).is_err());
    f.put("sys/devices/system/cpu/online", "0,2,8,1032");
    f.put("sys/fs/cgroup/tenant/job/cpuset.cpus.effective", "");
    assert!(discover(&f.0, vec![0, 2, 8, 1032], None).is_err());
    assert!(discover(&f.0, vec![], None).is_err());
}

#[test]
fn strict_mask_parsing_and_missing_online() {
    let f = Fixture::new(false);
    for text in [
        "0,,2",
        "0-",
        "3-2",
        "-1",
        "+1",
        "1048577",
        "0, 2",
        "0-999999999",
    ] {
        f.put("sys/devices/system/cpu/online", text);
        assert_eq!(f.plan().online_ids, Observation::Malformed, "{text}");
    }
    f.remove("sys/devices/system/cpu/online");
    let p = f.plan();
    assert_eq!(p.online_ids, Observation::Unavailable);
    assert_eq!(p.allowed_ids, [0, 2, 8, 1032]);
    assert!(p.warnings.iter().any(|w| w.contains("masks")));
}

#[test]
fn smt4_rounds_and_socket_node_order_are_deterministic() {
    let f = Fixture::new(false);
    f.quota("max 100000", "max 100000");
    // Add a second four-way core with lower package/node sort order.
    for cpu in [0, 2, 8, 1032] {
        f.core(cpu, "0,2,8,1032", 1, 0);
    }
    for cpu in [1, 3, 9, 1033] {
        f.core(cpu, "1,3,9,1033", 0, 0);
    }
    for cpu in [0, 2, 8, 1032] {
        fs::create_dir_all(f.0.join(format!("sys/devices/system/cpu/cpu{cpu}/node1"))).unwrap();
    }
    for cpu in [1, 3, 9, 1033] {
        fs::create_dir_all(f.0.join(format!("sys/devices/system/cpu/cpu{cpu}/node0"))).unwrap();
    }
    f.put("sys/devices/system/cpu/online", "0-3,8-9,1032-1033");
    for path in [
        "sys/fs/cgroup/tenant/job/cpuset.cpus.effective",
        "sys/fs/cgroup/tenant/cpuset.cpus.effective",
        "sys/fs/cgroup/cpuset.cpus.effective",
    ] {
        f.put(path, "0-3,8-9,1032-1033");
    }
    let p = discover(&f.0, vec![1033, 1032, 9, 8, 3, 2, 1, 0], None).unwrap();
    assert_eq!(p.topology.placement_order, [1, 0, 3, 2, 9, 8, 1033, 1032]);
    assert_eq!(p.worker_count, 8);
}

#[test]
fn unknown_sentinel_placeholder_and_contradictory_topology_fall_back() {
    for change in 0..7 {
        let f = Fixture::new(false);
        match change {
            0 => f.remove("sys/devices/system/cpu/cpu0/topology/core_cpus_list"),
            1 => f.put(
                "sys/devices/system/cpu/cpu0/topology/physical_package_id",
                "-1",
            ),
            2 => f.put("sys/devices/system/cpu/cpu0/topology/core_cpus_list", "0"),
            3 => f.put("sys/devices/system/cpu/cpu0/topology/core_cpus_list", "8"),
            4 => {
                for cpu in [0, 2, 8, 1032] {
                    f.core(cpu, &cpu.to_string(), 0, 0);
                }
            }
            5 => f.put("sys/devices/system/cpu/cpu0/topology/core_id", "-1"),
            _ => f.put(
                "sys/devices/system/cpu/cpu0/topology/core_cpus_list",
                "0,,8",
            ),
        }
        let p = f.plan();
        assert_eq!(p.topology.confidence, "unknown", "change {change}");
        assert_eq!(p.topology.placement_order, [0, 2, 8, 1032]);
    }
}

#[test]
fn arm_style_thread_siblings_fallback_and_unknown_capacity() {
    let f = Fixture::new(false);
    for (cpu, siblings) in [(0, "0,8"), (8, "0,8"), (2, "2,1032"), (1032, "2,1032")] {
        f.remove(&format!(
            "sys/devices/system/cpu/cpu{cpu}/topology/core_cpus_list"
        ));
        f.put(
            &format!("sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list"),
            siblings,
        );
        f.put(
            &format!("sys/devices/system/cpu/cpu{cpu}/topology/die_id"),
            "-1",
        );
    }
    f.remove("sys/devices/system/cpu/cpu0/cpu_capacity");
    let p = f.plan();
    assert_eq!(p.topology.confidence, "exposed");
    assert_eq!(p.topology.cpus[0].capacity_class, Observation::Unavailable);
    assert_eq!(p.selected_cpu_ids, [0, 2]);
}

#[test]
fn split_v1_mounts_inherited_cpuset_and_unchanged_legacy_floor() {
    let f = Fixture::new(true);
    let p = discover(&f.0, vec![0, 1, 2, 3], None).unwrap();
    assert_eq!(p.cpu_limits.cgroup_version, Some(1));
    assert_eq!(p.allowed_ids, [1, 2, 3]);
    assert_eq!(p.worker_count, 1);
    assert_eq!(p.capacity.display_value(), 0.5);
    assert_eq!(
        p.visible_memory_limit,
        Observation::Known(Limit::Limited(Counter(2147483648)))
    );
    f.put("sys/fs/cgroup/cpu/tenant/cpu.cfs_quota_us", "150000");
    let new = discover(&f.0, vec![0, 1, 2, 3], None).unwrap();
    let old = serverbench_system::detect(&f.0, vec![0, 1, 2, 3]).unwrap();
    assert_eq!(new.worker_count, 2);
    assert_eq!(old.cpu.usable_cpus, 1);
    assert_eq!(old.cpu.effective_capacity, 1.5);
    assert_eq!(old.cpu.affinity_cpus, [1, 2, 3]);
    // Effective empty is literal even on v1; configured empty is inherited.
    f.put("sys/fs/cgroup/cpuset/tenant/job/cpuset.effective_cpus", "");
    assert!(discover(&f.0, vec![0, 1, 2, 3], None).is_err());
}

#[test]
fn hidden_namespaces_escaped_mounts_and_traversal() {
    let f = Fixture::new(false);
    f.put("proc/self/cgroup", "0::/\n");
    f.put(
        "proc/self/mountinfo",
        "30 20 0:28 /hidden /sys/fs/cgroup rw - cgroup2 cgroup rw\n",
    );
    // Missing cpu.max at a namespace root must never become unlimited.
    let p = f.plan();
    assert_eq!(p.visible_quota, Observation::Unavailable);
    assert!(!p.cpu_limits.visible_hierarchy_complete);
    f.put("sys/fs/cgroup/cpu.max", "max 100000");
    assert_eq!(f.plan().visible_quota, Observation::Known(Limit::Unlimited));
    assert!(f.plan().cpu_limits.hidden_ancestry_possible);
    f.put("proc/self/cgroup", "0::/hidden/child\n");
    f.put("sys/fs/cgroup/child/cpu.max", "50000 100000");
    assert_eq!(f.plan().capacity.display_value(), 0.5);
    f.put("proc/self/cgroup", "0::/../escape\n");
    assert_eq!(f.plan().visible_quota, Observation::Malformed);
    f.put("proc/self/cgroup", "0::/job\n");
    f.put(
        "proc/self/mountinfo",
        "30 20 0:28 / /sys/fs/cgroup\\040space rw - cgroup2 cgroup rw\n",
    );
    f.put("sys/fs/cgroup space/job/cpu.max", "50000 100000");
    assert_eq!(f.plan().capacity.display_value(), 0.5);
}

#[test]
fn hybrid_selects_controller_specific_v1_membership() {
    let f = Fixture::new(true);
    let membership = fs::read_to_string(f.0.join("proc/self/cgroup")).unwrap();
    let mounts = fs::read_to_string(f.0.join("proc/self/mountinfo")).unwrap();
    f.put("proc/self/cgroup", &format!("0::/unified\n{membership}"));
    f.put(
        "proc/self/mountinfo",
        &format!("40 20 0:40 / /unified rw - cgroup2 cgroup rw\n{mounts}"),
    );
    let p = discover(&f.0, vec![0, 1, 2, 3], None).unwrap();
    assert_eq!(p.cpu_limits.cgroup_version, Some(1));
    assert_eq!(p.capacity.display_value(), 0.5);
}

#[test]
fn changed_allocation_signatures_exclude_transient_resource_context() {
    let f = Fixture::new(false);
    let before = f.plan();
    f.put("proc/loadavg", "9.0 8.0 7.0 1/2 3");
    f.put(
        "sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq",
        "999999",
    );
    f.put("sys/class/thermal/thermal_zone0/temp", "90000");
    f.put("sys/fs/cgroup/tenant/job/memory.current", "999999");
    let mut context = f.plan();
    context.warnings.push("context".into());
    context.caches = Observation::Unavailable;
    assert!(!context.changed_since(&before).unwrap());
    f.quota("50000 100000", "300000 200000");
    assert!(f.plan().changed_since(&before).unwrap());
    f.quota("150001 100000", "300000 200000");
    f.put("sys/devices/system/cpu/online", "0,2,8");
    assert!(f.plan().changed_since(&before).unwrap());
    f.put("sys/devices/system/cpu/online", "0,2,8,1032");
    f.put("sys/fs/cgroup/tenant/job/cpuset.cpus.effective", "0,2,8");
    assert!(f.plan().changed_since(&before).unwrap());
}

#[test]
#[cfg(target_os = "linux")]
fn runtime_pin_probe_is_confined_and_leaves_caller_unchanged() {
    let before = serverbench_system::affinity().unwrap();
    serverbench_system::allocation::probe_pin(before[0] as u32).unwrap();
    assert_eq!(serverbench_system::affinity().unwrap(), before);
    assert!(serverbench_system::allocation::probe_pin(1_048_577).is_err());
    assert_eq!(serverbench_system::affinity().unwrap(), before);
}

#[test]
fn unavailable_proc_and_sys_are_explicit() {
    let f = Fixture::new(false);
    f.remove("proc/self/cgroup");
    let p = f.plan();
    assert_eq!(p.visible_quota, Observation::Unavailable);
    assert_eq!(p.cpu_limits.cgroup_version, None);
    assert!(p.cpu_limits.hidden_ancestry_possible);
    assert_eq!(p.effective_cpuset_ids, Observation::Unavailable);
    assert_eq!(p.worker_count, 4);
    assert_eq!(p.allowed_ids, [0, 2, 8, 1032]);
}

#[test]
fn malformed_membership_and_mounts_are_not_missing_limits() {
    let f = Fixture::new(false);
    for text in [
        "nonsense",
        "x:cpu:/tenant/job",
        "0:cpu:/tenant/job",
        "0::relative",
        "",
    ] {
        f.put("proc/self/cgroup", text);
        assert_eq!(f.plan().visible_quota, Observation::Malformed, "{text}");
    }
    f.put("proc/self/cgroup", "0::/tenant/job");
    f.put("proc/self/mountinfo", "malformed mountinfo");
    assert_eq!(f.plan().visible_quota, Observation::Malformed);
    f.remove("proc/self/mountinfo");
    assert_eq!(f.plan().visible_quota, Observation::Unavailable);
}

#[test]
fn malformed_optional_topology_falls_back_and_topology_changes_signature() {
    let f = Fixture::new(false);
    let before = f.plan();
    f.put("sys/devices/system/cpu/cpu0/topology/die_id", "bad");
    let after = f.plan();
    assert_eq!(after.topology.confidence, "unknown");
    assert!(after.changed_since(&before).unwrap());
}

// Ensure fixture paths remain relative and do not silently become host reads.
#[test]
fn fixture_maps_use_relative_paths() {
    for text in [
        include_str!("../../../tests/fixtures/allocation/v1-split.json"),
        include_str!("../../../tests/fixtures/allocation/v2-sparse-smt.json"),
    ] {
        let values: serde_json::Value = serde_json::from_str(text).unwrap();
        for key in values.as_object().unwrap().keys() {
            assert!(!Path::new(key).is_absolute());
            assert!(!key.contains(".."));
        }
    }
}
