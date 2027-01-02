use std::collections::HashMap;

use async_trait::async_trait;
use chrono::{DateTime, SecondsFormat, Utc};
use k8s_openapi::api::core::v1::{Node as K8sNode, NodeCondition, NodeSpec};
use kube::api::{ListParams, Patch, PatchParams};
use serde::Deserialize;
use system_configuration_common::partial::{self, Partial};

use super::nodes::{PAGE_SIZE, instance_id_from_provider_id};

pub const ANNOTATION_SUFFIX: &str = "protective-cordon";

pub const CONDITION_TYPE: &str = "ProtectiveCordon";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CordonNode {
    pub name: String,
    pub uid: String,
    pub unschedulable: bool,
    pub protective: bool,
    pub condition: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    pub status: bool,
    pub reason: &'static str,
    pub message: String,
    pub at: DateTime<Utc>,
}

#[async_trait]
pub trait CordonApi: Send + Sync {
    async fn list(&self) -> Result<HashMap<String, CordonNode>, String>;
    async fn cordon(&self, name: &str, at: DateTime<Utc>) -> Result<(), String>;
    async fn uncordon(&self, name: &str) -> Result<(), String>;
    async fn forget(&self, name: &str) -> Result<(), String>;
    async fn set_condition(&self, name: &str, condition: &Condition) -> Result<(), String>;
}

#[derive(Clone, Debug, Deserialize)]
struct Conditions {
    conditions: Option<Vec<NodeCondition>>,
}

/// A node without the list of images on it.
type Listed = Partial<K8sNode, Option<NodeSpec>, Conditions>;

pub struct KubeCordon(kube::Api<Listed>);

impl KubeCordon {
    #[must_use]
    pub fn new(client: kube::Client) -> Self {
        Self(kube::Api::all(client))
    }

    async fn patch(&self, name: &str, patch: serde_json::Value) -> Result<(), String> {
        self.0
            .patch(name, &PatchParams::default(), &Patch::Merge(patch))
            .await
            .map(|_| ())
            .map_err(|e| format!("patch node {name}: {e}"))
    }
}

#[async_trait]
impl CordonApi for KubeCordon {
    async fn list(&self) -> Result<HashMap<String, CordonNode>, String> {
        let mut out = HashMap::new();
        let params = ListParams::default().limit(PAGE_SIZE);
        partial::for_each(&self.0, params, |n| out.extend(from_k8s_node(&n)))
            .await
            .map_err(|e| format!("list nodes: {e}"))?;
        Ok(out)
    }

    async fn cordon(&self, name: &str, at: DateTime<Utc>) -> Result<(), String> {
        self.patch(name, cordon_patch(at)).await
    }

    async fn uncordon(&self, name: &str) -> Result<(), String> {
        self.patch(name, uncordon_patch()).await
    }

    async fn forget(&self, name: &str) -> Result<(), String> {
        self.patch(name, forget_patch()).await
    }

    async fn set_condition(&self, name: &str, condition: &Condition) -> Result<(), String> {
        self.0
            .patch_status(
                name,
                &PatchParams::default(),
                &Patch::Strategic(condition_patch(condition)),
            )
            .await
            .map(|_| ())
            .map_err(|e| format!("patch node {name} status: {e}"))
    }
}

#[must_use]
pub fn annotation_key() -> String {
    crate::annotations::key(ANNOTATION_SUFFIX)
}

/// volume-autoscaler 0.1.0 wrote this key, and its cordons must still be lifted.
fn legacy_annotation_key() -> String {
    crate::annotations::legacy_key(ANNOTATION_SUFFIX)
}

fn cordon_patch(at: DateTime<Utc>) -> serde_json::Value {
    serde_json::json!({
        "metadata": {"annotations": {
            annotation_key(): at.to_rfc3339_opts(SecondsFormat::Secs, true),
            legacy_annotation_key(): null,
        }},
        "spec": {"unschedulable": true},
    })
}

fn uncordon_patch() -> serde_json::Value {
    serde_json::json!({
        "metadata": {"annotations": {annotation_key(): null, legacy_annotation_key(): null}},
        "spec": {"unschedulable": null},
    })
}

fn forget_patch() -> serde_json::Value {
    serde_json::json!({"metadata": {"annotations": {annotation_key(): null, legacy_annotation_key(): null}}})
}

/// Merges conditions by `type`, so those of the kubelet are never overwritten.
fn condition_patch(c: &Condition) -> serde_json::Value {
    let at = c.at.to_rfc3339_opts(SecondsFormat::Secs, true);
    serde_json::json!({
        "status": {"conditions": [{
            "type": CONDITION_TYPE,
            "status": if c.status { "True" } else { "False" },
            "reason": c.reason,
            "message": c.message,
            "lastHeartbeatTime": at,
            "lastTransitionTime": at,
        }]},
    })
}

fn from_k8s_node(n: &Listed) -> Option<(String, CordonNode)> {
    let spec = n.spec.as_ref();
    let instance_id = instance_id_from_provider_id(
        spec.and_then(|s| s.provider_id.as_deref())
            .unwrap_or_default(),
    );
    if instance_id.is_empty() {
        return None;
    }
    let node = CordonNode {
        name: n.metadata.name.clone().unwrap_or_default(),
        uid: n.metadata.uid.clone().unwrap_or_default(),
        unschedulable: spec.and_then(|s| s.unschedulable).unwrap_or(false),
        protective: n.metadata.annotations.as_ref().is_some_and(|a| {
            a.contains_key(&annotation_key()) || a.contains_key(&legacy_annotation_key())
        }),
        condition: n
            .status
            .as_ref()
            .and_then(|s| s.conditions.as_ref())
            .and_then(|cs| cs.iter().find(|c| c.type_ == CONDITION_TYPE))
            .map(|c| c.status == "True"),
    };
    Some((instance_id, node))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use k8s_openapi::api::core::v1::NodeStatus;
    use kube::api::ObjectMeta;
    use system_configuration_common::partial::testing::partial;

    use super::*;

    #[test]
    fn legacy_mark_is_still_protective() {
        let mut n = node(
            "aws:///ap-northeast-2a/i-0123456789abcdef0",
            Some(true),
            false,
        );
        n.metadata.annotations = Some(BTreeMap::from([(
            legacy_annotation_key(),
            "2026-10-09T00:00:00Z".to_string(),
        )]));
        assert!(from_k8s_node(&partial(&n)).unwrap().1.protective);
    }

    fn node(provider_id: &str, unschedulable: Option<bool>, marked: bool) -> K8sNode {
        K8sNode {
            metadata: ObjectMeta {
                name: Some("ip-10-0-1-5".into()),
                uid: Some("u".into()),
                annotations: marked.then(|| {
                    BTreeMap::from([(annotation_key(), "2026-10-09T00:00:00Z".to_string())])
                }),
                ..ObjectMeta::default()
            },
            spec: Some(NodeSpec {
                provider_id: Some(provider_id.into()),
                unschedulable,
                ..NodeSpec::default()
            }),
            status: None,
        }
    }

    fn with_condition(mut n: K8sNode, type_: &str, status: &str) -> K8sNode {
        n.status = Some(NodeStatus {
            conditions: Some(vec![NodeCondition {
                type_: type_.into(),
                status: status.into(),
                ..NodeCondition::default()
            }]),
            ..NodeStatus::default()
        });
        n
    }

    #[test]
    fn node_reduction() {
        let (id, n) = from_k8s_node(&partial(&node(
            "aws:///ap-northeast-2a/i-1",
            Some(true),
            true,
        )))
        .unwrap();
        assert_eq!(id, "i-1");
        assert_eq!(
            n,
            CordonNode {
                name: "ip-10-0-1-5".into(),
                uid: "u".into(),
                unschedulable: true,
                protective: true,
                condition: None,
            }
        );
        let (_, n) = from_k8s_node(&partial(&node("aws:///zone/i-2", None, false))).unwrap();
        assert!(!n.unschedulable);
        assert!(!n.protective);
        let marked = node("aws:///zone/i-3", Some(true), true);
        let (_, n) = from_k8s_node(&partial(&with_condition(
            marked.clone(),
            CONDITION_TYPE,
            "True",
        )))
        .unwrap();
        assert_eq!(n.condition, Some(true));
        let (_, n) = from_k8s_node(&partial(&with_condition(
            marked.clone(),
            CONDITION_TYPE,
            "False",
        )))
        .unwrap();
        assert_eq!(n.condition, Some(false));
        let (_, n) =
            from_k8s_node(&partial(&with_condition(marked, "DiskPressure", "True"))).unwrap();
        assert_eq!(n.condition, None);
        assert!(from_k8s_node(&partial(&node("aws:///zone/fargate-x", None, false))).is_none());
        assert!(from_k8s_node(&partial(&K8sNode::default())).is_none());
    }

    #[test]
    fn patch_shapes() {
        let at = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        assert_eq!(
            cordon_patch(at),
            serde_json::json!({
                "metadata": {"annotations": {
                    "volume-autoscaler.sh/protective-cordon": "2023-11-14T22:13:20Z",
                    "volume-autoscaler/protective-cordon": null,
                }},
                "spec": {"unschedulable": true},
            })
        );
        assert_eq!(
            uncordon_patch(),
            serde_json::json!({
                "metadata": {"annotations": {
                    "volume-autoscaler.sh/protective-cordon": null,
                    "volume-autoscaler/protective-cordon": null,
                }},
                "spec": {"unschedulable": null},
            })
        );
        assert_eq!(
            forget_patch(),
            serde_json::json!({"metadata": {"annotations": {
                "volume-autoscaler.sh/protective-cordon": null,
                "volume-autoscaler/protective-cordon": null,
            }}})
        );
        assert_eq!(
            condition_patch(&Condition {
                status: true,
                reason: "ProtectiveCordonApplied",
                message: "m".into(),
                at,
            }),
            serde_json::json!({
                "status": {"conditions": [{
                    "type": "ProtectiveCordon",
                    "status": "True",
                    "reason": "ProtectiveCordonApplied",
                    "message": "m",
                    "lastHeartbeatTime": "2023-11-14T22:13:20Z",
                    "lastTransitionTime": "2023-11-14T22:13:20Z",
                }]},
            })
        );
    }
}
