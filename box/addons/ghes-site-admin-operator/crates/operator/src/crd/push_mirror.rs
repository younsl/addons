//! The `PushMirror` custom resource: every project of a GitLab group and its
//! subgroups, or of every group, pushed to the GitHub Enterprise Server
//! repository of the same name in one organization.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use kube::{CustomResource, KubeSchema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::LOGIN_PATTERN;

const GROUP_PATTERN: &str = r"^[A-Za-z0-9_.][A-Za-z0-9_.-]*(/[A-Za-z0-9_.][A-Za-z0-9_.-]*)*$";
const MAX_EXCLUDES: usize = 1000;

/// Mirrors GitLab groups into one GHES organization.
///
/// The source is one group with its subgroups, or every group. Each project
/// gets a repository named after its path, which the operator creates when it
/// is missing, and a GitLab push mirror into it.
#[derive(CustomResource, KubeSchema, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[kube(
    group = "ghes-site-admin-operator.sh",
    version = "v1alpha1",
    kind = "PushMirror",
    plural = "pushmirrors",
    singular = "pushmirror",
    shortname = "ghmirror",
    status = "PushMirrorStatus",
    derive = "PartialEq",
    doc = "Mirrors every project of a GitLab group and its subgroups, or of every group, into a GitHub Enterprise Server organization.",
    printcolumn = r#"{"name":"Group","type":"string","jsonPath":".spec.gitlab.group"}"#,
    printcolumn = r#"{"name":"All Groups","type":"boolean","jsonPath":".spec.gitlab.allGroups"}"#,
    printcolumn = r#"{"name":"Organization","type":"string","jsonPath":".spec.ghes.organization"}"#,
    printcolumn = r#"{"name":"Projects","type":"integer","jsonPath":".status.projects"}"#,
    printcolumn = r#"{"name":"Mirrored","type":"integer","jsonPath":".status.mirrored"}"#,
    printcolumn = r#"{"name":"Push Failed","type":"integer","jsonPath":".status.pushFailed"}"#,
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"Reason","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].reason","priority":1}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[cfg_attr(test, kube(cel))]
#[serde(rename_all = "camelCase")]
pub struct PushMirrorSpec {
    pub gitlab: GitLabSource,
    pub ghes: GhesTarget,
    /// Whether GitLab pushes on every change. `false` keeps the mirrors but
    /// pauses them.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Push only protected branches.
    #[serde(default)]
    pub only_protected_branches: bool,
    /// Skip refs that diverged on GHES instead of overwriting them.
    #[serde(default)]
    pub keep_divergent_refs: bool,
    #[serde(default)]
    pub sync_options: SyncOptions,
    /// Seconds between two passes over the source projects. GitLab pushes
    /// commits on its own schedule either way.
    #[serde(default = "resync_interval_seconds")]
    #[schemars(range(min = 30, max = 86400))]
    pub resync_interval_seconds: u32,
}

const fn yes() -> bool {
    true
}

const fn resync_interval_seconds() -> u32 {
    300
}

/// The projects to mirror: `group` or `allGroups: true`, not both.
#[derive(KubeSchema, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[x_kube(
    validation = Rule::new("has(self.group) != self.allGroups").message("set either gitlab.group or gitlab.allGroups: true"),
    validation = Rule::new("has(self.group) == has(oldSelf.group) && self.allGroups == oldSelf.allGroups").message("gitlab.group and gitlab.allGroups are immutable"),
    validation = Rule::new("!has(self.group) || !has(self.exclude) || !self.exclude.exists(e, self.group.lowerAscii() == e.lowerAscii() || self.group.lowerAscii().startsWith(e.lowerAscii() + '/'))").message("exclude covers gitlab.group itself, which would skip every project")
)]
#[serde(rename_all = "camelCase")]
pub struct GitLabSource {
    /// The full path of one group, such as `platform` or `platform/backend`.
    /// Its projects and the projects of every subgroup are mirrored, archived
    /// ones included. Immutable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(regex(pattern = GROUP_PATTERN), length(max = 255))]
    #[x_kube(validation = Rule::new("self == oldSelf").message("gitlab.group is immutable"))]
    pub group: Option<String>,
    /// Mirror the projects of every group the GitLab token can see,
    /// archived ones included. Projects in personal namespaces are left out.
    /// Immutable.
    #[serde(default)]
    pub all_groups: bool,
    /// Projects or groups to leave out. An entry matches a project path (the
    /// repository name), a full project path, or a full group path with
    /// everything below it. Compared case-insensitively.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        length(max = MAX_EXCLUDES),
        inner(regex(pattern = GROUP_PATTERN), length(max = 255)),
        extend("x-kubernetes-list-type" = "set")
    )]
    pub exclude: Vec<String>,
}

#[derive(KubeSchema, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GhesTarget {
    /// The organization that receives the repositories. Immutable.
    #[schemars(regex(pattern = LOGIN_PATTERN), length(max = 39))]
    #[x_kube(validation = Rule::new("self == oldSelf").message("ghes.organization is immutable"))]
    pub organization: String,
    /// Create a missing repository. `false` reports the project in
    /// `status.failedProjects` until the repository exists.
    #[serde(default = "yes")]
    pub create_repositories: bool,
    /// Push into a repository that already has content although this
    /// resource did not record it. Off by default, so an unrelated repository
    /// with the same name is never overwritten. An empty repository is always
    /// used.
    #[serde(default)]
    pub adopt_existing_repositories: bool,
    /// The visibility of a repository the operator creates. An existing
    /// repository keeps its own.
    #[serde(default)]
    pub visibility: Visibility,
}

/// Project settings carried over to the GHES repository besides its Git data.
#[derive(KubeSchema, Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncOptions {
    /// Give each repository the topics of its GitLab project, converted to
    /// valid GitHub topic names. The topics replace those set on GHES.
    #[serde(default)]
    pub topics: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
pub enum Visibility {
    #[default]
    Private,
    Internal,
}

impl Visibility {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Internal => "internal",
        }
    }
}

/// One GitLab push mirror this resource manages.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMirror {
    /// The project path with its namespace.
    pub project: String,
    pub project_id: i64,
    pub mirror_id: i64,
    /// The repository name on GHES.
    pub repository: String,
    /// GitLab's state of the last push: `none`, `scheduled`, `started`,
    /// `finished`, or `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_update_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_successful_update_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    /// GitLab's default branch, once the GHES repository uses it too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    /// The topics the GHES repository was last given from GitLab.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<String>,
}

/// A project the operator could not mirror, with the reason.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIssue {
    pub project: String,
    pub reason: String,
}

/// What the operator last observed and applied.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PushMirrorStatus {
    /// The `metadata.generation` the status was computed from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// The GitLab group ID. Unset with `allGroups`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<i64>,
    /// Projects found in the source after the last sync, excluded ones left
    /// out.
    #[serde(default)]
    pub projects: i32,
    /// Projects with a push mirror after the last sync.
    #[serde(default)]
    pub mirrored: i32,
    /// Mirrors whose last push failed.
    #[serde(default)]
    pub push_failed: i32,
    /// Identifies the mirror credentials, so a rotated token replaces every
    /// mirror. Not the token itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_fingerprint: Option<String>,
    /// The push mirrors this resource manages. Only these are updated or
    /// removed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirrors: Vec<ProjectMirror>,
    /// Projects the last sync could not mirror, with the reason.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_projects: Vec<ProjectIssue>,
    /// When the last sync finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_time: Option<Time>,
    /// `Ready` reports whether every project has a mirror and no last push
    /// failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use kube::CustomResourceExt as _;

    #[test]
    fn defaults_apply_on_deserialize() {
        let s: PushMirrorSpec = serde_json::from_value(serde_json::json!({
            "gitlab": {"group": "platform"},
            "ghes": {"organization": "acme"}
        }))
        .unwrap();
        assert_eq!(s.gitlab.group.as_deref(), Some("platform"));
        assert!(!s.gitlab.all_groups);
        assert!(s.enabled);
        assert!(!s.only_protected_branches);
        assert!(!s.keep_divergent_refs);
        assert_eq!(s.resync_interval_seconds, 300);
        assert_eq!(s.gitlab.exclude, Vec::<String>::new());
        assert!(s.ghes.create_repositories);
        assert!(!s.ghes.adopt_existing_repositories);
        assert_eq!(s.ghes.visibility, Visibility::Private);
        assert!(!s.sync_options.topics);
    }

    #[test]
    fn visibility_maps_to_the_api_value() {
        assert_eq!(Visibility::Private.as_str(), "private");
        assert_eq!(Visibility::Internal.as_str(), "internal");
    }

    #[test]
    fn crd_is_cluster_scoped_with_validations() {
        let crd = PushMirror::crd();
        assert_eq!(crd.spec.scope, "Cluster");
        let schema = serde_json::to_string(&crd.spec.versions[0].schema).unwrap();
        assert!(schema.contains("gitlab.group is immutable"), "{schema}");
        assert!(
            schema.contains("ghes.organization is immutable"),
            "{schema}"
        );
        assert!(schema.contains(r#""default":true"#), "{schema}");
        assert!(schema.contains(r#""minimum":30"#), "{schema}");
        assert!(schema.contains(r#""default":300"#), "{schema}");
        assert!(schema.contains(r#""maximum":86400"#), "{schema}");
    }

    fn mirror(gitlab: &serde_json::Value) -> PushMirror {
        PushMirror::new(
            "m",
            serde_json::from_value(serde_json::json!({
                "gitlab": gitlab,
                "ghes": {"organization": "acme"}
            }))
            .unwrap(),
        )
    }

    fn rejected(m: &PushMirror, message: &str) {
        let err = m.validate_cel().expect_err(message);
        assert!(err.to_string().contains(message), "{err}");
    }

    #[test]
    fn cel_accepts_each_source() {
        mirror(&serde_json::json!({"group": "platform/backend", "exclude": ["legacy", "platform/backend/old"]}))
            .validate_cel()
            .unwrap();
        mirror(&serde_json::json!({"allGroups": true, "exclude": ["sandbox"]}))
            .validate_cel()
            .unwrap();
    }

    #[test]
    fn cel_needs_exactly_one_source() {
        rejected(&mirror(&serde_json::json!({})), "set either gitlab.group");
        rejected(
            &mirror(&serde_json::json!({"group": "platform", "allGroups": true})),
            "set either gitlab.group",
        );
    }

    #[test]
    fn cel_rejects_an_exclude_that_covers_the_group() {
        rejected(
            &mirror(
                &serde_json::json!({"group": "platform/backend", "exclude": ["Platform/Backend"]}),
            ),
            "exclude covers gitlab.group",
        );
        rejected(
            &mirror(&serde_json::json!({"group": "platform/backend", "exclude": ["platform"]})),
            "exclude covers gitlab.group",
        );
        mirror(&serde_json::json!({"group": "platform", "exclude": ["plat"]}))
            .validate_cel()
            .unwrap();
    }

    #[test]
    fn cel_keeps_the_source_and_organization() {
        let old = mirror(&serde_json::json!({"group": "platform"}));
        let mut to_all = old.clone();
        to_all.spec.gitlab.group = None;
        to_all.spec.gitlab.all_groups = true;
        let err = to_all.validate_cel_update(&old).unwrap_err();
        assert!(err.to_string().contains("immutable"), "{err}");

        let mut org = old.clone();
        org.spec.ghes.organization = "other".into();
        let err = org.validate_cel_update(&old).unwrap_err();
        assert!(
            err.to_string().contains("ghes.organization is immutable"),
            "{err}"
        );

        let mut excluded = old.clone();
        excluded.spec.gitlab.exclude = vec!["legacy".into()];
        excluded.validate_cel_update(&old).unwrap();
    }
}
