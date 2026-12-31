//! Reads Argo Rollout resources straight from the Kubernetes API.
//!
//! Everything the verdict needs (`status.stableRS`, `status.currentPodHash`,
//! `status.pauseConditions`, `status.abort`) is state the Rollout controller
//! already writes back to the CR, so no Argo Rollouts API is involved.

use async_trait::async_trait;
use kube::api::{Api, ApiResource, DynamicObject, GroupVersionKind, ListParams};
use serde_json::Value;
use thiserror::Error;

use super::application::{nested, nested_str};
use crate::gate::{AppSnapshot, RolloutSnapshot};

/// Argo CD's tracking annotation, `<app>:<group>/<kind>:<namespace>/<name>`.
/// Its key is fixed, unlike the label's.
const TRACKING_ANNOTATION: &str = "argocd.argoproj.io/tracking-id";

/// Why a read against the Kubernetes API failed.
#[derive(Debug, Error)]
pub enum ReadError {
    #[error("list rollouts in namespace {namespace:?}: {source}")]
    List {
        namespace: String,
        #[source]
        source: kube::Error,
    },
}

/// Lists the Rollouts of one Application on the cluster the gate runs in. The
/// Kubernetes implementation is the only one in production. The trait exists
/// so the engine and the HTTP handler can be exercised without a cluster.
#[async_trait]
pub trait RolloutReader: Send + Sync {
    /// Returns every Rollout belonging to `app`.
    async fn list(&self, app: &AppSnapshot) -> Result<Vec<RolloutSnapshot>, ReadError>;
}

/// The Argo Rollout resource.
#[must_use]
pub fn rollout_resource() -> ApiResource {
    ApiResource::from_gvk_with_plural(
        &GroupVersionKind::gvk("argoproj.io", "v1alpha1", "Rollout"),
        "rollouts",
    )
}

/// The Kubernetes-backed [`RolloutReader`].
pub struct KubeRolloutReader {
    client: kube::Client,
    tracking_label: String,
}

impl KubeRolloutReader {
    #[must_use]
    pub fn new(client: kube::Client, tracking_label: &str) -> Self {
        Self {
            client,
            tracking_label: tracking_label.to_string(),
        }
    }
}

#[async_trait]
impl RolloutReader for KubeRolloutReader {
    async fn list(&self, app: &AppSnapshot) -> Result<Vec<RolloutSnapshot>, ReadError> {
        let namespace = app.dest_namespace.as_str();
        let api: Api<DynamicObject> = if namespace.is_empty() {
            Api::all_with(self.client.clone(), &rollout_resource())
        } else {
            Api::namespaced_with(self.client.clone(), namespace, &rollout_resource())
        };
        // No selector, because an annotation cannot be selected on.
        let list = api
            .list(&ListParams::default())
            .await
            .map_err(|source| ReadError::List {
                namespace: namespace.to_string(),
                source,
            })?;
        Ok(list
            .items
            .iter()
            .filter_map(|obj| {
                let value = serde_json::to_value(obj).ok()?;
                if !belongs_to(&value, &app.name, &self.tracking_label) {
                    return None;
                }
                // One malformed Rollout must not hide the rest.
                rollout_from_value(&value)
            })
            .collect())
    }
}

/// Reports whether Argo CD tracks this Rollout as part of the named
/// Application.
///
/// The annotation decides when it describes this very object. One copied from
/// another object is ignored, as Argo CD does, and the label is what is left.
fn belongs_to(obj: &Value, app: &str, tracking_label: &str) -> bool {
    let object = format!(
        "argoproj.io/Rollout:{}/{}",
        nested_str(obj, &["metadata", "namespace"]),
        nested_str(obj, &["metadata", "name"])
    );
    match nested_str(obj, &["metadata", "annotations", TRACKING_ANNOTATION]).split_once(':') {
        Some((owner, tracked)) if tracked == object => owner == app,
        _ => nested_str(obj, &["metadata", "labels", tracking_label]) == app,
    }
}

/// Reduces a Rollout document to the fields the gate reasons about, or `None`
/// when the document has no name.
#[must_use]
pub fn rollout_from_value(obj: &Value) -> Option<RolloutSnapshot> {
    let name = nested_str(obj, &["metadata", "name"]);
    if name.is_empty() {
        return None;
    }

    let (strategy, total_steps) = strategy_of(obj);

    Some(RolloutSnapshot {
        name: name.to_string(),
        namespace: nested_str(obj, &["metadata", "namespace"]).to_string(),
        strategy,
        phase: nested_str(obj, &["status", "phase"]).to_string(),
        stable_hash: nested_str(obj, &["status", "stableRS"]).to_string(),
        current_hash: nested_str(obj, &["status", "currentPodHash"]).to_string(),
        current_step: nested(obj, &["status", "currentStepIndex"]).and_then(Value::as_i64),
        total_steps,
        paused: nested(obj, &["status", "pauseConditions"])
            .and_then(Value::as_array)
            .is_some_and(|conditions| !conditions.is_empty()),
        aborted: nested(obj, &["status", "abort"])
            .and_then(Value::as_bool)
            .unwrap_or(false),
        since: since(obj),
    })
}

/// When the Rollout entered its current state.
///
/// The controller stamps an abort and a pause but not a step, so a running
/// update counts from the later of its start and the end of its last pause.
fn since(obj: &Value) -> Option<String> {
    let items = |field: &str| {
        nested(obj, &["status", field])
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
    };
    let pauses = items("pauseConditions");
    // Timestamps are RFC 3339 in UTC, so they order as strings.
    let since = if nested(obj, &["status", "abort"]) == Some(&Value::Bool(true)) {
        Some(nested_str(obj, &["status", "abortedAt"]))
    } else if pauses.is_empty() {
        items("conditions")
            .iter()
            .filter(|c| {
                matches!(nested_str(c, &["type"]), "Completed" | "Paused")
                    && nested_str(c, &["status"]) == "False"
            })
            .map(|c| nested_str(c, &["lastTransitionTime"]))
            .max()
    } else {
        pauses.iter().map(|p| nested_str(p, &["startTime"])).min()
    };
    since.filter(|s| !s.is_empty()).map(ToString::to_string)
}

/// The strategy name and, for a canary, how many steps it declares.
fn strategy_of(obj: &Value) -> (String, usize) {
    if let Some(canary) = nested(obj, &["spec", "strategy", "canary"]) {
        let steps = canary
            .get("steps")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        return ("canary".to_string(), steps);
    }
    if nested(obj, &["spec", "strategy", "blueGreen"]).is_some() {
        return ("blueGreen".to_string(), 0);
    }
    (String::new(), 0)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn rollout_reads_every_field() {
        let obj = json!({
            "metadata": {"name": "payment-api", "namespace": "payments"},
            "spec": {"strategy": {"canary": {"steps": [
                {"setWeight": 10}, {"pause": {}}, {"setWeight": 50}, {"pause": {}}
            ]}}},
            "status": {
                "phase": "Paused",
                "stableRS": "aaa",
                "currentPodHash": "bbb",
                "currentStepIndex": 1,
                "pauseConditions": [{"reason": "CanaryPauseStep"}],
                "abort": false
            }
        });
        let snap = rollout_from_value(&obj).unwrap();
        assert_eq!(snap.name, "payment-api");
        assert_eq!(snap.namespace, "payments");
        assert_eq!(snap.strategy, "canary");
        assert_eq!(snap.phase, "Paused");
        assert_eq!(snap.stable_hash, "aaa");
        assert_eq!(snap.current_hash, "bbb");
        assert_eq!(snap.current_step, Some(1));
        assert_eq!(snap.total_steps, 4);
        assert!(snap.paused);
        assert!(!snap.aborted);
        assert!(snap.in_progress());
    }

    #[test]
    fn since_follows_the_current_state() {
        let started = "2026-01-01T00:00:00Z";
        let resumed = "2026-01-01T01:00:00Z";
        let paused = "2026-01-01T02:00:00Z";
        let aborted = "2026-01-01T03:00:00Z";
        let since = |status: Value| {
            rollout_from_value(&json!({"metadata": {"name": "r"}, "status": status}))
                .unwrap()
                .since
        };
        let first_step = json!([
            {"type": "Completed", "status": "False", "lastTransitionTime": started},
            {"type": "Available", "status": "False", "lastTransitionTime": aborted},
        ]);
        let after_pause = json!([
            {"type": "Completed", "status": "False", "lastTransitionTime": started},
            {"type": "Paused", "status": "False", "lastTransitionTime": resumed},
        ]);
        let pause = json!([{"reason": "CanaryPauseStep", "startTime": paused}]);

        assert_eq!(
            since(json!({"conditions": first_step})).as_deref(),
            Some(started)
        );
        assert_eq!(
            since(json!({"conditions": after_pause})).as_deref(),
            Some(resumed)
        );
        assert_eq!(
            since(json!({"conditions": after_pause, "pauseConditions": pause})).as_deref(),
            Some(paused)
        );
        assert_eq!(
            since(json!({"pauseConditions": pause, "abort": true, "abortedAt": aborted}))
                .as_deref(),
            Some(aborted)
        );
        assert_eq!(since(json!({"abort": true})), None);
        assert_eq!(since(json!({})), None);
    }

    #[test]
    fn rollout_defaults_and_strategies() {
        assert!(rollout_from_value(&json!({"spec": {}})).is_none());

        let bare = rollout_from_value(&json!({"metadata": {"name": "r"}})).unwrap();
        assert_eq!(bare.strategy, "");
        assert_eq!(bare.total_steps, 0);
        assert!(bare.current_step.is_none());
        assert!(!bare.paused);
        assert!(!bare.aborted);
        assert!(!bare.in_progress());

        let blue_green = rollout_from_value(&json!({
            "metadata": {"name": "r"},
            "spec": {"strategy": {"blueGreen": {"activeService": "svc"}}},
            "status": {"abort": true}
        }))
        .unwrap();
        assert_eq!(blue_green.strategy, "blueGreen");
        assert!(blue_green.aborted);

        let empty_pause = rollout_from_value(&json!({
            "metadata": {"name": "r"},
            "spec": {"strategy": {"canary": {}}},
            "status": {"pauseConditions": []}
        }))
        .unwrap();
        assert!(!empty_pause.paused);
        assert_eq!(empty_pause.total_steps, 0);
    }

    #[test]
    fn rollout_resource_targets_argoproj() {
        let ar = rollout_resource();
        assert_eq!(ar.group, "argoproj.io");
        assert_eq!(ar.version, "v1alpha1");
        assert_eq!(ar.plural, "rollouts");
        assert_eq!(ar.kind, "Rollout");
    }

    #[test]
    fn ownership_prefers_the_annotation_over_the_label() {
        const LABEL: &str = "argocd.argoproj.io/instance";
        let owned = |annotation: Value, label: Value| {
            let obj = json!({"metadata": {
                "name": "api", "namespace": "payments",
                "annotations": {TRACKING_ANNOTATION: annotation},
                "labels": {LABEL: label},
            }});
            belongs_to(&obj, "prd-api", LABEL)
        };
        let ours = json!("prd-api:argoproj.io/Rollout:payments/api");
        let theirs = json!("other:argoproj.io/Rollout:payments/api");
        let copied = json!("prd-api:argoproj.io/Rollout:payments/web");

        assert!(owned(ours, Value::Null));
        assert!(owned(Value::Null, json!("prd-api")));
        assert!(owned(copied.clone(), json!("prd-api")));
        assert!(!owned(theirs, json!("prd-api")));
        assert!(!owned(copied, Value::Null));
        assert!(!owned(Value::Null, Value::Null));
        assert!(!belongs_to(
            &json!({"metadata": {"name": "api"}}),
            "prd-api",
            LABEL
        ));
    }

    #[test]
    fn read_error_names_the_namespace() {
        let err = ReadError::List {
            namespace: "payments".to_string(),
            source: kube::Error::Api(Box::new(kube::core::Status::failure(
                "forbidden",
                "Forbidden",
            ))),
        };
        assert!(err.to_string().contains("payments"));
    }
}
