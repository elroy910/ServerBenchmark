use crate::allocation::{list, observe};
use serverbench_core::allocation::{CpuTopology, Observation, Topology};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

fn id(path: &Path) -> Observation<u32> {
    let value = observe(path, |s| s.parse::<i64>().ok());
    match value {
        Observation::Known(n) if n < 0 => Observation::Unavailable,
        Observation::Known(n) => {
            u32::try_from(n).map_or(Observation::Malformed, Observation::Known)
        }
        Observation::Unavailable => Observation::Unavailable,
        Observation::Unreadable => Observation::Unreadable,
        Observation::Malformed => Observation::Malformed,
    }
}
fn node(path: &Path) -> Observation<u32> {
    let Ok(entries) = fs::read_dir(path) else {
        return Observation::Unavailable;
    };
    let mut ids = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            return Observation::Unreadable;
        };
        let name = entry.file_name();
        if let Some(text) = name.to_str().and_then(|n| n.strip_prefix("node")) {
            if let Ok(n) = text.parse::<u32>() {
                ids.push(n);
            }
        }
    }
    match ids.as_slice() {
        [n] => Observation::Known(*n),
        [] => Observation::Unavailable,
        _ => Observation::Malformed,
    }
}
pub fn discover(root: &Path, allowed: &[u32]) -> Topology {
    let cpus: Vec<_> = allowed
        .iter()
        .map(|cpu| {
            let base = root.join(format!("sys/devices/system/cpu/cpu{cpu}"));
            let topology = base.join("topology");
            let primary = observe(&topology.join("core_cpus_list"), list);
            let siblings = if primary == Observation::Unavailable {
                observe(&topology.join("thread_siblings_list"), list)
            } else {
                primary
            };
            CpuTopology {
                cpu_id: *cpu,
                siblings,
                package_id: id(&topology.join("physical_package_id")),
                die_id: id(&topology.join("die_id")),
                core_id: id(&topology.join("core_id")),
                node_id: node(&base),
                capacity_class: observe(&base.join("cpu_capacity"), |s| {
                    s.parse::<u64>().ok().filter(|n| *n > 0)
                }),
            }
        })
        .collect();
    order(cpus, allowed)
}
fn order(cpus: Vec<CpuTopology>, allowed: &[u32]) -> Topology {
    let groups = validated_groups(&cpus, allowed);
    match groups {
        Some(groups) => {
            let mut placement_order = Vec::with_capacity(allowed.len());
            let rounds = groups.iter().map(Vec::len).max().unwrap_or(0);
            for round in 0..rounds {
                for group in &groups {
                    if let Some(id) = group.get(round) {
                        placement_order.push(*id);
                    }
                }
            }
            Topology {
                confidence: "exposed".into(),
                fallback_reason: None,
                cpus,
                core_groups: groups,
                placement_order,
            }
        }
        None => Topology {
            confidence: "unknown".into(),
            fallback_reason: Some("missing_sentinel_or_inconsistent_core_topology".into()),
            cpus,
            core_groups: Vec::new(),
            placement_order: allowed.to_vec(),
        },
    }
}
fn validated_groups(cpus: &[CpuTopology], allowed: &[u32]) -> Option<Vec<Vec<u32>>> {
    let by_id: BTreeMap<_, _> = cpus.iter().map(|c| (c.cpu_id, c)).collect();
    let mut seen = BTreeSet::new();
    let mut groups = Vec::new();
    let mut core_keys = BTreeSet::new();
    for cpu in cpus {
        if matches!(cpu.die_id, Observation::Malformed)
            || matches!(cpu.node_id, Observation::Malformed)
        {
            return None;
        }
        let siblings = cpu.siblings.known()?;
        if !siblings.contains(&cpu.cpu_id) {
            return None;
        }
        let group: Vec<_> = siblings
            .iter()
            .filter(|id| allowed.binary_search(id).is_ok())
            .copied()
            .collect();
        let package = *cpu.package_id.known()?;
        let core = *cpu.core_id.known()?;
        let die = cpu.die_id.known().copied();
        let node = cpu.node_id.known().copied();
        for id in &group {
            let other = by_id.get(id)?;
            if other.siblings.known()? != siblings
                || other.package_id.known() != Some(&package)
                || other.core_id.known() != Some(&core)
                || other.die_id.known().copied() != die
                || other.node_id.known().copied() != node
            {
                return None;
            }
        }
        if seen.insert(group.clone()) {
            // Separate singleton groups all claiming core 0/package 0 are kernel
            // placeholder topology, not evidence that these are physical cores.
            if !core_keys.insert((package, die, core)) {
                return None;
            }
            groups.push((node, package, die, core, group));
        }
    }
    groups.sort();
    Some(
        groups
            .into_iter()
            .map(|(_, _, _, _, group)| group)
            .collect(),
    )
}
