//! The `Team` custom resource: one GitHub Enterprise Server team, its
//! maintainers, and its members.

use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use kube::{CustomResource, KubeSchema};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{LOGIN_PATTERN, UserIssue};

const MAX_USERS: usize = 500;

/// Declares a team in a GitHub Enterprise Server organization. The operator
/// creates the team when it is missing and keeps its settings, maintainers,
/// and members equal to the spec.
#[derive(CustomResource, KubeSchema, Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[kube(
    group = "ghes-site-admin-operator.sh",
    version = "v1alpha1",
    kind = "Team",
    plural = "teams",
    singular = "team",
    shortname = "ghteam",
    status = "TeamStatus",
    derive = "PartialEq",
    doc = "Declares a GitHub Enterprise Server team with its maintainers and members.",
    printcolumn = r#"{"name":"Organization","type":"string","jsonPath":".spec.organization"}"#,
    printcolumn = r#"{"name":"Slug","type":"string","jsonPath":".status.slug"}"#,
    printcolumn = r#"{"name":"Maintainers","type":"integer","jsonPath":".status.maintainers"}"#,
    printcolumn = r#"{"name":"Members","type":"integer","jsonPath":".status.members"}"#,
    printcolumn = r#"{"name":"Waiting","type":"integer","jsonPath":".status.waiting"}"#,
    printcolumn = r#"{"name":"Ready","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].status"}"#,
    printcolumn = r#"{"name":"Reason","type":"string","jsonPath":".status.conditions[?(@.type==\"Ready\")].reason","priority":1}"#,
    printcolumn = r#"{"name":"Age","type":"date","jsonPath":".metadata.creationTimestamp"}"#
)]
#[x_kube(
    validation = Rule::new("!has(self.maintainers) || !has(self.members) || self.maintainers.all(m, !(m in self.members))").message("a login may be listed in maintainers or members, not both"),
    validation = Rule::new("!has(self.parentTeam) || self.privacy != 'Secret'").message("a Secret team cannot have a parentTeam")
)]
#[serde(rename_all = "camelCase")]
pub struct TeamSpec {
    /// The organization that owns the team. Immutable.
    #[schemars(regex(pattern = LOGIN_PATTERN), length(max = 39))]
    #[x_kube(validation = Rule::new("self == oldSelf").message("organization is immutable"))]
    pub organization: String,
    /// The team name. Defaults to `metadata.name`. Changing it renames the
    /// team, and GitHub derives a new slug from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 255))]
    pub name: Option<String>,
    /// The team description. Unset leaves the description on GitHub as is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(max = 1024))]
    pub description: Option<String>,
    /// `Closed` (visible to every organization member) or `Secret` (visible
    /// to its members and organization owners only).
    #[serde(default)]
    pub privacy: Privacy,
    /// Whether team members get notifications when the team is mentioned.
    /// Unset leaves the setting on GitHub as is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notification_setting: Option<NotificationSetting>,
    /// The slug of the parent team. Unset makes the team a top-level team.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(regex(pattern = r"^[a-z0-9][a-z0-9._-]*$"), length(max = 255))]
    pub parent_team: Option<String>,
    /// Logins with the maintainer role. Logins compare case-insensitively.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        length(max = MAX_USERS),
        inner(regex(pattern = LOGIN_PATTERN), length(max = 39)),
        extend("x-kubernetes-list-type" = "set")
    )]
    pub maintainers: Vec<String>,
    /// Logins with the member role. Logins compare case-insensitively.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        length(max = MAX_USERS),
        inner(regex(pattern = LOGIN_PATTERN), length(max = 39)),
        extend("x-kubernetes-list-type" = "set")
    )]
    pub members: Vec<String>,
    /// What happens to the GitHub team when this resource is deleted:
    /// `Orphan` (default) keeps it, `Delete` deletes it.
    #[serde(default)]
    pub deletion_policy: DeletionPolicy,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
pub enum Privacy {
    #[default]
    Closed,
    Secret,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
pub enum NotificationSetting {
    Enabled,
    Disabled,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
pub enum DeletionPolicy {
    #[default]
    Orphan,
    Delete,
}

/// What the operator last observed and applied.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TeamStatus {
    /// The `metadata.generation` the status was computed from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_generation: Option<i64>,
    /// The team ID on GitHub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    /// The team slug this resource manages. Set once the team exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    /// The team page on GitHub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Maintainers on the team after the last sync.
    #[serde(default)]
    pub maintainers: i32,
    /// Members on the team after the last sync.
    #[serde(default)]
    pub members: i32,
    /// Logins whose organization invitation is still pending.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_invitations: Vec<String>,
    /// Listed logins with no usable account yet: never signed in
    /// (`NotFound`) or `Suspended`. Retried until the account appears.
    #[serde(default)]
    pub waiting: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_users: Vec<UserIssue>,
    /// Logins the last sync could not add, remove, or change, with the reason.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_users: Vec<UserIssue>,
    /// When the last sync finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_sync_time: Option<Time>,
    /// `Ready` reports whether GitHub matches the spec.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<Condition>,
}

impl Team {
    /// The team name on GitHub: `spec.name`, else `metadata.name`.
    pub fn team_name(&self) -> String {
        self.spec
            .name
            .clone()
            .or_else(|| self.metadata.name.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kube::CustomResourceExt as _;

    fn team(name: Option<&str>) -> Team {
        let mut t = Team::new(
            "platform",
            TeamSpec {
                organization: "acme".into(),
                name: name.map(str::to_string),
                description: None,
                privacy: Privacy::default(),
                notification_setting: None,
                parent_team: None,
                maintainers: vec![],
                members: vec![],
                deletion_policy: DeletionPolicy::default(),
            },
        );
        t.metadata.name = Some("platform".into());
        t
    }

    #[test]
    fn team_name_defaults_to_metadata_name() {
        assert_eq!(team(None).team_name(), "platform");
        assert_eq!(team(Some("Platform Team")).team_name(), "Platform Team");
    }

    #[test]
    fn spec_defaults_apply_on_deserialize() {
        let spec: TeamSpec = serde_json::from_value(serde_json::json!({
            "organization": "acme"
        }))
        .unwrap();
        assert_eq!(spec.privacy, Privacy::Closed);
        assert_eq!(spec.deletion_policy, DeletionPolicy::Orphan);
        assert_eq!(spec.maintainers, Vec::<String>::new());
    }

    #[test]
    fn crd_is_cluster_scoped_with_validations() {
        let crd = Team::crd();
        assert_eq!(crd.spec.scope, "Cluster");
        let schema = serde_json::to_string(&crd.spec.versions[0].schema).unwrap();
        assert!(schema.contains("organization is immutable"), "{schema}");
        assert!(schema.contains("x-kubernetes-list-type"), "{schema}");
        assert!(schema.contains("a Secret team cannot have a parentTeam"));
    }
}
