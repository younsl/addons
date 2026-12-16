//! The `ActionsSync` custom resource: action repositories copied from
//! GitHub.com into GitHub Enterprise Server, the way the `actions-sync` tool
//! does.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use kube::{CustomResource, KubeSchema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `owner/name`: an owner as in `LOGIN_PATTERN`, then a repository name.
pub const REPOSITORY_PATTERN: &str =
    r"^[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?/[A-Za-z0-9._-]{1,100}$";
const MAX_REPOSITORIES: usize = 100;

/// Copies action repositories from the source into GHES.
///
/// The source is GitHub.com unless the operator is configured otherwise. A
/// missing organization and repository are created, then every branch and
/// tag is force-updated to match the source on each pass.
#[derive(CustomResource, KubeSchema, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[kube(
    group = "ghes-site-admin-operator.sh",
    version = "v1alpha1",
    kind = "ActionsSync",
    plural = "actionssyncs",
    singular = "actionssync",
    shortname = "ghactions",
    status = "ActionsSyncStatus",
    derive = "PartialEq",
    doc = "Copies action repositories from GitHub.com into GitHub Enterprise Server, every branch and tag.",
    printcolumn = r#"{"name":"Synced","type":"integer","jsonPath":".status.synced"}"#,
    printcolumn = r#"{"name":"Failed","type":"integer","jsonPath":".status.failed"}"#,
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"Reason","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].reason","priority":1}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[cfg_attr(test, kube(cel))]
#[serde(rename_all = "camelCase")]
pub struct ActionsSyncSpec {
    /// The repositories to copy. Two entries may not share a destination,
    /// compared case-insensitively.
    #[schemars(length(min = 1, max = MAX_REPOSITORIES))]
    #[x_kube(validation = Rule::new("self.all(r, self.exists_one(o, (has(o.destination) ? o.destination : o.name).lowerAscii() == (has(r.destination) ? r.destination : r.name).lowerAscii()))").message("two repositories share a destination"))]
    pub repositories: Vec<ActionRepository>,
    /// Create a missing destination organization, which needs a site
    /// administrator token with the `site_admin` scope. `false` reports its
    /// repositories in `status.failedRepositories` until it exists.
    #[serde(default = "yes")]
    pub create_organizations: bool,
    /// Create a missing destination repository. `false` reports it in
    /// `status.failedRepositories` until it exists.
    #[serde(default = "yes")]
    pub create_repositories: bool,
    /// Push into a repository that already has content although this
    /// resource did not record it. Off by default, so an unrelated repository
    /// with the same name is never overwritten. An empty repository is always
    /// used.
    #[serde(default)]
    pub adopt_existing_repositories: bool,
    /// The visibility of a repository the operator creates. `Public` lets
    /// every workflow on the instance use the action. `Internal` also opens
    /// the repository's actions to the whole enterprise. An existing
    /// repository keeps its own.
    #[serde(default)]
    pub visibility: ActionVisibility,
    /// Seconds between two passes. Each pass compares the refs of every
    /// repository and pushes only what changed.
    #[serde(default = "resync_interval_seconds")]
    #[schemars(range(min = 60, max = 86400))]
    pub resync_interval_seconds: u32,
}

const fn yes() -> bool {
    true
}

const fn resync_interval_seconds() -> u32 {
    3600
}

/// One repository: the source, and where it lands on GHES.
#[derive(KubeSchema, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActionRepository {
    /// The source repository, such as `actions/checkout`.
    #[schemars(regex(pattern = REPOSITORY_PATTERN), length(max = 140))]
    pub name: String,
    /// The GHES repository, such as `actions-mirror/checkout`. Defaults to
    /// `name`, which keeps `uses: actions/checkout@v4` working unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(regex(pattern = REPOSITORY_PATTERN), length(max = 140))]
    pub destination: Option<String>,
}

impl ActionRepository {
    pub fn destination(&self) -> &str {
        self.destination.as_deref().unwrap_or(&self.name)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
pub enum ActionVisibility {
    #[default]
    Public,
    Internal,
}

impl ActionVisibility {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Internal => "internal",
        }
    }
}

/// One repository this resource copies into.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SyncedRepository {
    /// The source repository.
    pub source: String,
    /// The GHES repository.
    pub repository: String,
    /// Branches and tags on the source after the last pass.
    #[serde(default)]
    pub refs: i32,
    /// The source's default branch, once the GHES repository uses it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    /// When a pass last pushed a change into the repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_update_time: Option<Time>,
}

/// A repository the last pass could not copy, with the reason.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryIssue {
    pub repository: String,
    pub reason: String,
}

/// What the operator last observed and applied.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ActionsSyncStatus {
    /// The `metadata.generation` the status was computed from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// Repositories that match their source after the last pass.
    #[serde(default)]
    pub synced: i32,
    /// Repositories the last pass could not copy.
    #[serde(default)]
    pub failed: i32,
    /// The repositories this resource copies into. Only these are pushed
    /// into without `adoptExistingRepositories`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<SyncedRepository>,
    /// Repositories the last pass could not copy, by source, with the
    /// reason.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_repositories: Vec<RepositoryIssue>,
    /// When the last pass finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_time: Option<Time>,
    /// `Ready` reports whether every repository matches its source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kube::CustomResourceExt as _;
    use serde_json::json;

    fn sync(repositories: &serde_json::Value) -> ActionsSync {
        ActionsSync::new(
            "actions",
            serde_json::from_value(json!({ "repositories": repositories })).unwrap(),
        )
    }

    #[test]
    fn defaults_apply_on_deserialize() {
        let s = sync(&json!([{"name": "actions/checkout"}])).spec;
        assert!(s.create_organizations);
        assert!(s.create_repositories);
        assert!(!s.adopt_existing_repositories);
        assert_eq!(s.visibility, ActionVisibility::Public);
        assert_eq!(s.resync_interval_seconds, 3600);
        assert_eq!(s.repositories[0].destination(), "actions/checkout");
    }

    #[test]
    fn destination_overrides_the_name() {
        let s = sync(&json!([{"name": "actions/checkout", "destination": "mirror/checkout"}])).spec;
        assert_eq!(s.repositories[0].destination(), "mirror/checkout");
        assert_eq!(ActionVisibility::Internal.as_str(), "internal");
        assert_eq!(ActionVisibility::Public.as_str(), "public");
    }

    #[test]
    fn crd_is_cluster_scoped_with_validations() {
        let crd = ActionsSync::crd();
        assert_eq!(crd.spec.scope, "Cluster");
        assert_eq!(crd.spec.names.plural, "actionssyncs");
        let schema = serde_json::to_string(&crd.spec.versions[0].schema).unwrap();
        assert!(
            schema.contains("two repositories share a destination"),
            "{schema}"
        );
        assert!(schema.contains(r#""maxItems":100"#), "{schema}");
        assert!(schema.contains(r#""minimum":60"#), "{schema}");
        assert!(schema.contains(r#""default":3600"#), "{schema}");
    }

    #[test]
    fn cel_rejects_a_shared_destination() {
        sync(&json!([
            {"name": "actions/checkout"},
            {"name": "actions/setup-node"},
            {"name": "docker/login-action", "destination": "mirror/login-action"}
        ]))
        .validate_cel()
        .unwrap();
        for repos in [
            json!([{"name": "actions/checkout"}, {"name": "Actions/Checkout"}]),
            json!([{"name": "actions/checkout"}, {"name": "acme/checkout", "destination": "actions/checkout"}]),
        ] {
            let err = sync(&repos).validate_cel().unwrap_err();
            assert!(err.to_string().contains("share a destination"), "{err}");
        }
    }
}
