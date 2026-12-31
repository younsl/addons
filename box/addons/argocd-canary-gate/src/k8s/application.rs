//! Reduces an Argo CD Application document to the fields the gate reasons
//! about.
//!
//! The webhook gets the document inside `AdmissionReview.request.object`. The
//! UI extension preview has only a name, so [`KubeAppReader`] fetches the
//! Application from the API and both paths share the same parser, which is
//! what keeps the panel and the webhook from disagreeing about what an
//! Application says.

use async_trait::async_trait;
use kube::api::{Api, ApiResource, DynamicObject, GroupVersionKind};
use serde_json::Value;
use thiserror::Error;

use crate::config::{ArgoCd, Config};
use crate::gate::AppSnapshot;

/// How Argo CD addresses the cluster it runs in.
const LOCAL_SERVER: &str = "https://kubernetes.default.svc";

/// Why an Application document could not be reduced to a snapshot.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SnapshotError {
    #[error("application has no metadata.name")]
    MissingName,
}

/// Why a read against the Kubernetes API failed.
#[derive(Debug, Error)]
pub enum AppReadError {
    #[error("get application {name}: {source}")]
    Get {
        name: String,
        #[source]
        source: kube::Error,
    },
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
}

/// Fetches one Application snapshot by name. The Kubernetes implementation is
/// the only one in production. The trait exists so the extension API can be
/// exercised without a cluster.
#[async_trait]
pub trait AppReader: Send + Sync {
    /// Returns `Ok(None)` when the Application does not exist.
    async fn get(&self, name: &str) -> Result<Option<AppSnapshot>, AppReadError>;
}

/// The Argo CD Application resource.
#[must_use]
pub fn application_resource() -> ApiResource {
    ApiResource::from_gvk_with_plural(
        &GroupVersionKind::gvk("argoproj.io", "v1alpha1", "Application"),
        "applications",
    )
}

/// The Kubernetes-backed [`AppReader`].
pub struct KubeAppReader {
    api: Api<DynamicObject>,
    cfg: Config,
}

impl KubeAppReader {
    /// Scopes a reader to the namespace holding the Applications.
    #[must_use]
    pub fn new(client: kube::Client, cfg: Config) -> Self {
        Self {
            api: Api::namespaced_with(client, &cfg.argocd.namespace, &application_resource()),
            cfg,
        }
    }
}

#[async_trait]
impl AppReader for KubeAppReader {
    async fn get(&self, name: &str) -> Result<Option<AppSnapshot>, AppReadError> {
        match self.api.get(name).await {
            Ok(obj) => {
                let value = serde_json::to_value(&obj).unwrap_or(Value::Null);
                Ok(Some(snapshot_from_value(&value, &self.cfg)?))
            }
            Err(kube::Error::Api(status)) if status.code == 404 => Ok(None),
            Err(source) => Err(AppReadError::Get {
                name: name.to_string(),
                source,
            }),
        }
    }
}

/// Reduces an Application document to a snapshot.
pub fn snapshot_from_value(obj: &Value, cfg: &Config) -> Result<AppSnapshot, SnapshotError> {
    let name = nested_str(obj, &["metadata", "name"]);
    if name.is_empty() {
        return Err(SnapshotError::MissingName);
    }

    let server = nested_str(obj, &["spec", "destination", "server"]);
    let cluster = match nested_str(obj, &["spec", "destination", "name"]) {
        "" => server,
        name => name,
    };
    Ok(AppSnapshot {
        name: name.to_string(),
        dest_namespace: nested_str(obj, &["spec", "destination", "namespace"]).to_string(),
        cluster: cluster.to_string(),
        local: is_local(cluster, &cfg.argocd),
        rollouts: managed_rollouts(obj),
        health: nested_str(obj, &["status", "health", "status"]).to_string(),
        skip_requested: skip_requested(obj, &cfg.exempt.annotation),
    })
}

fn is_local(cluster: &str, argocd: &ArgoCd) -> bool {
    cluster.is_empty()
        || cluster.trim_end_matches('/') == LOCAL_SERVER
        || argocd.local_cluster_names.iter().any(|n| n == cluster)
}

/// The names of the Rollouts in `status.resources`, which Argo CD fills in whichever
/// tracking method it uses.
fn managed_rollouts(obj: &Value) -> Vec<String> {
    nested(obj, &["status", "resources"])
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| {
            nested_str(r, &["group"]) == "argoproj.io" && nested_str(r, &["kind"]) == "Rollout"
        })
        .map(|r| nested_str(r, &["name"]).to_string())
        .collect()
}

fn skip_requested(obj: &Value, annotation: &str) -> bool {
    nested(obj, &["metadata", "annotations", annotation])
        .and_then(Value::as_str)
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
}

/// Walks a decoded document and returns the value at `path`.
pub fn nested<'a>(obj: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(obj, |current, key| current.get(key))
}

/// Walks a decoded document and returns the string at `path`, or `""`.
pub fn nested_str<'a>(obj: &'a Value, path: &[&str]) -> &'a str {
    nested(obj, path)
        .and_then(Value::as_str)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const SKIP: &str = "canary-gate.younsl.github.io/skip";

    #[test]
    fn snapshot_reads_every_field() {
        let obj = json!({
            "metadata": {"name": "prd-api", "annotations": {SKIP: " TRUE "}},
            "spec": {"destination": {"namespace": "payments", "name": "prd"}},
            "status": {"health": {"status": "Suspended"}, "resources": [
                {"group": "argoproj.io", "kind": "Rollout", "version": "v1alpha1",
                 "namespace": "payments", "name": "api"},
                {"group": "apps", "kind": "Deployment", "name": "worker"},
                {"group": "argoproj.io", "kind": "AnalysisTemplate", "name": "smoke"},
            ]}
        });
        let snap = snapshot_from_value(&obj, &Config::default()).unwrap();
        assert_eq!(snap.name, "prd-api");
        assert_eq!(snap.cluster, "prd");
        assert!(!snap.local);
        assert_eq!(snap.rollouts, ["api"]);
        assert_eq!(snap.health, "Suspended");
        assert_eq!(snap.dest_namespace, "payments");
        assert!(snap.skip_requested);
    }

    #[test]
    fn local_destinations_are_recognised() {
        let cfg = Config::parse("argocd:\n  localClusterNames: [in-cluster, hub]\n").unwrap();
        let local = |destination: Value| {
            let obj = json!({"metadata": {"name": "a"}, "spec": {"destination": destination}});
            snapshot_from_value(&obj, &cfg).unwrap().local
        };
        assert!(local(json!({})));
        assert!(local(json!({"server": "https://kubernetes.default.svc"})));
        assert!(local(json!({"server": "https://kubernetes.default.svc/"})));
        assert!(local(json!({"name": "in-cluster"})));
        assert!(local(json!({"name": "hub"})));
        assert!(!local(json!({"name": "prd"})));
        assert!(!local(json!({"server": "https://10.0.0.1"})));
    }

    #[test]
    fn snapshot_defaults_and_errors() {
        let cfg = Config::default();
        let err = snapshot_from_value(&json!({"spec": {}}), &cfg).unwrap_err();
        assert_eq!(err, SnapshotError::MissingName);

        let snap = snapshot_from_value(&json!({"metadata": {"name": "api"}}), &cfg).unwrap();
        assert_eq!(snap.dest_namespace, "");
        assert!(!snap.skip_requested);

        let obj = json!({"metadata": {"name": "api", "annotations": {SKIP: "yes"}}});
        assert!(!snapshot_from_value(&obj, &cfg).unwrap().skip_requested);
        assert!(snap.rollouts.is_empty(), "{:?}", snap.rollouts);
    }

    #[test]
    fn application_resource_targets_argoproj() {
        let ar = application_resource();
        assert_eq!(ar.group, "argoproj.io");
        assert_eq!(ar.version, "v1alpha1");
        assert_eq!(ar.plural, "applications");
        assert_eq!(ar.kind, "Application");
    }

    #[test]
    fn read_error_messages_name_the_operation() {
        let err: AppReadError = SnapshotError::MissingName.into();
        assert_eq!(err.to_string(), "application has no metadata.name");
    }

    #[test]
    fn nested_helpers_walk_and_default() {
        let obj = json!({"a": {"b": "c"}});
        assert_eq!(nested_str(&obj, &["a", "b"]), "c");
        assert_eq!(nested_str(&obj, &["a", "x"]), "");
        assert!(nested(&obj, &["a"]).is_some());
        assert!(nested(&obj, &["z", "b"]).is_none());
    }
}
