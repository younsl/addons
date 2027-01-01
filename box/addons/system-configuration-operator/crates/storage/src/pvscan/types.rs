use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use chrono::{DateTime, Utc};

pub const KIND_PVC: &str = "persistentvolumeclaim";
pub const KIND_PV: &str = "persistentvolume";

pub const REASON_NO_CONSUMER_POD: &str = "no_consumer_pod";
pub const REASON_STATEFULSET_SCALED_DOWN: &str = "statefulset_scaled_down";
pub const REASON_UNBOUND: &str = "unbound";

pub const REASON_AVAILABLE: &str = "available";
pub const REASON_RELEASED: &str = "released";
pub const REASON_FAILED: &str = "failed";
pub const REASON_MISSING_CLAIM: &str = "missing_claim";
pub const REASON_UNUSED_CLAIM: &str = "bound_to_unused_claim";

pub const REASON_MOUNTED_BY_POD: &str = "mounted_by_pod";
pub const REASON_STATEFULSET_SLOT: &str = "statefulset_slot";
pub const REASON_BOUND_TO_USED_CLAIM: &str = "bound_to_used_claim";
pub const REASON_PENDING: &str = "pending";

pub const UNUSED_PVC_REASONS: [&str; 3] = [
    REASON_NO_CONSUMER_POD,
    REASON_STATEFULSET_SCALED_DOWN,
    REASON_UNBOUND,
];
pub const UNUSED_PV_REASONS: [&str; 5] = [
    REASON_RELEASED,
    REASON_AVAILABLE,
    REASON_FAILED,
    REASON_MISSING_CLAIM,
    REASON_UNUSED_CLAIM,
];

pub const PHASE_BOUND: &str = "Bound";
pub const PHASE_AVAILABLE: &str = "Available";
pub const PHASE_RELEASED: &str = "Released";
pub const PHASE_FAILED: &str = "Failed";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pvc {
    pub namespace: String,
    pub name: String,
    pub uid: String,
    pub phase: String,
    pub volume_name: String,
    pub storage_class: String,
    pub capacity_bytes: i64,
    pub annotations: BTreeMap<String, String>,
    pub owned: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pv {
    pub name: String,
    pub uid: String,
    pub phase: String,
    pub storage_class: String,
    pub capacity_bytes: i64,
    pub reclaim_policy: String,
    pub claim_namespace: String,
    pub claim_name: String,
    pub claim_uid: String,
    pub volume_id: String,
    pub annotations: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatefulSet {
    pub namespace: String,
    pub name: String,
    pub replicas: i32,
    pub ordinal_start: i32,
    pub claim_templates: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inventory {
    pub pvcs: Vec<Pvc>,
    pub pvs: Vec<Pv>,
    pub claims_in_use: HashSet<String>,
    pub stateful_sets: Vec<StatefulSet>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Finding {
    pub kind: String,
    pub namespace: String,
    pub name: String,
    pub uid: String,
    pub unused: bool,
    pub reason: String,
    pub unused_since: Option<DateTime<Utc>>,
    pub age: Duration,
    pub reportable: bool,
    pub capacity_bytes: i64,
    pub storage_class: String,
    pub volume_id: String,
    pub volume_name: String,
    pub claim_namespace: String,
    pub claim_name: String,
    pub reclaim_policy: String,
    pub annotations: BTreeMap<String, String>,
    pub owned: bool,
    pub delete_after: Option<DateTime<Utc>>,
}

impl Finding {
    #[must_use]
    pub fn key(&self) -> String {
        if self.namespace.is_empty() {
            self.name.clone()
        } else {
            format!("{}/{}", self.namespace, self.name)
        }
    }

    #[must_use]
    pub fn bound_to(&self) -> String {
        if self.kind == KIND_PVC {
            return self.volume_name.clone();
        }
        if self.claim_name.is_empty() {
            return String::new();
        }
        format!("{}/{}", self.claim_namespace, self.claim_name)
    }

    #[must_use]
    pub const fn unused_days(&self) -> u64 {
        self.age.as_secs() / (24 * 3600)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_and_bound_to() {
        let claim = Finding {
            kind: KIND_PVC.into(),
            namespace: "ns".into(),
            name: "c".into(),
            volume_name: "pv-1".into(),
            ..Finding::default()
        };
        assert_eq!(claim.key(), "ns/c");
        assert_eq!(claim.bound_to(), "pv-1");
        let pv = Finding {
            kind: KIND_PV.into(),
            name: "pv-1".into(),
            claim_namespace: "ns".into(),
            claim_name: "c".into(),
            age: Duration::from_secs(3 * 86400 + 5),
            ..Finding::default()
        };
        assert_eq!(pv.key(), "pv-1");
        assert_eq!(pv.bound_to(), "ns/c");
        assert_eq!(pv.unused_days(), 3);
        let unclaimed = Finding {
            kind: KIND_PV.into(),
            ..Finding::default()
        };
        assert_eq!(unclaimed.bound_to(), "");
    }
}
