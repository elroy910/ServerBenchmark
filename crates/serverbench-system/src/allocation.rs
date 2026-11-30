//! Read-only allocation discovery for the future v2 runner. V1 never calls this.
use serverbench_core::{
    allocation::{AllocationPlan, Hierarchy, Limit, Observation, Ratio, Scope, PLAN_PROTOCOL},
    v2::Counter,
    Error, Result,
};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Component, Path, PathBuf},
};

pub(crate) fn observe<T>(path: &Path, parse: impl FnOnce(&str) -> Option<T>) -> Observation<T> {
    match fs::read_to_string(path) {
        Ok(text) => parse(text.trim()).map_or(Observation::Malformed, Observation::Known),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Observation::Unavailable,
        Err(_) => Observation::Unreadable,
    }
}
pub(crate) fn list(text: &str) -> Option<Vec<u32>> {
    if text.is_empty() {
        return Some(Vec::new());
    }
    let mut ids = BTreeSet::new();
    for token in text.split(',') {
        let parse = |v: &str| {
            (!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
                .then(|| v.parse::<u32>().ok())
                .flatten()
                .filter(|v| *v <= 1_048_576)
        };
        let (first, last) = match token.split_once('-') {
            Some((a, b)) => (parse(a)?, parse(b)?),
            None => {
                let n = parse(token)?;
                (n, n)
            }
        };
        if first > last {
            return None;
        }
        ids.extend(first..=last);
    }
    Some(ids.into_iter().collect())
}
fn positive(text: &str) -> Option<u64> {
    (text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
        .filter(|n| *n > 0)
}
pub fn parse_quota(text: &str, version: u8) -> Option<Limit<Ratio>> {
    if ![1, 2].contains(&version) {
        return None;
    }
    let fields: Vec<_> = text.split_whitespace().collect();
    if fields.len() != 2 {
        return None;
    }
    let period = positive(fields[1])?;
    if (version == 2 && fields[0] == "max") || (version == 1 && fields[0] == "-1") {
        Some(Limit::Unlimited)
    } else {
        Some(Limit::Limited(
            Ratio::new(positive(fields[0])?, period).ok()?,
        ))
    }
}
fn decode_mount(text: &str) -> String {
    text.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}
fn absolute_safe(text: &str) -> bool {
    text.starts_with('/')
        && !text.contains('\\')
        && !text.contains('\0')
        && !Path::new(text)
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
}
struct Location {
    version: u8,
    leaf: PathBuf,
    mount: PathBuf,
    complete: bool,
}

/// Controller-specific resolution supports v1 split mounts and hybrid setups.
/// No claim is made that the visible cgroup namespace is the host namespace.
fn locate(root: &Path, controller: &str) -> Observation<Location> {
    let membership = observe(&root.join("proc/self/cgroup"), |s| Some(s.to_owned()));
    let mounts = observe(&root.join("proc/self/mountinfo"), |s| Some(s.to_owned()));
    let (members, mounts) = match (membership, mounts) {
        (Observation::Known(a), Observation::Known(b)) => (a, b),
        (Observation::Unreadable, _) | (_, Observation::Unreadable) => {
            return Observation::Unreadable
        }
        _ => return Observation::Unavailable,
    };
    let mut lines = Vec::new();
    for line in members.lines() {
        let p: Vec<_> = line.splitn(3, ':').collect();
        if p.len() != 3
            || p[0].parse::<u32>().is_err()
            || (p[0] == "0") != p[1].is_empty()
            || !absolute_safe(p[2])
        {
            return Observation::Malformed;
        }
        lines.push(p);
    }
    if lines.is_empty() {
        return Observation::Malformed;
    }
    let member = lines
        .iter()
        .find(|p| p[1].split(',').any(|c| c == controller))
        .or_else(|| lines.iter().find(|p| p[0] == "0" && p[1].is_empty()));
    let Some(member) = member else {
        return Observation::Unavailable;
    };
    let version = if member[1].is_empty() { 2 } else { 1 };
    if !absolute_safe(member[2]) {
        return Observation::Malformed;
    }
    let mut malformed_mount = false;
    for line in mounts.lines() {
        let Some((before, after)) = line.split_once(" - ") else {
            malformed_mount = true;
            continue;
        };
        let b: Vec<_> = before.split_whitespace().collect();
        let a: Vec<_> = after.split_whitespace().collect();
        if b.len() < 6 || a.len() < 3 {
            malformed_mount = true;
            continue;
        }
        if (version == 2 && a[0] != "cgroup2")
            || (version == 1 && (a[0] != "cgroup" || !a[2].split(',').any(|c| c == controller)))
        {
            continue;
        }
        let mount_root = decode_mount(b[3]);
        let mount_point = decode_mount(b[4]);
        if !absolute_safe(&mount_root) || !absolute_safe(&mount_point) {
            return Observation::Malformed;
        }
        let relative = if member[2] == "/" {
            Path::new("")
        } else {
            Path::new(member[2])
                .strip_prefix(&mount_root)
                .unwrap_or_else(|_| Path::new(member[2].trim_start_matches('/')))
        };
        let mount = root.join(mount_point.trim_start_matches('/'));
        return Observation::Known(Location {
            version,
            leaf: mount.join(relative),
            mount,
            complete: mount_root == "/" && member[2] != "/",
        });
    }
    if malformed_mount || mounts.is_empty() {
        Observation::Malformed
    } else {
        Observation::Unavailable
    }
}
fn hierarchy<T>(
    root: &Path,
    controller: &str,
    get: impl Fn(&Path, u8, bool) -> Observation<T>,
) -> Hierarchy<T> {
    let location = locate(root, controller);
    let (location, failure) = match location {
        Observation::Known(v) => (Some(v), Observation::Unavailable),
        Observation::Malformed => (None, Observation::Malformed),
        Observation::Unreadable => (None, Observation::Unreadable),
        Observation::Unavailable => (None, Observation::Unavailable),
    };
    let Some(location) = location else {
        return Hierarchy {
            cgroup_version: None,
            visible_hierarchy_complete: false,
            hidden_ancestry_possible: true,
            scopes: vec![Scope {
                ordinal: 0,
                observation: failure,
            }],
        };
    };
    let mut scopes = Vec::new();
    let mut dir = location.leaf;
    loop {
        let at_root = dir == location.mount && location.complete;
        scopes.push(Scope {
            ordinal: scopes.len() as u32,
            observation: get(&dir, location.version, at_root),
        });
        if dir == location.mount {
            break;
        }
        if !dir.pop() || !dir.starts_with(&location.mount) {
            break;
        }
    }
    let complete = location.complete
        && scopes
            .iter()
            .all(|s| matches!(s.observation, Observation::Known(_)));
    Hierarchy {
        cgroup_version: Some(location.version),
        visible_hierarchy_complete: complete,
        hidden_ancestry_possible: true,
        scopes,
    }
}
fn cpu_limit(dir: &Path, version: u8, true_root: bool) -> Observation<Limit<Ratio>> {
    if version == 2 {
        let value = observe(&dir.join("cpu.max"), |s| parse_quota(s, version));
        // The real v2 root has no cpu.max. Do not apply this to namespace roots.
        if true_root && value == Observation::Unavailable {
            Observation::Known(Limit::Unlimited)
        } else {
            value
        }
    } else {
        let q = observe(&dir.join("cpu.cfs_quota_us"), |s| Some(s.to_owned()));
        let p = observe(&dir.join("cpu.cfs_period_us"), |s| Some(s.to_owned()));
        match (q, p) {
            (Observation::Known(q), Observation::Known(p)) => parse_quota(&format!("{q} {p}"), 1)
                .map_or(Observation::Malformed, Observation::Known),
            (Observation::Unreadable, _) | (_, Observation::Unreadable) => Observation::Unreadable,
            _ => Observation::Unavailable,
        }
    }
}
fn memory_limit(dir: &Path, version: u8, true_root: bool) -> Observation<Limit<Counter>> {
    let name = if version == 2 {
        "memory.max"
    } else {
        "memory.limit_in_bytes"
    };
    let value = observe(&dir.join(name), |s| {
        if version == 2 && s == "max" {
            Some(Limit::Unlimited)
        } else {
            let n = s.parse::<u64>().ok()?;
            // v1's large PAGE_COUNTER_MAX sentinel is architecture dependent;
            // keep its numeric bound instead of guessing that it is unlimited.
            Some(Limit::Limited(Counter(n)))
        }
    });
    if version == 2 && true_root && value == Observation::Unavailable {
        Observation::Known(Limit::Unlimited)
    } else {
        value
    }
}
fn cpuset(dir: &Path, version: u8, _: bool) -> Observation<Vec<u32>> {
    let names = if version == 2 {
        ["cpuset.cpus.effective", "cpuset.cpus.effective"]
    } else {
        ["cpuset.effective_cpus", "cpuset.cpus"]
    };
    let first = observe(&dir.join(names[0]), list);
    if version == 1 && first == Observation::Unavailable {
        match observe(&dir.join(names[1]), list) {
            // A configured empty v1 cpuset inherits; it is not an empty effective mask.
            Observation::Known(ids) if ids.is_empty() => Observation::Unavailable,
            other => other,
        }
    } else {
        first
    }
}
fn failure<T, U>(value: &Observation<T>) -> Observation<U> {
    match value {
        Observation::Unreadable => Observation::Unreadable,
        Observation::Malformed => Observation::Malformed,
        _ => Observation::Unavailable,
    }
}
fn minimum<T: Clone>(
    h: &Hierarchy<Limit<T>>,
    less: impl Fn(&T, &T) -> bool,
) -> Observation<Limit<T>> {
    let mut bound: Option<T> = None;
    let mut unknown = None;
    for scope in &h.scopes {
        match &scope.observation {
            Observation::Known(Limit::Limited(value)) => {
                if bound.as_ref().is_none_or(|old| less(value, old)) {
                    bound = Some(value.clone());
                }
            }
            Observation::Known(Limit::Unlimited) => {}
            other => {
                if unknown.is_none() {
                    unknown = Some(failure(other));
                }
            }
        }
    }
    // A known finite ceiling remains a ceiling even if another ancestor is unreadable.
    match bound {
        Some(value) => Observation::Known(Limit::Limited(value)),
        None => unknown.unwrap_or(Observation::Known(Limit::Unlimited)),
    }
}

pub fn discover(
    root: &Path,
    affinity: Vec<usize>,
    virtualized: Option<bool>,
) -> Result<AllocationPlan> {
    let mut affinity: Vec<u32> = affinity
        .into_iter()
        .map(|n| {
            u32::try_from(n)
                .ok()
                .filter(|n| *n <= 1_048_576)
                .ok_or_else(|| Error::new(5, "CPU ID out of range"))
        })
        .collect::<Result<_>>()?;
    affinity.sort_unstable();
    affinity.dedup();
    let cpu_limits = hierarchy(root, "cpu", cpu_limit);
    let memory_limits = hierarchy(root, "memory", memory_limit);
    let cpuset_scopes = hierarchy(root, "cpuset", cpuset);
    let mut effective_cpuset: Option<Vec<u32>> = None;
    for s in &cpuset_scopes.scopes {
        if let Observation::Known(ids) = &s.observation {
            effective_cpuset = Some(match effective_cpuset {
                Some(old) => old
                    .into_iter()
                    .filter(|id| ids.binary_search(id).is_ok())
                    .collect(),
                None => ids.clone(),
            });
        }
    }
    let effective_cpuset_ids = effective_cpuset
        .map(Observation::Known)
        .unwrap_or_else(|| failure(&cpuset_scopes.scopes[0].observation));
    let online_ids = observe(&root.join("sys/devices/system/cpu/online"), list);
    let logical_cpu_ids_visible = observe(&root.join("proc/cpuinfo"), |s| {
        let mut ids = BTreeSet::new();
        for (k, v) in s.lines().filter_map(|l| l.split_once(':')) {
            if k.trim() == "processor" {
                let parsed = list(v.trim())?;
                if parsed.len() != 1 {
                    return None;
                }
                ids.insert(parsed[0]);
            }
        }
        (!ids.is_empty()).then(|| ids.into_iter().collect())
    });
    let allowed_ids: Vec<_> = affinity
        .iter()
        .copied()
        .filter(|id| {
            effective_cpuset_ids
                .known()
                .is_none_or(|ids| ids.binary_search(id).is_ok())
                && online_ids
                    .known()
                    .is_none_or(|ids| ids.binary_search(id).is_ok())
        })
        .collect();
    if allowed_ids.is_empty() {
        return Err(Error::new(
            5,
            "empty effective CPU set in preview allocation",
        ));
    }
    let visible_quota = minimum(&cpu_limits, |a, b| a.less_than(*b));
    let visible_memory_limit = minimum(&memory_limits, |a, b| a < b);
    let count_capacity = Ratio::new(allowed_ids.len() as u64, 1)?;
    let capacity = match &visible_quota {
        Observation::Known(Limit::Limited(q)) if q.less_than(count_capacity) => *q,
        _ => count_capacity,
    };
    let worker_count = capacity.ceiling().max(1).min(allowed_ids.len() as u64) as u32;
    let topology = crate::topology::discover(root, &allowed_ids);
    let selected_cpu_ids = topology
        .placement_order
        .iter()
        .take(worker_count as usize)
        .copied()
        .collect();
    let caches = crate::cache::discover(root, &allowed_ids);
    let mut warnings = vec!["Visible cgroup ancestry does not establish host-side VM or hidden namespace limits; capacity is a visible ceiling, not a reservation.".into()];
    if !cpu_limits.visible_hierarchy_complete {
        warnings.push("CPU limits are incompletely observed; known finite bounds are retained, and unavailable limits are not unlimited.".into());
    }
    if effective_cpuset_ids.known().is_none() || online_ids.known().is_none() {
        warnings.push("Some CPU masks are unavailable or invalid; allowed IDs use the known masks and process affinity.".into());
    }
    if topology.confidence == "unknown" {
        warnings.push(
            "Topology is unknown or inconsistent; selection falls back to ascending CPU IDs."
                .into(),
        );
    }
    let mut plan = AllocationPlan {
        protocol: PLAN_PROTOCOL.into(),
        profile: "v2-preview".into(),
        allocation_signature_sha256: String::new(),
        architecture: std::env::consts::ARCH.into(),
        perspective: if virtualized == Some(true) {
            "guest-visible"
        } else {
            "process-visible; physical host unverified"
        }
        .into(),
        logical_cpu_ids_visible,
        process_affinity_ids: affinity,
        effective_cpuset_ids,
        online_ids,
        allowed_ids,
        cpu_limits,
        memory_limits,
        cpuset_scopes,
        visible_quota,
        visible_memory_limit,
        capacity,
        visible_capacity_cpu_equivalents: capacity.display_value(),
        worker_count,
        selected_cpu_ids,
        actual_worker_cpu_ids: None,
        placement_policy: "physical-first-v1".into(),
        buffer_ownership: "private-worker-first-touch-v1".into(),
        topology,
        caches,
        warnings,
    };
    plan.execution_signature()?;
    plan.allocation_signature_sha256 = plan.signature()?;
    Ok(plan)
}

pub fn current() -> Result<AllocationPlan> {
    let legacy = crate::current()?;
    discover(Path::new("/"), crate::affinity()?, legacy.virtualized)
}

/// Probe a disposable thread; the caller's affinity and host settings stay intact.
pub fn probe_pin(cpu: u32) -> Result<()> {
    let allowed = crate::affinity()?;
    if !allowed.contains(&(cpu as usize)) {
        return Err(Error::new(5, "probe CPU is outside current affinity"));
    }
    std::thread::Builder::new()
        .name("allocation-probe".into())
        .spawn(move || {
            if !crate::pin(cpu as usize) || crate::affinity()? != [cpu as usize] {
                return Err(Error::new(5, "preview affinity pin verification failed"));
            }
            Ok(())
        })
        .map_err(|_| Error::new(5, "cannot create preview affinity probe thread"))?
        .join()
        .map_err(|_| Error::new(5, "preview affinity probe thread failed"))?
}
