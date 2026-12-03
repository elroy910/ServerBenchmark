//! Allocation planning diagnostics. Separate from immutable v1/v2 result documents.
use crate::{v2::Counter, Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const PLAN_PROTOCOL: &str = "allocation-plan-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum Observation<T> {
    Known(T),
    Unavailable,
    Unreadable,
    Malformed,
}
impl<T> Observation<T> {
    pub fn known(&self) -> Option<&T> {
        match self {
            Self::Known(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "value", rename_all = "snake_case")]
pub enum Limit<T> {
    Limited(T),
    Unlimited,
}

/// Positive exact ratio; raw quota/period remain in scope records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RatioFields")]
pub struct Ratio {
    pub numerator: Counter,
    pub denominator: Counter,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RatioFields {
    numerator: Counter,
    denominator: Counter,
}
impl TryFrom<RatioFields> for Ratio {
    type Error = Error;
    fn try_from(value: RatioFields) -> Result<Self> {
        Self::new(value.numerator.0, value.denominator.0)
    }
}
impl Ratio {
    pub fn new(numerator: u64, denominator: u64) -> Result<Self> {
        if numerator == 0 || denominator == 0 {
            return Err(Error::new(4, "nonpositive allocation ratio"));
        }
        Ok(Self {
            numerator: Counter(numerator),
            denominator: Counter(denominator),
        })
    }
    pub fn less_than(self, other: Self) -> bool {
        u128::from(self.numerator.0) * u128::from(other.denominator.0)
            < u128::from(other.numerator.0) * u128::from(self.denominator.0)
    }
    pub fn ceiling(self) -> u64 {
        self.numerator.0 / self.denominator.0
            + u64::from(self.numerator.0 % self.denominator.0 != 0)
    }
    pub fn display_value(self) -> f64 {
        self.numerator.0 as f64 / self.denominator.0 as f64
    }
    pub fn reduced(self) -> Self {
        let (mut a, mut b) = (self.numerator.0, self.denominator.0);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        Self {
            numerator: Counter(self.numerator.0 / a),
            denominator: Counter(self.denominator.0 / a),
        }
    }
}

/// Ordinal 0 is the process's leaf; increasing ordinals are visible ancestors.
/// Paths and task identifiers are deliberately absent from exported data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope<T> {
    pub ordinal: u32,
    pub observation: Observation<T>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hierarchy<T> {
    pub cgroup_version: Option<u8>,
    pub visible_hierarchy_complete: bool,
    pub hidden_ancestry_possible: bool,
    pub scopes: Vec<Scope<T>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuTopology {
    pub cpu_id: u32,
    pub siblings: Observation<Vec<u32>>,
    pub package_id: Observation<u32>,
    pub die_id: Observation<u32>,
    pub core_id: Observation<u32>,
    pub node_id: Observation<u32>,
    pub capacity_class: Observation<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topology {
    pub confidence: String,
    pub fallback_reason: Option<String>,
    pub cpus: Vec<CpuTopology>,
    pub core_groups: Vec<Vec<u32>>,
    pub placement_order: Vec<u32>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cache {
    pub cpu_id: u32,
    pub index: u32,
    pub level: Observation<u32>,
    pub kind: Observation<String>,
    pub size_bytes: Observation<Counter>,
    pub shared_cpu_ids: Observation<Vec<u32>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AllocationPlan {
    pub protocol: String,
    pub profile: String,
    pub allocation_signature_sha256: String,
    pub architecture: String,
    pub perspective: String,
    pub logical_cpu_ids_visible: Observation<Vec<u32>>,
    pub process_affinity_ids: Vec<u32>,
    pub effective_cpuset_ids: Observation<Vec<u32>>,
    pub online_ids: Observation<Vec<u32>>,
    pub allowed_ids: Vec<u32>,
    pub cpu_limits: Hierarchy<Limit<Ratio>>,
    pub memory_limits: Hierarchy<Limit<Counter>>,
    pub cpuset_scopes: Hierarchy<Vec<u32>>,
    pub visible_quota: Observation<Limit<Ratio>>,
    pub visible_memory_limit: Observation<Limit<Counter>>,
    pub capacity: Ratio,
    pub visible_capacity_cpu_equivalents: f64,
    pub worker_count: u32,
    pub selected_cpu_ids: Vec<u32>,
    /// No timed workers exist in PR-2. A later engine records verified placement.
    pub actual_worker_cpu_ids: Option<Vec<u32>>,
    pub placement_policy: String,
    pub buffer_ownership: String,
    pub topology: Topology,
    pub caches: Observation<Vec<Cache>>,
    pub warnings: Vec<String>,
}

/// Stable allocation identity for future preview repeats and phase-boundary checks.
/// It includes observed sets, exact limits/availability, topology and policy, but
/// excludes load, frequency, temperature, memory consumption, labels and caches.
impl AllocationPlan {
    /// Bridge to PR-0's unchanged preview result contract. Rich observations stay
    /// in this plan; the future engine must also record its actual pinned workers.
    pub fn execution_signature(&self) -> Result<crate::v2::AllocationSignature> {
        use crate::v2::{AllocationSignature, Quota};
        let quota = match &self.visible_quota {
            Observation::Known(Limit::Limited(r)) => Quota::Limited {
                quota_us: r.numerator,
                period_us: r.denominator,
            },
            Observation::Known(Limit::Unlimited) => Quota::Unlimited,
            _ => Quota::Unknown,
        };
        let signature = AllocationSignature {
            allowed_cpu_ids: self.allowed_ids.clone(),
            selected_cpu_ids: self.selected_cpu_ids.clone(),
            worker_count: self.worker_count,
            quota,
            visible_cpu_equivalents: self.visible_capacity_cpu_equivalents,
            visibility_complete: self.cpu_limits.visible_hierarchy_complete
                && !self.cpu_limits.hidden_ancestry_possible,
            placement_policy: self.placement_policy.clone(),
            topology_confidence: self.topology.confidence.clone(),
            buffer_ownership: self.buffer_ownership.clone(),
        };
        signature.validate()?;
        Ok(signature)
    }
    pub fn signature(&self) -> Result<String> {
        let bytes = serde_json::to_vec(&(
            (
                &self.protocol,
                &self.profile,
                &self.architecture,
                &self.perspective,
            ),
            (
                &self.logical_cpu_ids_visible,
                &self.process_affinity_ids,
                &self.effective_cpuset_ids,
                &self.online_ids,
                &self.allowed_ids,
                &self.cpu_limits,
                &self.cpuset_scopes,
                self.capacity.reduced(),
                &self.selected_cpu_ids,
                self.worker_count,
                &self.placement_policy,
                &self.buffer_ownership,
                &self.topology,
            ),
        ))?;
        let mut hash = Sha256::new();
        hash.update(b"serverbench:allocation-plan:v1\0");
        hash.update(bytes);
        Ok(format!("{:x}", hash.finalize()))
    }
    pub fn changed_since(&self, before: &Self) -> Result<bool> {
        Ok(self.signature()? != before.signature()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rationals_round_trip_without_float_loss_and_reject_zero() {
        let value = Ratio::new(9007199254740993, 9007199254740992).unwrap();
        let text = serde_json::to_string(&value).unwrap();
        assert!(text.contains("\"9007199254740993\""));
        assert_eq!(serde_json::from_str::<Ratio>(&text).unwrap(), value);
        assert_eq!(value.ceiling(), 2);
        for text in [
            r#"{"numerator":"1","denominator":"0"}"#,
            r#"{"numerator":"0","denominator":"1"}"#,
            r#"{"numerator":1,"denominator":2}"#,
        ] {
            assert!(serde_json::from_str::<Ratio>(text).is_err());
        }
    }
}
