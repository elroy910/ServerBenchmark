use serverbench_core::allocation::{AllocationPlan, Limit, Observation, Ratio};
use std::fmt::Write;

fn observation<T>(value: &Observation<T>, format: impl FnOnce(&T) -> String) -> String {
    match value {
        Observation::Known(v) => format(v),
        Observation::Unavailable => "unavailable".into(),
        Observation::Unreadable => "unreadable".into(),
        Observation::Malformed => "malformed".into(),
    }
}
fn quota(value: &Observation<Limit<Ratio>>) -> String {
    observation(value, |limit| match limit {
        Limit::Unlimited => "unlimited (visible scopes only)".into(),
        Limit::Limited(q) => format!(
            "{}/{} us = {:.6} CPU-equivalents (visible ceiling)",
            q.numerator,
            q.denominator,
            q.display_value()
        ),
    })
}
pub fn console(plan: &AllocationPlan) -> String {
    let mut out = format!("ServerBench allocation preview — {}\nProfile: {} (planning only; no v2 benchmark or CPU Index)\nPerspective: {}\n", plan.protocol, plan.profile, plan.perspective);
    let _ = writeln!(out, "Logical CPU IDs visible: {}\nProcess affinity: {:?}\nEffective cpuset: {}\nOnline CPU IDs: {}\nAllowed CPU IDs: {:?}",
        observation(&plan.logical_cpu_ids_visible, |ids| format!("{ids:?}")), plan.process_affinity_ids,
        observation(&plan.effective_cpuset_ids, |ids| format!("{ids:?}")),
        observation(&plan.online_ids, |ids| format!("{ids:?}")), plan.allowed_ids);
    let _ = writeln!(out, "CPU quota: {}", quota(&plan.visible_quota));
    for scope in &plan.cpu_limits.scopes {
        let _ = writeln!(
            out,
            "  Visible CPU scope {} (leaf=0): {}",
            scope.ordinal,
            quota(&scope.observation)
        );
    }
    let _ = writeln!(out, "Cgroup version: {}\nVisible CPU hierarchy fully observed: {}\nHidden ancestry possible: {}",
        plan.cpu_limits.cgroup_version.map_or_else(|| "unavailable".into(), |v| v.to_string()),
        plan.cpu_limits.visible_hierarchy_complete, plan.cpu_limits.hidden_ancestry_possible);
    let _ = writeln!(
        out,
        "Visible memory limit: {}",
        observation(&plan.visible_memory_limit, |limit| match limit {
            Limit::Unlimited => "unlimited (visible scopes only)".into(),
            Limit::Limited(n) => format!("{n} bytes"),
        })
    );
    let _ = writeln!(out, "Visible capacity: {:.6} CPU-equivalents\nPlanned workers: {}\nSelected CPU IDs: {:?}\nActual worker CPU IDs: unavailable (planning only)\nPlacement: {}\nTopology confidence: {}\nCore groups ({}): {:?}",
        plan.visible_capacity_cpu_equivalents, plan.worker_count, plan.selected_cpu_ids, plan.placement_policy,
        plan.topology.confidence, plan.perspective, plan.topology.core_groups);
    if let Some(reason) = &plan.topology.fallback_reason {
        let _ = writeln!(out, "Topology fallback: {reason}");
    }
    if let Ok(signature) = plan.signature() {
        let _ = writeln!(out, "Allocation signature: {signature}");
    }
    for warning in &plan.warnings {
        let _ = writeln!(out, "WARNING: {warning}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits_are_not_conflated() {
        assert!(quota(&Observation::Known(Limit::Unlimited))
            .contains("unlimited (visible scopes only)"));
        assert_eq!(quota(&Observation::Unavailable), "unavailable");
        assert_eq!(quota(&Observation::Unreadable), "unreadable");
        assert_eq!(quota(&Observation::Malformed), "malformed");
        assert!(quota(&Observation::Known(Limit::Limited(
            Ratio::new(150000, 100000).unwrap()
        )))
        .contains("1.500000"));
    }
}
